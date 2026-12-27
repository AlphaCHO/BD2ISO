//! Single-volume, read-only UDF 2.50 for BD-ROM.
//!
//! On-disc offsets follow ECMA-167 Parts 3 and 4, constrained by ECMA TR/112-3.
//! The public writer accepts a streaming sink, so no seeking or full-image cache
//! is necessary. All layout decisions are made before the first byte is written.
//! The recording time is sampled once during planning in UTC, including the
//! timestamps on directory and file entries. Source times are not copied.
#![forbid(unsafe_code)]

mod address;
mod directory;
mod encode;
mod extent;
mod layout;
mod metadata;
mod stream;
mod tag;
mod volume;

pub use encode::{short_label, validate_label};
pub use layout::{Layout, plan};

const BLOCK: usize = 2048;
const SECTOR: u32 = BLOCK as u32;
const ALIGN: u32 = 32;
const REV: u16 = 0x0250;
type Sector = [u8; BLOCK];

/// A path below the implicit root, using forward slashes. Directories have
/// size zero here, even though they have a directory stream in the image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
}

#[cfg(test)]
mod tests;
