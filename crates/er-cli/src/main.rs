//! `enyell-recover` — command-line front-end of ENYELL RECOVER 2026.
//! Created by Enyell Valdez · Developed by ENYELL STUDIOS · Apache-2.0

use clap::{Parser, Subcommand};
use er_carver::{extract, mark_duplicates, CarveOptions, Carver, Integrity, SignatureRegistry};
use er_core::output::{same_volume, SafeOutputDir};
use er_core::{BlockSource, Control, SliceSource, SourceKind};
use er_device::SourceSpec;
use er_partition::{analyze, lost};
use er_store::{FoundItem, Store};
use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const ABOUT: &str = "ENYELL RECOVER 2026 — Advanced Data Recovery Engine\n\
Created by Enyell Valdez · Developed by ENYELL STUDIOS\n\n\
SOURCE can be a disk image (raw/dd/fixed VHD), `disk:N` (physical drive N) or `X:` (volume).\n\
Sources are only ever read. Physical drives and volumes need an elevated (administrator) prompt.\n\
Recovery is never guaranteed: overwritten data, TRIM on SSDs, encryption and physical damage\n\
can make files unrecoverable.";

#[derive(Parser)]
#[command(name = "enyell-recover", version, about = ABOUT)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
    /// Print machine-readable JSON instead of text.
    #[arg(long, global = true)]
    json: bool,
    /// Do not record this run in the recovery history database.
    #[arg(long, global = true)]
    no_history: bool,
    /// History database (default: %LOCALAPPDATA%\EnyellRecover\enyell-recover.db).
    #[arg(long, global = true)]
    db: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Windows compatibility, privileges, physical drives and volumes.
    System,
    /// Partition table and file systems of a source.
    Info { source: String },
    /// Search the whole source for boot sectors of lost or deleted partitions.
    LostPartitions { source: String },
    /// List files (deleted and live) from the NTFS / FAT / exFAT metadata of a volume.
    Scan {
        source: String,
        /// Partition index (see `info`). Default: the only partition with a file system.
        #[arg(long)]
        partition: Option<u32>,
        /// Show only deleted entries.
        #[arg(long)]
        deleted_only: bool,
    },
    /// Recover deleted files using file-system metadata (original names and folders).
    Recover {
        source: String,
        #[arg(short, long)]
        out: PathBuf,
        #[arg(long)]
        partition: Option<u32>,
        /// Only entries whose path contains this text (case-insensitive).
        #[arg(long)]
        filter: Option<String>,
        /// Also copy files that are not deleted.
        #[arg(long)]
        include_live: bool,
        /// Also recover entries whose clusters were reused (content is likely wrong).
        #[arg(long)]
        include_overwritten: bool,
    },
    /// Recover files by content signature (file carving).
    Carve {
        source: String,
        /// Destination folder for recovered files (must not be on the damaged drive).
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Byte-level scan (slower). Default: sector-aligned scan.
        #[arg(long)]
        deep: bool,
        /// Only these types (ids or extensions), e.g. --types jpeg,png,pdf
        #[arg(long, value_delimiter = ',')]
        types: Vec<String>,
        /// Restrict the scan to one partition (index from `info`).
        #[arg(long)]
        partition: Option<u32>,
        /// List what would be recovered without writing anything.
        #[arg(long)]
        list_only: bool,
        /// Folder with declarative signature plugins (*.json).
        #[arg(long)]
        plugins: Option<PathBuf>,
    },
    /// Create a sector-by-sector image (resumable, bad sectors logged, SHA-256).
    Image {
        source: String,
        dest: PathBuf,
        /// Read block size in KiB.
        #[arg(long, default_value_t = 1024)]
        block_kib: usize,
    },
    /// Verify an image against the SHA-256 recorded in its map.
    Verify { image: PathBuf },
    /// SHA-256 of a whole source.
    Hash { source: String },
    /// List the supported file signatures (built-in and plugins).
    Signatures {
        #[arg(long)]
        plugins: Option<PathBuf>,
    },
    /// Validate and list declarative signature plugins.
    Plugins {
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Recovery history and statistics.
    History {
        #[arg(long, default_value_t = 20)]
        limit: i64,
        /// Export one session as an HTML report.
        #[arg(long)]
        html: Option<i64>,
        /// Export one session's found items as CSV.
        #[arg(long)]
        csv: Option<i64>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

type R = Result<(), Box<dyn std::error::Error>>;

struct Ctx {
    json: bool,
    store: Option<Store>,
    control: Arc<Control>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let control = Arc::new(Control::new());
    {
        let c = control.clone();
        let _ = ctrlc::set_handler(move || {
            eprintln!("\nCancelling… (progress is kept where supported)");
            c.cancel();
        });
    }
    let store = if cli.no_history {
        None
    } else {
        let path = cli.db.clone().unwrap_or_else(default_db);
        match Store::open(&path) {
            Ok(s) => {
                let _ = s.mark_interrupted();
                Some(s)
            }
            Err(e) => {
                eprintln!("note: history disabled ({e})");
                None
            }
        }
    };
    let mut ctx = Ctx {
        json: cli.json,
        store,
        control,
    };
    let result = match cli.cmd {
        Cmd::System => cmd_system(&ctx),
        Cmd::Info { ref source } => cmd_info(&ctx, source),
        Cmd::LostPartitions { ref source } => cmd_lost(&ctx, source),
        Cmd::Scan {
            ref source,
            partition,
            deleted_only,
        } => cmd_scan(&ctx, source, partition, deleted_only),
        Cmd::Recover {
            ref source,
            ref out,
            partition,
            ref filter,
            include_live,
            include_overwritten,
        } => cmd_recover(
            &mut ctx,
            source,
            out,
            partition,
            filter.as_deref(),
            include_live,
            include_overwritten,
        ),
        Cmd::Carve {
            ref source,
            ref out,
            deep,
            ref types,
            partition,
            list_only,
            ref plugins,
        } => cmd_carve(
            &mut ctx,
            source,
            out.as_ref(),
            deep,
            types,
            partition,
            list_only,
            plugins.as_deref(),
        ),
        Cmd::Image {
            ref source,
            ref dest,
            block_kib,
        } => cmd_image(&ctx, source, dest, block_kib),
        Cmd::Verify { ref image } => cmd_verify(&ctx, image),
        Cmd::Hash { ref source } => cmd_hash(&ctx, source),
        Cmd::Signatures { ref plugins } => cmd_signatures(&ctx, plugins.as_deref()),
        Cmd::Plugins { ref dir } => cmd_plugins(&ctx, dir.as_deref()),
        Cmd::History {
            limit,
            html,
            csv,
            ref out,
        } => cmd_history(&ctx, limit, html, csv, out.as_deref()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

// ---------------------------------------------------------------- helpers

fn default_db() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("EnyellRecover").join("enyell-recover.db")
}

fn default_plugin_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("EnyellRecover").join("plugins")
}

fn banner(json: bool) {
    if !json {
        eprintln!(
            "{} v{} · Created by {} · Developed by {}\n",
            er_core::PRODUCT_NAME,
            er_core::VERSION,
            er_core::CREATOR,
            er_core::COMPANY
        );
    }
}

fn human(n: u64) -> String {
    const U: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.2} {}", U[i])
    }
}

/// Strips the `\\?\` verbatim prefix that canonicalize() adds on Windows.
fn pretty(p: &Path) -> String {
    let s = p.display().to_string();
    s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s)
}

