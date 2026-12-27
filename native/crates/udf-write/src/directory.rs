//! Metadata partition directory streams (ECMA-167 4/14.4).
use crate::{
    BLOCK, SECTOR, address::MetadataLbn, encode::*, extent::long, layout::Node, tag::seal,
};
use std::io::{self, Write};

fn fid_size(offset: u64, name_len: usize) -> (usize, usize) {
    let size = (38 + name_len).next_multiple_of(4);
    let end = (offset as usize + size) % BLOCK;
    // A FID may straddle blocks. Keep the next 16-byte descriptor tag
    // entirely within one block, using a full implementation identifier.
    let imp = if end > BLOCK - 16 { 32 } else { 0 };
    (size + imp, imp)
}

pub(crate) fn size(nodes: &[Node], index: usize) -> u64 {
    nodes[index].children.iter().fold(40_u64, |pos, &id| {
        pos + fid_size(pos, nodes[id].name.len()).0 as u64
    })
}

fn fid(
    out: &mut impl Write,
    start: MetadataLbn,
    offset: u64,
    entry: &Node,
    parent: bool,
) -> io::Result<u64> {
    let name = if parent { &[][..] } else { &entry.name };
    let (len, imp) = fid_size(offset, name.len());
    let mut fid = [0; 328]; // 38 fixed + 32 implementation + 255 maximum, padded
    u16_at(&mut fid, 16, 1);
    fid[18] = if parent {
        10
    } else if entry.is_dir {
        2
    } else {
        0
    };
    fid[19] = name.len() as u8;
    long(&mut fid, 20, SECTOR, entry.icb.0, 1);
    u32_at(&mut fid, 32, entry.unique);
    u16_at(&mut fid, 36, imp as u16);
    if imp != 0 {
        implementation(&mut fid, 38)
    }
    put(&mut fid, 38 + imp, name);
    seal(
        &mut fid[..len],
        257,
        start.0 + (offset / SECTOR as u64) as u32,
    );
    out.write_all(&fid[..len])?;
    Ok(offset + len as u64)
}

pub(crate) fn write(out: &mut impl Write, nodes: &[Node], node: &Node) -> io::Result<()> {
    let mut pos = fid(out, node.dir_data, 0, &nodes[node.parent], true)?;
    for &child in &node.children {
        pos = fid(out, node.dir_data, pos, &nodes[child], false)?;
    }
    debug_assert_eq!(pos, node.size);
    out.write_all(&[0; BLOCK][..(pos.next_multiple_of(SECTOR as u64) - pos) as usize])
}
