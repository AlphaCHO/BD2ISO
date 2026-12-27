//! Independent, strict reader for the read-only UDF 2.50 subset used by BD2ISO.
//! All addresses are derived from the image. No data payloads are loaded here.
#![forbid(unsafe_code)]

mod anchor;
mod decode;
mod file;
mod partition;
mod walk;

use std::io::{Read, Seek, SeekFrom};

#[derive(Debug)]
pub struct Image {
    pub label: String,
    /// Disc-relative paths. The root itself is implicit.
    pub entries: Vec<Entry>,
}

#[derive(Debug)]
pub struct Entry {
    pub path: String,
    pub is_dir: bool,
    /// For files, the exact byte count excluding sector padding. Zero for directories.
    pub size: u64,
    pub extents: Vec<Extent>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Extent {
    /// Absolute byte offset in the ISO.
    pub offset: u64,
    pub length: u64,
}

type Checked<T> = Result<T, String>;
const BLOCK: usize = 2048;
type Sector = [u8; BLOCK];
const MAX_METADATA: usize = 128 * 1024 * 1024;

fn ensure(condition: bool, msg: &str) -> Checked<()> {
    if condition {
        Ok(())
    } else {
        Err(msg.to_owned())
    }
}

fn read_at<R: Read + Seek>(source: &mut R, offset: u64, dst: &mut [u8]) -> Checked<()> {
    source
        .seek(SeekFrom::Start(offset))
        .and_then(|_| source.read_exact(dst))
        .map_err(|e| format!("Could not read ISO at byte {offset}: {e}"))
}

fn sector<R: Read + Seek>(source: &mut R, lba: u32) -> Checked<Sector> {
    let mut block = [0; BLOCK];
    read_at(source, u64::from(lba) * BLOCK as u64, &mut block)?;
    Ok(block)
}

/// Parse a complete, finalized single-volume BD-ROM image. Fail closed when any
/// required copy is damaged, even when one of the copies would still be usable.
pub fn read<R: Read + Seek>(input: &mut R) -> Result<Image, String> {
    let length = input.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    ensure(
        length.is_multiple_of(BLOCK as u64),
        "ISO is not sector aligned",
    )?;
    let blocks = u32::try_from(length / BLOCK as u64).map_err(|_| "ISO exceeds UDF limits")?;
    ensure(blocks > 513, "Truncated ISO")?;
    let volume = anchor::inspect(input, blocks)?;
    let (metadata, occupied) = partition::metadata(input, &volume)?;
    let entries = walk::tree(&volume, &metadata, occupied)?;
    Ok(Image {
        label: volume.label,
        entries,
    })
}
