<p align="center"><img src="apps/desktop/public/logo.png" width="140" alt="ENYELL RECOVER"></p>

# ENYELL RECOVER 2026

**Advanced Data Recovery Engine** · Data Recovery & Digital Forensics

> Created by **Enyell Valdez** · Developed by **ENYELL STUDIOS** · Licensed under Apache-2.0
>
> 🇪🇸 [Leer en español](README.es.md)

ENYELL RECOVER is an open-source data-recovery tool for Windows 10/11, written in Rust, with a desktop app and a command-line interface. It reads disks, volumes and disk images **read-only**, finds partitions (including lost ones), lists deleted files from NTFS, FAT and exFAT metadata, and recovers files by parsing their real structure.

> ⚠️ **No recovery tool can promise to recover everything.** Overwritten data, TRIM on SSDs, encryption (e.g. BitLocker) and physical damage can make files unrecoverable. Stop using the affected drive immediately and never recover files onto the same drive.

## Download

**[Download the latest version](https://github.com/EnyellValdez/Enyell-Recover/releases/latest)** for Windows 10 or 11, then run the installer:

* `ENYELL.RECOVER.2026_…_x64-setup.exe` for most PCs (Intel / AMD);
* `ENYELL.RECOVER.2026_…_arm64-setup.exe` for Windows on Arm PCs (Snapdragon).

The `.msi` files are the same app for managed installs. The app starts as administrator, because reading drives sector by sector needs it, and installed copies update themselves (Settings > Updates).

> Windows may show **"Windows protected your PC"**: the installer does not carry a code-signing certificate yet. Choose **More info**, then **Run anyway**. The installers are built from this repository by the [release workflow](.github/workflows/release.yml) and updates are verified with the project key before they are installed.

<p align="center"><img src="docs/screenshots/results.png" width="820" alt="Results of a scan: deleted files with their state and the destination panel"></p>

## Privacy

* No account, no telemetry, no ads. Nothing about your files or drives leaves your PC.
* The only connection the app makes on its own is the update check against this repository's releases on GitHub at start-up; turn it off in Settings. Links (source code, issues) open in your browser only when you click them.
* If WebView2 is missing (older Windows 10), the installer downloads it from Microsoft.
* The history of scans stays in `%LOCALAPPDATA%EnyellRecover`; recovered files go only to the folder you choose, never to the drive they came from.

## Status — v1.0.0

| Component | State |
|---|---|
| Read-only sources, safe output (no overwrite, no path traversal, same-disk check) | ✅ tested |
| Physical drives and volumes: enumeration, SSD / TRIM, removable, aligned raw reads | ✅ tested on this PC's drives |
| Partitions: MBR (+extended), GPT (+backup header), superfloppy, lost-partition scan | ✅ tested |
| NTFS, FAT12/16/32, exFAT deleted-file engines | ✅ lab-tested on Windows-formatted volumes: NTFS 10/10, FAT32 9/9, exFAT 9/9 byte-identical |
| ReFS, BitLocker | detected and reported; not recovered |
| Imaging: bad-sector map, resume, SHA-256 verification | ✅ tested |
| File carving: 30+ formats with structural parsers (see below) | ✅ tested, real files byte-identical |
| Fragmented PNG (two pieces) rebuild, JPEG restart-marker check | ✅ tested |
| Declarative signature plugins | ✅ tested |
| SQLite history, resumable sessions, HTML / CSV / JSON reports | ✅ tested |
| Desktop app (Tauri 2 + React), Spanish / English | ✅ builds, UI tests pass |
| Recycle Bin recovery (original names and folders from `$I` records) | ✅ lab-tested |
| Disk health: NVMe SMART log (wear, spare, temperature, integrity errors), failure prediction | ✅ tested on this PC's drives |
| Installers for x64 and ARM64 published by CI; in-app updates verified with the project signing key | ✅ |
| Code-signing certificate (no SmartScreen warning), published recovery rates on large and fragmented volumes | 🚧 see [ROADMAP](ROADMAP.md) |

Carving formats: JPEG, PNG, GIF, BMP, TIFF and camera RAW (CR2, DNG, NEF, ARW, PEF), PSD/PSB, PDF, ZIP family (DOCX, XLSX, PPTX, EPUB, JAR, APK), RAR 4/5, 7z, WAV, AVI, WebP, MP3, FLAC, MP4/MOV/M4A/HEIC/AVIF/CR3/3GP, MKV/WebM, SQLite, PE (EXE/DLL/SYS), ELF.

Details, test results and known limitations: [docs/PROGRESS.md](docs/PROGRESS.md).

## Quick start

Requirements: Rust (stable, MSVC) and, for the desktop app, Node.js. See [docs/BUILDING.md](docs/BUILDING.md).

```powershell
cargo build --release -p er-cli
.\target\release\enyell-recover.exe system
.\target\release\enyell-recover.exe info disk:1
.\target\release\enyell-recover.exe scan E: --deleted-only
.\target\release\enyell-recover.exe recover E: --out D:\Recovered
.\target\release\enyell-recover.exe carve disk.img --out D:\Recovered --plugins .\plugins\examples
.\target\release\enyell-recover.exe image disk:1 D:\disk1.img
.\target\release\enyell-recover.exe history --html 3 --out D:\session-3.html
```

Drives (`disk:N`) and volumes (`X:`) need an elevated prompt; disk images do not. Run `enyell-recover <command> --help` for every option.

Desktop app from source:

```powershell
cd apps\desktop
npm install
npm run tauri dev
```

Every recovered file is tagged with an integrity verdict:

* **verified** – full structure parsed, checksums / end markers verified
* **structural** – length taken from consistent header fields
* **truncated** – the beginning is intact, the end is missing
* **damaged** – structure complete but a checksum or mandatory part failed

## Architecture

Rust workspace: `er-core`, `er-device`, `er-partition`, `er-fs`, `er-carver`, `er-imaging`, `er-store`, `er-cli`, and the Tauri app in `apps/desktop`, a thin client over the same crates. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Contributing

Contributions are welcome. A new file signature, either as a plugin ([plugins/examples](plugins/examples)) or a built-in parser, is the easiest place to start. Read [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md).

## License

Apache License 2.0 — © 2026 Enyell Valdez / ENYELL STUDIOS. See [LICENSE](LICENSE).
