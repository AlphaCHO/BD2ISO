use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=build.rs");
    let dest = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(dest.join("disc.ico"), icon()).unwrap();
    fs::copy("assets/app.manifest", dest.join("app.manifest")).unwrap();
    let compiler = rc_path().unwrap_or_else(|| PathBuf::from("rc.exe"));
    let version = env!("CARGO_PKG_VERSION");
    let tuple = version.replace('.', ",");
    let script = format!(
        r#"1 ICON "disc.ico"
1 24 "app.manifest"
1 VERSIONINFO
FILEVERSION {tuple},0
PRODUCTVERSION {tuple},0
FILEOS 0x40004
FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904b0"
  BEGIN
   VALUE "ProductName", "BD2ISO\0"
   VALUE "LegalCopyright", "Copyright (c) 2026 AlphaCHO\0"
   VALUE "FileDescription", "BD2ISO - Blu-ray image builder\0"
   VALUE "OriginalFilename", "BD2ISO.exe\0"
   VALUE "FileVersion", "{version}\0"
   VALUE "ProductVersion", "{version}\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END"#
    );
    fs::write(dest.join("app.rc"), script).unwrap();
    assert!(
        Command::new(compiler)
            .current_dir(&dest)
            .args(["/nologo", "/fo", "app.res", "app.rc"])
            .status()
            .expect("Windows SDK resource compiler (rc.exe)")
            .success()
    );
    println!("cargo:rustc-link-arg-bin=BD2ISO=/MANIFEST:NO");
    println!(
        "cargo:rustc-link-arg-bin=BD2ISO={}",
        dest.join("app.res").display()
    );
}
fn rc_path() -> Option<PathBuf> {
    let root = env::var_os("ProgramFiles(x86)")?;
    let dir = Path::new(&root).join(r"Windows Kits\10\bin");
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|d| d.path().join(r"x64\rc.exe"))
        .filter(|p| p.exists())
        .max()
}

// A compact multi-size ICO. The painted disc has a radial highlight and a central hub.
fn icon() -> Vec<u8> {
    let sizes = [16u32, 32, 48, 64];
    let mut bytes = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut images = Vec::new();
    for n in sizes {
        let base = images.len();
        let length = n * n * 4;
        for word in [40, n, n * 2, 0x200001, 0, length, 0, 0, 0, 0] {
            images.extend(word.to_le_bytes())
        }
        for y in (0..n).rev() {
            for x in 0..n {
                let mut rgba = [0u32; 4];
                for j in 0..4 {
                    for i in 0..4 {
                        let u = ((4 * x + i) as f64 + 0.5) / (2 * n) as f64 - 1.;
                        let v = ((4 * y + j) as f64 + 0.5) / (2 * n) as f64 - 1.;
                        let r = u.hypot(v);
                        if r > 0.98 || r < 0.115 {
                            continue;
                        }
                        let shine = ((u - v).abs() * 2.).min(1.);
                        let color = if (0.16..0.26).contains(&r) || (0.78..0.815).contains(&r) {
                            [247, 241, 207]
                        } else if r < 0.32 || r > 0.92 {
                            [150, 64, 15]
                        } else {
                            [
                                246,
                                (208. - shine * 104.) as u32,
                                (93. - shine * 73.) as u32,
                            ]
                        };
                        for (a, c) in rgba.iter_mut().zip(color) {
                            *a += c
                        }
                        rgba[3] += 1;
                    }
                }
                let count = rgba[3];
                for c in &rgba[..3] {
                    images.push((c / count.max(1)) as u8)
                }
                images.push((count * 255 / 16) as u8);
            }
        }
        images.resize(images.len() + (n.div_ceil(32) * 4 * n) as usize, 0);
        bytes.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        bytes.extend(((images.len() - base) as u32).to_le_bytes());
        bytes.extend(((6 + 16 * sizes.len() + base) as u32).to_le_bytes());
    }
    bytes.extend(images);
    bytes
}
