# Changelog

All notable changes to ENYELL RECOVER are documented here ([Keep a Changelog](https://keepachangelog.com), [SemVer](https://semver.org)).

## [Unreleased]

## [1.0.0] — 2026-12-06

First public release: installers for Windows 10 and 11 on x64 and ARM64, published on GitHub with updates the app installs itself.

### Added
- Installers for ARM64 PCs (Windows on Arm) next to the x64 ones, built and published by the release workflow.
- In-app updates: the app checks the project's GitHub releases at start-up (can be turned off in Settings), shows a bar when a new version exists and installs it only if its signature matches the project key. A scan in progress blocks the update.
- `Release` workflow: pushing a `v*` tag builds, signs and publishes the Windows installers with `latest.json`. `scripts/set-version.mjs` sets the version in every file that declares it.
- About: buttons to the source code and the issue tracker on GitHub (`EnyellValdez/Enyell-Recover`).
- Recover from the history: every found item keeps where it lives on the source, so results of an earlier run can be previewed and recovered without scanning again. The source is reopened only if its size and first sector still match the scanned drive; otherwise the app asks for a new scan.
- Recovery center: "New recovery" action on the results step; drives are drawn to scale with their volumes so the source is picked from the disk itself.

- Brand: the ENYELL RECOVER logo (assets/brand) is the app, window and installer icon and appears in the sidebar and About. `scripts/make-brand-assets.ps1` rebuilds every derived image.
- Installer: Spanish and English with a language picker, license page, installer art, per-machine install under Program Files, Start menu folder ENYELL STUDIOS; the executable is now `EnyellRecover.exe`.

- Recycle Bin page: pick a drive and the app looks for the files emptied from its Recycle Bin and lists them under their original names; results can be filtered to "Recycle Bin only".
- Own title bar: the Windows title bar is gone; minimize, maximize and close are drawn inside the app.
- The installed app always runs as administrator (release builds carry a `requireAdministrator` manifest; development builds do not).
- Disk health reads the SMART / health log of NVMe drives (life used, spare, temperature, integrity errors, power-on hours, data written and read, unsafe shutdowns) with a read-only query, and gives each drive a verdict: Healthy, Needs attention, Failing or No data, with the reasons. NVMe drives that do not answer the Windows failure-prediction query now get it from their critical warning.

### Changed
- Disk health: the TRIM note is about recovering deleted files, not about the condition of the drive; it is now a separate line under the verdict instead of a warning sign.
- Redesigned interface: warm neutrals on graphite, blue only for actions, cyan only for a scan in progress; content separated by space and rules instead of boxes; Chivo and Chivo Mono (mono only for measured values).

### Fixed
- Deleted files whose data reads as zeros (erased by TRIM on SSDs, or wiped) were shown as Good; they are now marked Overwritten with a note, in the app and the CLI.
- Files found in the Recycle Bin were listed under their `$R…` name; they now show their original name, extension and category.
- The source link pointed to a repository that does not exist.
- NVMe serial numbers were shown with a trailing period.
- A volume with no deleted files now says so and offers to search the drive's other partitions or the whole drive. Bootable USB sticks have two partitions, and files deleted from the small one did not show up when the big one was scanned.
- Installer: the welcome and finish titles use three lines, so "ENYELL RECOVER 2026" is no longer cut off.

## [0.9.0] — 2026-12-06

Milestones 0.2 to 0.9 of the roadmap, released together.

### Added
- `er-device` (0.2): physical drives (`\.\PhysicalDriveN`) and volumes with model, serial, bus, removable, SSD / TRIM and failure prediction, read without administrator rights; read-only raw access through sector-aligned reads; Windows version, architecture and elevation detection.
- `er-imaging` (0.3): sector-by-sector imaging with per-sector retry, zero-filled bad sectors recorded in a map, resumable acquisition from a sidecar `.ermap.json`, SHA-256 computed while imaging and re-verifiable later; existing images are never overwritten.
- `er-fs` (0.4, 0.5): NTFS engine (MFT and `$MFTMirr`, fixups, `$STANDARD_INFORMATION` / `$FILE_NAME`, resident and non-resident data, extension records, path rebuild with orphans, overwrite estimate from `$Bitmap`, Recycle Bin `$I` metadata, time-stomping hint); FAT12/16/32 engine (deleted entries, checksum-validated long names, deleted folders, contiguous-chain recovery with reuse check); exFAT engine (deleted entry sets accepted only when their set checksum matches, allocation bitmap).
- Desktop app (0.6): Tauri 2 + React 19 + TypeScript + Tailwind 4, Spanish and English. Recovery center (source → analysis → mode → live scan → results with preview → safe destination), dashboard, drives, history, recovered files, deep scan, lost partitions, carving, imaging, drive health, integrity (hashes and duplicates), file metadata, reports, plugins, sessions, settings and about. Pause, resume and cancel for scans; elevated restart on demand.
- `er-store` (0.7): SQLite store with versioned migrations shared by the CLI and the app: sessions (with resume offsets), found items, recovered files, logs, settings, plugin state; HTML and CSV (formula-injection safe) exports.
- Plugins (0.8): data-only JSON manifests (`enyell-recover-plugin/1`) describing signatures with fixed, header-field or footer lengths; strict limits and id-collision checks; example in `plugins/examples/web-fonts.json`.
- Formats (0.9): MP3, FLAC (CRC-8 / CRC-16 verified), Matroska / WebM, PE (exe/dll/sys) and ELF, RAR 4 and 5 (header CRCs), PSD / PSB, TIFF-based RAW (TIFF, CR2, DNG, NEF, ARW, PEF).
- Fragmentation: carved files may consist of several fragments; PNG files split in two sector-aligned pieces are rebuilt and accepted only when every chunk CRC matches; JPEG restart markers out of order mark the file as damaged.
- CLI: `system`, `scan`, `recover`, `image`, `verify`, `plugins`, `history` (with `--html` / `--csv`), `carve --plugins`, `--no-history`, `--db`; physical drives (`disk:N`) and volumes (`X:`) as sources; Ctrl+C cancels cleanly; a destination on the source disk is refused.

### Changed
- `CarvedFile` carries an optional fragment list; extraction follows it.

### Fixed (found by the scenario lab)
- NTFS: files in an emptied Recycle Bin were not linked to their `$I` record, because the `$RECYCLE.BIN` folder name itself was taken for a `$R` file. Their original path and deletion time are now restored.
- FAT: a deleted file without a long name now carries a note that its first letter was erased by the file system and is shown as `_`.
- Lab: data is flushed to the virtual disk before files are deleted or the volume is formatted, and protected system folders are skipped. New scenarios: formatted drive with TRIM (nothing must be reported) and without TRIM (every intact file must be carved back).

## [0.1.0] — 2026-12-06

### Added
- `er-core`: read-only `BlockSource`, `ImageFile`, `SliceSource`, bounded `StreamReader`, SHA-256, `SafeOutputDir` (sanitized names, no overwrite, no path traversal, same-volume detection).
- `er-partition`: MBR + extended chain, GPT with CRC validation and backup fallback, superfloppy volumes, detection of NTFS / FAT12/16/32 / exFAT / ReFS / BitLocker, lost-partition scan.
- `er-carver`: signature engine with structural parsers for JPEG, PNG, GIF, BMP, PDF, ZIP-family (DOCX/XLSX/PPTX/EPUB/JAR/APK), RIFF (WAV/AVI/WebP), ISO-BMFF (MP4/MOV/M4A/HEIC/AVIF/CR3/3GP), SQLite, 7z; integrity verdicts; extraction with SHA-256 and duplicate detection; runtime signature registration.
- `enyell-recover` CLI: `info`, `lost-partitions`, `carve`, `hash`, `signatures`, `--json`.
