use crate::{
    i18n::tr,
    ui::*,
    win32::{Event, MAIN, Window},
};
use disc::Disc;
use job::{Operation, Request};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::Instant,
};

/// One scan and its derived preview travel together, even on same-folder rescans.
/// Keep only the byte count, never a reusable plan for a later build.
struct Preview {
    disc: Disc,
    estimate: Result<u64, String>,
    summary: String,
    warning: String,
}

impl Preview {
    fn new(disc: Disc) -> Self {
        // The volume identifiers occupy fixed-width UDF fields. A missing or
        // invalid title should not prevent us estimating the image size.
        let estimate = job::layout(&disc, "BD2ISO").map(|plan| plan.size());
        let size = estimate.as_ref().map_or_else(|_| "—".into(), |&n| gib(n));
        let count = disc.entries.iter().filter(|e| !e.is_dir).count();
        let summary = format!(
            "{count} {}    ·    {}    ·    {}  {}",
            tr("files"),
            gib(job::source_bytes(&disc)),
            tr("size"),
            size
        );
        let warning = disc.warnings.join("   ");
        Self {
            disc,
            estimate,
            summary,
            warning,
        }
    }

    fn validate(&self, label: &str) -> Result<(), String> {
        self.estimate.as_ref().map_err(Clone::clone)?;
        udf_write::validate_label(label)
    }
}

