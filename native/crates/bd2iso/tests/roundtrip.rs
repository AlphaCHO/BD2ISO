//! Synthetic folders only. No installed ISO software, virtual drive or movie files.
#![cfg(windows)]

use job::{Operation, Request, run};
use std::{
    fs,
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const TITLE: &str = "An Extended Title: Synthetic Disc - 4K Ultra HD";
const STREAM: &str = "BDMV/STREAM/00001.m2ts";

struct Fixture {
    root: PathBuf,
    source: PathBuf,
    output: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Self::without_certificate();
        fixture.put("CERTIFICATE/零字节.bin", b"");
        fs::create_dir_all(fixture.source.join("CERTIFICATE/空 文件夹")).unwrap();
        fixture
    }
    fn without_certificate() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "native-roundtrip-{}-{nonce}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let fixture = Self {
            output: root.join("自定义 [1] O'Neil.iso"),
            source: root.join("中文电影 [test]"),
            root,
        };
        fixture.put("BDMV/index.bdmv", b"i");
        fixture.put("BDMV/MovieObject.bdmv", &[1; 2047]);
        fixture.put("BDMV/PLAYLIST/00001.mpls", &[2; 2048]);
        fixture.put("BDMV/CLIPINF/00001.clpi", &[3; 2049]);
        fixture.put(STREAM, &[4; 4097]);
        fixture.put("BDMV/META/DL/jacket.jpg", b"embedded cover");
        fixture.put(
            "BDMV/META/DL/bdmt_eng.xml",
            format!(
                "<disclib xmlns='urn:BDA:bdmv;disclib' xmlns:di='urn:BDA:bdmv;discinfo'>\
             <di:discinfo><di:title><di:name>{TITLE}</di:name></di:title></di:discinfo></disclib>"
            )
            .as_bytes(),
        );
        fixture.put("poster.jpg", b"external poster");
        fixture
    }
    fn put(&self, path: &str, data: &[u8]) {
        let file = self.source.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, data).unwrap();
    }
    fn request(&self, operation: Operation) -> Request {
        Request {
            disc: disc::scan(&self.source).unwrap(),
            output: self.output.clone(),
            label: TITLE.into(),
            operation,
        }
    }
    fn cli(&self, mode: &str, label: Option<&str>, ok: bool) -> String {
        let mut command = Command::new(env!("CARGO_BIN_EXE_BD2ISO"));
        command.arg(mode).arg(self.source.join("BDMV"));
        if mode != "--inspect" {
            command.arg(&self.output);
        }
        if let Some(text) = label {
            command.args(["--label", text]);
        }
        for var in ["LOCALAPPDATA", "TEMP", "TMP"] {
            command.env(var, &self.root);
        }
        let out = command.output().unwrap();
        let json = String::from_utf8(out.stdout).unwrap();
        assert_eq!(
            out.status.success(),
            ok,
            "{json}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(json.lines().count(), 1, "{json:?}");
        assert!(
            json.starts_with(&format!("{{\"ok\":{ok},")) && json.trim_end().ends_with('}'),
            "{json}"
        );
        json
    }
    fn partials(&self) -> usize {
        fs::read_dir(&self.root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension() == Some("partial".as_ref()))
            .count()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if self.root.parent() == Some(std::env::temp_dir().as_path())
            && self
                .root
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("native-roundtrip-")
        {
            fs::remove_dir_all(&self.root).unwrap();
        }
    }
}

fn successful(req: &Request) -> u64 {
    let status = run(req, |_| true);
    assert!(status.pending.is_none(), "{:?}", status.result);
    status.result.unwrap()
}

fn patch(path: &Path, position: u64, value: u8) {
    let mut f = fs::OpenOptions::new().write(true).open(path).unwrap();
    f.seek(SeekFrom::Start(position)).unwrap();
    f.write_all(&[value]).unwrap();
    f.sync_all().unwrap();
}

