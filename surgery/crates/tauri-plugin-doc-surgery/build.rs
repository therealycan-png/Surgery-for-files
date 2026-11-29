// Generates the permission set for every command, so the app's capability
// file can allow them by name ("doc-surgery:default").
const COMMANDS: &[&str] = &[
    "engine_info",
    "pdf_page_count",
    "pdf_merge",
    "pdf_select",
    "pdf_reorder",
    "pdf_delete",
    "pdf_split",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
