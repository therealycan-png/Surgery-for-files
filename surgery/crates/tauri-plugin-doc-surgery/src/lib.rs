//! Tauri commands for Surgery for Files.
//!
//! The UI picks files with the system picker (Android: Storage Access
//! Framework `content://` documents, which also cover Drive, Downloads and
//! USB). This plugin copies each picked file into the app's private
//! workspace once, runs every edit there through `doc_core` (checked,
//! versioned, undoable, crash-safe), and writes results only to a NEW
//! document the user creates with the system "Save as" dialog. The user's
//! original file is read once and never written.
//!
//! Slow work runs on a blocking thread so the UI never freezes.

// Several commands bind a result before returning it so the workspace lock
// is released before the state it borrows from (edition-2021 drop order).
#![allow(clippy::let_and_return)]

mod claude;
mod helper;
mod office;
mod tools;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use doc_core::safe_save::edited_name;
use doc_core::ooxml::OfficeEdit;
use doc_core::workspace::{self, DocInfo, DocKind, Edit, EditOutcome, Workspace};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::ipc::Response;
use tauri::path::BaseDirectory;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};

/// Bundled OCR model, as listed in the app's `bundle.resources`.
const TESSDATA_RESOURCE: &str = "tessdata/eng.traineddata";
/// Widest preview the UI may ask for.
const MAX_PREVIEW_PX: u32 = 3000;

pub(crate) struct Shared<R: Runtime> {
    ws: Mutex<Workspace>,
    #[cfg(target_os = "android")]
    android: tauri::plugin::PluginHandle<R>,
    #[cfg(not(target_os = "android"))]
    _r: std::marker::PhantomData<R>,
}

/// Registers the plugin. The app must also register `tauri_plugin_fs` and
/// `tauri_plugin_dialog`.
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("doc-surgery")
        .invoke_handler(tauri::generate_handler![
            engine_info,
            list_documents,
            open_documents,
            render_page,
            pdf_text_lines,
            search_pdf,
            hidden_info,
            size_report,
            apply_edit,
            split_document,
            undo,
            redo,
            close_document,
            suggested_name,
            export_document,
            export_text,
            office::office_items,
            office::office_slides,
            office::office_placeholders,
            office::office_image,
            office::office_preview,
            office::export_office_pdf,
            office::office_to_pdf_document,
            office::pdf_to_word,
            office::make_handouts,
            office::preview_line_at,
            helper::helper_status,
            helper::helper_start,
            helper::open_termux,
            take_incoming,
            persist_access,
            tools::prepare_export,
            tools::compress_pictures,
            tools::save_prepared,
            tools::open_locked,
            tools::convert_to_pdf,
            claude::prepare_for_claude,
            claude::share_for_claude,
            claude::save_for_claude,
            claude::copy_for_claude,
        ])
        .setup(|app, _api| {
            let root = app.path().app_data_dir()?.join("workspace");
            let ws = Workspace::open(&root, None).map_err(|e| e.to_string())?;
            #[cfg(target_os = "android")]
            let android = _api.register_android_plugin("app.surgeryforfiles.docsurgery", "DocSurgeryPlugin")?;
            app.manage(Shared::<R> {
                ws: Mutex::new(ws),
                #[cfg(target_os = "android")]
                android,
                #[cfg(not(target_os = "android"))]
                _r: std::marker::PhantomData,
            });
            Ok(())
        })
        .build()
}

#[derive(Serialize)]
struct EngineInfo {
    engine: &'static str,
    features: &'static [&'static str],
    milestone: &'static str,
}

#[tauri::command]
fn engine_info() -> EngineInfo {
    EngineInfo {
        engine: "MuPDF",
        features: &["pdf-pages", "markup", "redaction", "ocr", "optimize", "text", "docx", "pptx", "helper", "compress", "stamp", "security", "export"],
        milestone: "M2",
    }
}

/// Documents still open from before (also after Android closed the app).
#[tauri::command]
fn list_documents<R: Runtime>(app: AppHandle<R>) -> Result<Vec<DocInfo>, String> {
    let state = app.state::<Shared<R>>();
    let docs = lock(&state)?.documents().map_err(msg);
    docs
}

/// Copies picked files into the workspace. `uris` are what the file picker
/// returned (`content://` on Android, paths on desktop).
#[tauri::command]
async fn open_documents<R: Runtime>(app: AppHandle<R>, uris: Vec<String>) -> Result<Vec<DocInfo>, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let mut opened = Vec::new();
        for uri in uris {
            let name = display_name(&app, &state, &uri);
            let file = open_read(&app, &uri)?;
            let info = lock(&state)?.import(&name, file).map_err(msg)?;
            opened.push(info);
        }
        Ok(opened)
    })
    .await
}