fn print_json<T: Serialize>(v: &T) -> R {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn open(source: &str) -> Result<(SourceSpec, Box<dyn BlockSource>), Box<dyn std::error::Error>> {
    let spec = SourceSpec::parse(source);
    let src = er_device::open_source(&spec)?;
    Ok((spec, src))
}

fn kind_name(k: SourceKind) -> &'static str {
    match k {
        SourceKind::ImageFile => "image_file",
        SourceKind::PhysicalDevice => "physical_device",
        SourceKind::Memory => "memory",
        SourceKind::Slice => "slice",
    }
}

/// Refuses destinations on the drive being recovered; prepares the folder.
fn safe_destination(
    spec: &SourceSpec,
    src: &dyn BlockSource,
    out: &Path,
) -> Result<SafeOutputDir, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out)?;
    if let Some(disk) = spec.disk_number() {
        if er_device::disks_of_path(out).contains(&disk) {
            return Err(format!(
                "destination {} is on physical disk {disk}, the disk being recovered. Choose a folder on another drive: \
                 writing there could overwrite the files you want back.",
                out.display()
            )
            .into());
        }
    }
    if matches!(spec, SourceSpec::Disk(_) | SourceSpec::Volume(_))
        && er_device::disks_of_path(out).is_empty()
    {
        eprintln!("note: could not determine which disk the destination is on; make sure it is NOT the source drive.");
    }
    let dir = SafeOutputDir::prepare(out)?;
    if let SourceSpec::Image(p) = spec {
        let canon = std::fs::canonicalize(p)?;
        if dir.root().starts_with(&canon) {
            return Err("destination cannot be inside the source".into());
        }
        if same_volume(&canon, dir.root())? && src.kind() == SourceKind::ImageFile {
            eprintln!(
                "note: destination is on the same volume as the image file. This is safe for images,\n      \
                 but never recover onto the drive you are trying to recover from.\n"
            );
        }
    }
    Ok(dir)
}

