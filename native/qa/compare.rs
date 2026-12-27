//! Developer-only, read-only comparison of two finalized BD-ROM UDF 2.50
//! images. This parser does not use the BD2ISO authoring or verification code.
//! Build from native/: rustc --edition 2024 -O qa/compare.rs -o target/compare.exe
//!   compare --inspect <image.iso> [--tree]
//!   compare --metadata-only <reference.iso> <candidate.iso>
//!   compare <reference.iso> <candidate.iso>
//! File differences include a zero-based offset, both first byte values in hex,
//! and totals over the entire file, including all subsequent extents.
//! UTF-8 JSON goes to stdout; progress goes to stderr. A successful run reports
//! differences in JSON. Exit code 1 means the comparison could not be completed.
#![forbid(unsafe_code)]
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt::Write as _,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const BLOCK: u64 = 2048;
const LIMIT: u64 = 128 * 1024 * 1024;
const PAYLOAD: usize = 8 * 1024 * 1024;
type Sector = [u8; BLOCK as usize];

fn check(ok: bool, s: &str) -> Result<()> {
    if !ok { Err(s.into()) } else { Ok(()) }
}
// All field reads below are in fixed-size records or validated slices.
fn u16le(a: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(a[i..i + 2].try_into().unwrap())
}
fn u32le(a: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(a[i..i + 4].try_into().unwrap())
}
fn u64le(a: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(a[i..i + 8].try_into().unwrap())
}

fn tag(data: &[u8], expected: u16, position: u32) -> Result<()> {
    check(data.len() >= 16, "Truncated tag")?;
    let crc_data = data
        .get(16..16 + u16le(data, 10) as usize)
        .ok_or("Invalid CRC length")?;
    let mut crc = 0u16;
    for &x in crc_data {
        crc ^= u16::from(x) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x1021
            }
        }
    }
    let sum = data[..16]
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 4)
        .fold(0u8, |v, (_, x)| v.wrapping_add(*x));
    if u16le(data, 0) != expected
        || u32le(data, 12) != position
        || sum != data[4]
        || crc != u16le(data, 8)
    {
        return Err(format!(
            "Invalid UDF tag at block {position}: expected {expected}, found {}, location {}",
            u16le(data, 0),
            u32le(data, 12)
        )
        .into());
    }
    Ok(())
}

fn decode(a: &[u8]) -> Result<String> {
    match a.split_first() {
        Some((8, body)) => Ok(body.iter().copied().map(char::from).collect()),
        Some((16, body)) if body.len().is_multiple_of(2) => Ok(String::from_utf16(
            &body
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_be_bytes)
                .collect::<Vec<_>>(),
        )?),
        _ => Err("Invalid CS0 string".into()),
    }
}
fn label(a: &[u8]) -> Result<String> {
    let (&len, rest) = a.split_last().ok_or("Missing d-string")?;
    if len == 0 {
        return Ok(String::new());
    }
    decode(rest.get(..len as usize).ok_or("Invalid d-string length")?)
}
fn identifier(a: &[u8], start: usize) -> String {
    String::from_utf8_lossy(&a[start + 1..start + 24])
        .trim_end_matches('\0')
        .to_owned()
}

#[derive(Clone, Copy, Debug)]
struct Run {
    offset: u64,
    len: u64,
}
impl Run {
    fn read(self, f: &mut File, dst: &mut [u8]) -> Result<()> {
        check(self.len == dst.len() as u64, "Read size mismatch")?;
        f.seek(SeekFrom::Start(self.offset))?;
        f.read_exact(dst)?;
        Ok(())
    }
}

fn sector(f: &mut File, lba: u32) -> Result<Sector> {
    let mut b = [0u8; BLOCK as usize];
    Run {
        offset: lba as u64 * BLOCK,
        len: BLOCK,
    }
    .read(f, &mut b)?;
    Ok(b)
}

#[derive(Debug)]
struct Node {
    directory: bool,
    bytes: u64,
    runs: Vec<Run>,
    modification: [u8; 12],
}
impl Node {
    fn directory_bytes(&self, f: &mut File) -> Result<Vec<u8>> {
        check(self.bytes <= LIMIT, "Directory exceeds inspection limit")?;
        let mut data = vec![0u8; self.bytes as usize];
        let mut pos = 0;
        for &run in &self.runs {
            let end = pos + run.len as usize;
            run.read(f, &mut data[pos..end])?;
            pos = end;
        }
        Ok(data)
    }
    fn first(&self) -> u64 {
        self.runs.first().map_or(0, |r| r.offset)
    }
}