/// Files handed to the app by Share, Open with or drag-and-drop, waiting
/// to be opened. The UI calls this at start and whenever it is told new
/// files arrived.
#[tauri::command]
fn take_incoming<R: Runtime>(_app: AppHandle<R>) -> Result<Vec<String>, String> {
    #[cfg(target_os = "android")]
    {
        #[derive(Deserialize)]
        struct Incoming {
            uris: Vec<String>,
        }
        let state = _app.state::<Shared<R>>();
        let r: Incoming = state.android.run_mobile_plugin("takeIncoming", ()).map_err(|e| e.to_string())?;
        Ok(r.uris)
    }
    #[cfg(not(target_os = "android"))]
    Ok(Vec::new())
}

/// Asks Android to keep read access to a picked file for Recent files.
/// Returns whether it was granted (not every source allows it).
#[tauri::command]
fn persist_access<R: Runtime>(_app: AppHandle<R>, uri: String) -> Result<bool, String> {
    #[cfg(target_os = "android")]
    {
        #[derive(Serialize)]
        struct Args<'a> {
            uri: &'a str,
        }
        #[derive(Deserialize)]
        struct Kept {
            kept: bool,
        }
        let state = _app.state::<Shared<R>>();
        let r: Kept = state.android.run_mobile_plugin("persistAccess", Args { uri: &uri }).map_err(|e| e.to_string())?;
        Ok(r.kept)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = uri;
        Ok(true)
    }
}

/// Every line of text on a PDF page, with its box, font, size and colour,
/// for editing it like a text box.
#[tauri::command]
async fn pdf_text_lines<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    page: usize,
) -> Result<Vec<doc_core::pdf::text_edit::TextLine>, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let path = {
            let ws = lock(&state)?;
            if ws.kind(&id).map_err(msg)? != DocKind::Pdf {
                return Err("text boxes are for PDF pages".into());
            }
            ws.current_path(&id).map_err(msg)?
        };
        doc_core::pdf::text_edit::text_lines(&path, page).map_err(msg)
    })
    .await
}

/// Every place a word or phrase appears in a PDF, page by page.
#[tauri::command]
async fn search_pdf<R: Runtime>(app: AppHandle<R>, id: String, needle: String) -> Result<Vec<doc_core::pdf::Hit>, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let path = {
            let ws = lock(&state)?;
            if ws.kind(&id).map_err(msg)? != DocKind::Pdf {
                return Err("search is for PDFs; Word and PowerPoint have Find and replace".into());
            }
            ws.current_path(&id).map_err(msg)?
        };
        doc_core::pdf::search(&path, &needle).map_err(msg)
    })
    .await
}

/// Details a file carries that nobody sees on the page (author, company,
/// attached files, scripts).
#[tauri::command]
async fn hidden_info<R: Runtime>(app: AppHandle<R>, id: String) -> Result<Vec<doc_core::hidden::Detail>, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let path = lock(&state)?.current_path(&id).map_err(msg)?;
        doc_core::hidden::find(&path).map_err(msg)
    })
    .await
}

/// Where a file's size is: totals by kind and the biggest items.
#[tauri::command]
async fn size_report<R: Runtime>(app: AppHandle<R>, id: String) -> Result<doc_core::compress::SizeReport, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let path = lock(&state)?.current_path(&id).map_err(msg)?;
        doc_core::compress::size_report(&path).map_err(msg)
    })
    .await
}

/// A page preview as PNG bytes (sent raw, not as JSON, to keep it fast).
#[tauri::command]
async fn render_page<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    page: usize,
    width: u32,
) -> Result<Response, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let path = {
            let ws = lock(&state)?;
            match ws.kind(&id).map_err(msg)? {
                DocKind::Pdf => ws.current_path(&id).map_err(msg)?,
                // Word and PowerPoint pages come from the helper's PDF preview.
                _ => {
                    let p = ws.preview_path(&id).map_err(msg)?;
                    if !p.is_file() {
                        return Err("start the helper to see the pages of this document".into());
                    }
                    p
                }
            }
        };
        let png = doc_core::pdf::render::page_png(&path, page, width.clamp(16, MAX_PREVIEW_PX)).map_err(msg)?;
        Ok(Response::new(png))
    })
    .await
}

