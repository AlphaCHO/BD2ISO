//! Recorded extents. The two most significant length bits encode the kind.
//! Keep each non-final segment a multiple of the 64 KiB alignment unit.
use crate::{BLOCK, SECTOR, address::blocks, encode::*, layout::Node};

pub(crate) const MAX: u64 = (1 << 30) - (64 << 10);
pub(crate) const EFE: usize = 216;
pub(crate) const AED: usize = 24;

pub(crate) fn long(dst: &mut [u8], i: usize, bytes: u32, lbn: u32, part: u16) {
    u32_at(dst, i, bytes);
    u32_at(dst, i + 4, lbn);
    u16_at(dst, i + 8, part);
}

pub(crate) fn short(dst: &mut [u8], i: usize, bytes: u32, lbn: u32) {
    u32_at(dst, i, bytes);
    u32_at(dst, i + 4, lbn);
}

pub(crate) fn continuations(size: u64) -> u64 {
    let n = size.div_ceil(MAX);
    let initial = ((BLOCK - EFE) / 16) as u64;
    // Each new block adds slots, minus the pointer consuming one old slot.
    n.saturating_sub(initial)
        .div_ceil(((BLOCK - AED) / 16 - 1) as u64)
}

/// Write one block's array of long_ad entries. Type 3 points to metadata,
/// while all regular file segments point to physical data.
pub(crate) fn array(
    dst: &mut [u8],
    header: usize,
    node: &Node,
    emitted: &mut u64,
    next: u32,
) -> usize {
    let mut i = header;
    while *emitted < node.size {
        let remaining = node.size - *emitted;
        if remaining > MAX && i + 32 > BLOCK {
            long(dst, i, 0xc000_0000 | SECTOR, next, 1);
            i += 16;
            break;
        }
        let n = remaining.min(MAX);
        long(
            dst,
            i,
            n as u32,
            node.file_data.0 + blocks(*emitted) as u32,
            0,
        );
        *emitted += n;
        i += 16;
    }
    u32_at(dst, header - 4, (i - header) as u32);
    i
}
