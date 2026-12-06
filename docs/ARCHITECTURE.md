# ENYELL RECOVER 2026 — Architecture

> Created by **Enyell Valdez** · Developed by **ENYELL STUDIOS** · Apache-2.0

## 1. Principles

1. **Real recovery only.** Every feature that is shown in the UI is backed by an engine that has tests. No simulated progress, no decorative buttons.
2. **The source is read-only.** The engine's device abstraction (`BlockSource`) has *no write method*. Sources are opened with read access only. Recovered data is written exclusively through `SafeOutputDir`, which refuses to overwrite, sanitizes names, blocks path traversal and detects when the destination lives on the same volume as the source.
3. **Engine and UI are separated.** The Rust workspace is usable on its own (library + CLI). The Tauri/React desktop app is a thin client over the same crates.
4. **Honest results.** Every recovered item carries an `Integrity` verdict (`verified`, `structural`, `truncated`, `damaged`). Encrypted volumes (BitLocker) and unsupported features are reported, not hidden.
5. **Extensible by design.** File signatures are trait objects registered at runtime; declarative JSON plugins add new ones without running third-party code.

## 2. Workspace layout

```
enyell-recover/
├─ Cargo.toml                 # Rust workspace (version 1.0.0)
├─ crates/
│  ├─ er-core/                # BlockSource, StreamReader, Control (pause/resume/cancel), hashing, SafeOutputDir
│  ├─ er-device/              # Windows drives & volumes (IOCTL), SSD/TRIM, sector-aligned read-only access
│  ├─ er-partition/           # MBR / GPT / superfloppy, file-system detection, lost-partition scan
│  ├─ er-fs/                  # NTFS, FAT12/16/32 and exFAT engines (live + deleted entries)
│  ├─ er-carver/              # signature carving, 30+ parsers, fragments, declarative plugins
│  ├─ er-imaging/             # sector-by-sector imaging, bad-sector map, resume, SHA-256
│  ├─ er-store/               # SQLite store (versioned migrations), HTML / CSV export
│  └─ er-cli/                 # `enyell-recover` command-line front-end
├─ apps/desktop/
│  ├─ src-tauri/              # Tauri 2 backend: commands, background jobs, previews
│  └─ src/                    # React 19 + TypeScript + Tailwind 4 UI, i18n (es / en)
├─ plugins/examples/          # example signature plugin
├─ lab/                       # scripts that build reproducible NTFS / FAT / exFAT test images
└─ docs/
```

## 3. Data flow

```
 Physical drive / volume / disk image
              │  (read-only handle)
              ▼
        BlockSource ──► er-partition::analyze ──► DiskLayout (partitions + file systems)
              │                                         │
              │                    ┌────────────────────┴─────────────────┐
              ▼                    ▼                                      ▼
       SliceSource (partition)   FS engines (NTFS/FAT/exFAT)       er-carver (signatures)
              │                    │  named files, folders             │  nameless files
              └────────────────────┴──────────────┬────────────────────┘
                                                  ▼
                                   Recovery candidates (+ Integrity)
                                                  ▼
                              SafeOutputDir (other volume, no overwrite)
                                                  ▼
                              SHA-256, duplicate detection, JSON report
```

## 4. Core interfaces

```rust
pub trait BlockSource: Send + Sync {
    fn len(&self) -> u64;
    fn sector_size(&self) -> u32;
    fn kind(&self) -> SourceKind;
    fn label(&self) -> String;
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize>;
    // no write method — by design
}

pub trait FileSignature: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn extension(&self) -> &'static str;
    fn category(&self) -> Category;
    fn magics(&self) -> &[Magic];
    fn max_size(&self) -> u64;
    fn measure(&self, src: &dyn BlockSource, offset: u64) -> Result<Option<Measured>>;
}
```

`measure` must *parse* the format (segments, chunks, boxes, central directory, CRCs) to find the real end of the file. A bare header match is never enough to produce a result.

## 5. Recovery modes → engines

| Mode | Engines |
|---|---|
| Quick Scan | FS engine on detected partitions (deleted records only) |
| Deep Scan | FS engine + sector-aligned carving of the whole device |
| NTFS / FAT32 / exFAT Recovery | specific FS engine |
| File Carving | er-carver (sector-aligned or byte-level) |
| Recycle Bin Recovery | NTFS engine filtered to `$Recycle.Bin` + `$I` metadata parsing |
| Formatted Drive Analysis | lost-partition scan + carving |
| Lost Partition Analysis | `er-partition::lost` |
| Advanced Metadata Recovery | NTFS `$STANDARD_INFORMATION` / `$FILE_NAME`, EXIF, etc. |
| External Device Recovery | same engines over removable devices |
| Custom Scan | user-selected engines, ranges and signatures |

## 6. Security model

* Source handles: `GENERIC_READ` only; elevation requested only for raw device access.
* Destination: canonicalized, never on the source volume for physical devices, `create_new` (no overwrite), sanitized names (reserved Windows names, `..`, separators, control characters).
* Recovered files are never executed or opened automatically.
* No partition repair, no file-system writes during recovery.
* Plugins are data only (JSON). They cannot run code, open files or use the network; every manifest is validated against strict limits before use.
* The destination check uses the physical disks behind each path (`er-device`), so a destination on another partition of the source disk is refused too.

## 7. Desktop app

The app in `apps/desktop` is a thin client: every action is a Tauri command in `src-tauri/src/commands.rs` that calls the engine crates.

* Long work (scans, recovery, imaging, hashing) runs on background threads registered in `jobs.rs`. Each job owns an `er_core::Control`, so the UI can pause, resume or cancel it. Progress reaches the UI through the `scan-progress`, `scan-done`, `task-progress` and `task-done` events.
* Found items are written to the SQLite store as they are found and queried page by page, so large result lists are paged instead of held in the UI. The data needed to recover an item stays in memory for the current run; results from an earlier run can be reviewed and exported, and recovering them again requires a new scan.
* Previews (`preview.rs`) read at most 16 MiB for images, 64 KiB for text and 4 KiB for the hex view, straight from the source, without writing anything.
* Raw drive access needs administrator rights. The app runs without them and offers to restart elevated when raw access is needed.
* The UI never presents a number it did not get from the engine. In a plain browser (no Tauri), every command reports that the engine is unavailable instead of showing sample data.

## 8. Plugins

A plugin is a JSON manifest (`enyell-recover-plugin/1`) with up to 32 signatures. Each signature gives header patterns and a rule for the file length: fixed size, a size field in the header, or an end marker. The engine wraps them in `DeclarativeSignature` and treats them like built-in signatures; results are marked as coming from a plugin. Manifests that are too large, malformed, or reuse an id are rejected with a message. The app and the CLI load plugins from `%LOCALAPPDATA%\EnyellRecover\plugins`; in the app, each one can be turned off.

## 9. Storage

`er-store` keeps a single SQLite database at `%LOCALAPPDATA%\EnyellRecover\enyell-recover.db`, shared by the CLI and the app. Migrations are numbered and recorded in `PRAGMA user_version`; each runs in its own transaction, and a database created by a newer version is refused rather than modified. Tables: `sessions` (source, mode, status, progress and resume offset), `found_items`, `recovered_files` (path and SHA-256), `logs`, `settings` and `plugin_state`.