#[derive(Clone, Copy, PartialOrd, Ord, PartialEq, Eq)]
struct Address {
    map: u16,
    lbn: u32,
}
fn pointer(data: &[u8], at: usize) -> Address {
    Address {
        map: u16le(data, at + 8),
        lbn: u32le(data, at + 4),
    }
}

struct Maps {
    physical: u16,
    metadata: u16,
    partition: Run,
    meta_runs: Vec<Run>,
}
impl Maps {
    fn resolve(&self, loc: Address, len: u64) -> Result<Vec<Run>> {
        let mut pos = u64::from(loc.lbn) * BLOCK;
        let mut remain = len;
        let spans = if loc.map == self.physical {
            std::slice::from_ref(&self.partition)
        } else if loc.map == self.metadata {
            &self.meta_runs
        } else {
            return Err("Unknown partition reference".into());
        };
        let mut runs = Vec::new();
        for run in spans {
            if remain == 0 {
                break;
            }
            if pos >= run.len {
                pos -= run.len;
                continue;
            }
            let size = remain.min(run.len - pos);
            runs.push(Run {
                offset: run.offset + pos,
                len: size,
            });
            remain -= size;
            pos = 0;
        }
        check(remain == 0, "Extent crosses partition boundary")?;
        Ok(runs)
    }
    fn descriptor(&self, f: &mut File, addr: Address) -> Result<(Sector, u64)> {
        let run = self.resolve(addr, BLOCK)?[0];
        let mut b = [0u8; BLOCK as usize];
        run.read(f, &mut b)?;
        Ok((b, run.offset))
    }
    fn node(&self, f: &mut File, addr: Address, kind: u8) -> Result<Node> {
        let (mut b, base) = self.descriptor(f, addr)?;
        let id = u16le(&b, 0);
        tag(&b, id, addr.lbn)?;
        let fixed = match id {
            261 => 176,
            266 => 216,
            _ => return Err(format!("Unsupported file tag {id}").into()),
        };
        check(b[27] == kind, "Unexpected file type in ICB")?;
        let flags = u16le(&b, 34) & 7;
        let bytes = u64le(&b, 56);
        let mtime = if id == 261 { 84 } else { 92 };
        let modification = b[mtime..mtime + 12].try_into()?;
        let mut start = fixed + u32le(&b, fixed - 8) as usize;
        let mut count = u32le(&b, fixed - 4) as usize;
        let mut runs = Vec::new();
        let mut consumed = 0u64;
        let mut seen = BTreeSet::new();
        loop {
            let ads = b
                .get(start..start + count)
                .ok_or("Invalid allocation descriptor list")?;
            if flags == 3 {
                check(count as u64 == bytes, "Embedded size mismatch")?;
                if bytes != 0 {
                    runs.push(Run {
                        offset: base + start as u64,
                        len: bytes,
                    })
                }
                consumed = bytes;
                break;
            }
            let width = match flags {
                0 => 8,
                1 => 16,
                _ => return Err("Extended allocation descriptors unsupported".into()),
            };
            check(
                ads.len().is_multiple_of(width),
                "Invalid allocation descriptor length",
            )?;
            let mut next = None;
            for (n, ad) in ads.chunks_exact(width).enumerate() {
                let encoded = u32le(ad, 0);
                let length = u64::from(encoded & 0x3fff_ffff);
                let place = if flags == 1 {
                    pointer(ad, 0)
                } else {
                    Address {
                        map: addr.map,
                        lbn: u32le(ad, 4),
                    }
                };
                match encoded >> 30 {
                    0 => {
                        check(consumed + length <= bytes, "Extents exceed declared length")?;
                        runs.extend(self.resolve(place, length)?);
                        consumed += length;
                    }
                    3 => {
                        check(
                            (n + 1) * width == ads.len() && length == BLOCK,
                            "Invalid AED link",
                        )?;
                        next = Some(place);
                    }
                    _ => return Err("Sparse UDF data is outside the comparison profile".into()),
                }
            }
            let Some(loc) = next else { break };
            check(
                seen.len() < 4096 && seen.insert(loc),
                "Looping allocation continuation",
            )?;
            b = self.descriptor(f, loc)?.0;
            tag(&b, 258, loc.lbn)?;
            start = 24;
            count = u32le(&b, 20) as usize;
        }
        check(consumed == bytes, "Incomplete extent list")?;
        Ok(Node {
            directory: kind == 4,
            bytes,
            runs,
            modification,
        })
    }
}

