fn main() {
    // Listing the commands makes each one need a permission in capabilities/.
    let commands =
        tauri_build::AppManifest::new().commands(&["scan", "get_settings", "save_settings"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(commands))
        .expect("the Tauri build script failed");
}