#[test]
fn large_pipeline_and_hash_cancel_then_retry() {
    let f = Fixture::new();
    let stream = f.source.join(STREAM);
    let size = (65 << 20) + 17;
    fs::OpenOptions::new()
        .write(true)
        .open(&stream)
        .unwrap()
        .set_len(size)
        .unwrap();
    patch(&stream, size - 1, 71);
    let mut req = f.request(Operation::Create);
    let mut read = 0;
    let cancelled = run(&req, |p| {
        if p.phase == "hash" && p.path == STREAM {
            read = p.done;
            return false;
        }
        true
    });
    assert!(read > 0 && read < size);
    assert!(cancelled.result.unwrap_err().contains("Cancelled"));
    assert!(cancelled.preallocated.is_some());
    for name in ["reserve", "write", "flush", "structure", "hash"] {
        assert!(cancelled.timings_ms.contains_key(name));
    }
    assert!(!f.output.exists());
    req.operation = Operation::Retry(cancelled.pending.unwrap());
    let outcome = run(&req, |p| {
        assert_ne!(p.phase, "hash");
        true
    });
    outcome.result.unwrap();
    assert!(outcome.timings_ms.contains_key("compare"));
    assert!(f.output.exists());
}

#[test]
fn reserve_cancel_never_publishes_an_empty_image() {
    let f = Fixture::new();
    let status = run(&f.request(Operation::Create), |p| p.phase != "reserve");
    assert!(status.result.unwrap_err().contains("Cancelled"));
    assert!(status.pending.is_none());
    assert!(!f.output.exists());
    assert_eq!(f.partials(), 0);
}

