//! Surgery for Files, phase 1: offline document surgery on Android.
//!
//! This app carries only the document engine and its UI. ArtCraft's AI
//! features (cloud providers, video encoders, browser emulation) are left out
//! until phase 2, which makes the APK about a third of the size and keeps all
//! network code out of it. The full ArtCraft build is still checked in CI.

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_doc_surgery::init())
        .run(tauri::generate_context!())
        .expect("the app failed to start");
}