/// Picks the partition (volume window) to work on.
fn pick_volume<'a>(
    src: &'a dyn BlockSource,
    partition: Option<u32>,
) -> Result<(SliceSource<'a>, u64), Box<dyn std::error::Error>> {
    let layout = analyze(src)?;
    let p = match partition {
        Some(idx) => layout
            .partitions
            .iter()
            .find(|p| p.index == idx)
            .ok_or_else(|| format!("partition #{idx} not found (see `info`)"))?,
        None => {
            let with_fs: Vec<_> = layout
                .partitions
                .iter()
                .filter(|p| p.filesystem.is_some())
                .collect();
            match with_fs.as_slice() {
                [one] => *one,
                [] => return Err(
                    "no partition with a recognised file system; try `lost-partitions` or `carve`"
                        .into(),
                ),
                many => {
                    let list: Vec<String> = many
                        .iter()
                        .map(|p| {
                            format!(
                                "#{} {}",
                                p.index,
                                p.filesystem.as_ref().map(|f| f.kind.name()).unwrap_or("?")
                            )
                        })
                        .collect();
                    return Err(format!(
                        "several partitions found ({}); choose one with --partition",
                        list.join(", ")
                    )
                    .into());
                }
            }
        }
    };
    Ok((SliceSource::new(src, p.offset, p.length), p.offset))
}

fn progress_line(json: bool, label: &str, done: u64, total: u64) {
    if !json {
        eprint!(
            "\r{label} {:5.1}%   ",
            done as f64 * 100.0 / total.max(1) as f64
        );
        let _ = std::io::stderr().flush();
    }
}

// ---------------------------------------------------------------- commands

fn cmd_system(ctx: &Ctx) -> R {
    banner(ctx.json);
    let caps = er_device::capabilities();
    let devices = er_device::list_devices();
    let volumes = er_device::list_volumes();
    if ctx.json {
        return print_json(
            &serde_json::json!({ "capabilities": caps, "devices": devices, "volumes": volumes }),
        );
    }
    println!(
        "System      {} (build {}) {} · {:?}",
        caps.os,
        caps.build.map(|b| b.to_string()).unwrap_or("?".into()),
        caps.arch,
        caps.support
    );
    println!(
        "Elevated    {}",
        if caps.elevated {
            "yes"
        } else {
            "no (physical drives and volumes need an administrator prompt)"
        }
    );
    for n in &caps.notes {
        println!("            {n}");
    }
    println!("\nPhysical drives");
    for d in &devices {
        println!(
            "  disk:{:<3} {:>11}  {:<8} {}{}{}",
            d.index,
            human(d.size),
            d.bus,
            d.model.as_deref().unwrap_or("?"),
            if d.removable { "  [removable]" } else { "" },
            match d.ssd {
                Some(true) => "  [SSD]",
                Some(false) => "  [HDD]",
                None => "",
            }
        );
        for w in d.warnings() {
            println!("           ! {w}");
        }
    }
    println!("\nVolumes");
    for v in &volumes {
        println!(
            "  {:<4} {:<8} {:<10} {:>11}  {}{}",
            v.letter,
            v.filesystem.as_deref().unwrap_or("?"),
            v.drive_type,
            v.total_bytes.map(human).unwrap_or_default(),
            v.label.as_deref().unwrap_or(""),
            v.disk_number
                .map(|n| format!("  (disk:{n})"))
                .unwrap_or_default()
        );
    }
    Ok(())
}

fn cmd_info(ctx: &Ctx, source: &str) -> R {
    banner(ctx.json);
    let (_, img) = open(source)?;
    let layout = analyze(img.as_ref())?;
    if ctx.json {
        return print_json(&layout);
    }
    println!("Source      {}", img.label());
    println!("Size        {} ({} bytes)", human(img.len()), img.len());
    println!(
        "Scheme      {:?}  (sector size {})",
        layout.scheme, layout.sector_size
    );
    if let Some(g) = &layout.disk_guid {
        println!("Disk GUID   {g}");
    }
    println!();
    for p in &layout.partitions {
        let fs = p
            .filesystem
            .as_ref()
            .map(|f| {
                format!(
                    "{} · cluster {} · {}",
                    f.kind.name(),
                    f.cluster_size,
                    human(f.total_bytes)
                )
            })
            .unwrap_or_else(|| "no recognised file system".into());
        println!(
            "#{:<3} offset {:>14}  size {:>11}  {:<28} {}{}",
            p.index,
            p.offset,
            human(p.length),
            p.type_name,
            fs,
            p.name
                .as_ref()
                .map(|n| format!("  \"{n}\""))
                .unwrap_or_default()
        );
        if let Some(f) = &p.filesystem {
            for n in &f.notes {
                println!("     ! {n}");
            }
        }
    }
    for w in &layout.warnings {
        println!("warning: {w}");
    }
    Ok(())
}