enum Update {
    Scan(Result<Box<Preview>, String>),
    Status(usize, String, String),
    Done(job::Outcome),
}
struct App {
    ui: Window,
    preview: Option<Box<Preview>>,
    worker: Option<Receiver<Update>>,
    cancel: Arc<AtomicBool>,
    auto_label: bool,
    auto_file: bool,
    selected: usize,
    valid_input: bool,
    log: Option<PathBuf>,
    pending: Option<job::Pending>,
    finished: Option<PathBuf>,
    closing: bool,
    success_message: &'static str,
}
fn gib(n: u64) -> String {
    if n < 1 << 30 {
        format!("{:.2} MiB", n as f64 / 1048576.)
    } else {
        format!("{:.2} GiB", n as f64 / 1073741824.)
    }
}
fn normalized(name: &str) -> String {
    let mut name = name.trim();
    while name
        .get(name.len().saturating_sub(4)..)
        .is_some_and(|end| end.eq_ignore_ascii_case(".iso"))
    {
        name = &name[..name.len() - 4]
    }
    if name.is_empty() {
        String::new()
    } else {
        format!("{name}.iso")
    }
}
impl App {
    fn new() -> Self {
        Self {
            ui: build(),
            preview: None,
            worker: None,
            cancel: Arc::default(),
            auto_label: true,
            auto_file: true,
            selected: 0,
            valid_input: false,
            log: None,
            pending: None,
            finished: None,
            closing: false,
            success_message: "success",
        }
    }
    fn buttons(&self) {
        let busy = self.worker.is_some();
        let loaded = self.preview.is_some();
        let pending = self.pending.is_some();
        for id in INPUTS {
            self.ui
                .enable(id, !busy && !pending && (loaded || id == BROWSE));
        }
        self.ui.enable(
            TITLE,
            !busy
                && !pending
                && self
                    .preview
                    .as_ref()
                    .is_some_and(|p| !p.disc.titles.is_empty()),
        );
        self.ui.enable(DETAILS, loaded && !busy);
        self.ui.enable(COMPARE, self.finished.is_some() && !busy);
        self.ui.enable(OPEN, self.finished.is_some());
        self.ui.enable(LOG, self.log.is_some());
        self.ui.enable(CANCEL, busy || pending);
        self.ui
            .set(CANCEL, tr(if !busy && pending { "edit" } else { "cancel" }));
        self.ui
            .set(MAIN, tr(if pending { "retry" } else { "create" }));
        self.ui
            .enable(MAIN, !busy && self.valid_input && self.finished.is_none());
    }
    fn scan(&mut self, path: PathBuf) {
        if self.worker.is_some() || self.pending.is_some() {
            return;
        }
        self.ui.set(STATUS, tr("reading"));
        self.ui.set(INFO, "");
        self.ui.progress(BAR, 0);
        self.finished = None;
        self.log = None;
        self.cancel.store(false, Ordering::Release);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let scan = disc::scan(&path).map(Preview::new).map(Box::new);
            let _ = tx.send(Update::Scan(scan));
        });
        self.worker = Some(rx);
        self.buttons();
    }
    fn load(&mut self, preview: Box<Preview>) {
        let disc = &preview.disc;
        let same = self
            .preview
            .as_ref()
            .is_some_and(|p| p.disc.root == disc.root);
        if !same {
            self.auto_file = true;
            self.auto_label = true;
            self.selected = 0;
            self.ui.set(
                DIR,
                &disc
                    .root
                    .parent()
                    .unwrap_or_else(|| Path::new(""))
                    .to_string_lossy(),
            );
        }
        if self.selected >= disc.titles.len() {
            self.selected = 0
        }
        self.ui.set(SOURCE, &disc.root.to_string_lossy());
        let mut items: Vec<_> = disc
            .titles
            .iter()
            .map(|t| format!("{}   ·   {}", t.name, t.lang.to_uppercase()))
            .collect();
        if items.is_empty() {
            items.push(tr("manual").into())
        }
        self.ui.choices(TITLE, &items, self.selected);
        self.ui.set(SOURCE_NOTE, &preview.summary);
        self.preview = Some(preview);
        self.defaults();
    }
    fn defaults(&mut self) {
        let Some(preview) = &self.preview else {
            return;
        };
        let title = preview.disc.titles.get(self.selected);
        let name = title.map_or("", |t| t.name.as_str());
        self.ui
            .set(XML, title.map_or(tr("missing"), |t| t.source.as_str()));
        if self.auto_label {
            self.ui.set(LABEL_BOX, name)
        }
        if self.auto_file {
            self.ui.set(FILE, &disc::suggest_filename(name))
        }
        self.refresh()
    }
    fn destination(&self) -> Result<PathBuf, String> {
        let leaf = normalized(&self.ui.get(FILE));
        disc::validate_filename(&leaf)?;
        let folder = self.ui.get(DIR);
        if folder.trim().is_empty() {
            return Err(tr("outputmissing").into());
        }
        std::path::absolute(PathBuf::from(folder).join(leaf)).map_err(|e| e.to_string())
    }
    fn refresh(&mut self) {
        let Some(preview) = &self.preview else { return };
        self.finished = None;
        self.ui.progress(BAR, 0);
        let label = self.ui.get(LABEL_BOX);
        let dest = self.destination();
        self.ui.set(
            DEST,
            &dest
                .as_ref()
                .map_or_else(|_| String::new(), |d| d.display().to_string()),
        );
        let short = udf_write::short_label(&label);
        if !preview.warning.is_empty() {
            self.ui.set(INFO, &preview.warning);
        } else if short != label {
            self.ui.set(INFO, &format!("{}   ·   {short}", tr("short")));
        } else {
            self.ui.set(INFO, "");
        }
        let ready = preview.validate(&label).and(dest);
        self.valid_input = ready.is_ok();
        self.buttons();
        self.ui.set(
            STATUS,
            ready.as_ref().map_or_else(|e| e.as_str(), |_| tr("ready")),
        );
    }
    fn details(&self) {
        let Some(preview) = &self.preview else { return };
        let d = &preview.disc;
        let mut sections = vec![
            d.root.display().to_string(),
            if d.certificate {
                "BDMV  +  CERTIFICATE"
            } else {
                "BDMV"
            }
            .to_owned(),
        ];
        for (key, items) in [
            ("excluded", &d.excluded),
            ("warning", &d.warnings),
            ("error", &d.errors),
        ] {
            if !items.is_empty() {
                sections.push(format!("{}\n{}", tr(key), items.join("\n")))
            }
        }
        let label = self.ui.get(LABEL_BOX);
        sections.push(format!(
            "{}\n{label}\n\n{}\n{}",
            tr("label"),
            tr("short"),
            udf_write::short_label(&label)
        ));
        self.ui.message(&sections.join("\n\n"))
    }
    fn start(&mut self, compare: bool) -> Result<(), String> {
        let Some(preview) = &self.preview else {
            return Ok(());
        };
        let output = self.destination()?;
        let label = self.ui.get(LABEL_BOX);
        preview.validate(&label)?;
        self.ui.set(FILE, &normalized(&self.ui.get(FILE)));
        let operation = if compare {
            Operation::Verify
        } else if let Some(p) = self.pending.clone() {
            Operation::Retry(p)
        } else {
            Operation::Create
        };
        self.success_message = match operation {
            Operation::Create => "success",
            Operation::Retry(_) => "retried",
            Operation::Verify => "matched",
        };
        let request = Request {
            disc: preview.disc.clone(),
            output,
            label,
            operation,
        };
        self.cancel.store(false, Ordering::Release);
        let cancel = self.cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.ui.progress(BAR, 0);
        self.ui.set(INFO, "");
        self.ui.set(STATUS, tr("preflight"));
        std::thread::spawn(move || {
            let mut last = Instant::now();
            let mut phase = "";
            let mut began = last;
            let result = job::run(&request, |p| {
                if cancel.load(Ordering::Acquire) {
                    return false;
                }
                let changed = p.phase != phase;
                if changed || last.elapsed().as_millis() > 100 {
                    last = Instant::now();
                    if changed {
                        phase = p.phase;
                        began = last;
                    }
                    let pc = p.done.saturating_mul(100).checked_div(p.total).unwrap_or(0) as usize;
                    let title = tr(match phase {
                        "write" => "writing",
                        "compare" => "comparing",
                        other => other,
                    });
                    let status = if matches!(phase, "write" | "hash" | "compare") {
                        let rate =
                            p.done as f64 / began.elapsed().as_secs_f64().max(0.01) / 1048576.;
                        format!(
                            "{title}     {pc}%     ·     {} / {}     ·     {rate:.1} MiB/s",
                            gib(p.done),
                            gib(p.total)
                        )
                    } else {
                        title.to_string()
                    };
                    if tx
                        .send(Update::Status(pc, status, p.path.to_owned()))
                        .is_err()
                    {
                        return false;
                    }
                }
                true
            });
            let _ = tx.send(Update::Done(result));
        });
        self.worker = Some(rx);
        self.buttons();
        Ok(())
    }
    fn tick(&mut self) {
        while let Some(rx) = &self.worker {
            match rx.try_recv() {
                Ok(Update::Status(pc, status, info)) => {
                    if self.cancel.load(Ordering::Acquire) {
                        continue;
                    }
                    self.ui.set(STATUS, &status);
                    self.ui.set(INFO, &info);
                    self.ui.progress(BAR, pc);
                }
                Ok(Update::Scan(result)) => {
                    self.worker = None;
                    if self.cancel.load(Ordering::Acquire) {
                        self.ui.set(STATUS, tr("idle"));
                        self.buttons();
                        continue;
                    }
                    match result {
                        Ok(preview) => self.load(preview),
                        Err(e) => {
                            self.buttons();
                            self.ui.set(STATUS, &e);
                            self.ui.message(&e)
                        }
                    }
                }
                Ok(Update::Done(out)) => {
                    self.worker = None;
                    self.log = out.log;
                    self.pending = out.pending;
                    match out.result {
                        Ok(_) => {
                            self.finished = self.destination().ok();
                            self.ui.progress(BAR, 100);
                            self.ui.set(STATUS, tr(self.success_message));
                            self.ui.set(INFO, &self.ui.get(DEST));
                        }
                        Err(mut error) => {
                            if let Some(p) = &self.pending {
                                error.push_str(&format!(
                                    "\n\n{}\n{}",
                                    tr("partial"),
                                    p.path().display()
                                ));
                            }
                            self.ui
                                .set(STATUS, error.lines().next().unwrap_or_default());
                            self.ui.set(INFO, "");
                            if !self.closing && !self.cancel.load(Ordering::Acquire) {
                                self.ui.message(&error);
                            }
                        }
                    }
                    self.buttons()
                }
                Err(TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.buttons();
                    self.ui.set(STATUS, tr("busyerror"))
                }
                Err(TryRecvError::Empty) => return,
            }
        }
    }
    fn command(&mut self, id: usize, code: usize) {
        if id == CANCEL && self.worker.is_some() {
            self.cancel.store(true, Ordering::Release);
            self.ui.set(STATUS, tr("stopping"));
            return;
        }
        if self.worker.is_some() {
            return;
        }
        match (id, code) {
            (BROWSE, 0) => {
                if let Some(p) = self.ui.browse(Path::new(&self.ui.get(SOURCE))) {
                    self.scan(p)
                }
            }
            (PICK_DIR, 0) => {
                if let Some(p) = self.ui.browse(Path::new(&self.ui.get(DIR))) {
                    self.ui.set(DIR, &p.to_string_lossy());
                    self.refresh()
                }
            }
            (TITLE, 1) => {
                self.selected = self.ui.select(TITLE);
                self.defaults()
            }
            (RESET_LABEL, 0) => {
                self.auto_label = true;
                self.defaults()
            }
            (RESET_FILE, 0) => {
                self.auto_file = true;
                self.defaults()
            }
            (LABEL_BOX | FILE | DIR, 0x300) if self.ui.changed(id) => {
                if id == LABEL_BOX {
                    self.auto_label = false
                }
                if id == FILE {
                    self.auto_file = false
                }
                self.refresh()
            }
            (MAIN | COMPARE, 0) => {
                if let Err(e) = self.start(id == COMPARE) {
                    self.ui.message(&e)
                }
            }
            (LOG, 0) => {
                if let Some(p) = &self.log {
                    self.ui.message(
                        &std::fs::read_to_string(p).unwrap_or_else(|_| p.display().to_string()),
                    )
                }
            }
            (OPEN, 0) => {
                if let Some(dir) = self.finished.as_deref().and_then(Path::parent) {
                    self.ui.open(dir)
                }
            }
            (CANCEL, 0) => {
                self.pending = None;
                self.refresh()
            }
            (DETAILS, 0) => self.details(),
            _ => {}
        }
    }
}

