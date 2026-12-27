# BD2ISO

<a id="zh"></a>
**English** · [简体中文](README.zh-CN.md)

Create a **UDF 2.50 ISO** from a Blu-ray or UHD Blu-ray folder on Windows x64. BD2ISO runs without installation and verifies every file before saving the finished image.

**[Download BD2ISO.exe](https://github.com/AlphaCHO/BD2ISO/releases/latest/download/BD2ISO.exe)** · [Portable ZIP and checksums](https://github.com/AlphaCHO/BD2ISO/releases/latest) · [User guide and CLI](native/README.md) · [Build from source](#build)

## Create an ISO

1. Run `BD2ISO.exe` directly, or extract the ZIP for the same executable, user guide and license.
2. Drop the disc folder or its `BDMV` directory into the window. BD2ISO includes the entire `BDMV` tree and the adjacent `CERTIFICATE` folder when present. Extra covers and metadata in the disc root stay outside the image.
3. Choose a title from the disc metadata. Edit **Volume label** and **ISO file name** independently. For example, the label `North-Star: Open Horizons` suggests `North-Star - Open Horizons.iso` on Windows.
4. Choose an output folder outside the source and click **Create ISO**. Keep the source unchanged until the job finishes.

BD2ISO hashes the source in blocks as it writes. It then parses the ISO independently, checks its structure and compares the SHA-256 hash of each block with the source hash recorded during copying. **Compare all files** reads the current source and compares it byte for byte with the ISO. Existing destination files are never replaced.

## Supported discs and limitations

- Use complete, readable 2D disc folders. BD2ISO does not decrypt or transcode content. It rejects 3D SSIF layouts.
- File data is preserved. Timestamps, sector locations and total image size can differ from an original disc.
- The interface is in English. A [Simplified Chinese translation example](native/locales/zh-CN.example.json) is included for developers.

<a id="build"></a>
## Build from source

Use Windows x64, stable Rust with the MSVC toolchain, rustfmt, Clippy, Visual Studio C++ Build Tools, the Windows SDK and PowerShell 7. Run this command from the repository root.

```powershell
pwsh -NoProfile -File .\scripts\package.ps1
```

The script checks the five local Cargo packages, runs the tests, and builds the executable, portable ZIP and `SHA256SUMS.txt` under `dist/native/`. Cargo runs offline. For development, run Cargo inside `native/` so it loads the workspace's Windows linker settings.

```powershell
Set-Location native
cargo test --workspace --locked --offline
cargo run --locked --offline -p bd2iso
```

The [writer](native/crates/udf-write) and [reader](native/crates/udf-read) are independent Rust implementations. The [job runner](native/crates/job) coordinates copying, verification and cancellation. The [ISO comparison utility](native/qa/compare.rs) is for developer testing.

See [Releasing BD2ISO](RELEASING.md) for version checks, tagging and draft releases.

## License

Copyright (c) 2026 AlphaCHO. Distributed under the [MIT License](LICENSE). The standalone executable includes the full notice, available via `BD2ISO.exe --license`.
