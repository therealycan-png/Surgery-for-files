//! Tauri commands for Surgery for Files.
//!
//! Every command is a thin wrapper over `doc_core`: it runs the job on a
//! blocking thread (MuPDF work must not stall the UI thread), then saves the
//! verified result as a new file next to where the user asked. Nothing here
//! can write over an input file; `doc_core::safe_save` refuses it.

use std::path::{Path, PathBuf};

use doc_core::safe_save::{edited_name, VerifiedOutput};
use serde::Serialize;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Manager, Runtime};

/// Registers the plugin. In the app: `.plugin(tauri_plugin_doc_surgery::init())`.
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("doc-surgery")
        .invoke_handler(tauri::generate_handler![
            engine_info,
            pdf_page_count,
            pdf_merge,
            pdf_select,
            pdf_reorder,
            pdf_delete,
            pdf_split,
        ])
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
        features: &["pdf-pages", "ocr", "redaction", "pdf-to-docx"],
        milestone: "M0",
    }
}

#[tauri::command]
async fn pdf_page_count(path: String) -> Result<usize, String> {
    let path = local_path(&path)?;
    run(move || doc_core::pdf::page_count(&path)).await
}

/// Merges `inputs` in order and saves the result in `out_dir`.
#[tauri::command]
async fn pdf_merge<R: Runtime>(
    app: AppHandle<R>,
    inputs: Vec<String>,
    out_dir: String,
) -> Result<String, String> {
    let inputs = inputs
        .iter()
        .map(|p| local_path(p))
        .collect::<Result<Vec<_>, _>>()?;
    let staging = staging_dir(&app)?;
    let out_dir = local_path(&out_dir)?;
    run(move || {
        let refs: Vec<&Path> = inputs.iter().map(PathBuf::as_path).collect();
        let out = doc_core::pdf::merge(&refs, &staging)?;
        save_next_to(out, &out_dir, &inputs[0], "merged", &refs)
    })
    .await
}

/// Builds a new PDF from `pages` (0-based, in order) of `input`.
#[tauri::command]
async fn pdf_select<R: Runtime>(
    app: AppHandle<R>,
    input: String,
    pages: Vec<usize>,
) -> Result<String, String> {
    one_input(app, input, move |src, staging| {
        doc_core::pdf::select(src, &pages, staging)
    })
    .await
}

#[tauri::command]
async fn pdf_reorder<R: Runtime>(
    app: AppHandle<R>,
    input: String,
    order: Vec<usize>,
) -> Result<String, String> {
    one_input(app, input, move |src, staging| {
        doc_core::pdf::reorder(src, &order, staging)
    })
    .await
}

#[tauri::command]
async fn pdf_delete<R: Runtime>(
    app: AppHandle<R>,
    input: String,
    pages: Vec<usize>,
) -> Result<String, String> {
    one_input(app, input, move |src, staging| {
        doc_core::pdf::delete(src, &pages, staging)
    })
    .await
}

/// Splits `input` at the given half-open, 0-based ranges `[start, end)`.
#[tauri::command]
async fn pdf_split<R: Runtime>(
    app: AppHandle<R>,
    input: String,
    ranges: Vec<(usize, usize)>,
) -> Result<Vec<String>, String> {
    let src = local_path(&input)?;
    let staging = staging_dir(&app)?;
    run(move || {
        let ranges: Vec<_> = ranges.into_iter().map(|(a, b)| a..b).collect();
        let parts = doc_core::pdf::split(&src, &ranges, &staging)?;
        let dir = parent_dir(&src)?;
        parts
            .into_iter()
            .enumerate()
            .map(|(i, part)| save_next_to(part, &dir, &src, &format!("part {}", i + 1), &[&src]))
            .collect()
    })
    .await
}

async fn one_input<R, F>(app: AppHandle<R>, input: String, job: F) -> Result<String, String>
where
    R: Runtime,
    F: FnOnce(&Path, &Path) -> doc_core::Result<VerifiedOutput> + Send + 'static,
{
    let src = local_path(&input)?;
    let staging = staging_dir(&app)?;
    run(move || {
        let out = job(&src, &staging)?;
        let dir = parent_dir(&src)?;
        save_next_to(out, &dir, &src, "", &[&src])
    })
    .await
}

/// Saves a verified result in `dir` as "<original name> (edited <time>)",
/// with an optional label such as "merged" or "part 2".
fn save_next_to(
    out: VerifiedOutput,
    dir: &Path,
    original: &Path,
    label: &str,
    originals: &[&Path],
) -> doc_core::Result<String> {
    let file_name = original
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| doc_core::Error::Invalid("the file name is not readable".into()))?;
    let mut name = edited_name(file_name, &chrono::Local::now());
    if !label.is_empty() {
        name = name.replacen(" (edited ", &format!(" ({label}, edited "), 1);
    }
    let saved = out.persist_new(dir, &name, originals)?;
    log::info!("saved {}", saved.display());
    Ok(saved.to_string_lossy().into_owned())
}

/// M0 works on plain file paths. Android `content://` documents from the
/// system picker arrive with the Storage Access Framework bridge in M1; until
/// then they are refused with a clear message instead of failing oddly.
fn local_path(p: &str) -> Result<PathBuf, String> {
    if p.starts_with("content://") {
        return Err(
            "Files from the Android picker are supported from milestone M1. \
                    This build can only open files by path."
                .into(),
        );
    }
    Ok(PathBuf::from(p))
}

fn parent_dir(p: &Path) -> doc_core::Result<PathBuf> {
    p.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| doc_core::Error::Invalid("the file has no folder".into()))
}

fn staging_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    app.path()
        .app_cache_dir()
        .map(|d| d.join("surgery-staging"))
        .map_err(|e| format!("no cache folder: {e}"))
}

async fn run<T, F>(job: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> doc_core::Result<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(job)
        .await
        .map_err(|e| format!("the job stopped unexpectedly: {e}"))?
        .map_err(|e| e.to_string())
}