pub fn run(initial: Option<PathBuf>) {
    let mut app = App::new();
    app.buttons();
    app.ui.show(BROWSE);
    if let Some(path) = initial {
        app.scan(path)
    }
    while let Some(event) = app.ui.next() {
        match event {
            Event::Command(id, code) => app.command(id, code),
            Event::Dropped(p) => app.scan(p),
            Event::Tick => app.tick(),
            Event::Close if app.worker.is_none() => break,
            Event::Close => {
                if app.ui.confirm(tr("confirm")) {
                    app.closing = true;
                    app.cancel.store(true, Ordering::Release)
                }
            }
        }
        if app.closing && app.worker.is_none() {
            break;
        }
    }
}
#[test]
fn unique_extension() {
    assert_eq!(normalized("BD.ISO.iso"), "BD.iso");
    assert_eq!(normalized("电影"), "电影.iso");
    assert_eq!(normalized("  "), "");
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    fn source(bytes: u64) -> Disc {
        Disc {
            root: "Example".into(),
            entries: vec![disc::Entry {
                path: "movie.m2ts".into(),
                size: bytes,
                is_dir: false,
                modified: None,
            }],
            titles: vec![],
            warnings: vec![],
            errors: vec![],
            excluded: vec![],
            certificate: false,
        }
    }

    #[test]
    fn estimates_are_independent_of_label_edits() {
        let preview = Preview::new(source(79 << 30));
        let size = *preview.estimate.as_ref().unwrap();
        for label in [
            "Movie",
            "中文名称",
            "North-Star: Open Horizons - 4K Ultra HD",
        ] {
            preview.validate(label).unwrap();
            assert_eq!(job::layout(&preview.disc, label).unwrap().size(), size);
        }
        assert!(preview.validate("").is_err());
        assert!(preview.validate(&"蓝".repeat(64)).is_err());
        assert!(preview.validate("Corrected title").is_ok());
        assert_eq!(preview.estimate, Ok(size));
    }

    #[test]
    fn same_folder_rescan_replaces_sizes_and_errors() {
        let first = Preview::new(source(2048));
        let mut changed = source(1 << 30);
        assert_eq!(first.disc.root, changed.root);
        let second = Preview::new(changed.clone());
        assert_ne!(first.estimate, second.estimate);
        assert_ne!(first.summary, second.summary);
        changed.errors.push("Missing index.bdmv".into());
        let invalid = Preview::new(changed);
        assert_eq!(invalid.validate("Movie"), Err("Missing index.bdmv".into()));
    }
}
