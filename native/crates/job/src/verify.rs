use super::{
    Progress,
    digest::{Digest, Sha256, Snapshot},
    pipeline::{Copier, block_size},
    preflight::source,
};
use disc::Disc;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
};

pub fn check(
    disc: &Disc,
    file: &mut File,
    size: Option<u64>,
    label: &str,
    snapshot: Option<&Snapshot>,
    report: &mut impl FnMut(Progress<'_>) -> bool,
) -> Result<(), String> {
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    if size.is_some_and(|v| v != length) {
        return Err("Unexpected ISO size.".into());
    }
    if !report(Progress::new("structure", "", 0, 0)) {
        return Err("Cancelled.".into());
    }
    let image = udf_read::read(file)?;
    if image.label != label {
        return Err(format!(
            "Volume label mismatch. Expected {label:?}, found {:?}.",
            image.label
        ));
    }
    if image.entries.len() != disc.entries.len() {
        return Err("ISO entry count differs from the source.".into());
    }
    let indexed: BTreeMap<_, _> = image
        .entries
        .iter()
        .map(|item| (item.path.as_str(), item))
        .collect();
    if indexed.len() != image.entries.len() {
        return Err("Duplicate ISO path.".into());
    }
    let mut files = Vec::new();
    for src in &disc.entries {
        let name = &src.path;
        let dst = *indexed
            .get(name.as_str())
            .ok_or_else(|| format!("Missing ISO path: {name}"))?;
        if dst.is_dir != src.is_dir || dst.size != src.size {
            return Err(format!("Type or length mismatch: {name}"));
        }
        if !src.is_dir {
            let mut left = src.size;
            for span in &dst.extents {
                if span.length == 0
                    || span
                        .offset
                        .checked_add(span.length)
                        .is_none_or(|end| end > length)
                    || span.length > left
                {
                    return Err(format!("Extent out of bounds: {name}"));
                }
                left -= span.length;
            }
            if left != 0 {
                return Err(format!("Incomplete ISO file: {name}"));
            }
            files.push((src, dst));
        }
    }
    let total = super::source_bytes(disc);
    if let Some(expected) = snapshot {
        return rehash(file, &files, expected, total, report);
    }

    // --verify and retries always read both sides. Overlap reading the next
    // source block with reading and comparing the current ISO block.
    let mut copier = Copier::new();
    let mut buffer = Vec::new();
    let mut done = 0u64;
    for (src, dst) in files {
        let name = &src.path;
        if !report(Progress::new("compare", name, done, total)) {
            return Err("Cancelled.".into());
        }
        let (input, _) = source(disc, src).map_err(|e| format!("{name}: {e}"))?;
        let mut payload = Payload::new(file, &dst.extents);
        let mut position = 0;
        copier
            .copy(input, &mut io::sink(), src.size, |bytes| {
                if buffer.len() < bytes.len() {
                    buffer.resize(bytes.len(), 0)
                }
                let data = &mut buffer[..bytes.len()];
                payload.read_block(data)?;
                if bytes != data {
                    let i = bytes
                        .iter()
                        .zip(data.iter())
                        .position(|(x, y)| x != y)
                        .unwrap() as u64;
                    let at = position + i;
                    let absolute = physical_offset(&dst.extents, at)
                        .ok_or_else(|| io::Error::other("Missing ISO offset"))?;
                    return Err(io::Error::other(format!(
                        "Content mismatch: file byte {at}, ISO byte {absolute}."
                    )));
                }
                position += bytes.len() as u64;
                done += bytes.len() as u64;
                if !report(Progress::new("compare", name, done, total)) {
                    return Err(io::Error::other("Cancelled."));
                }
                Ok(())
            })
            .map_err(|err| format!("{name}: {err}"))?;
    }
    Ok(())
}

fn physical_offset(spans: &[udf_read::Extent], mut relative: u64) -> Option<u64> {
    for span in spans {
        if relative < span.length {
            return span.offset.checked_add(relative);
        }
        relative -= span.length;
    }
    None
}

/// Read logical file bytes continuously, even when a hash block straddles
/// the end of a UDF allocation descriptor. Never include sector padding.
struct Payload<'a, R> {
    iso: &'a mut R,
    spans: &'a [udf_read::Extent],
    offset: u64,
}
impl<'a, R: Read + Seek> Payload<'a, R> {
    fn new(iso: &'a mut R, spans: &'a [udf_read::Extent]) -> Self {
        Self {
            iso,
            spans,
            offset: 0,
        }
    }
    fn read_block(&mut self, mut dst: &mut [u8]) -> io::Result<()> {
        while !dst.is_empty() {
            let (span, rest) = self
                .spans
                .split_first()
                .ok_or_else(|| io::Error::other("ISO extent missing"))?;
            if self.offset == 0 {
                self.iso.seek(SeekFrom::Start(span.offset))?;
            }
            let n = (span.length - self.offset).min(dst.len() as u64) as usize;
            self.iso.read_exact(&mut dst[..n])?;
            dst = &mut dst[n..];
            self.offset += n as u64;
            if self.offset == span.length {
                self.spans = rest;
                self.offset = 0;
            }
        }
        Ok(())
    }
}

type Work = (Vec<u8>, Digest);
type Reply = (Vec<u8>, Result<bool, String>);

