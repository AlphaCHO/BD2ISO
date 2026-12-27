//! Read only the metadata partition into memory. Verify the complete second
//! copy, including slack blocks, in bounded chunks.
use crate::anchor::Volume;
use crate::file::{self, Occupied};
use crate::{BLOCK, Checked, ensure, read_at, sector};
use std::io::{Read, Seek};

pub fn metadata<R: Read + Seek>(input: &mut R, v: &Volume) -> Checked<(Vec<u8>, Occupied)> {
    let mut physical = Occupied::new(v.blocks);
    let mut contents = vec![0; v.meta_blocks as usize * BLOCK];
    let mut scratch = vec![0; 128 * 1024];
    for (index, &loc) in v.metadata.iter().enumerate() {
        physical.claim(loc, 1)?;
        let entry = sector(input, v.start + loc)?;
        let node = file::inspect(
            &entry,
            loc,
            250 + index as u8,
            v.physical_ref,
            v.physical_ref,
            |next| {
                physical.claim(next, 1)?;
                sector(input, v.start + next)
            },
        )?;
        ensure(
            node.length == contents.len() as u64,
            "Metadata length disagrees with integrity size table",
        )?;
        let mut cursor = 0usize;
        for part in node.segments {
            ensure(
                part.block.is_multiple_of(32) && part.bytes.is_multiple_of(32 * BLOCK as u32),
                "Invalid metadata allocation alignment",
            )?;
            physical.claim(part.block, part.blocks())?;
            let mut at = u64::from(v.start + part.block) * BLOCK as u64;
            let end = cursor + part.bytes as usize;
            let slice = &mut contents[cursor..end];
            if index == 0 {
                read_at(input, at, slice)?;
            } else {
                for chunk in slice.chunks(scratch.len()) {
                    let window = &mut scratch[..chunk.len()];
                    read_at(input, at, window)?;
                    ensure(window == chunk, "UDF metadata mirror differs from primary")?;
                    at += chunk.len() as u64;
                }
            }
            cursor = end;
        }
    }
    Ok((contents, physical))
}
