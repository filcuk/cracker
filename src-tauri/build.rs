fn main() {
    // The window and tray icon is embedded at compile time; rebuild when the
    // generated icons change (tauri-build doesn't watch them).
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
