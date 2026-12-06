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
powershell -ExecutionPolicy Bypass -File scripts\set-release-secrets.ps1
```

It signs in to GitHub with the GitHub CLI if needed and sets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` from `%USERPROFILE%\.tauri`, without printing them.

Keep a backup of `%USERPROFILE%\.tauri\enyell-recover.key` and its password outside this PC. If the key is lost, installed copies can no longer be updated and users have to reinstall by hand. Never commit it.

Publishing a version:

```powershell
node scripts\set-version.mjs 1.0.0      # Cargo.toml, package.json, tauri.conf.json
# add the entry to CHANGELOG.md, commit
git tag v1.0.0
git push origin main v1.0.0
```

The `Release` workflow (`.github/workflows/release.yml`) refuses a tag that does not match the version in the files, runs the tests, builds and signs the x64 NSIS and MSI installers and publishes the release with `latest.json`; a second job then adds the ARM64 installers to the same release. ARM64 is cross-compiled on the x64 runner, and the CI workflow builds it on every push so a break shows up before a release. From that moment, installed copies offer the update.

### Code signing (Authenticode)

The updater signature protects updates; it does not tell Windows who published the installer, so SmartScreen shows "Windows protected your PC" until the installer carries an Authenticode signature. Since 2023 code-signing keys must live in a hardware module or a cloud signing service, so a `.pfx` file in a repository secret is no longer an option. Choices for this project:

* **SignPath Foundation**: free for open-source projects. Apply at signpath.org; once accepted, their GitHub action signs the installers after the build step.
* **Azure Trusted Signing**: monthly fee and identity validation, open to individuals only in some countries. `bundle.windows.signCommand` in `tauri.conf.json` calls `trusted-signing-cli` during the build.
* **Certum Open Source Code Signing**: yearly fee and identity check; the key stays on a card or in their SimplySign cloud, so signing runs on the owner's PC and releases are uploaded by hand.

SmartScreen also builds reputation per certificate, so the warning fades as more people install signed releases.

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
