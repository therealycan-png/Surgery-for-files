// Generates a permission per command, so the app's capability file can allow
// them by name ("doc-surgery:default"), and wires in the Android (Kotlin) part.
const COMMANDS: &[&str] = &[
    "engine_info",
    "list_documents",
    "open_documents",
    "render_page",
    "pdf_text_lines",
    "apply_edit",
    "split_document",
    "undo",
    "redo",
    "close_document",
    "suggested_name",
    "export_document",
    "export_text",
    "office_items",
    "office_slides",
    "office_placeholders",
    "office_image",
    "office_preview",
    "export_office_pdf",
    "office_to_pdf_document",
    "pdf_to_word",
    "preview_line_at",
    "helper_status",
    "helper_start",
    "open_termux",
    "take_incoming",
    "persist_access",
    "prepare_export",
    "compress_pictures",
    "save_prepared",
    "open_locked",
    "convert_to_pdf",
    "prepare_for_claude",
    "share_for_claude",
    "save_for_claude",
    "copy_for_claude",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).android_path("android").build();
}
