use std::path::PathBuf;
use std::time::SystemTime;

/// One source snapshot. Structural errors block authoring but still allow preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disc {
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    pub titles: Vec<Title>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
    pub excluded: Vec<String>,
    pub certificate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Slash-separated, relative to the disc root, preserving source spelling.
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
    pub modified: Option<SystemTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title {
    pub name: String,
    pub lang: String,
    pub source: String,
}