struct Image {
    file: File,
    length: u64,
    label: String,
    fields: String,
    paths: BTreeMap<String, Node>,
}
impl Image {
    fn open(path: &Path) -> Result<Self> {
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1);
        }
        let mut f = options.open(path)?;
        let length = f.metadata()?.len();
        check(
            length.is_multiple_of(BLOCK) && length >= 514 * BLOCK,
            "Invalid image size",
        )?;
        let last = u32::try_from(length / BLOCK - 1)?;
        let anchor = sector(&mut f, 256)?;
        tag(&anchor, 2, 256)?;
        let mut anchors = vec![256];
        for at in [last - 256, last] {
            let b = sector(&mut f, at)?;
            if u16le(&b, 0) == 2 {
                tag(&b, 2, at)?;
                check(anchor[16..32] == b[16..32], "Anchor mismatch")?;
                anchors.push(at)
            }
        }
        let main = u32le(&anchor, 20);
        let reserve = u32le(&anchor, 28);
        let mut descriptors = BTreeMap::new();
        for i in 0..(u32le(&anchor, 16) / BLOCK as u32).min(256) {
            let lba = main.checked_add(i).ok_or("Invalid main VDS")?;
            let b = sector(&mut f, lba)?;
            let id = u16le(&b, 0);
            tag(&b, id, lba)?;
            if id == 8 {
                break;
            }
            check(
                descriptors.insert(id, b).is_none(),
                "Duplicate volume descriptors",
            )?;
        }
        let pvd = descriptors.get(&1).ok_or("Missing primary volume")?;
        let pd = descriptors.get(&5).ok_or("Missing physical partition")?;
        let lv = descriptors.get(&6).ok_or("Missing logical volume")?;
        let name = label(&lv[84..212])?;
        let revision = u16le(lv, 240);
        check(
            revision == 0x0250
                && u32le(lv, 212) == 2048
                && u32le(lv, 268) == 2
                && u32le(lv, 264) == 70,
            "Expected 2048-byte UDF 2.50 with two partition maps",
        )?;
        let (physical, meta) = if lv[440] == 1 {
            (0, &lv[446..510])
        } else {
            (1, &lv[440..504])
        };
        check(
            identifier(meta, 4) == "*UDF Metadata Partition",
            "Missing metadata partition",
        )?;
        let part = u32le(pd, 188);
        let part_len = u32le(pd, 192);
        check(
            (part as u64 + part_len as u64) * BLOCK <= length,
            "Invalid physical partition",
        )?;
        let mut maps = Maps {
            physical,
            metadata: 1 - physical,
            partition: Run {
                offset: part as u64 * BLOCK,
                len: part_len as u64 * BLOCK,
            },
            meta_runs: Vec::new(),
        };
        let metadata = maps.node(
            &mut f,
            Address {
                map: physical,
                lbn: u32le(meta, 40),
            },
            250,
        )?;
        maps.meta_runs = metadata.runs;
        let fsd_addr = pointer(lv, 248);
        let fsd = maps.descriptor(&mut f, fsd_addr)?.0;
        tag(&fsd, 256, fsd_addr.lbn)?;
        check(
            label(&fsd[112..240])? == name,
            "FSD label inconsistent with volume",
        )?;
        let paths = walk(&mut f, &maps, pointer(&fsd, 400))?;
        let li_pos = u32le(lv, 436);
        let li = sector(&mut f, li_pos)?;
        tag(&li, 9, li_pos)?;
        let files = paths.values().filter(|v| !v.directory).count();
        let dirs = paths.len() - files;
        check(
            u32le(&li, 128) as usize == files && u32le(&li, 132) as usize == dirs + 1,
            "LVID count discrepancy",
        )?;
        let fields = format!(
            r#""udf":"2.50","label":{},"short_id":{},"application":{},"implementation":{},"iso_bytes":{},"anchors":{:?},"main_vds":{main},"reserve_vds":{reserve},"partition_lba":{part},"partition_sectors":{part_len},"metadata_bytes":{},"metadata_mirror":{},"files":{files},"directories":{dirs}"#,
            quote(&name),
            quote(&label(&pvd[24..56])?),
            quote(&identifier(pvd, 344)),
            quote(&identifier(pvd, 388)),
            length,
            anchors,
            metadata.bytes,
            meta[58] & 1 == 1
        );
        Ok(Self {
            file: f,
            length,
            label: name,
            fields,
            paths,
        })
    }
}

