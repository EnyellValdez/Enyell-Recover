# Development log — ENYELL RECOVER 2026

Last update: 2026-12-06 · v1.0.0

## Environment (dev machine)

Windows 10 Home 19045 x64 · 32 GB RAM · Rust stable (MSVC) · VS 2022 Build Tools (C++) · Node.js 26.14 · Microsoft Edge / WebView2.

## Finished (implemented **and** tested)

| Area | What | Tests |
|---|---|---|
| er-core | read-only `BlockSource`, `ImageFile`, `SliceSource`, `StreamReader`, `Control` (pause / resume / cancel), SHA-256, `SafeOutputDir` | 11 unit tests |
| er-device | drive and volume enumeration, SSD / TRIM, removable, aligned reads, elevation check, NVMe SMART / health log | 5 unit tests + `enyell-recover system` on this PC's two NVMe drives |
| er-partition | MBR + EBR, GPT (+backup), superfloppy, FS detection, lost partitions | 13 tests |
| er-fs | NTFS, FAT12/16/32, exFAT engines | 6 unit tests + 5 whole-volume lab tests on Windows-formatted images (below) |
| er-imaging | imaging with bad-sector map, resume, SHA-256 verify | 3 tests (including simulated unreadable sectors and an interrupted run) |
| er-carver | 30+ structural parsers, fragments, PNG two-piece repair, JPEG restart check, plugins | 6 unit + 9 lab + 10 format tests |
| er-store | migrations, sessions, items, item locators (recovery from the history), Recycle Bin filter, queries, stats, CSV / HTML export | 8 tests |
| er-cli | 12 commands, history, Ctrl+C, same-disk destination refused | end-to-end runs below |
| desktop app | Tauri backend + React UI (18 pages, ES / EN), own title bar, Recycle Bin, disk health verdicts, in-app updates | 3 Rust tests, 15 Vitest tests, 3 Playwright tests |

## Test results

* `cargo test --workspace`: **81 passed, 0 failed**.
* `cargo clippy --workspace --all-targets -- -D warnings`: clean. `cargo fmt --check`: clean.
* Desktop UI: `tsc --noEmit` and `vite build` clean; Vitest 15/15; Playwright 3/3 in Microsoft Edge (shell and language switch, every page with real engine data, empty volume pointing at the other partitions of a USB stick).
* The desktop executable starts and opens its window (`ENYELL RECOVER 2026`).
* False positives: byte-level scan of 16 MiB of random data → **0** results.
* **Real files, carving (0.1):** 9 real files from this PC in a raw image with noise → 9/9 byte-identical by SHA-256, ~960 MiB/s in release mode.
* **Real files, new formats (0.9):** `notepad.exe`, `kernel32.dll`, `null.sys` and the Windows sample videos `SDR/HDRSample.mkv` → 5/5 byte-identical.
* **PNG split in two pieces:** rebuilt and verified (all CRCs) for three split / gap combinations.
* **Plugins:** the example `web-fonts.json` plugin recovered a real WOFF and a real WOFF2 font from a raw image with noise → 2/2 byte-identical.
* **Scenario lab (2026-12-06):** VHDs formatted by Windows itself, filled with real files, then files and whole folders deleted. Every deleted file must be found and recovered byte for byte (SHA-256):
  * NTFS: **10/10**, including a file sent to the Recycle Bin and the bin emptied (original path and deletion time restored from `$I`).
  * FAT32: **9/9** (contiguous files; names without a long-name entry lose their first letter, shown as `_`, as on every FAT volume).
  * exFAT: **9/9**.
  * Quick-formatted drive with TRIM (the Windows default): the old data was zeroed during the format; the engine correctly reports nothing and invents nothing.
  * Quick-formatted drive without TRIM (USB stick, hard disk): **7/7** structured files carved back byte-identical after the new NTFS metadata (3.4 MiB) was written over the old FAT32 volume. Windows zeroes a virtual disk when formatting it even with `DisableDeleteNotify = 1`, so this case is composed from the real FAT32 image plus the real blocks a quick format writes; which files survive is decided by the FAT32 engine, not assumed.
* **Real drives (2026-12-06):** a USB stick made bootable by Rufus (NTFS + small FAT partition): a text file deleted from the FAT partition was found and recovered intact; the NTFS partition, where nothing had been written, correctly showed nothing. Files emptied from the Recycle Bin on this PC's NVMe SSDs (TRIM on): their MFT records had been reused and no deleted `$Recycle.Bin` entry remained, so the engine reported nothing and invented nothing.
* **CLI end-to-end:** carving with a plugin (4/4 byte-identical), image creation and verification, history and HTML report.

## Pending

1. Larger, fragmented and partly overwritten volumes (including a formatted volume where the new metadata lands on old files) before publishing recovery rates.
2. Authenticode code-signing certificate for the installers (options in [BUILDING.md](BUILDING.md#code-signing-authenticode)). Releases for x64 and ARM64 are built and published by CI; the ARM64 build is checked on every push but has not been run on Arm hardware yet.
3. ReFS recovery; executable plugins in a separate sandboxed process.

## Known limitations

* FAT clears cluster chains on delete: files are recovered assuming contiguous clusters, which is usually true on removable media but not always.
* Carving rebuilds only two-piece PNG files; other fragmented files are recovered up to the first gap (truncated) or marked damaged.
* After TRIM (SSDs, and volumes Windows formats on devices that accept it) deleted data is physically erased; no tool can recover it.
* FAT: a deleted file with no long-name entry loses the first letter of its name.
* ReFS: detection and metadata only. BitLocker volumes must be unlocked in Windows first.
* Results from an earlier run are recovered by reading the source again: it must be the same drive (checked by size and first sector), and anything written to it since the scan may have overwritten files. Sessions made before this was added need a new scan.
* SQLite databases written by legacy writers that do not maintain the in-header size are skipped.