#[test]
fn standalone_executable_includes_the_complete_license() {
    let f = Fixture::without_certificate();
    let exe = f.root.join("BD2ISO.exe");
    fs::copy(env!("CARGO_BIN_EXE_BD2ISO"), &exe).unwrap();
    let invoke = |arg: &str| {
        let out = Command::new(&exe)
            .current_dir(&f.root)
            .arg(arg)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(invoke("--help").contains("--license"));
    let text = include_str!("../../../../LICENSE");
    assert!(text.contains("Copyright (c) 2026 AlphaCHO"));
    assert_eq!(
        invoke("--license").trim_end(),
        format!(r#"{{"ok":true,"spdx":"MIT","license":{text:?}}}"#)
    );
}

#[test]
fn cli_json_preview_custom_label_and_verification() {
    let f = Fixture::new();
    let preview = f.cli("--inspect", None, true);
    for expected in [
        TITLE,
        r#""files":8,"#,
        r#""certificate":true"#,
        r#""excluded":["poster.jpg"]"#,
        r#""errors":[]"#,
        r#""filename":"An Extended Title - Synthetic Disc - 4K Ultra HD.iso""#,
    ] {
        assert!(preview.contains(expected), "{preview}");
    }
    assert!(!f.output.exists());
    let custom = Some("自定义: \"A\" / B");
    let json = f.cli("--build", custom, true);
    assert!(json.contains(r#""label":"自定义: \"A\" / B""#), "{json}");
    assert!(json.contains(r#""full_compare":false"#));
    assert!(json.contains(r#""verification":"sha256-blocks""#));
    assert!(json.contains(r#""timings_ms":{"#) && json.contains(r#""hash":"#));
    assert!(json.contains(r#""udf":"2.50""#));
    let before = fs::read(&f.output).unwrap();
    assert!(f.cli("--verify", None, false).contains("mismatch"));
    assert!(
        f.cli("--verify", custom, true)
            .contains(r#""full_compare":true"#)
    );
    f.cli("--build", custom, false);
    assert_eq!(fs::read(&f.output).unwrap(), before);
    assert_eq!(f.partials(), 0);
}

#[test]
fn preview_errors_do_not_author_a_broken_source() {
    let f = Fixture::new();
    fs::remove_file(f.source.join(STREAM)).unwrap();
    let preview = f.cli("--inspect", None, true);
    assert!(
        preview.contains(r#""errors":[""#) && preview.contains("m2ts"),
        "{preview}"
    );
    f.cli("--build", None, false);
    assert!(!f.output.exists());
}

#[test]
fn complete_tree_many_entries_and_cross_buffer_content_difference() {
    let f = Fixture::new();
    for i in 0_u32..130 {
        f.put(&format!("BDMV/PLAYLIST/{i:05}.mpls"), &i.to_le_bytes());
    }
    const BLOCK: usize = 4 * 1024 * 1024;
    f.put(STREAM, &vec![0xd3; BLOCK + 7]);
    let req = f.request(Operation::Create);
    assert_eq!(req.disc.titles[0].name, TITLE);
    let size = successful(&req);
    assert_eq!(size, job::layout(&req.disc, TITLE).unwrap().size());
    assert_eq!(size, fs::metadata(&f.output).unwrap().len());
    assert_eq!(size % 2048, 0);
    let verify = f.request(Operation::Verify);
    assert_eq!(verify.disc, req.disc);
    let cancelled = run(&verify, |p| p.phase != "compare" || p.done == 0);
    assert!(cancelled.result.unwrap_err().contains("Cancelled"));
    assert_eq!(size, successful(&verify));
    patch(&f.source.join(STREAM), BLOCK as u64 + 3, 5);
    let msg = run(&f.request(Operation::Verify), |_| true)
        .result
        .unwrap_err();
    assert!(
        msg.contains(STREAM) && msg.contains("4194307") && msg.contains("ISO byte"),
        "{msg}"
    );
}

#[test]
fn changed_source_and_nested_destination_are_refused() {
    let f = Fixture::new();
    let mut req = f.request(Operation::Create);
    req.output = f.source.join("BDMV/bad.iso");
    assert!(run(&req, |_| true).result.is_err());
    assert!(!req.output.exists());
    req.output = f.output.clone();
    let result = run(&req, |p| {
        if p.phase == "flush" {
            f.put(STREAM, b"changed length");
        }
        true
    });
    assert!(result.result.unwrap_err().contains("changed"));
    assert!(run(&req, |_| true).result.is_err());
    assert!(!f.output.exists());
    assert_eq!(f.partials(), 0);
}

#[test]
fn cancel_before_and_after_finishing_writes_then_retry() {
    let f = Fixture::new();
    let mut req = f.request(Operation::Create);
    let abort_write = run(&req, |p| p.phase != "write");
    assert!(abort_write.result.unwrap_err().contains("Cancelled"));
    assert!(abort_write.pending.is_none());
    assert_eq!(f.partials(), 0);
    let abort_check = run(&req, |p| p.phase != "structure");
    assert!(abort_check.result.unwrap_err().contains("Cancelled"));
    assert_eq!(f.partials(), 1);
    assert!(!f.output.exists());
    req.operation = Operation::Retry(abort_check.pending.unwrap());
    let mut compared = false;
    let retry = run(&req, |p| {
        assert_ne!(p.phase, "write");
        compared |= p.phase == "compare";
        true
    });
    retry.result.unwrap();
    assert!(compared && retry.pending.is_none());
    assert_eq!(f.partials(), 0);
    assert!(f.output.exists());
}

#[test]
fn late_output_collision_preserves_other_file() {
    let f = Fixture::new();
    let req = f.request(Operation::Create);
    let result = run(&req, |p| {
        if p.phase == "publish" {
            let mut blocker = fs::File::create_new(&f.output).unwrap();
            blocker.write_all(b"someone else's file").unwrap();
        }
        true
    });
    assert!(result.result.is_err());
    assert!(result.pending.unwrap().path().exists());
    assert_eq!(fs::read(&f.output).unwrap(), b"someone else's file");
}

#[test]
fn verified_file_cannot_be_swapped_or_modified_before_publish() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = Fixture::new();
    let mut checked = false;
    let outcome = run(&f.request(Operation::Create), |p| {
        if p.phase == "publish" {
            let staged = fs::read_dir(&f.root)
                .unwrap()
                .filter_map(Result::ok)
                .map(|e| e.path())
                .find(|p| p.extension() == Some("partial".as_ref()))
                .unwrap();
            // Neither a writer nor another process seeking rename rights can
            // take a handle at the last observable point before publication.
            for access in [0x4000_0000, 0x0001_0000] {
                let denied = fs::OpenOptions::new()
                    .read(true)
                    .access_mode(access)
                    .open(&staged)
                    .unwrap_err();
                assert_eq!(denied.raw_os_error(), Some(32), "{denied}");
            }
            checked = true;
        }
        true
    });
    outcome.result.unwrap();
    assert!(checked && f.output.is_file());
}

#[test]
fn retry_rejects_copy_swapped_in_for_pending_file() {
    let f = Fixture::new();
    let mut req = f.request(Operation::Create);
    let pending = run(&req, |p| p.phase != "publish").pending.unwrap();
    let old = f.root.join("original.partial");
    assert_eq!(
        pending.path().parent().unwrap(),
        f.root.canonicalize().unwrap()
    );
    fs::rename(pending.path(), &old).unwrap();
    fs::copy(&old, pending.path()).unwrap();
    req.operation = Operation::Retry(pending);
    let error = run(&req, |_| true).result.unwrap_err();
    assert!(error.contains("replaced"), "{error}");
    assert!(!f.output.exists());
    assert_eq!(f.partials(), 2);
}

#[test]
fn retry_does_not_trust_a_completed_but_modified_partial_image() {
    let f = Fixture::new();
    let mut req = f.request(Operation::Create);
    let pending = run(&req, |p| p.phase != "publish").pending.unwrap();
    // Locate the unique test stream in the closed file independently of the
    // writer and reader. Changing only this byte leaves all descriptors valid.
    let bytes = fs::read(pending.path()).unwrap();
    let stream = bytes
        .windows(32)
        .position(|window| window == [4; 32])
        .unwrap();
    patch(pending.path(), stream as u64 + 1, 0xff);
    req.operation = Operation::Retry(pending);
    let outcome = run(&req, |_| true);
    let error = outcome.result.unwrap_err();
    assert!(
        error.contains(STREAM) && error.contains("mismatch"),
        "{error}"
    );
    assert!(outcome.pending.unwrap().path().exists());
    assert!(!f.output.exists());
}

#[test]
fn only_bdmv_is_required_and_same_size_source_changes_are_reported() {
    let f = Fixture::without_certificate();
    let req = f.request(Operation::Create);
    assert!(!req.disc.certificate);
    assert!(
        req.disc
            .entries
            .iter()
            .all(|e| e.path == "BDMV" || e.path.starts_with("BDMV/"))
    );
    successful(&req);
    successful(&f.request(Operation::Verify));
    patch(&f.source.join("BDMV/META/DL/jacket.jpg"), 0, b'x');
    let error = run(&f.request(Operation::Verify), |_| true)
        .result
        .unwrap_err();
    assert!(
        error.contains("jacket.jpg") && error.contains("mismatch"),
        "{error}"
    );
}

#[test]
fn truncated_and_damaged_images_fail_validation() {
    let f = Fixture::new();
    let size = successful(&f.request(Operation::Create));
    let verify = f.request(Operation::Verify);
    patch(&f.output, 256 * 2048, 0);
    assert!(run(&verify, |_| true).result.is_err());
    patch(&f.output, 256 * 2048, 2);
    successful(&verify);
    fs::OpenOptions::new()
        .write(true)
        .open(&f.output)
        .unwrap()
        .set_len(size - 2048)
        .unwrap();
    assert!(run(&verify, |_| true).result.is_err());
}
