//! Metadata file ICBs live in the physical partition. The FSD, regular
//! objects and directory streams live inside their duplicated contents.
use crate::{
    ALIGN, BLOCK, Layout, SECTOR, Sector, address::*, directory, encode::*, extent::*,
    layout::Node, stream::zero_blocks, tag::seal,
};
use std::io::{self, Write};

fn file_set(plan: &Layout) -> Sector {
    let mut b = [0; BLOCK];
    put(&mut b, 16, &plan.stamp);
    u16_at(&mut b, 28, 3);
    u16_at(&mut b, 30, 3);
    u32_at(&mut b, 32, 1);
    u32_at(&mut b, 36, 1);
    charset(&mut b, 48);
    put(&mut b, 112, &plan.label);
    charset(&mut b, 240);
    put(&mut b, 304, &plan.short);
    long(&mut b, 400, SECTOR, plan.nodes[0].icb.0, 1);
    domain(&mut b, 416);
    seal(&mut b[..512], 256, 0);
    b
}

fn header(kind: u8, len: u64, links: u16) -> Sector {
    let mut b = [0; BLOCK];
    u16_at(&mut b, 20, 4); // strategy 4, no parent ICB field
    u16_at(&mut b, 24, 1);
    b[27] = kind;
    u16_at(&mut b, 34, u16::from(kind == 5)); // regular files use long_ad
    u32_at(&mut b, 36, u32::MAX);
    u32_at(&mut b, 40, u32::MAX);
    let permissions = if kind == 4 { 5 } else { 4 }; // read and directory search
    u32_at(&mut b, 44, permissions * (1 + 32 + 1024));
    u16_at(&mut b, 48, links);
    u64_at(&mut b, 56, len);
    b
}

fn metadata_fe(plan: &Layout, at: PhysicalLbn, kind: u8) -> Sector {
    let bytes = plan.meta_blocks * SECTOR;
    let mut b = header(kind, bytes as u64, 1);
    u64_at(&mut b, 64, plan.meta_blocks as u64);
    for i in [72, 84, 96] {
        put(&mut b, i, &plan.stamp)
    }
    u32_at(&mut b, 108, 1);
    implementation(&mut b, 128);
    u32_at(&mut b, 172, 8);
    short(&mut b, 176, bytes, at.0 + ALIGN);
    seal(&mut b[..184], 261, at.0);
    b
}

fn regular_efe(plan: &Layout, node: &Node, emitted: &mut u64) -> Sector {
    let mut b = header(if node.is_dir { 4 } else { 5 }, node.size, node.links);
    u64_at(&mut b, 64, node.size);
    u64_at(&mut b, 72, blocks(node.size));
    for i in [80, 92, 104, 116] {
        put(&mut b, i, &plan.stamp)
    }
    u32_at(&mut b, 128, 1);
    implementation(&mut b, 168);
    u64_at(&mut b, 200, node.unique as u64);
    let len = if node.is_dir {
        u32_at(&mut b, 212, 8);
        short(&mut b, EFE, node.size as u32, node.dir_data.0);
        EFE + 8
    } else {
        array(&mut b, EFE, node, emitted, node.icb.0 + 1)
    };
    seal(&mut b[..len], 266, node.icb.0);
    b
}

pub(crate) fn write(out: &mut impl Write, plan: &Layout, mirror: bool) -> io::Result<()> {
    let (at, kind) = if mirror {
        (plan.mirror, 251)
    } else {
        (PRIMARY, 250)
    };
    out.write_all(&metadata_fe(plan, at, kind))?;
    zero_blocks(out, ALIGN - 1)?;
    out.write_all(&file_set(plan))?;
    let mut pos = 1;
    for node in &plan.nodes {
        debug_assert_eq!(pos, node.icb.0);
        let mut emitted = 0;
        out.write_all(&regular_efe(plan, node, &mut emitted))?;
        pos += 1;
        if node.is_dir {
            directory::write(out, &plan.nodes, node)?;
            pos += blocks(node.size) as u32;
        } else {
            while emitted < node.size {
                let mut b = [0; BLOCK];
                let len = array(&mut b, AED, node, &mut emitted, pos + 1);
                seal(&mut b[..len], 258, pos);
                out.write_all(&b)?;
                pos += 1;
            }
        }
    }
    zero_blocks(out, plan.meta_blocks - pos)
}
