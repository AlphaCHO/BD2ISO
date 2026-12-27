use disc::scan;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "bd2iso-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let item = Self(root);
        for name in [
            "index.bdmv",
            "MovieObject.bdmv",
            "PLAYLIST/00001.mpls",
            "CLIPINF/00000.clpi",
            "STREAM/00000.m2ts",
            "META/DL/jacket.jpg",
        ] {
            item.file(&format!("BDMV/{name}"), b"demo");
        }
        item
    }
    fn file(&self, leaf: &str, bytes: &[u8]) {
        let file = self.0.join(leaf);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }
    fn title(&self, leaf: &str, title: &str) {
        let xml = format!(
            "<disclib xmlns='urn:BDA:bdmv;disclib' xmlns:di='urn:BDA:bdmv;discinfo'>\
            <di:discinfo><di:title><di:name>{title}</di:name></di:title></di:discinfo></disclib>"
        );
        self.file(&format!("BDMV/META/DL/{leaf}"), xml.as_bytes());
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if self.0.parent() == Some(std::env::temp_dir().as_path())
            && self
                .0
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("bd2iso-test-")
        {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}

#[test]
fn scan_explicit_and_implicit_roots_match() {
    let folder = Fixture::new();
    folder.file("poster.jpg", b"skip");
    folder.file("extra/ignore.bin", b"skip");
    fs::create_dir_all(folder.0.join("CERTIFICATE/空目录")).unwrap();
    folder.title("bdmt_ara.xml", "Other");
    folder.title("BDMT_ENG.XML", "Some: Title &amp; More");
    let disc = scan(&folder.0).unwrap();
    assert_eq!(disc, scan(&folder.0.join("BDMV")).unwrap());
    assert!(disc.errors.is_empty());
    assert!(disc.warnings.is_empty());
    assert!(disc.certificate);
    assert_eq!(disc.excluded, ["extra", "poster.jpg"]);
    assert_eq!(disc.entries.iter().filter(|e| !e.is_dir).count(), 8);
    assert!(disc.entries.windows(2).all(|p| p[0].path < p[1].path));
    assert!(
        disc.entries
            .iter()
            .any(|e| e.path == "CERTIFICATE/空目录" && e.is_dir && e.size == 0)
    );
    assert!(
        disc.entries
            .iter()
            .any(|e| e.path == "BDMV/META/DL/jacket.jpg" && e.size == 4)
    );
    assert_eq!(disc.titles[0].name, "Some: Title & More");
    assert_eq!(disc.titles[0].source, "BDMV/META/DL/BDMT_ENG.XML");
    assert_eq!(disc.titles[1].lang, "ara");
}

#[test]
fn malformed_metadata_is_packaged_and_other_languages_still_work() {
    let folder = Fixture::new();
    folder.file("BDMV/META/DL/bdmt_eng.xml", b"<!DOCTYPE unsupported>");
    folder.file("BDMV/META/DL/bdmt_spa.xml", &vec![0; 2 * 1024 * 1024 + 1]);
    folder.title("bdmt_zho.xml", "电影");
    let disc = scan(&folder.0).unwrap();
    assert_eq!(disc.titles.len(), 1);
    assert_eq!(disc.titles[0].name, "电影");
    assert!(!disc.certificate);
    assert!(disc.errors.is_empty());
    assert_eq!(disc.warnings.len(), 3);
    assert!(
        disc.entries
            .iter()
            .any(|e| e.path == "BDMV/META/DL/bdmt_eng.xml")
    );
}

#[test]
fn invalid_structure_is_a_preview_not_a_build() {
    let folder = Fixture::new();
    fs::remove_file(folder.0.join("BDMV/PLAYLIST/00001.mpls")).unwrap();
    folder.file("BDMV/PLAYLIST/inner/00001.mpls", b"wrong");
    folder.file("BDMV/STREAM/SSIF/00001.ssif", b"3D");
    let disc = scan(&folder.0).unwrap();
    assert_eq!(disc.titles[0].source, "folder");
    assert_eq!(disc.errors.len(), 2);
    assert!(disc.errors.iter().any(|e| e.contains("SSIF")));
    assert!(disc.errors.iter().any(|e| e.contains("PLAYLIST")));
    assert!(scan(&folder.0.join("BDMV/index.bdmv")).is_err());
}
