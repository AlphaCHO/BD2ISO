//! Decode FE/EFE and allocation descriptors, including AED continuations.
use crate::decode::{dword, qword, tag, word};
use crate::{BLOCK, Checked, Sector, ensure};
use std::collections::BTreeMap;

/// Used separately for physical data and metadata. Unlike a bitmap this does
/// not allocate memory proportional to the declared image size.
pub struct Occupied {
    limit: u32,
    ends: BTreeMap<u32, u32>,
}

impl Occupied {
    pub fn new(limit: u32) -> Self {
        Self {
            limit,
            ends: BTreeMap::new(),
        }
    }
    pub fn claim(&mut self, start: u32, count: u32) -> Checked<()> {
        let end = start
            .checked_add(count)
            .ok_or("UDF block number overflow")?;
        ensure(
            count > 0 && end <= self.limit,
            "Extent outside its partition",
        )?;
        if let Some((_, &previous_end)) = self.ends.range(..end).next_back() {
            ensure(previous_end <= start, "UDF extent overlap, alias or cycle")?;
        }
        ensure(self.ends.len() < 1_000_000, "Too many UDF extents")?;
        self.ends.insert(start, end);
        Ok(())
    }
}

pub struct Segment {
    pub block: u32,
    pub bytes: u32,
}

impl Segment {
    pub fn blocks(&self) -> u32 {
        self.bytes.div_ceil(BLOCK as u32)
    }
}

pub struct Node {
    pub segments: Vec<Segment>,
    pub length: u64,
    pub unique_id: u64,
}

fn allocations<F>(
    initial: &[u8],
    long: bool,
    data_ref: u16,
    home_ref: u16,
    mut continuation: F,
) -> Checked<Vec<Segment>>
where
    F: FnMut(u32) -> Checked<Sector>,
{
    let width = if long { 16 } else { 8 };
    let mut parts = Vec::<Segment>::new();
    let mut ads = initial;
    let mut chains = 0u32;
    // Each AED is fetched through a callback which claims the block in
    // Occupied. A repeated pointer therefore fails before the next read.
    let mut current = Vec::new();
    loop {
        ensure(
            ads.len().is_multiple_of(width),
            "Truncated allocation descriptor",
        )?;
        let mut next = None;
        for (idx, ad) in ads.chunks_exact(width).enumerate() {
            let field = dword(ad, 0);
            let bytes = field & 0x3fff_ffff;
            let block = dword(ad, 4);
            let kind = field >> 30;
            let target = if long { word(ad, 8) } else { home_ref };
            if kind == 3 {
                ensure(
                    (idx + 1) * width == ads.len() && target == home_ref && bytes == BLOCK as u32,
                    "Invalid UDF continuation pointer",
                )?;
                next = Some(block);
                break;
            }
            ensure(
                kind == 0 && bytes > 0 && target == data_ref,
                "Invalid or unrecorded extent",
            )?;
            if let Some(previous) = parts.last() {
                ensure(
                    previous.bytes.is_multiple_of(BLOCK as u32),
                    "Unaligned non-final extent",
                )?;
            }
            parts.push(Segment { block, bytes });
        }
        let Some(lbn) = next else { break };
        chains += 1;
        ensure(chains <= 4096, "Allocation descriptor chain too long")?;
        let aed = continuation(lbn)?;
        let n = dword(&aed, 20) as usize;
        ensure(n > 0 && n <= BLOCK - 24, "Invalid AED payload length")?;
        tag(&aed, 258, lbn, 24 + n)?;
        current.clear();
        current.extend_from_slice(&aed[24..24 + n]);
        ads = &current;
    }
    Ok(parts)
}

/// Short descriptors for directory streams and the two metadata files.
/// Ordinary file data lives in the physical partition, using long ADs.
pub fn inspect<F>(
    entry: &Sector,
    lbn: u32,
    kind: u8,
    home_ref: u16,
    data_ref: u16,
    continuation: F,
) -> Checked<Node>
where
    F: FnMut(u32) -> Checked<Sector>,
{
    let tag_id = word(entry, 0);
    let (fixed, recorded_at) = match tag_id {
        261 => (176, 64),
        266 => (216, 72),
        _ => return Err(format!("Expected file entry at block {lbn}")),
    };
    let attrs = dword(entry, fixed - 8) as usize;
    let ad_len = dword(entry, fixed - 4) as usize;
    let length = fixed + attrs + ad_len;
    tag(entry, tag_id, lbn, length)?;
    let size = qword(entry, 56);
    if tag_id == 266 {
        ensure(qword(entry, 64) == size, "UDF object size mismatch")?;
    }
    let long = kind == 5;
    ensure(
        entry[27] == kind && word(entry, 20) == 4 && (word(entry, 34) & 7) == u16::from(long),
        "Unexpected UDF ICB file type, strategy, or allocation mode",
    )?;
    let segments = allocations(
        &entry[fixed + attrs..length],
        long,
        data_ref,
        home_ref,
        continuation,
    )?;
    let allocated: u64 = segments.iter().map(|s| u64::from(s.bytes)).sum();
    ensure(
        allocated == size && qword(entry, recorded_at) == size.div_ceil(BLOCK as u64),
        "UDF file length mismatch",
    )?;
    Ok(Node {
        segments,
        length: size,
        unique_id: qword(entry, fixed - 16),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_overlaps_and_out_of_range() {
        let mut r = Occupied::new(20);
        r.claim(3, 4).unwrap();
        r.claim(7, 1).unwrap();
        r.claim(1, 2).unwrap();
        for (start, count) in [
            (0, 2),
            (0, 10),
            (2, 1),
            (4, 2),
            (7, 1),
            (19, 2),
            (0, 0),
            (u32::MAX, 5),
        ] {
            assert!(r.claim(start, count).is_err());
        }
    }
    #[test]
    fn reject_partial_interior_extent_and_sparse_files() {
        let mut ads = [0u8; 16];
        ads[0] = 1;
        ads[8] = 2;
        assert!(allocations(&ads, false, 1, 1, |_| unreachable!()).is_err());
        ads[3] = 0x40;
        assert!(allocations(&ads[..8], false, 1, 1, |_| unreachable!()).is_err());
        ads[3] = 0;
        assert_eq!(
            allocations(&ads[..8], false, 1, 1, |_| unreachable!()).unwrap()[0].bytes,
            1
        );
    }
}