fn walk(f: &mut File, maps: &Maps, root: Address) -> Result<BTreeMap<String, Node>> {
    let mut paths = BTreeMap::new();
    let mut queue = VecDeque::from([(String::new(), root, true)]);
    let mut seen = BTreeSet::new();
    let mut budget = LIMIT;
    while let Some((path, addr, is_dir)) = queue.pop_front() {
        check(seen.insert(addr), "Repeated ICB or directory cycle")?;
        let node = maps
            .node(f, addr, if is_dir { 4 } else { 5 })
            .map_err(|e| format!("{path} ICB {}: {e}", addr.lbn))?;
        if is_dir {
            budget = budget
                .checked_sub(node.bytes)
                .ok_or("Excessive directory bytes")?;
            let data = node.directory_bytes(f)?;
            let mut cursor = 0usize;
            while cursor < data.len() {
                let fid = &data[cursor..];
                check(fid.len() >= 38 && u16le(fid, 0) == 257, "Bad FID header")?;
                let start = 38 + u16le(fid, 36) as usize;
                let end = start + fid[19] as usize;
                let len = end.next_multiple_of(4);
                tag(fid.get(..len).ok_or("Truncated FID")?, 257, u32le(fid, 12))?;
                if fid[18] & 0x0c == 0 {
                    let name = decode(&fid[start..end])?;
                    check(
                        !name.is_empty()
                            && !name.contains(['\0', '/', '\\'])
                            && !matches!(name.as_str(), "." | ".."),
                        "Bad name",
                    )?;
                    let child = if path.is_empty() {
                        name
                    } else {
                        format!("{path}/{name}")
                    };
                    budget = budget
                        .checked_sub(child.len() as u64)
                        .ok_or("Path budget exceeded")?;
                    check(
                        child.len() <= 131072 && queue.len() + paths.len() < 100000,
                        "Tree too large",
                    )?;
                    queue.push_back((child, pointer(fid, 20), fid[18] & 2 != 0));
                }
                cursor += len;
            }
        }
        if !path.is_empty() {
            check(paths.insert(path, node).is_none(), "Duplicate path")?
        }
    }
    Ok(paths)
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn strings<'a>(s: impl Iterator<Item = &'a String>) -> String {
    format!("[{}]", s.map(|k| quote(k)).collect::<Vec<_>>().join(","))
}
impl Image {
    fn summary(&self, tree: bool) -> String {
        let files = self.paths.iter().filter(|(_, v)| !v.directory);
        let dirs = self
            .paths
            .iter()
            .filter(|(_, v)| v.directory)
            .map(|(k, _)| k);
        let bytes: u64 = files.clone().map(|(_, v)| v.bytes).sum();
        let parents = self
            .paths
            .keys()
            .filter_map(|k| k.rsplit_once('/').map(|(s, _)| s))
            .collect::<BTreeSet<_>>();
        let empty = strings(dirs.clone().filter(|k| !parents.contains(k.as_str())));
        let rows = if tree {
            format!(
                r#","tree":[{}]"#,
                files
                    .clone()
                    .map(|(k, v)| format!(
                        r#"{{"path":{},"size":{},"extents":{},"first_offset":{},"contiguous":{}}}"#,
                        quote(k),
                        v.bytes,
                        v.runs.len(),
                        v.first(),
                        v.runs
                            .windows(2)
                            .all(|r| r[0].offset.checked_add(r[0].len) == Some(r[1].offset))
                    ))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        } else {
            String::new()
        };
        let largest = files
            .max_by_key(|(_, v)| v.bytes)
            .map(|(k, v)| {
                format!(
                    r#"{{"path":{},"size":{},"extents":{},"first_offset":{}}}"#,
                    quote(k),
                    v.bytes,
                    v.runs.len(),
                    v.first()
                )
            })
            .unwrap_or_else(|| "null".into());
        format!(
            r#"{{{},"file_bytes":{bytes},"directory_paths":{},"empty_directories":{empty},"largest":{largest}{rows}}}"#,
            self.fields,
            strings(dirs)
        )
    }
}

struct Stream<'a> {
    runs: &'a [Run],
    in_run: u64,
    offset: u64,
}
impl<'a> Stream<'a> {
    fn new(node: &'a Node) -> Self {
        Self {
            runs: &node.runs,
            in_run: 0,
            offset: u64::MAX,
        }
    }
    fn fill(&mut self, f: &mut File, mut dst: &mut [u8]) -> Result<()> {
        while !dst.is_empty() {
            let run = self.runs.first().ok_or("Ran out of file extents")?;
            let begin = run.offset + self.in_run;
            if self.offset != begin {
                f.seek(SeekFrom::Start(begin))?;
            }
            let n = dst.len().min((run.len - self.in_run) as usize);
            check(n > 0, "Empty run")?;
            f.read_exact(&mut dst[..n])?;
            self.in_run += n as u64;
            self.offset = begin + n as u64;
            dst = &mut dst[n..];
            if self.in_run == run.len {
                self.runs = &self.runs[1..];
                self.in_run = 0;
            }
        }
        Ok(())
    }
}

