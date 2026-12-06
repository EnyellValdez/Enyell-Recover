// Builds the data used by the screenshot review (tests/e2e/screens.spec.ts) from the REAL
// engine: this PC's drives (`enyell-recover system`) and the deleted files the NTFS engine
// finds in the lab image (`lab/images/ntfs.vhd`). Nothing is invented.
//
// The result (engine.json) describes this machine, so it is git-ignored and serial numbers
// are removed. Run: node tests/e2e/fixtures/make.mjs   (after `cargo build -p er-cli` and
// `lab/create-lab.ps1`).

import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../../../../..");
const cli = join(root, "target/debug/enyell-recover.exe");
const run = (...args) => JSON.parse(execFileSync(cli, ["--json", "--no-history", ...args], { encoding: "utf8" }));

const system = run("system");
for (const d of system.devices) d.serial = null;

const image = join(root, "lab/images/ntfs.vhd");
const analysis = run("info", image);
const scan = run("scan", image);
const signatures = run("signatures");
const pl = run("plugins", "--dir", join(root, "plugins/examples"));
const plugins = { directory: "%LOCALAPPDATA%\\EnyellRecover\\plugins", errors: pl.errors, plugins: pl.plugins.map((p) => ({ info: p.plugin, enabled: p.enabled })) };

const category = (name) => {
  const ext = (name.split(".").pop() ?? "").toLowerCase();
  if (["jpg", "jpeg", "png", "gif", "bmp", "tif", "tiff", "webp"].includes(ext)) return "images";
  if (["pdf", "doc", "docx", "txt", "md", "rtf"].includes(ext)) return "documents";
  if (["mp3", "wav", "flac"].includes(ext)) return "audio";
  if (["mp4", "mov", "mkv"].includes(ext)) return "videos";
  if (["zip", "rar", "7z"].includes(ext)) return "archives";
  if (["exe", "dll", "sys"].includes(ext)) return "executables";
  return "other";
};

const session = 7;
const items = scan.entries
  .filter((e) => !e.is_dir && (e.original_path || !e.path.startsWith("/$")) && !e.path.includes("System Volume Information"))
  .map((e, i) => ({ e, i, name: e.original_path ? e.original_path.split(/[\\/]/).pop() : e.name }))
  .map(({ e, i, name }) => ({
    id: i + 1,
    session_id: session,
    engine: "ntfs",
    path: e.original_path ?? e.path,
    name,
    extension: name.includes(".") ? name.split(".").pop().toLowerCase() : "",
    category: category(name),
    size: e.size,
    deleted: e.deleted,
    quality: e.chance,
    modified: e.modified,
    payload: JSON.stringify({ notes: e.notes, created: e.created, deleted_at: e.deleted_at, hidden: e.hidden, system: e.system }),
  }));

const now = Math.floor(Date.now() / 1000);
const found = items.filter((i) => i.deleted).length;
const sessions = [
  { id: session, created_unix: now - 3600, updated_unix: now - 3500, source: "lab/images/ntfs.vhd", source_kind: "image", mode: "quick", status: "completed", progress: 1, resume_offset: 0, files_found: found, files_recovered: 0, bytes_scanned: analysis.source_size, destination: null, options_json: "{}", error: null },
];

writeFileSync(
  join(here, "engine.json"),
  JSON.stringify({ system, signatures, plugins, analysis: { label: "ntfs.vhd", kind: "image", size: analysis.source_size, layout: analysis }, sessions, items }, null, 1),
);
console.log(`engine.json: ${system.devices.length} drives, ${items.length} items (${found} deleted)`);
