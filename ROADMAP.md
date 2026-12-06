# Roadmap — ENYELL RECOVER 2026

Each milestone ships only when its tests pass. The "lab" figures come from volumes formatted by Windows itself, with files deleted and every one checked byte for byte (see [docs/PROGRESS.md](docs/PROGRESS.md)).

| Milestone | Content | Status |
|---|---|---|
| **0.1 Engine MVP** | read-only core, MBR/GPT, FS detection, lost partitions, carving (10 parsers), CLI | ✅ done |
| **0.2 Devices** | physical drive & volume enumeration, aligned raw reads, elevation on demand, removable / SSD / TRIM detection | ✅ done |
| **0.3 Imaging** | sector-by-sector imaging, bad-sector map, resume, SHA-256 verification | ✅ done |
| **0.4 NTFS** | MFT (+`$MFTMirr`), fixups, deleted records, path rebuild, data runs, overwrite check via `$Bitmap`, Recycle Bin `$I` | ✅ done · lab 10/10 |
| **0.5 FAT / exFAT** | deleted entries, LFN rebuild, cluster chains, exFAT set checksums and allocation bitmap | ✅ done · lab FAT32 9/9, exFAT 9/9 |
| **0.6 Desktop app** | Tauri 2 + React + TS + Tailwind: dashboard, drives, recovery center, live results, preview, ES/EN | ✅ done |
| **0.7 Sessions** | SQLite store with migrations, history, resumable sessions, HTML / CSV / JSON reports | ✅ done |
| **0.8 Plugins** | declarative, data-only signature plugins with validation and limits | ✅ done |
| **0.9 Formats** | MP3, FLAC, MKV/WebM, PE/ELF, RAR 4/5, PSD/PSB, TIFF-based camera RAW, two-fragment PNG repair, JPEG restart-marker checks | ✅ done |
| 1.0 | larger lab (fragmented and partly overwritten volumes) and published recovery metrics, signed installer, CI releases (x64 + ARM64) | next |

After 1.0: ReFS recovery, executable plugins in a separate sandboxed process, more fragmentation-aware formats.