fn cmd_lost(ctx: &Ctx, source: &str) -> R {
    banner(ctx.json);
    let (_, img) = open(source)?;
    let layout = analyze(img.as_ref())?;
    let rep = lost::scan(img.as_ref(), &layout.partitions, &ctx.control, |d, t| {
        progress_line(ctx.json, "Scanning sectors…", d, t)
    })?;
    if ctx.json {
        return print_json(&rep);
    }
    eprintln!();
    if rep.candidates.is_empty() {
        println!("No partition boot sectors found.");
    }
    for c in &rep.candidates {
        println!(
            "{:<9} at byte {:>14}  {:>11}  confidence: {:?}{}",
            c.filesystem.kind.name(),
            c.offset,
            human(c.filesystem.total_bytes),
            c.confidence,
            if c.matches_known {
                "  (already in partition table)"
            } else {
                "  (LOST)"
            }
        );
        for e in &c.evidence {
            println!("          · {e}");
        }
    }
    for (o, l) in &rep.unreadable_ranges {
        println!("unreadable: {l} bytes at {o}");
    }
    if rep.cancelled {
        println!("(cancelled)");
    }
    Ok(())
}

fn cmd_scan(ctx: &Ctx, source: &str, partition: Option<u32>, deleted_only: bool) -> R {
    banner(ctx.json);
    let (_, src) = open(source)?;
    let (vol, _) = pick_volume(src.as_ref(), partition)?;
    let scan = er_fs::scan_volume(&vol, &ctx.control, |d, t| {
        progress_line(ctx.json, "Reading file-system metadata…", d, t)
    })?;
    if !ctx.json {
        eprintln!();
    }
    let entries: Vec<_> = scan
        .entries
        .iter()
        .filter(|e| !deleted_only || e.deleted)
        .collect();
    if ctx.json {
        return print_json(&serde_json::json!({
            "filesystem": scan.filesystem, "cluster_size": scan.cluster_size,
            "warnings": scan.warnings, "cancelled": scan.cancelled, "entries": entries
        }));
    }
    println!(
        "{} · cluster {} bytes · {} entries",
        scan.filesystem,
        scan.cluster_size,
        scan.entries.len()
    );
    for e in &entries {
        if e.is_dir && !e.deleted {
            continue;
        }
        println!(
            "{} {:<11?} {:>11}  {}{}",
            if e.deleted { "DEL" } else { "   " },
            e.chance,
            if e.is_dir {
                "<dir>".to_string()
            } else {
                human(e.size)
            },
            e.original_path.as_deref().unwrap_or(&e.path),
            if e.notes.is_empty() {
                String::new()
            } else {
                format!("  — {}", e.notes.join("; "))
            }
        );
    }
    let del = scan
        .entries
        .iter()
        .filter(|e| e.deleted && !e.is_dir)
        .count();
    println!("\n{del} deleted files listed. Chance: excellent/good = data clusters still free; partial = some reused; overwritten = all reused.");
    for w in &scan.warnings {
        println!("warning: {w}");
    }
    Ok(())
}

