use super::platform;
use disc::{Disc, Entry};
use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
pub fn layout(disc: &Disc, label: &str) -> Result<udf_write::Layout, String> {
    if !disc.errors.is_empty() {
        return Err(disc.errors.join("\n"));
    }
    let list: Vec<_> = disc
        .entries
        .iter()
        .map(|e| udf_write::Entry {
            path: e.path.clone(),
            size: e.size,
            is_dir: e.is_dir,
        })
        .collect();
    udf_write::plan(&list, label)
}
pub fn target(disc: &Disc, out: &Path, create: bool) -> Result<PathBuf, String> {
    let file = out
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Choose an ISO file name.")?;
    disc::validate_filename(file)?;
    let absolute = std::path::absolute(out).map_err(|e| e.to_string())?;
    let dir = absolute
        .parent()
        .ok_or("Choose an output folder.")?
        .canonicalize()
        .map_err(|e| format!("Output folder: {e}"))?;
    if !dir.is_dir() {
        return Err("The output folder is not a directory.".into());
    }
    let root = disc.root.canonicalize().map_err(|e| e.to_string())?;
    let root = root.to_string_lossy().to_uppercase();
    if Path::new(&dir.to_string_lossy().to_uppercase()).starts_with(&root) {
        return Err("Choose a folder outside the source.".into());
    }
    let out = dir.join(file);
    match out.symlink_metadata() {
        Ok(_) if create => Err("The destination already exists. Choose a different name.".into()),
        Ok(m) if !m.is_file() || m.file_attributes() & 0x400 != 0 => {
            Err("Expected an ordinary ISO file.".into())
        }
        Err(e) if !create || e.kind() != io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(out),
    }
}
pub fn source(disc: &Disc, e: &Entry) -> io::Result<(File, (u32, u32, u32))> {
    let path = disc.root.join(Path::new(&e.path.replace('/', r"\")));
    let file = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(0x00200000 | 0x08000000)
        .open(&path)?;
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.file_attributes() & 0x400 != 0
        || meta.len() != e.size
        || meta.modified().ok() != e.modified
    {
        return Err(io::Error::other(format!("Source changed: {}", e.path)));
    }
    let id = platform::identity(&file)?;
    Ok((file, id))
}
pub fn unchanged(disc: &Disc) -> Result<(), String> {
    if &disc::scan(&disc.root)? != disc {
        return Err("Source changed during the job. Scan it again.".into());
    }
    Ok(())
}
