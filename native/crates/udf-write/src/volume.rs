//! Volume descriptors are addressed by absolute sector number. Both VDS
//! copies have the same bodies. The tag location and checksum change.
use crate::{
    ALIGN, BLOCK, Layout, REV, SECTOR, Sector, address::*, encode::*, extent::*, tag::seal,
};

pub(crate) fn recognition(name: &[u8; 5]) -> Sector {
    let mut b = [0; BLOCK];
    put(&mut b, 1, name);
    b[6] = 1;
    b
}

pub(crate) fn anchor(plan: &Layout, at: Lba) -> Sector {
    let mut b = [0; BLOCK];
    short(&mut b, 16, 16 * SECTOR, MAIN.0);
    short(&mut b, 24, 16 * SECTOR, plan.reserve().0);
    seal(&mut b[..512], 2, at.0);
    b
}

pub(crate) fn terminating(at: u32) -> Sector {
    let mut b = [0; BLOCK];
    seal(&mut b[..512], 8, at);
    b
}

fn primary(b: &mut Sector, plan: &Layout) {
    put(b, 24, &plan.short);
    u16_at(b, 56, 1);
    u16_at(b, 58, 1);
    u16_at(b, 60, 2);
    u16_at(b, 62, 3);
    u32_at(b, 64, 1);
    u32_at(b, 68, 1);
    put(b, 72, &plan.volume_set);
    charset(b, 200);
    charset(b, 264);
    put(b, 376, &plan.stamp);
    implementation(b, 388);
    u16_at(b, 488, 1);
}

fn logical_info(b: &mut Sector, plan: &Layout) {
    udf_id(b, 20, b"*UDF LV Info");
    charset(b, 52);
    put(b, 116, &plan.label);
    implementation(b, 352);
}

fn partition(b: &mut Sector, plan: &Layout) {
    u16_at(b, 20, 1); // allocated, physical partition number 0
    put(b, 25, b"+NSR03");
    u32_at(b, 184, 1); // read only
    u32_at(b, 188, PARTITION.0);
    u32_at(b, 192, plan.part_blocks);
    implementation(b, 196);
}

fn logical_volume(b: &mut Sector, plan: &Layout) {
    charset(b, 20);
    put(b, 84, &plan.label);
    u32_at(b, 212, SECTOR);
    domain(b, 216);
    long(b, 248, SECTOR, 0, 1); // FSD
    u32_at(b, 264, 6 + 64);
    u32_at(b, 268, 2);
    implementation(b, 272);
    short(b, 432, 4 * SECTOR, INTEGRITY.0);
    // Type 1 physical partition, volume 1 partition 0.
    put(b, 440, &[1, 6, 1, 0, 0, 0]);
    // Type 2 metadata partition, backed by the same physical partition.
    let m = &mut b[446..510];
    put(m, 0, &[2, 64]);
    udf_id(m, 4, b"*UDF Metadata Partition");
    u16_at(m, 36, 1);
    u32_at(m, 40, PRIMARY.0);
    u32_at(m, 44, plan.mirror.0);
    u32_at(m, 48, u32::MAX);
    u32_at(m, 52, ALIGN);
    u16_at(m, 56, ALIGN as u16);
    m[58] = 1;
}

pub(crate) fn sequence(plan: &Layout, at: Lba) -> impl Iterator<Item = Sector> + '_ {
    [(1, 512), (4, 512), (5, 512), (6, 510), (7, 24), (8, 512)]
        .into_iter()
        .enumerate()
        .map(move |(i, (id, len))| {
            let pos = at.0 + i as u32;
            if id == 8 {
                return terminating(pos);
            }
            let mut b = [0; BLOCK];
            u32_at(&mut b, 16, i as u32 + 1);
            match id {
                1 => primary(&mut b, plan),
                4 => logical_info(&mut b, plan),
                5 => partition(&mut b, plan),
                6 => logical_volume(&mut b, plan),
                7 => {} // zero unallocated volume extents
                _ => unreachable!(),
            }
            seal(&mut b[..len], id, pos);
            b
        })
}

pub(crate) fn integrity(plan: &Layout) -> Sector {
    let mut b = [0; BLOCK];
    put(&mut b, 16, &plan.stamp);
    u32_at(&mut b, 28, 1); // closed
    u64_at(&mut b, 40, plan.nodes.len() as u64 + 15);
    u32_at(&mut b, 72, 2);
    u32_at(&mut b, 76, 46);
    // Zero free space in both read-only partitions.
    u32_at(&mut b, 88, plan.part_blocks);
    u32_at(&mut b, 92, plan.meta_blocks);
    implementation(&mut b, 96);
    u32_at(&mut b, 128, plan.nodes.len() as u32 - plan.dirs);
    u32_at(&mut b, 132, plan.dirs);
    for i in [136, 138, 140] {
        u16_at(&mut b, i, REV);
    }
    seal(&mut b[..142], 9, INTEGRITY.0);
    b
}
