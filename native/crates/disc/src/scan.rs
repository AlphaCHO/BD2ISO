use crate::{Disc, Entry, Title, bdmt};
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};

pub(super) fn linked(info: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes directory junctions, mount points, and cloud placeholders.
        info.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        info.file_type().is_symlink()
    }
}

fn inspect(path: &Path) -> Result<Metadata, String> {
    let info = fs::symlink_metadata(path)
        .map_err(|e| format!("Cannot inspect {}: {e}", path.display()))?;
    if linked(&info) {
        return Err(format!(
            "Links and reparse points are not supported: {}",
            path.display()
        ));
    }
    Ok(info)
}

fn disc_root(path: &Path) -> Result<PathBuf, String> {
    let selected = std::path::absolute(path).map_err(|e| format!("Invalid source: {e}"))?;
    // Inspect parents before descending. Resolving a link first loses the evidence.
    for directory in selected.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if directory.file_name().is_some() && !inspect(directory)?.is_dir() {
            return Err(format!("Expected a folder: {}", directory.display()));
        }
    }
    if selected
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("BDMV"))
        && let Some(parent) = selected.parent()
    {
        return Ok(parent.to_owned());
    }
    Ok(selected)
}

/// Enumerate complete included trees without opening stream data. Root extras are
/// listed by name only, so even an inaccessible unrelated directory is harmless.
fn inventory(disc: &mut Disc) -> Result<(), String> {
    let mut pending = vec![(disc.root.clone(), String::new())];
    while let Some((path, parent)) = pending.pop() {
        let mut children = fs::read_dir(&path)
            .and_then(|iter| iter.collect::<Result<Vec<_>, _>>())
            .map_err(|e| format!("Cannot enumerate {}: {e}", path.display()))?;
        children.sort_unstable_by_key(|e| e.file_name());
        let mut names = std::collections::HashSet::new();
        for child in children {
            let leaf = child.file_name();
            if parent.is_empty()
                && !leaf.eq_ignore_ascii_case("BDMV")
                && !leaf.eq_ignore_ascii_case("CERTIFICATE")
            {
                disc.excluded.push(leaf.to_string_lossy().into_owned());
                continue;
            }
            let leaf = leaf
                .to_str()
                .ok_or_else(|| format!("Invalid Unicode file name in {}", path.display()))?;
            if leaf.contains(['\\', '/', ':']) || !names.insert(leaf.to_uppercase()) {
                return Err(format!(
                    "Unsupported or ambiguous name: {}",
                    child.path().display()
                ));
            }
            let relative = if parent.is_empty() {
                leaf.to_string()
            } else {
                format!("{parent}/{leaf}")
            };
            let location = child.path();
            let info = inspect(&location)?;
            if info.is_dir() {
                if relative.eq_ignore_ascii_case("CERTIFICATE") {
                    disc.certificate = true;
                }
                pending.push((location, relative.clone()));
            } else if parent.is_empty() {
                disc.errors
                    .push(format!("Expected a directory named {leaf}."));
                continue;
            } else if !info.is_file() {
                return Err(format!("Unsupported file type: {relative}"));
            }
            disc.entries.push(Entry {
                path: relative,
                size: if info.is_dir() { 0 } else { info.len() },
                is_dir: info.is_dir(),
                modified: info.modified().ok(),
            });
        }
    }
    disc.entries.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    disc.excluded.sort_unstable();
    Ok(())
}

fn has_file_in(path: &str, directory: &str, ext: &str) -> bool {
    path.rsplit_once('/').is_some_and(|(dir, name)| {
        dir.eq_ignore_ascii_case(directory)
            && name
                .rsplit_once('.')
                .is_some_and(|(base, suffix)| !base.is_empty() && suffix.eq_ignore_ascii_case(ext))
    })
}