fn cmd_recover(
    ctx: &mut Ctx,
    source: &str,
    out: &Path,
    partition: Option<u32>,
    filter: Option<&str>,
    include_live: bool,
    include_overwritten: bool,
) -> R {
    banner(ctx.json);
    let (spec, src) = open(source)?;
    let dir = safe_destination(&spec, src.as_ref(), out)?;
    let (vol, _) = pick_volume(src.as_ref(), partition)?;
    let session = ctx.store.as_ref().and_then(|s| {
        s.create_session(&src.label(), kind_name(src.kind()), "filesystem", "{}")
            .ok()
    });
    let scan = er_fs::scan_volume(&vol, &ctx.control, |d, t| {
        progress_line(ctx.json, "Reading file-system metadata…", d, t)
    })?;
    if !ctx.json {
        eprintln!();
    }
    let needle = filter.map(|f| f.to_lowercase());
    let selected: Vec<_> = scan
        .entries
        .iter()
        .filter(|e| !e.is_dir && (e.deleted || include_live))
        .filter(|e| include_overwritten || e.chance != er_fs::Chance::Overwritten)
        .filter(|e| match &needle {
            Some(n) => e
                .original_path
                .as_deref()
                .unwrap_or(&e.path)
                .to_lowercase()
                .contains(n),
            None => true,
        })
        .collect();
    let mut item_ids = vec![None; selected.len()];
    if let (Some(store), Some(sid)) = (ctx.store.as_mut(), session) {
        let items: Vec<FoundItem> = selected
            .iter()
            .map(|e| FoundItem {
                id: 0,
                session_id: sid,
                engine: scan.filesystem.to_lowercase(),
                path: e.original_path.clone().unwrap_or_else(|| e.path.clone()),
                name: e.name.clone(),
                extension: e
                    .name
                    .rsplit_once('.')
                    .map(|x| x.1.to_lowercase())
                    .unwrap_or_default(),
                category: "file".into(),
                size: e.size as i64,
                deleted: e.deleted,
                quality: serde_json::to_value(e.chance)
                    .ok()
                    .and_then(|v| v.as_str().map(String::from))
                    .unwrap_or_default(),
                modified: e.modified,
                payload: "{}".into(),
            })
            .collect();
        if let Ok(ids) = store.add_items(sid, &items) {
            item_ids = ids.into_iter().map(Some).collect();
        }
    }
    let mut recovered = vec![];
    let mut errors = vec![];
    for (i, e) in selected.iter().enumerate() {
        if ctx.control.is_cancelled() {
            break;
        }
        match er_fs::recover_entry(&vol, e, &dir, &ctx.control) {
            Ok(r) => {
                if let (Some(store), Some(sid)) = (ctx.store.as_ref(), session) {
                    let _ = store.add_recovered(
                        sid,
                        item_ids[i],
                        &pretty(&r.output),
                        &r.sha256,
                        r.bytes,
                    );
                }
                if !ctx.json {
                    println!(
                        "  + {:<11?} {:>11}  {}",
                        e.chance,
                        human(r.bytes),
                        pretty(&r.output)
                    );
                }
                recovered.push(r);
            }
            Err(err) => errors.push(format!("{}: {err}", e.path)),
        }
    }
    if let (Some(store), Some(sid)) = (ctx.store.as_ref(), session) {
        let _ = store.set_destination(sid, &pretty(dir.root()));
        let status = if ctx.control.is_cancelled() {
            "cancelled"
        } else {
            "completed"
        };
        let _ = store.set_status(sid, status, None);
        for e in &errors {
            let _ = store.log(Some(sid), "error", e);
        }
    }
    let report = serde_json::json!({
        "product": er_core::PRODUCT_NAME, "version": er_core::VERSION,
        "created_by": er_core::CREATOR, "developed_by": er_core::COMPANY,
        "generated_unix": now(), "source": src.label(), "filesystem": scan.filesystem,
        "recovered": recovered, "errors": errors, "warnings": scan.warnings,
        "notice": "SHA-256 is computed on the data written. 'chance' estimates whether the clusters were reused; \
                   a file can be complete but still have been modified before deletion."
    });
    let (path, mut f) = dir.create_file(None, "enyell-recover-report.json")?;
    f.write_all(serde_json::to_string_pretty(&report)?.as_bytes())?;
    if ctx.json {
        return print_json(&report);
    }
    println!(
        "\nRecovered {} of {} selected files to {}",
        recovered.len(),
        selected.len(),
        pretty(dir.root())
    );
    println!("Report: {}", pretty(&path));
    for e in &errors {
        println!("error: {e}");
    }
    Ok(())
}

fn registry_with_plugins(dir: Option<&Path>, json: bool) -> SignatureRegistry {
    let mut reg = SignatureRegistry::with_builtin();
    let dir = dir
        .map(Path::to_path_buf)
        .unwrap_or_else(default_plugin_dir);
    let ids: Vec<&str> = reg.iter().map(|s| s.id()).collect();
    let scan = er_carver::plugin::load_dir(&dir, &ids);
    for (p, e) in &scan.errors {
        if !json {
            eprintln!("plugin {}: {e}", p.display());
        }
    }
    for p in scan.plugins {
        for s in p.signatures {
            reg.register(s);
        }
    }
    reg
}

#[derive(Serialize)]
struct CarveReport<'a> {
    product: &'static str,
    version: &'static str,
    created_by: &'static str,
    developed_by: &'static str,
    generated_unix: u64,
    source: String,
    source_kind: SourceKind,
    scanned_range: (u64, u64),
    mode: &'static str,
    outcome: &'a er_carver::ScanOutcome,
    extracted: &'a [er_carver::ExtractedFile],
    extraction_errors: &'a [String],
    notice: &'static str,
}

