//! Forward-only image generation. Each source file is copied once.
use crate::{ALIGN, BLOCK, Layout, SECTOR, address::*, metadata, volume::*};
use std::io::{self, Write};

pub(crate) fn zero_blocks(out: &mut impl Write, mut count: u32) -> io::Result<()> {
    static ZEROS: [u8; BLOCK * 32] = [0; BLOCK * 32];
    while count > 0 {
        let step = count.min(32);
        out.write_all(&ZEROS[..step as usize * BLOCK])?;
        count -= step;
    }
    Ok(())
}

impl Layout {
    /// Emit the planned image. The callback must write the requested number of
    /// bytes without final block padding. An I/O error stops the write at once.
    pub fn write<W: Write, F: FnMut(&str, u64, &mut W) -> io::Result<()>>(
        &self,
        out: &mut W,
        mut copy: F,
    ) -> io::Result<()> {
        zero_blocks(out, 16)?;
        for name in [b"BEA01", b"NSR03", b"TEA01"] {
            out.write_all(&recognition(name))?
        }
        zero_blocks(out, MAIN.0 - 19)?;
        for b in sequence(self, MAIN) {
            out.write_all(&b)?
        }
        zero_blocks(out, INTEGRITY.0 - (MAIN.0 + 6))?;
        out.write_all(&integrity(self))?;
        out.write_all(&terminating(INTEGRITY.0 + 1))?;
        zero_blocks(out, 256 - (INTEGRITY.0 + 2))?;
        out.write_all(&anchor(self, Lba(256)))?;
        zero_blocks(out, PARTITION.0 - 257)?;

        metadata::write(out, self, false)?;
        let mut pos = ALIGN + self.meta_blocks;
        for node in self.nodes.iter().filter(|n| !n.is_dir) {
            zero_blocks(out, node.file_data.0 - pos)?;
            copy(&node.path, node.size, out)?;
            let pad = node.size.next_multiple_of(SECTOR as u64) - node.size;
            out.write_all(&[0; BLOCK][..pad as usize])?;
            pos = node.file_data.0 + blocks(node.size) as u32;
        }
        zero_blocks(out, self.mirror.0 - pos)?;
        metadata::write(out, self, true)?;

        let penultimate = Lba(self.last.0 - 256);
        zero_blocks(
            out,
            penultimate.0 - PhysicalLbn(self.part_blocks).absolute().0,
        )?;
        out.write_all(&anchor(self, penultimate))?;
        for b in sequence(self, self.reserve()) {
            out.write_all(&b)?
        }
        zero_blocks(out, self.last.0 - (self.reserve().0 + 6))?;
        out.write_all(&anchor(self, self.last))
    }
}
