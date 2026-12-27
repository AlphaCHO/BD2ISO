//! Volume-level fields are absolute logical sector numbers.
use std::collections::BTreeMap;
use std::io::{Read, Seek};

use crate::decode::{domain, dword, identifier, label, tag, word};
use crate::{BLOCK, Checked, MAX_METADATA, Sector, ensure, sector};

pub struct Volume {
    pub label: String,
    pub start: u32,
    pub blocks: u32,
    pub physical_ref: u16,
    pub meta_ref: u16,
    pub metadata: [u32; 2],
    pub meta_blocks: u32,
    pub fsd: u32,
    pub files: u32,
    pub dirs: u32,
}

struct Region {
    start: u32,
    count: u32,
}

impl Region {
    fn extent(src: &[u8], at: usize) -> Checked<Self> {
        let bytes = dword(src, at);
        ensure(
            bytes.is_multiple_of(BLOCK as u32) && bytes > 0 && bytes < 1 << 30,
            "Bad volume extent length",
        )?;
        Ok(Self {
            start: dword(src, at + 4),
            count: bytes / BLOCK as u32,
        })
    }
    fn end(&self) -> u64 {
        u64::from(self.start) + u64::from(self.count)
    }
    fn disjoint(&self, other: &Self) -> bool {
        self.end() <= u64::from(other.start) || other.end() <= u64::from(self.start)
    }
}

fn volume_sequence<R: Read + Seek>(
    input: &mut R,
    region: &Region,
) -> Checked<BTreeMap<u16, Sector>> {
    ensure(
        region.count >= 16,
        "UDF volume descriptor sequence too short",
    )?;
    let mut found = BTreeMap::new();
    for lba in region.start..region.start + 6 {
        let bytes = sector(input, lba)?;
        let id = word(&bytes, 0);
        let length = match id {
            1 | 4 | 5 | 8 => 512,
            6 => 440 + dword(&bytes, 264) as usize,
            7 => 24 + 8 * dword(&bytes, 20) as usize,
            _ => return Err("Unexpected volume descriptor".into()),
        };
        tag(&bytes, id, lba, length)?;
        ensure(
            found.insert(id, bytes).is_none(),
            "Duplicate volume descriptor",
        )?;
        if id == 8 {
            break;
        }
    }
    ensure(found.len() == 6, "Incomplete volume descriptor sequence")?;
    Ok(found)
}

