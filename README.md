# BD2ISO

Create a **UDF 2.50 ISO** from a readable Blu-ray or UHD Blu-ray folder on Windows x64. The portable app writes the image locally and reads every file back before publishing the result.

**[Download BD2ISO.exe](https://github.com/AlphaCHO/BD2ISO/releases/latest/download/BD2ISO.exe)** · [Portable ZIP and checksums](https://github.com/AlphaCHO/BD2ISO/releases/latest) · [简体中文](#zh) · [User guide and CLI](native/README.md) · [Build from source](#build) · [MIT license](LICENSE)

## Create an ISO

1. Run `BD2ISO.exe` directly, or extract the ZIP for the same executable, user guide and license.
2. Drop the disc folder or its `BDMV` directory into the window. BD2ISO includes the entire `BDMV` tree and the adjacent `CERTIFICATE` folder when present. Extra covers and metadata in the disc root stay outside the image.
3. Choose a title from the disc metadata. Edit **Volume label** and **ISO file name** independently. For example, the label `North-Star: Open Horizons` suggests `North-Star - Open Horizons.iso` on Windows.
4. Choose an output folder outside the source and click **Create ISO**. Keep the source unchanged until the job finishes.

BD2ISO hashes the source in blocks as it writes. It then parses the ISO independently, checks its structure and verifies the SHA-256 hashes of all file data read back from the image. **Compare all files** reads the current source and compares it byte for byte with the ISO. Existing destination files are never replaced.

### Scope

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

<a id="zh"></a>
## 简体中文

BD2ISO 可将可直接读取的 2D 蓝光或 UHD 蓝光目录打包为 UDF 2.50 ISO。Windows x64 便携版解压后即可运行，无需安装其他制盘软件。

拖入电影目录或其中的 `BDMV`，选择盘名，按需分别修改卷标和 ISO 文件名。把输出目录设在源目录之外，点击 **Create ISO**。程序会保留 `BDMV` 及同级的 `CERTIFICATE` 目录，忽略根目录中的外挂封面等附属文件。

生成后程序会自动回读全部文件，核对分块 SHA-256。要重新读取当前源文件并逐字节核对，请点击 **Compare all files**。程序不解密、不转码，不支持 3D SSIF。当前界面为英文。

[直接下载 EXE](https://github.com/AlphaCHO/BD2ISO/releases/latest/download/BD2ISO.exe) · [下载 ZIP 和 SHA-256 校验值](https://github.com/AlphaCHO/BD2ISO/releases/latest) · [本机编译](#build) · [MIT 许可证](LICENSE)