#[allow(clippy::too_many_arguments)]
fn cmd_carve(
    ctx: &mut Ctx,
    source: &str,
    out: Option<&PathBuf>,
    deep: bool,
    types: &[String],
    partition: Option<u32>,
    list_only: bool,
    plugins: Option<&Path>,
) -> R {
    let json = ctx.json;
    banner(json);
    let (spec, img) = open(source)?;
    let out_dir = if list_only {
        None
    } else {
        let Some(out) = out else {
            return Err("--out <folder> is required (or use --list-only)".into());
        };
        Some(safe_destination(&spec, img.as_ref(), out)?)
    };

    let (scan_src, base): (SliceSource<'_>, u64) = match partition {
        None => (SliceSource::new(img.as_ref(), 0, img.len()), 0),
        Some(idx) => {
            let layout = analyze(img.as_ref())?;
            let p = layout
                .partitions
                .iter()
                .find(|p| p.index == idx)
                .ok_or_else(|| format!("partition #{idx} not found (see `info`)"))?;
            (SliceSource::new(img.as_ref(), p.offset, p.length), p.offset)
        }
    };

    let mut reg = registry_with_plugins(plugins, json);
    if !types.is_empty() {
        reg.retain_ids(types);
        if reg.is_empty() {
            return Err("none of the requested --types is supported (see `signatures`)".into());
        }
    }
    let opts = if deep {
        CarveOptions::byte_level()
    } else {
        CarveOptions::sector_aligned()
    };
    let carver = Carver::new(reg, opts);
    let mode = if deep {
        "deep (byte-level)"
    } else {
        "sector-aligned"
    };
    let session = ctx.store.as_ref().and_then(|s| {
        s.create_session(&img.label(), kind_name(img.kind()), mode, "{}")
            .ok()
    });

    let store = ctx.store.as_ref();
    let mut last_save = std::time::Instant::now();
    let outcome = carver.scan(
        &scan_src,
        &ctx.control,
        |p| {
            if let (Some(st), Some(sid)) = (store, session) {
                if last_save.elapsed().as_secs() >= 2 {
                    let _ = st.update_progress(
                        sid,
                        p.fraction(),
                        p.position,
                        p.position - p.start,
                        p.found as i64,
                    );
                    last_save = std::time::Instant::now();
                }
            }
            if !json {
                eprint!(
                    "\r[{:5.1}%] {} / {} · {}/s · {} found      ",
                    p.fraction() * 100.0,
                    human(p.position - p.start),
                    human(p.end - p.start),
                    human(p.bytes_per_second as u64),
                    p.found
                );
                let _ = std::io::stderr().flush();
            }
        },
        |f| {
            if !json {
                eprintln!(
                    "\r  + {:<5} {:>11}  at {:>14}  {:?}{}",
                    f.extension,
                    human(f.length),
                    base + f.offset,
                    f.integrity,
                    f.note
                        .as_ref()
                        .map(|n| format!(" — {n}"))
                        .unwrap_or_default()
                );
            }
        },
    )?;
    if !json {
        eprintln!();
    }

    let mut item_ids = vec![None; outcome.files.len()];
    if let (Some(store), Some(sid)) = (ctx.store.as_mut(), session) {
        let items: Vec<FoundItem> = outcome
            .files
            .iter()
            .map(|f| FoundItem {
                id: 0,
                session_id: sid,
                engine: "carver".into(),
                path: format!("{}/{}", f.category.folder(), f.suggested_name()),
                name: f.suggested_name(),
                extension: f.extension.clone(),
                category: f.category.folder().into(),
                size: f.length as i64,
                deleted: true,
                quality: serde_json::to_value(f.integrity)
                    .ok()
                    .and_then(|v| v.as_str().map(String::from))
                    .unwrap_or_default(),
                modified: None,
                payload: serde_json::to_string(f).unwrap_or_default(),
            })
            .collect();
        if let Ok(ids) = store.add_items(sid, &items) {
            item_ids = ids.into_iter().map(Some).collect();
        }
        let _ = store.update_progress(
            sid,
            if outcome.cancelled { 0.0 } else { 1.0 },
            base + outcome.bytes_scanned,
            outcome.bytes_scanned,
            outcome.files.len() as i64,
        );
    }

    let mut extracted = vec![];
    let mut errors = vec![];
    if let Some(dir) = &out_dir {
        for (i, f) in outcome.files.iter().enumerate() {
            match extract(&scan_src, f, dir) {
                Ok(e) => {
                    if let (Some(store), Some(sid)) = (ctx.store.as_ref(), session) {
                        let _ = store.add_recovered(
                            sid,
                            item_ids[i],
                            &pretty(&e.path),
                            &e.sha256,
                            e.bytes,
                        );
                    }
                    extracted.push(e)
                }
                Err(e) => errors.push(format!("file {} at {}: {e}", f.id, base + f.offset)),
            }
        }
        mark_duplicates(&mut extracted);
    }
    if let (Some(store), Some(sid)) = (ctx.store.as_ref(), session) {
        if let Some(dir) = &out_dir {
            let _ = store.set_destination(sid, &pretty(dir.root()));
        }
        let _ = store.set_status(
            sid,
            if outcome.cancelled {
                "cancelled"
            } else {
                "completed"
            },
            None,
        );
        for e in &errors {
            let _ = store.log(Some(sid), "error", e);
        }
    }

    let report = CarveReport {
        product: er_core::PRODUCT_NAME,
        version: er_core::VERSION,
        created_by: er_core::CREATOR,
        developed_by: er_core::COMPANY,
        generated_unix: now(),
        source: img.label(),
        source_kind: img.kind(),
        scanned_range: (base, base + scan_src.len()),
        mode,
        outcome: &outcome,
        extracted: &extracted,
        extraction_errors: &errors,
        notice: "Carved files have no original names. Offsets in `outcome.files` are relative to scanned_range.0. \
                 Integrity: verified = full structure/checksums checked; structural = length from headers; \
                 truncated = end missing; damaged = checksum or mandatory part failed.",
    };

    if let Some(dir) = &out_dir {
        let (path, mut f) = dir.create_file(None, "enyell-recover-report.json")?;
        f.write_all(serde_json::to_string_pretty(&report)?.as_bytes())?;
        if !json {
            println!("Report: {}", pretty(&path));
        }
    }
    if json {
        return print_json(&report);
    }

    let count = |i: Integrity| outcome.files.iter().filter(|f| f.integrity == i).count();
    println!(
        "Scanned {} in {:.1}s{}",
        human(outcome.bytes_scanned),
        outcome.elapsed_ms as f64 / 1000.0,
        if outcome.cancelled {
            " (cancelled)"
        } else {
            ""
        }
    );
    println!(
        "Found {} files: {} verified, {} structural, {} truncated, {} damaged",
        outcome.files.len(),
        count(Integrity::Verified),
        count(Integrity::Structural),
        count(Integrity::Truncated),
        count(Integrity::Damaged)
    );
    if let Some(dir) = &out_dir {
        let dups = extracted
            .iter()
            .filter(|e| e.duplicate_of.is_some())
            .count();
        println!(
            "Recovered {} files to {} ({} duplicates)",
            extracted.len(),
            pretty(dir.root()),
            dups
        );
    }
    for e in &errors {
        println!("error: {e}");
    }
    for (o, l) in &outcome.unreadable_ranges {
        println!("unreadable: {} at byte {}", human(*l), base + o);
    }
    Ok(())
}

