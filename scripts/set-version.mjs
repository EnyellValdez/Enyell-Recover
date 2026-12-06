// Sets the version everywhere it is declared, so the app, the installer and the release tag
// agree. Usage: node scripts/set-version.mjs 1.0.0
//
// Files: Cargo.toml (workspace.package), apps/desktop/package.json,
// apps/desktop/src-tauri/tauri.conf.json.

import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const v = process.argv[2];
if (!v || !/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(v)) {
  console.error("usage: node scripts/set-version.mjs <major.minor.patch>");
  process.exit(1);
}

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

function edit(rel, fn) {
  const p = join(root, rel);
  const before = readFileSync(p, "utf8");
  const after = fn(before);
  if (after === before) throw new Error(`${rel}: version not found or already ${v}`);
  writeFileSync(p, after);
  console.log(`${rel} -> ${v}`);
}

edit("Cargo.toml", (s) => s.replace(/(\[workspace\.package\][^[]*?\nversion = ")[^"]+(")/, `$1${v}$2`));
edit("apps/desktop/package.json", (s) => s.replace(/("version": ")[^"]+(")/, `$1${v}$2`));
edit("apps/desktop/src-tauri/tauri.conf.json", (s) => s.replace(/("version": ")[^"]+(")/, `$1${v}$2`));
console.log(`Now: update CHANGELOG.md, commit, then  git tag v${v} && git push origin main v${v}`);