/// Runs one edit and makes the checked result the current version.
#[tauri::command]
async fn apply_edit<R: Runtime>(app: AppHandle<R>, id: String, edit: Edit) -> Result<EditOutcome, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        // A picture picked with the file picker is copied in first.
        let edit = match edit {
            Edit::Office { edit: OfficeEdit::ReplaceImage { item, image } } => {
                let uri = image.to_string_lossy().into_owned();
                let name = display_name(&app, &state, &uri).to_ascii_lowercase();
                let ext = match name.rsplit_once('.').map(|(_, e)| e) {
                    Some("png") => "png",
                    Some("jpg" | "jpeg") => "jpg",
                    _ => return Err("pick a PNG or JPEG picture".into()),
                };
                let staging = lock(&state)?.staging_dir();
                std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
                let tmp = tempfile::Builder::new().suffix(&format!(".{ext}")).tempfile_in(&staging).map_err(|e| e.to_string())?;
                let mut src = open_read(&app, &uri)?;
                std::io::copy(&mut src, &mut tmp.as_file()).map_err(|e| e.to_string())?;
                let (_, kept) = tmp.keep().map_err(|e| e.to_string())?;
                Edit::Office { edit: OfficeEdit::ReplaceImage { item, image: kept } }
            }
            other => other,
        };
        let tessdata = match edit {
            Edit::Ocr => Some(ensure_tessdata(&app)?),
            _ => None,
        };
        let mut job = lock(&state)?.begin(&id, &edit).map_err(msg)?;
        if tessdata.is_some() {
            job.tessdata = tessdata;
        }
        let result = workspace::run(&job, &edit);
        let outcome = lock(&state)?.finish(job, result).map_err(msg);
        outcome
    })
    .await
}

/// Splits a document into new documents at half-open, 0-based ranges.
#[tauri::command]
async fn split_document<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    ranges: Vec<(usize, usize)>,
) -> Result<Vec<DocInfo>, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let (path, name, staging) = {
            let ws = lock(&state)?;
            (ws.current_path(&id).map_err(msg)?, ws.name(&id).map_err(msg)?, ws.staging_dir())
        };
        let ranges: Vec<_> = ranges.into_iter().map(|(a, b)| a..b).collect();
        let parts = doc_core::pdf::split(&path, &ranges, &staging).map_err(msg)?;
        let docs = lock(&state)?.add_results(&name, parts).map_err(msg);
        docs
    })
    .await
}

#[tauri::command]
fn undo<R: Runtime>(app: AppHandle<R>, id: String) -> Result<DocInfo, String> {
    let state = app.state::<Shared<R>>();
    let doc = lock(&state)?.undo(&id).map_err(msg);
    doc
}

#[tauri::command]
fn redo<R: Runtime>(app: AppHandle<R>, id: String) -> Result<DocInfo, String> {
    let state = app.state::<Shared<R>>();
    let doc = lock(&state)?.redo(&id).map_err(msg);
    doc
}

/// Removes the document from the app. The user's original is not affected.
#[tauri::command]
fn close_document<R: Runtime>(app: AppHandle<R>, id: String) -> Result<(), String> {
    let state = app.state::<Shared<R>>();
    let done = lock(&state)?.close(&id).map_err(msg);
    done
}

/// A name for the "Save as" dialog, e.g. "Report (edited 2026-11-29 14.05).pdf".
#[tauri::command]
fn suggested_name<R: Runtime>(app: AppHandle<R>, id: String, ext: String) -> Result<String, String> {
    let state = app.state::<Shared<R>>();
    let (name, kind) = {
        let ws = lock(&state)?;
        (ws.name(&id).map_err(msg)?, ws.kind(&id).map_err(msg)?)
    };
    let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
    // "doc" means the document's own kind (pdf, docx or pptx).
    let ext = match ext.as_str() {
        "txt" => "txt",
        "pdf" => "pdf",
        _ => kind.ext(),
    };
    Ok(edited_name(&format!("{stem}.{ext}"), &chrono::Local::now()))
}

/// Writes the current version into a NEW document the user just created
/// with the "Save as" dialog, then reads it back to prove it arrived whole.
#[tauri::command]
async fn export_document<R: Runtime>(app: AppHandle<R>, id: String, uri: String) -> Result<(), String> {
    blocking(move || {
        let path = lock(&app.state::<Shared<R>>())?.current_path(&id).map_err(msg)?;
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        write_and_check(&app, &uri, &bytes)
    })
    .await
}

