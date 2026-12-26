fn main() {
    let mut attributes = tauri_build::Attributes::new();
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        // Tauri puts the manifest into the app only. Tests need it too, or they don't start:
        // Windows gives a program without one an older version of its dialogs.
        let windows = tauri_build::WindowsAttributes::new_without_app_manifest();
        attributes = attributes.windows_attributes(windows);
        let manifest = std::env::current_dir()
            .unwrap()
            .join("windows/app.manifest");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    }
    tauri_build::try_build(attributes).expect("the app could not be built");
}