/// Keep ISO reads sequential. Recycle one extra buffer so the consumer
/// can fill the next block while up to three cores check the previous ones.
fn rehash(
    file: &mut (impl Read + Seek),
    files: &[(&disc::Entry, &udf_read::Entry)],
    expected: &Snapshot,
    total: u64,
    report: &mut impl FnMut(Progress<'_>) -> bool,
) -> Result<(), String> {
    use std::{collections::VecDeque, sync::mpsc, thread};
    if expected.len() != files.len() {
        return Err("Snapshot file count mismatch.".into());
    }
    if !report(Progress::new("hash", "", 0, total)) {
        return Err("Cancelled.".into());
    }
    let workers = if total < 64 << 20 {
        1
    } else {
        thread::available_parallelism().map_or(1, |n| n.get().min(3))
    };
    thread::scope(|scope| {
        let mut pool = Vec::new();
        let stopped = || "Checksum worker stopped.".to_owned();
        for _ in 0..workers {
            let (tx, work) = mpsc::sync_channel::<Work>(2);
            let (result, rx) = mpsc::channel::<Reply>();
            thread::Builder::new()
                .name("bd2iso-sha256".into())
                .spawn_scoped(scope, move || {
                    let provider = Sha256::new();
                    for (buf, digest) in work {
                        let check = match &provider {
                            Ok(sha) => sha
                                .hash(&buf)
                                .map(|v| v == digest)
                                .map_err(|e| e.to_string()),
                            Err(e) => Err(e.to_string()),
                        };
                        if result.send((buf, check)).is_err() {
                            break;
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            pool.push((tx, rx));
        }
        // Answers are consumed in input order so the first reported mismatch
        // and progress are independent of the worker completion order.
        let mut done = 0;
        let mut queue = VecDeque::new();
        let mut next = 0;
        let mut collect = |(worker, name, pos): (usize, &str, u64)| -> Result<Vec<u8>, String> {
            let (buf, matches) = pool[worker].1.recv().map_err(|_| stopped())?;
            if !matches? {
                return Err(format!(
                    "SHA-256 mismatch: {name}, block starting at file byte {pos}."
                ));
            }
            done += buf.len() as u64;
            if !report(Progress::new("hash", name, done, total)) {
                return Err("Cancelled.".into());
            }
            Ok(buf)
        };
        for &(src, dst) in files {
            let name = src.path.as_str();
            let hashes = expected
                .get(name)
                .ok_or_else(|| format!("Missing snapshot: {name}"))?;
            let chunk = block_size(src.size) as u64;
            if hashes.len() as u64 != src.size.div_ceil(chunk) {
                return Err(format!("Invalid block count: {name}"));
            }
            let mut payload = Payload::new(file, &dst.extents);
            let mut pos = 0;
            for &digest in hashes {
                let mut buf = if queue.len() == workers + 1 {
                    collect(queue.pop_front().unwrap())?
                } else {
                    Vec::new()
                };
                let n = (src.size - pos).min(chunk) as usize;
                buf.resize(n, 0);
                payload
                    .read_block(&mut buf)
                    .map_err(|e| format!("{name} at {pos}: {e}"))?;
                pool[next].0.send((buf, digest)).map_err(|_| stopped())?;
                queue.push_back((next, name, pos));
                next = (next + 1) % workers;
                pos += n as u64;
            }
        }
        for pending in queue {
            collect(pending)?;
        }
        if done != total {
            return Err("Incomplete ISO hash verification.".into());
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use udf_read::Extent;

    #[test]
    fn rehash_uses_iso_extents_only_including_partial_tail_and_gaps() {
        let mut bytes = vec![42; (256 << 10) + 7];
        bytes[2051] = 9;
        let mut raw = b"skip".to_vec();
        raw.extend_from_slice(&bytes[..2050]);
        raw.extend_from_slice(b"gap");
        raw.extend_from_slice(&bytes[2050..]);
        raw.extend_from_slice(b"end");
        let size = bytes.len() as u64;
        let src = disc::Entry {
            path: "never-open-this.m2ts".into(),
            size,
            is_dir: false,
            modified: None,
        };
        let dst = udf_read::Entry {
            path: src.path.clone(),
            size,
            is_dir: false,
            extents: vec![
                Extent {
                    offset: 4,
                    length: 2050,
                },
                Extent {
                    offset: 2057,
                    length: size - 2050,
                },
            ],
        };
        let sha = Sha256::new().unwrap();
        let hashes = bytes
            .chunks(block_size(size))
            .map(|b| sha.hash(b).unwrap())
            .collect();
        let mut expected = Snapshot::from([(src.path.clone(), hashes)]);
        let mut input = Cursor::new(raw);
        let mut verified = 0;
        rehash(&mut input, &[(&src, &dst)], &expected, size, &mut |p| {
            verified = p.done;
            true
        })
        .unwrap();
        assert_eq!(verified, size);
        assert_eq!(physical_offset(&dst.extents, 2051), Some(2058));
        input.get_mut()[size as usize + 6] ^= 0x40;
        let msg = rehash(&mut input, &[(&src, &dst)], &expected, size, &mut |_| true).unwrap_err();
        assert!(
            msg.contains("262144") && msg.contains("SHA-256 mismatch") && msg.contains(&src.path),
            "{msg}"
        );
        expected.get_mut(&src.path).unwrap().pop();
        let msg = rehash(&mut input, &[(&src, &dst)], &expected, size, &mut |_| true).unwrap_err();
        assert!(msg.contains("block count"));
    }
}
