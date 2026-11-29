// Generates a permission per command, so the app's capability file can allow
// them by name ("doc-surgery:default"), and wires in the Android (Kotlin) part.
const COMMANDS: &[&str] = &[
    "engine_info",
    "list_documents",
    "open_documents",
    "render_page",
    "apply_edit",
    "split_document",
    "undo",
    "redo",
    "close_document",
    "suggested_name",
    "export_document",
    "export_text",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).android_path("android").build();
}
