use crate::{
    Progress,
    digest::{Sha256, Snapshot},
    pipeline::Copier,
    platform, preflight, verify,
};
use disc::Disc;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug)]
pub struct Pending {
    file: PathBuf,
    identity: (u32, u32, u32),
}
impl Pending {
    pub fn path(&self) -> &Path {
        &self.file
    }
}
#[derive(Clone, Debug)]
pub enum Operation {
    Create,
    Verify,
    Retry(Pending),
}
#[derive(Clone)]
pub struct Request {
    pub disc: Disc,
    pub label: String,
    pub output: PathBuf,
    pub operation: Operation,
}
pub struct Outcome {
    pub result: Result<u64, String>,
    pub log: Option<PathBuf>,
    pub pending: Option<Pending>,
    pub preallocated: Option<bool>,
    pub timings_ms: BTreeMap<&'static str, u128>,
}
fn token() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    )
}
fn new_log() -> Option<(PathBuf, File)> {
    if !cfg!(debug_assertions)
        && let Some(dir) = std::env::var_os("LOCALAPPDATA")
        && let Some(log) = log_in(PathBuf::from(dir))
    {
        return Some(log);
    }
    log_in(std::env::temp_dir())
}
fn log_in(root: PathBuf) -> Option<(PathBuf, File)> {
    let dir = root.join("BD2ISO").join("logs");
    fs::create_dir_all(&dir).ok()?;
    let name = dir.join(format!("native-{}.log", token()));
    File::create_new(&name).ok().map(|f| (name, f))
}
pub fn run(req: &Request, mut report: impl FnMut(Progress<'_>) -> bool) -> Outcome {
    let mut log = new_log();
    let mut pending = if let Operation::Retry(p) = &req.operation {
        Some(p.clone())
    } else {
        None
    };
    if let Some((_, file)) = &mut log {
        let _ = writeln!(
            file,
            "BD2ISO {}  {:?}\nSource: {}\nDestination: {}\nVolume: {:?}\nSource bytes: {}",
            env!("CARGO_PKG_VERSION"),
            req.operation,
            req.disc.root.display(),
            req.output.display(),
            req.label,
            crate::source_bytes(&req.disc)
        );
    }
    let mut phase = "";
    let mut last = Instant::now();
    let mut timings_ms = BTreeMap::new();
    let mut preallocated = None;
    let result = execute(req, &mut pending, &mut preallocated, &mut |p| {
        if p.phase != phase {
            if !phase.is_empty() {
                timings_ms.insert(phase, last.elapsed().as_millis());
            }
            last = Instant::now();
            phase = p.phase;
            if let Some((_, file)) = &mut log {
                let _ = writeln!(file, "{:?} {phase}", SystemTime::now());
            }
        }
        report(p)
    });
    if !phase.is_empty() {
        timings_ms.insert(phase, last.elapsed().as_millis());
    }
    if let Some((_, file)) = &mut log {
        if let Some(p) = &pending {
            let _ = writeln!(file, "Unpublished file: {}", p.path().display());
        }
        let _ = writeln!(
            file,
            "Space reserved: {preallocated:?}\nPhase times (ms): {timings_ms:?}\nResult: {result:?}"
        );
    }
    Outcome {
        result,
        pending,
        preallocated,
        timings_ms,
        log: log.map(|(p, _)| p),
    }
}

fn execute(
    req: &Request,
    pending: &mut Option<Pending>,
    preallocated: &mut Option<bool>,
    report: &mut impl FnMut(Progress<'_>) -> bool,
) -> Result<u64, String> {
    let disc = &req.disc;
    let full = matches!(req.operation, Operation::Verify);
    if !report(Progress::new("preflight", "", 0, 0)) {
        return Err("Cancelled.".into());
    }
    if !disc.errors.is_empty() {
        return Err(disc.errors.join("\n"));
    }
    udf_write::validate_label(&req.label)?;
    let dest = preflight::target(disc, &req.output, !full)?;
    preflight::unchanged(disc)?;
    if full {
        let mut file = File::options()
            .read(true)
            .share_mode(1)
            .custom_flags(0x0020_0000)
            .open(&dest)
            .map_err(|e| e.to_string())?;
        platform::ordinary(&file).map_err(|e| e.to_string())?;
        verify::check(disc, &mut file, None, &req.label, None, report)?;
        preflight::unchanged(disc)?;
        return file.metadata().map(|m| m.len()).map_err(|e| e.to_string());
    }
    let layout = preflight::layout(disc, &req.label)?;
    let size = layout.size();
    let folder = dest.parent().ok_or("Invalid output folder.")?;
    let mut snapshot = None;
    let mut guard = if let Some(p) = pending.as_ref() {
        if p.file.parent() != Some(folder) {
            return Err("The temporary ISO was moved.".into());
        }
        let file = platform::staging(&p.file, false).map_err(|e| e.to_string())?;
        if platform::identity(&file).map_err(|e| e.to_string())? != p.identity {
            return Err("The temporary ISO was replaced.".into());
        }
        file
    } else {
        platform::capacity(folder, size)?;
        let path = folder.join(format!("bd2iso-{}.partial", token()));
        let mut output =
            platform::staging(&path, true).map_err(|e| format!("{}: {e}", path.display()))?;
        let result = write_image(disc, &layout, &mut output, preallocated, report);
        match result {
            Ok((identity, digests)) => {
                snapshot = Some(digests);
                *pending = Some(Pending {
                    file: path,
                    identity,
                })
            }
            Err(e) => {
                if let Err(cleanup) = platform::discard(&output) {
                    return Err(format!(
                        "{e}. Unfinished file at {}: {cleanup}",
                        path.display()
                    ));
                }
                return Err(e.to_string());
            }
        }
        output
    };
    // A retry has no in-memory digests. Recompare every byte with the source.
    verify::check(
        disc,
        &mut guard,
        Some(size),
        &req.label,
        snapshot.as_ref(),
        report,
    )?;
    preflight::unchanged(disc)?;
    if !report(Progress::new("publish", "", size, size)) {
        return Err("Cancelled.".into());
    }
    platform::publish(&guard, &dest).map_err(|e| format!("Could not publish ISO: {e}"))?;
    *pending = None;
    Ok(size)
}

fn write_image(
    disc: &Disc,
    layout: &udf_write::Layout,
    out: &mut File,
    preallocated: &mut Option<bool>,
    report: &mut impl FnMut(Progress<'_>) -> bool,
) -> io::Result<((u32, u32, u32), Snapshot)> {
    let mut index = BTreeMap::new();
    for e in disc.entries.iter().filter(|e| !e.is_dir) {
        let (_, id) = preflight::source(disc, e)
            .map_err(|err| io::Error::other(format!("{}: {err}", e.path)))?;
        index.insert(e.path.as_str(), (e, id));
    }
    let total = crate::source_bytes(disc);
    let mut done = 0;
    if !report(Progress::new("reserve", "", 0, layout.size())) {
        return Err(io::Error::other("Cancelled."));
    }
    *preallocated = Some(platform::reserve(out, layout.size())?);
    let sha = Sha256::new()?;
    let mut snapshot = Snapshot::new();
    let mut copier = Copier::new();
    if !report(Progress::new("write", "", 0, total)) {
        return Err(io::Error::other("Cancelled."));
    }
    layout.write(out, |name, size, out| {
        let (e, id) = *index
            .get(name)
            .ok_or_else(|| io::Error::other(format!("Unknown file: {name}")))?;
        let (src, current) =
            preflight::source(disc, e).map_err(|err| io::Error::other(format!("{name}: {err}")))?;
        if current != id || e.size != size {
            return Err(io::Error::other(format!("Source changed: {name}")));
        }
        let mut blocks = Vec::new();
        let start = done;
        copier
            .copy(src, out, size, |data| {
                if !report(Progress::new("write", name, done, total)) {
                    return Err(io::Error::other("Cancelled."));
                }
                blocks.push(sha.hash(data)?);
                done += data.len() as u64;
                Ok(())
            })
            .map_err(|err| io::Error::other(format!("{name} near byte {}: {err}", done - start)))?;
        if done - start != size || snapshot.insert(name.to_owned(), blocks).is_some() {
            return Err(io::Error::other(format!("Unexpected data for {name}")));
        }
        Ok(())
    })?;
    if done != total || out.metadata()?.len() != layout.size() {
        return Err(io::Error::other(
            "Written length does not match the layout.",
        ));
    }
    if !report(Progress::new("flush", "", done, total)) {
        return Err(io::Error::other("Cancelled."));
    }
    out.sync_all()?;
    for (entry, id) in index.values() {
        let (_, current) = preflight::source(disc, entry)?;
        if current != *id {
            return Err(io::Error::other(format!("Source changed: {}", entry.path)));
        }
    }
    Ok((platform::identity(out)?, snapshot))
}
