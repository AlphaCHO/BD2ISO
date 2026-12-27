//! Reconstruct paths from the FSD, root ICB and directory streams.
use crate::anchor::Volume;
use crate::decode::{cs0, domain, dword, label, tag, word};
use crate::file::{self, Node, Occupied};
use crate::{BLOCK, Checked, Entry, Extent, Sector, ensure};
use std::collections::{BTreeSet, VecDeque};

fn block(metadata: &[u8], lbn: u32) -> Checked<&Sector> {
    let at = lbn as usize * BLOCK;
    metadata
        .get(at..at + BLOCK)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| "Address outside metadata".to_owned())
}

fn icb(record: &[u8], at: usize, reference: u16) -> Checked<u32> {
    ensure(
        word(record, at + 8) == reference && dword(record, at) == BLOCK as u32,
        "Invalid metadata ICB",
    )?;
    Ok(dword(record, at + 4))
}

struct Child {
    path: String,
    lbn: u32,
    parent: u32,
    is_dir: bool,
    fid_id: Option<u32>,
}

fn directory(metadata: &[u8], node: &Node, claimed: &mut Occupied) -> Checked<(Vec<u8>, Vec<u32>)> {
    ensure(
        node.length > 0 && node.length <= metadata.len() as u64,
        "Invalid directory size",
    )?;
    let mut data = Vec::with_capacity(node.length as usize);
    let mut addresses = Vec::new();
    for span in &node.segments {
        claimed.claim(span.block, span.blocks())?;
        let start = span.block as usize * BLOCK;
        data.extend_from_slice(&metadata[start..start + span.bytes as usize]);
        addresses.extend(span.block..span.block + span.blocks());
    }
    Ok((data, addresses))
}

fn children(
    data: &[u8],
    addresses: &[u32],
    parent: &Child,
    reference: u16,
    queue: &mut VecDeque<Child>,
    bytes_left: &mut usize,
    count_left: &mut usize,
) -> Checked<()> {
    let mut offset = 0;
    let mut parent_seen = false;
    let mut names = BTreeSet::new();
    while offset < data.len() {
        let fid = &data[offset..];
        ensure(fid.len() >= 38, "Incomplete directory record")?;
        let use_bytes = usize::from(word(fid, 36));
        let name_len = usize::from(fid[19]);
        let end = 38 + use_bytes + name_len;
        let length = end.next_multiple_of(4);
        tag(fid, 257, addresses[offset / BLOCK], length)?;
        ensure(
            word(fid, 16) == 1 && fid[18] & !0x0b == 0 && fid[end..length].iter().all(|&x| x == 0),
            "Invalid directory flags or padding",
        )?;
        let lbn = icb(fid, 20, reference)?;
        let is_dir = fid[18] & 2 != 0;
        if fid[18] & 8 != 0 {
            ensure(
                !parent_seen && name_len == 0 && is_dir && lbn == parent.parent,
                "Wrong or duplicate parent directory link",
            )?;
            parent_seen = true;
        } else {
            *count_left = count_left
                .checked_sub(1)
                .ok_or("More entries than declared by UDF integrity table")?;
            let name = cs0(&fid[38 + use_bytes..end])?;
            ensure(
                !matches!(name.as_str(), "." | "..")
                    && !name.contains(['/', '\\', ':'])
                    && names.insert(name.clone()),
                "Invalid or duplicate name in UDF directory",
            )?;
            let path = if parent.path.is_empty() {
                name
            } else {
                format!("{}/{name}", parent.path)
            };
            *bytes_left = bytes_left
                .checked_sub(path.len())
                .ok_or("Excessive UDF path data")?;
            ensure(path.len() <= 131072, "Excessive UDF path length")?;
            queue.push_back(Child {
                path,
                lbn,
                parent: parent.lbn,
                is_dir,
                fid_id: Some(dword(fid, 32)),
            });
        }
        offset += length;
    }
    ensure(parent_seen, "Missing parent directory link")
}

pub fn tree(volume: &Volume, metadata: &[u8], mut physical: Occupied) -> Checked<Vec<Entry>> {
    let mut used = Occupied::new(volume.meta_blocks);
    used.claim(volume.fsd, 1)?;
    let fsd = block(metadata, volume.fsd)?;
    tag(fsd, 256, volume.fsd, 512)?;
    domain(fsd, 416)?;
    ensure(
        label(&fsd[112..240])? == volume.label,
        "File set volume label mismatch",
    )?;
    let root = icb(fsd, 400, volume.meta_ref)?;
    let mut queue = VecDeque::from([Child {
        path: String::new(),
        lbn: root,
        parent: root,
        is_dir: true,
        fid_id: None,
    }]);
    let mut seen = BTreeSet::new();
    let mut entries = Vec::new();
    let mut files = 0u32;
    let mut dirs = 0u32;
    let mut bytes_left = 64 * 1024 * 1024;
    let count = u64::from(volume.files) + u64::from(volume.dirs);
    ensure(
        count > 0 && count <= u64::from(volume.meta_blocks),
        "UDF counts exceed metadata partition",
    )?;
    let mut count_left = count as usize - 1;
    while let Some(item) = queue.pop_front() {
        let lbn = item.lbn;
        used.claim(lbn, 1)?;
        let kind = if item.is_dir { 4 } else { 5 };
        let data_ref = if item.is_dir {
            volume.meta_ref
        } else {
            volume.physical_ref
        };
        let node = file::inspect(
            block(metadata, lbn)?,
            lbn,
            kind,
            volume.meta_ref,
            data_ref,
            |loc| {
                used.claim(loc, 1)?;
                Ok(*block(metadata, loc)?)
            },
        )?;
        ensure(
            seen.insert(node.unique_id) && item.fid_id.is_none_or(|x| x == node.unique_id as u32),
            "File identifier mismatch or duplicate unique ID",
        )?;
        let mut extents = Vec::new();
        if item.is_dir {
            dirs += 1;
            let (data, addresses) = directory(metadata, &node, &mut used)?;
            children(
                &data,
                &addresses,
                &item,
                volume.meta_ref,
                &mut queue,
                &mut bytes_left,
                &mut count_left,
            )?;
        } else {
            files += 1;
            for part in &node.segments {
                physical.claim(part.block, part.blocks())?;
                extents.push(Extent {
                    offset: u64::from(volume.start + part.block) * BLOCK as u64,
                    length: u64::from(part.bytes),
                });
            }
        }
        if !item.path.is_empty() {
            entries.push(Entry {
                path: item.path,
                is_dir: item.is_dir,
                size: if item.is_dir { 0 } else { node.length },
                extents,
            });
        }
    }
    ensure(
        files == volume.files && dirs == volume.dirs,
        "UDF file or directory count mismatch",
    )?;
    Ok(entries)
}
