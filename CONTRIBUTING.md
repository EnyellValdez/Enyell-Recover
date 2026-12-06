# Contributing to ENYELL RECOVER

Thank you for helping! ENYELL RECOVER is created by Enyell Valdez and developed by ENYELL STUDIOS.

## Ground rules

1. **No simulated features.** Code that appears in the UI or CLI must do real work and be tested.
2. **Never write to the source.** Use `BlockSource` for input and `SafeOutputDir` for output.
3. **Parse, don't guess.** A file signature must validate the format's structure, not just its header.
4. **Tests first-class.** Every parser needs a synthetic-image test and, ideally, a real-file check. Add a false-positive check where relevant.

## Workflow

```powershell
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Adding a file signature

1. Create `crates/er-carver/src/formats/<format>.rs` using `define_signature!`.
2. Implement `measure(src, offset, max)` that walks the real structure and returns `Measured` with an honest `Integrity`.
3. Register it in `formats::builtin()`.
4. Add cases to `crates/er-carver/tests/carve_lab.rs` (exact length, type, false positives).

## Commits & PRs

Small, focused PRs with a clear description of what was tested. By contributing you agree your work is licensed under Apache-2.0.
