fn main() {
    // Release builds (the installed app) always start as administrator; development builds
    // keep the default manifest so `tauri dev` runs from a normal terminal.
    let mut windows = tauri_build::WindowsAttributes::new();
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        windows = windows.app_manifest(include_str!("app.manifest"));
    }
    println!("cargo:rerun-if-changed=app.manifest");
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("failed to run the Tauri build script");
}