fn cmd_image(ctx: &Ctx, source: &str, dest: &Path, block_kib: usize) -> R {
    banner(ctx.json);
    let (spec, src) = open(source)?;
    if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
        if let Some(disk) = spec.disk_number() {
            if er_device::disks_of_path(parent).contains(&disk) {
                return Err(format!(
                    "the image cannot be written to disk {disk}, the disk being imaged"
                )
                .into());
            }
        }
    }
    let opts = er_imaging::ImagingOptions {
        block_size: block_kib.clamp(4, 64 * 1024) * 1024,
        ..Default::default()
    };
    let session = ctx.store.as_ref().and_then(|s| {
        s.create_session(&src.label(), kind_name(src.kind()), "imaging", "{}")
            .ok()
    });
    let rep = er_imaging::create_image(src.as_ref(), dest, &opts, &ctx.control, |p| {
        if !ctx.json {
            eprint!(
                "\r[{:5.1}%] {} / {} · {}/s · bad {}      ",
                p.done as f64 * 100.0 / p.total.max(1) as f64,
                human(p.done),
                human(p.total),
                human(p.bytes_per_second as u64),
                human(p.bad_bytes)
            );
        }
    })?;
    if let (Some(st), Some(sid)) = (ctx.store.as_ref(), session) {
        let _ = st.set_destination(sid, &pretty(&rep.image));
        if let Some(h) = &rep.sha256 {
            let _ = st.add_recovered(sid, None, &pretty(&rep.image), h, rep.bytes);
        }
        let _ = st.set_status(
            sid,
            if rep.completed {
                "completed"
            } else {
                "interrupted"
            },
            None,
        );
    }
    if ctx.json {
        return print_json(&rep);
    }
    eprintln!();
    println!("Image   {}", pretty(&rep.image));
    println!("Map     {}", pretty(&rep.map));
    if rep.resumed_from > 0 {
        println!("Resumed from byte {}", rep.resumed_from);
    }
    println!(
        "Bad     {} in {} ranges (filled with zeros, listed in the map)",
        human(rep.bad_bytes),
        rep.bad_ranges.len()
    );
    match (&rep.sha256, rep.completed) {
        (Some(h), true) => println!("SHA-256 {h}"),
        _ => println!(
            "Not finished{} — run the same command again to resume.",
            if rep.cancelled { " (cancelled)" } else { "" }
        ),
    }
    Ok(())
}

fn cmd_verify(ctx: &Ctx, image: &Path) -> R {
    banner(ctx.json);
    let total = std::fs::metadata(image)?.len();
    let (ok, digest) = er_imaging::verify_image(image, &ctx.control, |d| {
        progress_line(ctx.json, "Verifying…", d, total)
    })?;
    if ctx.json {
        return print_json(
            &serde_json::json!({ "image": image, "sha256": digest, "matches_map": ok }),
        );
    }
    eprintln!();
    println!("{digest}  {}", image.display());
    if ok {
        println!("OK: matches the SHA-256 recorded when the image was created.");
        Ok(())
    } else {
        Err(
            "the image does NOT match the SHA-256 recorded in its map (modified or corrupted)"
                .into(),
        )
    }
}