fn differing_byte(a: &[u8], b: &[u8]) -> Option<usize> {
    if a == b {
        None
    } else {
        a.iter().zip(b).position(|(x, y)| x != y)
    }
}

#[derive(Default)]
struct FileDifferences {
    first: Option<(u64, u8, u8)>,
    bytes: u64,
    bits: u128,
}

impl FileDifferences {
    fn include(&mut self, position: u64, a: &[u8], b: &[u8]) {
        assert_eq!(a.len(), b.len());
        // Keep the fast bulk comparison for identical blocks.
        if a == b {
            return;
        }
        for (i, (&x, &y)) in a.iter().zip(b).enumerate() {
            if x != y {
                self.first.get_or_insert((position + i as u64, x, y));
                self.bytes += 1;
                self.bits += u128::from((x ^ y).count_ones());
            }
        }
    }
}

#[test]
fn decodes_both_udf_string_forms() {
    assert_eq!(decode(&[8, b'A', 0xe9]).unwrap(), "Aé");
    assert_eq!(decode(&[16, 0x4e, 0x2d, 0x65, 0x87]).unwrap(), "中文");
    assert!(decode(&[16, 0x4e]).is_err());
}

#[test]
fn differences_include_later_blocks_and_preserve_first_offset() {
    let mut differences = FileDifferences::default();
    let start = 1u64 << 35;
    differences.include(start, &[1, 2], &[1, 2]);
    assert_eq!(differences.first, None);
    differences.include(start + 2, &[3, 0x12], &[3, 0x10]);
    differences.include(start + 4, &[0, 7, 0], &[255, 7, 5]);
    assert_eq!(differences.first, Some((start + 3, 0x12, 0x10)));
    assert_eq!(differences.bytes, 3);
    assert_eq!(differences.bits, 11);
}