/// Saves the document's text as a .txt file the user just created.
#[tauri::command]
async fn export_text<R: Runtime>(app: AppHandle<R>, id: String, uri: String) -> Result<(), String> {
    blocking(move || {
        let path = lock(&app.state::<Shared<R>>())?.current_path(&id).map_err(msg)?;
        let text = match doc_core::workspace::DocKind::detect(&path) {
            Some(DocKind::Pdf) => doc_core::pdf::extract_text(&path).map_err(msg)?,
            _ => doc_core::ooxml::plain_text(&path).map_err(msg)?,
        };
        write_and_check(&app, &uri, text.as_bytes())
    })
    .await
}

// ---- helpers ----

pub(crate) fn write_and_check<R: Runtime>(app: &AppHandle<R>, uri: &str, bytes: &[u8]) -> Result<(), String> {
    let target = parse_target(uri)?;
    {
        let mut opts = OpenOptions::new();
        opts.write(true).truncate(true).create(true);
        let mut out = app.fs().open(target.clone(), opts).map_err(|e| format!("could not write the new file: {e}"))?;
        std::io::Write::write_all(&mut out, bytes).map_err(|e| format!("could not write the new file: {e}"))?;
        out.sync_all().ok();
    }
    let mut back = Vec::with_capacity(bytes.len());
    let mut opts = OpenOptions::new();
    opts.read(true);
    app.fs()
        .open(target, opts)
        .and_then(|mut f| f.read_to_end(&mut back))
        .map_err(|e| format!("could not read the new file back to check it: {e}"))?;
    if Sha256::digest(&back) != Sha256::digest(bytes) {
        return Err("the saved file does not match what was written; please save again".into());
    }
    Ok(())
}

pub(crate) fn open_read<R: Runtime>(app: &AppHandle<R>, uri: &str) -> Result<std::fs::File, String> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    app.fs()
        .open(parse_target(uri)?, opts)
        .map_err(|e| format!("could not open the file: {e}"))
}

fn parse_target(uri: &str) -> Result<FilePath, String> {
    uri.parse::<FilePath>().map_err(|e| format!("not a usable file location: {e}"))
}

/// The name the user knows the file by.
pub(crate) fn display_name<R: Runtime>(_app: &AppHandle<R>, _state: &Shared<R>, uri: &str) -> String {
    #[cfg(target_os = "android")]
    if uri.starts_with("content://") {
        #[derive(Serialize)]
        struct Args<'a> {
            uri: &'a str,
        }
        #[derive(Deserialize)]
        struct Name {
            name: Option<String>,
        }
        if let Ok(Name { name: Some(n) }) = _state.android.run_mobile_plugin::<Name>("displayName", Args { uri }) {
            if !n.trim().is_empty() {
                return n;
            }
        }
        return "document.pdf".to_owned();
    }
    Path::new(uri.strip_prefix("file://").unwrap_or(uri))
        .file_name()
        .and_then(|n| n.to_str())
        .map_or_else(|| "document.pdf".to_owned(), str::to_owned)
}

/// Copies the bundled OCR model out of the APK once, into app storage where
/// Tesseract can read it as a normal file.
fn ensure_tessdata<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("tessdata");
    let target = dir.join("eng.traineddata");
    if target.is_file() {
        return Ok(dir);
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let source = app
        .path()
        .resolve(TESSDATA_RESOURCE, BaseDirectory::Resource)
        .map_err(|e| format!("the OCR data is missing from this build: {e}"))?;
    let mut opts = OpenOptions::new();
    opts.read(true);
    let mut input = app.fs().open(source, opts).map_err(|e| format!("the OCR data could not be read: {e}"))?;
    let tmp = dir.join("eng.traineddata.part");
    {
        let mut out = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        std::io::copy(&mut input, &mut out).map_err(|e| e.to_string())?;
        out.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub(crate) fn lock<'a, R: Runtime>(state: &'a Shared<R>) -> Result<std::sync::MutexGuard<'a, Workspace>, String> {
    // A panic in another command must not lock the user out of their documents.
    Ok(state.ws.lock().unwrap_or_else(|p| p.into_inner()))
}

pub(crate) fn msg(e: doc_core::Error) -> String {
    e.to_string()
}

pub(crate) async fn blocking<T, F>(job: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(job)
        .await
        .map_err(|e| format!("the job stopped unexpectedly: {e}"))?
}