pub fn inspect<R: Read + Seek>(input: &mut R, blocks: u32) -> Checked<Volume> {
    for (i, name) in [b"BEA01", b"NSR03", b"TEA01"].into_iter().enumerate() {
        let bytes = sector(input, 16 + i as u32)?;
        ensure(
            bytes[0] == 0 && &bytes[1..6] == name && bytes[6] == 1,
            "Bad UDF volume recognition sequence",
        )?;
    }
    let last = blocks - 1;
    let anchors = [256, last - 256, last];
    let anchor = sector(input, anchors[0])?;
    tag(&anchor, 2, anchors[0], 512)?;
    for &lba in &anchors[1..] {
        let copy = sector(input, lba)?;
        tag(&copy, 2, lba, 512)?;
        ensure(anchor[16..512] == copy[16..512], "UDF anchors disagree")?;
    }
    let main = Region::extent(&anchor, 16)?;
    let backup = Region::extent(&anchor, 24)?;
    ensure(
        main.end() <= u64::from(blocks) && backup.end() <= u64::from(blocks),
        "VDS outside ISO",
    )?;
    ensure(
        (main.end() - 1) / 32 < u64::from(backup.start) / 32
            || (backup.end() - 1) / 32 < u64::from(main.start) / 32,
        "UDF volume sequences share an ECC block",
    )?;
    let primary = volume_sequence(input, &main)?;
    let reserve = volume_sequence(input, &backup)?;
    for (id, bytes) in &primary {
        ensure(
            bytes[16..] == reserve[id][16..],
            "Primary and reserve volume descriptors disagree",
        )?;
    }
    let pd = &primary[&5];
    let number = word(pd, 22);
    identifier(pd, 24, b"+NSR03")?;
    ensure(
        dword(pd, 184) == 1 && pd[56..96].iter().all(|b| *b == 0),
        "Expected a read-only partition without a space table or bitmap",
    )?;
    let partition = Region {
        start: dword(pd, 188),
        count: dword(pd, 192),
    };
    let lv = &primary[&6];
    domain(lv, 216)?;
    let name = label(&lv[84..212])?;
    let iu = &primary[&4];
    identifier(iu, 20, b"*UDF LV Info")?;
    ensure(
        iu[116..244] == lv[84..212],
        "UDF logical volume labels disagree",
    )?;
    ensure(
        dword(lv, 212) == BLOCK as u32 && dword(lv, 264) == 70 && dword(lv, 268) == 2,
        "Invalid block size or partition maps",
    )?;

    // PartitionReferenceNumber is an index into the LVD, not a PD number.
    let (physical_ref, meta_ref, phys, meta) = match lv[440] {
        1 => (0, 1, &lv[440..446], &lv[446..510]),
        2 => (1, 0, &lv[504..510], &lv[440..504]),
        _ => return Err("Unknown UDF partition map".into()),
    };
    ensure(
        phys[..2] == [1, 6]
            && word(phys, 2) == 1
            && word(phys, 4) == number
            && meta[..2] == [2, 64]
            && word(meta, 36) == 1
            && word(meta, 38) == number,
        "Inconsistent partition numbers",
    )?;
    identifier(meta, 4, b"*UDF Metadata Partition")?;
    ensure(
        word(meta, 28) == 0x0250
            && dword(meta, 48) == u32::MAX
            && dword(meta, 52) == 32
            && word(meta, 56) == 32
            && meta[58] == 1,
        "Invalid BD-ROM metadata map",
    )?;
    ensure(
        dword(lv, 248) >= BLOCK as u32 && dword(lv, 248) < 1 << 30 && word(lv, 256) == meta_ref,
        "Invalid file set location",
    )?;

    let integrity = Region::extent(lv, 432)?;
    let areas = [&main, &backup, &integrity, &partition];
    for (idx, region) in areas.iter().enumerate() {
        ensure(
            region.start >= 19
                && region.count > 0
                && region.end() <= u64::from(blocks)
                && anchors
                    .iter()
                    .all(|&n| n < region.start || u64::from(n) >= region.end())
                && areas[..idx].iter().all(|o| region.disjoint(o)),
            "Overlapping or out-of-bounds UDF regions",
        )?;
    }
    let li = sector(input, integrity.start)?;
    let implementation_len = dword(&li, 76) as usize;
    ensure(
        dword(&li, 72) == 2 && implementation_len >= 46,
        "Invalid integrity descriptor size",
    )?;
    tag(&li, 9, integrity.start, 96 + implementation_len)?;
    ensure(
        dword(&li, 28) == 1 && dword(&li, 32) == 0,
        "UDF integrity sequence is not closed",
    )?;
    ensure(
        [136, 138, 140].into_iter().all(|i| word(&li, i) == 0x0250),
        "Wrong UDF revision in volume integrity descriptor",
    )?;
    ensure(integrity.count >= 2, "Missing integrity terminator")?;
    let end = sector(input, integrity.start + 1)?;
    tag(&end, 8, integrity.start + 1, 512)?;
    let meta_blocks = dword(&li, 88 + 4 * usize::from(meta_ref));
    ensure(
        dword(&li, 88 + 4 * usize::from(physical_ref)) == partition.count
            && meta_blocks > 0
            && meta_blocks as usize <= MAX_METADATA / BLOCK,
        "Invalid or oversized partition size table",
    )?;
    Ok(Volume {
        label: name,
        start: partition.start,
        blocks: partition.count,
        physical_ref,
        meta_ref,
        metadata: [dword(meta, 40), dword(meta, 44)],
        meta_blocks,
        fsd: dword(lv, 252),
        files: dword(&li, 128),
        dirs: dword(&li, 132),
    })
}
