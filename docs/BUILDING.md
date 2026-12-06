# Building ENYELL RECOVER

## Windows 10 / 11

1. Rust (stable, MSVC): `winget install Rustlang.Rustup`
2. Visual Studio 2022 Build Tools with the **Desktop development with C++** workload:
   `winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"`
3. Desktop app: Node.js LTS (`winget install OpenJS.NodeJS.LTS`). WebView2 ships with Windows 10/11.

### Engine and CLI

```powershell
cargo build --release -p er-cli
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
.\target\release\enyell-recover.exe --help
```

The binary is `target\release\enyell-recover.exe`.

### Desktop app

```powershell
cd apps\desktop
npm install
npm run tauri dev      # development window with hot reload
npm test               # unit tests (Vitest)
npm run test:e2e       # browser smoke test (Playwright, uses the installed Microsoft Edge)
npm run tauri build    # release build and installers (NSIS / MSI) in target\release\bundle
```

`npm run build` type-checks and builds the UI alone; opened in a normal browser it runs without the engine and says so.


### Releases and in-app updates

Installed copies check `https://github.com/EnyellValdez/Enyell-Recover/releases/latest/download/latest.json` when they start (users can turn this off in Settings) and offer the new version in a bar at the top of the window. The installer is accepted only if its signature matches the public key built into the app (`plugins.updater.pubkey` in `tauri.conf.json`), so only releases signed with the project key can update the app.

One-time setup, done by the repository owner:

```powershell
gh secret set TAURI_SIGNING_PRIVATE_KEY --repo EnyellValdez/Enyell-Recover < "$env:USERPROFILE\.tauri\enyell-recover.key"
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --repo EnyellValdez/Enyell-Recover < "$env:USERPROFILE\.tauri\enyell-recover.password.txt"
```

Keep a backup of `%USERPROFILE%\.tauri\enyell-recover.key` and its password outside this PC. If the key is lost, installed copies can no longer be updated and users have to reinstall by hand. Never commit it.

Publishing a version:

```powershell
node scripts\set-version.mjs 1.0.0      # Cargo.toml, package.json, tauri.conf.json
# add the entry to CHANGELOG.md, commit
git tag v1.0.0
git push origin main v1.0.0
```

The `Release` workflow (`.github/workflows/release.yml`) refuses a tag that does not match the version in the files, runs the tests, builds and signs the NSIS and MSI installers and publishes the release with `latest.json`. From that moment, installed copies offer the update.

### Test lab

`lab\create-lab.ps1` (run in an elevated PowerShell) creates small VHD images formatted by Windows itself as NTFS, FAT32 and exFAT, writes known files, deletes some of them and records the expected result. `cargo test -p er-fs --test lab -- --nocapture` then checks the engines against them; without the images those tests are skipped.

### Logo and installer art

The logo lives in `assets/brand/enyell-recover-logo.png` (2048 × 2048, transparent). When it changes:

```powershell
cd apps\desktop
npx tauri icon ..\..\assets\brand\enyell-recover-logo.png -o src-tauri\icons   # app and installer icons
cd ..\..
powershell -ExecutionPolicy Bypass -File scripts\make-brand-assets.ps1        # in-app logo and installer images
```

Delete the `android` and `ios` folders `tauri icon` creates; the app only ships for Windows.