fn structure(disc: &mut Disc) {
    if !disc.certificate {
        disc.warnings
            .push("No CERTIFICATE directory found. It will not be created.".into());
    }
    if !disc
        .entries
        .iter()
        .any(|e| e.is_dir && e.path.eq_ignore_ascii_case("BDMV"))
    {
        disc.errors
            .push("Select the disc root or its BDMV directory.".into());
        return;
    }
    for required in ["BDMV/index.bdmv", "BDMV/MovieObject.bdmv"] {
        if !disc
            .entries
            .iter()
            .any(|e| !e.is_dir && e.path.eq_ignore_ascii_case(required))
        {
            disc.errors.push(format!("Missing {required}."));
        }
    }
    for (directory, ext) in [
        ("BDMV/PLAYLIST", "mpls"),
        ("BDMV/CLIPINF", "clpi"),
        ("BDMV/STREAM", "m2ts"),
    ] {
        if !disc
            .entries
            .iter()
            .any(|e| !e.is_dir && has_file_in(&e.path, directory, ext))
        {
            disc.errors.push(format!("Missing {directory}/*.{ext}."));
        }
    }
    if disc.entries.iter().any(|e| {
        e.path.eq_ignore_ascii_case("BDMV/STREAM/SSIF")
            || e.path
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("ssif"))
    }) {
        disc.errors
            .push("3D Blu-ray SSIF shared stream layouts are not supported.".into());
    }
}

fn useful(name: &str) -> bool {
    name.chars().any(char::is_alphanumeric)
        && !matches!(
            name.to_ascii_lowercase().as_str(),
            "bdmv"
                | "blu-ray"
                | "blu-ray disc"
                | "bluray"
                | "bd-rom"
                | "bdrom"
                | "unknown"
                | "untitled"
                | "no title"
                | "new folder"
                | "disc"
        )
}

fn titles(disc: &mut Disc) {
    for entry in &disc.entries {
        if entry.is_dir || !has_file_in(&entry.path, "BDMV/META/DL", "xml") {
            continue;
        }
        let Some(lang) = entry
            .path
            .rsplit('/')
            .next()
            .and_then(|name| name.rsplit_once('.'))
            .and_then(|(name, _)| name.split_once('_'))
            .filter(|(prefix, lang)| prefix.eq_ignore_ascii_case("bdmt") && !lang.is_empty())
            .map(|(_, lang)| lang.to_ascii_lowercase())
        else {
            continue;
        };
        let path = entry
            .path
            .split('/')
            .fold(disc.root.clone(), |p, s| p.join(s));
        match bdmt::read_title(&path) {
            Ok(name) if useful(&name) => disc.titles.push(Title {
                name,
                lang,
                source: entry.path.clone(),
            }),
            Ok(_) => disc
                .warnings
                .push(format!("No usable disc title in {}.", entry.path)),
            Err(reason) => disc.warnings.push(format!(
                "Could not read title from {}: {reason}",
                entry.path
            )),
        }
    }
    disc.titles
        .sort_by_key(|t| !matches!(t.lang.as_str(), "eng" | "en"));
    if !disc.titles.is_empty() {
        return;
    }
    if let Some(name) = disc
        .root
        .file_name()
        .and_then(|v| v.to_str())
        .map(str::trim)
        .filter(|s| useful(s))
    {
        disc.titles.push(Title {
            name: name.to_string(),
            lang: "und".into(),
            source: "folder".into(),
        });
        disc.warnings
            .push("No usable metadata title. Using the folder name.".into());
    } else {
        disc.warnings
            .push("No usable disc title. Enter a volume label and file name.".into());
    }
}

/// Scan a disc root or its BDMV child. Failure to enumerate safely is fatal.
/// Missing disc components and invalid metadata remain available for preview.
pub fn scan(path: &Path) -> Result<Disc, String> {
    let mut disc = Disc {
        root: disc_root(path)?,
        entries: Vec::new(),
        titles: Vec::new(),
        warnings: Vec::new(),
        errors: Vec::new(),
        excluded: Vec::new(),
        certificate: false,
    };
    inventory(&mut disc)?;
    structure(&mut disc);
    titles(&mut disc);
    Ok(disc)
}
