# BD2ISO 0.3.1 for Windows x64

Create a read-only UDF 2.50 ISO from a complete, readable 2D Blu-ray or UHD folder. Run **BD2ISO.exe** directly. Writing and verification use built-in Rust code. No installation, network, administrator account, mounted drive or third-party disc software is needed.

[Project](https://github.com/AlphaCHO/BD2ISO) · [Downloads](https://github.com/AlphaCHO/BD2ISO/releases/latest) · [MIT license](https://github.com/AlphaCHO/BD2ISO/blob/main/LICENSE)

## Create an ISO

1. Drop a film folder or its BDMV subfolder into the window, or select **Browse**. Use **Show details** to review the scan. The image contains the complete BDMV tree and the adjacent CERTIFICATE folder if present. External covers and other files in the disc root are left out.
2. Select a disc title. English metadata is preferred. Edit **Volume label** and **ISO file name** separately. Each **Restore default** button resets only its own field. The original XML is never edited. Windows may show only the first 32 characters of a longer logical volume label.
3. Choose an existing output folder outside the source with enough free space. Prefer a local NTFS volume for large images. Keep the source unchanged throughout the job.
4. Select **Create ISO**. The app reserves space when supported, streams the data into a new temporary file, and records in-memory SHA-256 hashes per file block. After flushing it independently parses the volume, both metadata copies and file tree. It reads all file bytes back from the image and compares the hashes to the data received during copying. The final name is published only after verification. An existing file is never replaced.
5. Select **Compare all files** for a complete byte-by-byte check. Keep the original folder available. Cancelling this extra comparison leaves the finished ISO in place.

**Retry verification** is available while the same window has a completed but unpublished image. A retry compares every byte before publication. Editing settings or closing the app ends this retry session. Any complete unpublished image remains under its unique .partial name. Check **View log** before removing a pending file. Incomplete writes are discarded on handled cancellation or I/O failure. Logs may contain local paths and are stored in %LOCALAPPDATA%\BD2ISO\logs with a temporary folder fallback.

## Automation

Use PowerShell with a pipeline to wait for the Windows GUI executable. Standard output is one JSON object. Progress goes to standard error. A folder argument alone opens a preview.

```powershell
(.\BD2ISO.exe --license | ConvertFrom-Json).license
.\BD2ISO.exe --inspect 'D:\Movies\Example' | ConvertFrom-Json
.\BD2ISO.exe --build 'D:\Movies\Example' 'E:\Images\Example.iso' | Out-Host
.\BD2ISO.exe --verify 'D:\Movies\Example' 'E:\Images\Example.iso' | Out-Host
```

Check the exit code and the JSON `ok` value. Inspect can return a preview with structural errors that prevent a build. Supply `--label 'Custom label'` on both build and verify to override the expected title. Verification checks the default label when no override is supplied.

Build reports `verification: sha256-blocks` and whether storage was preallocated. Small files use smaller buffers. For large files the app overlaps source reads with hashing and output writes, then checks ISO blocks with up to three workers. Hashes use the Windows SHA-256 provider and are discarded after the job. No checksum file is added to the disc. Use `--verify` for a fresh direct comparison against the current source. Both commands include phase durations in `timings_ms`.

## Scope

The reader checks images authored with BD2ISO's read-only UDF profile. It is not a general ISO repair or extraction utility. It rejects incompatible layouts, links, 3D SSIF, ambiguous names and oversized directory trees. The UDF metadata partition is limited to 128 MiB and combined UTF-8 path data to 64 MiB. Video data is streamed. Image entries use the creation time of this build in UTC.

The program copies files unchanged. It does not decrypt, transcode, recreate an original sector layout or certify playback on a player. Keep the source until you have verified the image and checked playback on your device.