fn compare(mut a: Image, mut b: Image, metadata_only: bool) -> Result<()> {
    let began = Instant::now();
    let mut last = began;
    let only_a: Vec<_> = a
        .paths
        .keys()
        .filter(|k| !b.paths.contains_key(*k))
        .collect();
    let only_b: Vec<_> = b
        .paths
        .keys()
        .filter(|k| !a.paths.contains_key(*k))
        .collect();
    let mut different_kind = Vec::new();
    let mut different_size = Vec::new();
    let mut different_data = Vec::new();
    let mut matching = Vec::new();
    let mut time_diffs = 0;
    let mut offset_diffs = 0;
    let mut total = 0u64;
    for (name, v) in &a.paths {
        let Some(w) = b.paths.get(name) else { continue };
        if v.directory != w.directory {
            different_kind.push(name);
            continue;
        }
        if v.modification != w.modification {
            time_diffs += 1
        }
        if v.directory {
            continue;
        }
        if v.bytes != w.bytes {
            different_size.push(format!(
                r#"{{"path":{},"reference":{},"candidate":{}}}"#,
                quote(name),
                v.bytes,
                w.bytes
            ));
            continue;
        }
        if v.first() != w.first() {
            offset_diffs += 1
        }
        total = total.checked_add(v.bytes).ok_or("Byte count overflow")?;
        matching.push((name, v, w));
    }
    matching.sort_by_key(|(_, v, _)| v.first());
    let mut checked = 0u64;
    let mut checked_files = 0usize;
    let mut raw_match = if a.length != b.length {
        "false"
    } else {
        "null"
    };
    let mut raw_mismatch = None;
    if !metadata_only {
        let mut x = vec![0u8; PAYLOAD];
        let mut y = vec![0u8; PAYLOAD];
        if a.length == b.length {
            let mut pos = 0;
            a.file.rewind()?;
            b.file.rewind()?;
            while pos < a.length {
                let n = (a.length - pos).min(PAYLOAD as u64) as usize;
                a.file.read_exact(&mut x[..n])?;
                b.file.read_exact(&mut y[..n])?;
                if let Some(i) = differing_byte(&x[..n], &y[..n]) {
                    raw_mismatch = Some(pos + i as u64);
                    break;
                }
                pos += n as u64;
            }
            raw_match = if raw_mismatch.is_some() {
                "false"
            } else {
                "true"
            };
        }
        for &(name, v, w) in &matching {
            let mut left = Stream::new(v);
            let mut right = Stream::new(w);
            let mut pos = 0;
            let mut diff = FileDifferences::default();
            while pos < v.bytes {
                let n = (v.bytes - pos).min(PAYLOAD as u64) as usize;
                left.fill(&mut a.file, &mut x[..n])?;
                right.fill(&mut b.file, &mut y[..n])?;
                diff.include(pos, &x[..n], &y[..n]);
                pos += n as u64;
                checked += n as u64;
                if last.elapsed() >= Duration::from_secs(3) {
                    last = Instant::now();
                    eprintln!("compare {checked} / {total} {name}");
                }
            }
            checked_files += 1;
            if let Some((offset, left, right)) = diff.first {
                different_data.push(format!(
                    r#"{{"path":{},"first_different_byte":{offset},"reference_hex":"{left:02X}","candidate_hex":"{right:02X}","different_bytes":{},"different_bits":{}}}"#,
                    quote(name), diff.bytes, diff.bits
                ));
            }
        }
    }
    let only_dirs =
        |image: &Image, names: &[&String]| names.iter().all(|name| image.paths[*name].directory);
    let file_paths_sizes = only_dirs(&a, &only_a)
        && only_dirs(&b, &only_b)
        && different_kind.is_empty()
        && different_size.is_empty();
    let tree_matches = file_paths_sizes && only_a.is_empty() && only_b.is_empty();
    let files_equal = if metadata_only {
        "null"
    } else if file_paths_sizes && different_data.is_empty() {
        "true"
    } else {
        "false"
    };
    println!(
        r#"{{"reference":{},"candidate":{},"iso_bytes_delta":{},"identical_raw_iso":{raw_match},"raw_first_different_byte":{},"label_matches":{},"tree_matches":{tree_matches},"file_paths_sizes_match":{file_paths_sizes},"files_byte_identical":{files_equal},"reference_only":{},"candidate_only":{},"type_differences":{},"size_differences":[{}],"content_differences":[{}],"timestamps_different":{time_diffs},"file_first_offsets_different":{offset_diffs},"checked_files":{checked_files},"checked_bytes":{checked},"seconds":{:.3}}}"#,
        a.summary(false),
        b.summary(false),
        b.length as i128 - a.length as i128,
        raw_mismatch.map_or_else(|| "null".into(), |x| x.to_string()),
        a.label == b.label,
        strings(only_a.into_iter()),
        strings(only_b.into_iter()),
        strings(different_kind.into_iter()),
        different_size.join(","),
        different_data.join(","),
        began.elapsed().as_secs_f64()
    );
    Ok(())
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice(){
        [mode,path] if mode=="--inspect"=>println!("{}",Image::open(Path::new(path))?.summary(false)),
        [mode,path,tree] if mode=="--inspect"&&tree=="--tree"=>println!("{}",Image::open(Path::new(path))?.summary(true)),
        [mode,a,b] if mode=="--metadata-only"=>compare(Image::open(Path::new(a))?,Image::open(Path::new(b))?,true)?,
        [a,b]=>compare(Image::open(Path::new(a))?,Image::open(Path::new(b))?,false)?,
        _=>return Err(io::Error::other("Expected --inspect image.iso [--tree] or [--metadata-only] reference.iso candidate.iso").into())
    }
    Ok(())
}