fn cmd_hash(ctx: &Ctx, source: &str) -> R {
    banner(ctx.json);
    let (_, img) = open(source)?;
    let total = img.len();
    let digest =
        er_core::hash::sha256_range_controlled(img.as_ref(), 0, total, &ctx.control, |d| {
            progress_line(ctx.json, "Hashing…", d, total)
        })?;
    if ctx.json {
        return print_json(
            &serde_json::json!({ "source": img.label(), "bytes": total, "sha256": digest }),
        );
    }
    eprintln!();
    println!("{digest}  {}", img.label());
    Ok(())
}

fn cmd_signatures(ctx: &Ctx, plugins: Option<&Path>) -> R {
    let reg = registry_with_plugins(plugins, ctx.json);
    if ctx.json {
        let v: Vec<_> = reg
            .iter()
            .map(|s| serde_json::json!({"id": s.id(), "name": s.name(), "extension": s.extension(), "category": s.category()}))
            .collect();
        return print_json(&v);
    }
    banner(false);
    for s in reg.iter() {
        println!(
            "{:<10} {:<7} {:<10?} {}",
            s.id(),
            s.extension(),
            s.category(),
            s.name()
        );
    }
    Ok(())
}

fn cmd_plugins(ctx: &Ctx, dir: Option<&Path>) -> R {
    let dir = dir
        .map(Path::to_path_buf)
        .unwrap_or_else(default_plugin_dir);
    let reg = SignatureRegistry::with_builtin();
    let ids: Vec<&str> = reg.iter().map(|s| s.id()).collect();
    let scan = er_carver::plugin::load_dir(&dir, &ids);
    let infos: Vec<_> = scan
        .plugins
        .iter()
        .map(|p| {
            let enabled = ctx
                .store
                .as_ref()
                .and_then(|s| s.plugin_enabled(&p.manifest.id).ok().flatten())
                .unwrap_or(true);
            (p.info(), enabled)
        })
        .collect();
    if ctx.json {
        let errors: Vec<_> = scan
            .errors
            .iter()
            .map(|(p, e)| serde_json::json!({"file": p, "error": e}))
            .collect();
        let plugins: Vec<_> = infos
            .iter()
            .map(|(i, en)| serde_json::json!({"plugin": i, "enabled": en}))
            .collect();
        return print_json(
            &serde_json::json!({ "directory": dir, "plugins": plugins, "errors": errors }),
        );
    }
    banner(false);
    println!("Plugin folder: {}", dir.display());
    println!("Plugins are data-only JSON manifests (no code is executed).\n");
    if infos.is_empty() && scan.errors.is_empty() {
        println!("No plugins installed.");
    }
    for (i, en) in &infos {
        println!(
            "{} {} v{} — {} [{}]",
            if *en { "●" } else { "○" },
            i.id,
            i.version,
            i.name,
            i.signature_ids.join(", ")
        );
        println!("    sha256 {}", i.sha256);
    }
    for (p, e) in &scan.errors {
        println!("✗ {}: {e}", p.display());
    }
    Ok(())
}

fn cmd_history(
    ctx: &Ctx,
    limit: i64,
    html: Option<i64>,
    csv: Option<i64>,
    out: Option<&Path>,
) -> R {
    let Some(store) = ctx.store.as_ref() else {
        return Err("history is disabled".into());
    };
    if let Some(id) = html.or(csv) {
        let s = store
            .session(id)?
            .ok_or_else(|| format!("session #{id} not found"))?;
        let items = store.items(id, None, 1_000_000, 0)?;
        let (text, ext) = if html.is_some() {
            let rec = store.recovered(Some(id), 1_000_000)?;
            let logs = store.logs(Some(id), 10_000)?;
            (
                er_store::export::session_html(&s, &items, &rec, &logs),
                "html",
            )
        } else {
            (er_store::export::items_csv(&items), "csv")
        };
        let path = out
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(format!("enyell-recover-session-{id}.{ext}")));
        std::fs::write(&path, text)?;
        println!("Written {}", path.display());
        return Ok(());
    }
    let sessions = store.sessions(limit)?;
    let stats = store.stats()?;
    if ctx.json {
        return print_json(&serde_json::json!({ "stats": stats, "sessions": sessions }));
    }
    banner(false);
    println!(
        "{} sessions ({} completed) · {} items found · {} files recovered ({})\n",
        stats.sessions,
        stats.completed_sessions,
        stats.files_found,
        stats.files_recovered,
        human(stats.bytes_recovered as u64)
    );
    for s in sessions {
        println!(
            "#{:<4} {:<11} {:<16} found {:>6}  recovered {:>6}  {}",
            s.id, s.status, s.mode, s.files_found, s.files_recovered, s.source
        );
    }
    Ok(())
}
