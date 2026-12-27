# BD2ISO

<details name="bd2iso-language">
<summary><strong>简体中文</strong></summary>

<a id="zh"></a>

BD2ISO 可在 Windows x64 上将蓝光或 UHD 蓝光文件夹打包成 **UDF 2.50 ISO**。程序免安装，回读并校验全部文件后才保存成品。

**[下载 BD2ISO.exe](https://github.com/AlphaCHO/BD2ISO/releases/latest/download/BD2ISO.exe)** · [便携 ZIP 和校验值](https://github.com/AlphaCHO/BD2ISO/releases/latest) · [使用指南与命令行参数（英文）](native/README.md) · [从源码编译](#zh-build)

## 创建 ISO

1. 直接运行 `BD2ISO.exe`。如果需要使用说明和许可证，可以下载 ZIP 解压，里面的程序与单独下载的 EXE 相同。
2. 把光盘根目录或其中的 `BDMV` 文件夹拖入窗口。程序会打包整个 `BDMV` 目录，以及同级的 `CERTIFICATE` 目录（如有）。根目录下额外的封面和元数据文件不会写入镜像。
3. 从光盘元数据中选择片名。**Volume label**（卷标）和 **ISO file name**（ISO 文件名）可以分别修改。例如，卷标 `North-Star: Open Horizons` 对应的默认文件名为 `North-Star - Open Horizons.iso`。
4. 选择源目录以外的输出文件夹，点击 **Create ISO**（创建 ISO）。任务结束前请保持源目录不变。

程序在复制时计算源数据的分块 SHA-256，随后独立解析镜像，检查结构并逐块回读，核对校验值。点击 **Compare all files**（比对所有文件）可重新读取当前源文件，与镜像内容逐字节比对。程序不会覆盖已有的目标文件。

## 支持范围与限制

- 适用于完整、可直接读取的 2D 蓝光目录。程序不解密、不转码，不支持 3D SSIF 结构。
- 文件内容保持不变。时间戳、扇区位置和镜像总大小可能与原盘不同。
- 当前软件界面为英文。项目提供[简体中文翻译示例](native/locales/zh-CN.example.json)供开发者参考。

<a id="zh-build"></a>
## 从源码编译

在 Windows x64 上安装 Rust 稳定版（MSVC 工具链）、rustfmt、Clippy、Visual Studio C++ 生成工具、Windows SDK 和 PowerShell 7。在仓库根目录运行以下命令。

```powershell
pwsh -NoProfile -File .\scripts\package.ps1
```

打包脚本会检查工作区内的五个 Rust 包并运行测试，然后在 `dist/native/` 下生成可执行文件、便携 ZIP 和 `SHA256SUMS.txt`。Cargo 全程离线运行。日常开发时，请在 `native/` 目录中运行 Cargo，以便加载工作区的 Windows 链接配置。

```powershell
Set-Location native
cargo test --workspace --locked --offline
cargo run --locked --offline -p bd2iso
```

[UDF 写入器](native/crates/udf-write)和[读取器](native/crates/udf-read)分别用 Rust 独立实现。[任务模块](native/crates/job)负责复制、校验和取消操作。开发测试还可使用单独的 [ISO 比对工具](native/qa/compare.rs)。

版本检查、标签和发布草稿的操作步骤见[发布指南（英文）](RELEASING.md)。

## 许可证

版权所有 © 2026 AlphaCHO，采用 [MIT 许可证](LICENSE)。独立 EXE 内嵌完整许可声明，可运行 `BD2ISO.exe --license` 查看。

</details>

<details name="bd2iso-language" open>
<summary><strong>English</strong></summary>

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

</details>
