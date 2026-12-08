//! Word and PowerPoint commands, and conversions between kinds.

use doc_core::ooxml;
use doc_core::safe_save::write_verified;
use doc_core::workspace::{DocInfo, DocKind};
use serde::Serialize;
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, Runtime};

use crate::{blocking, helper, lock, msg, write_and_check, Shared};

/// Every editable paragraph, cell, header, footer, note and picture.
#[tauri::command]
pub async fn office_items<R: Runtime>(app: AppHandle<R>, id: String) -> Result<Vec<ooxml::Item>, String> {
    blocking(move || {
        let path = lock(&app.state::<Shared<R>>())?.current_path(&id).map_err(msg)?;
        ooxml::items(&path).map_err(msg)
    })
    .await
}

#[tauri::command]
pub async fn office_slides<R: Runtime>(app: AppHandle<R>, id: String) -> Result<Vec<ooxml::Slide>, String> {
    blocking(move || {
        let path = lock(&app.state::<Shared<R>>())?.current_path(&id).map_err(msg)?;
        ooxml::slides(&path).map_err(msg)
    })
    .await
}

#[tauri::command]
pub async fn office_placeholders<R: Runtime>(app: AppHandle<R>, id: String) -> Result<Vec<String>, String> {
    blocking(move || {
        let path = lock(&app.state::<Shared<R>>())?.current_path(&id).map_err(msg)?;
        ooxml::placeholders(&path).map_err(msg)
    })
    .await
}

/// The bytes of a picture in the document (for the variables panel).
#[tauri::command]
pub async fn office_image<R: Runtime>(app: AppHandle<R>, id: String, item: String) -> Result<Response, String> {
    blocking(move || {
        let path = lock(&app.state::<Shared<R>>())?.current_path(&id).map_err(msg)?;
        let (part, rid) = item.split_once('@').ok_or("not a picture")?;
        let mut pkg = ooxml::package::Package::open(&path).map_err(msg)?;
        let rel = pkg.rels(part).map_err(msg)?.into_iter().find(|r| r.id == rid).ok_or("that picture is gone")?;
        let target = ooxml::package::Package::target_of(part, &rel);
        Ok(Response::new(pkg.read(&target).map_err(msg)?))
    })
    .await
}

#[derive(Serialize)]
pub struct Preview {
    pub pages: usize,
    pub sizes: Vec<doc_core::pdf::render::PageSize>,
}

/// Makes (or reuses) the PDF preview of a Word/PowerPoint document's current
/// version with the helper, so its pages can be shown.
#[tauri::command]
pub async fn office_preview<R: Runtime>(app: AppHandle<R>, id: String) -> Result<Preview, String> {
    blocking(move || {
        let pdf = ensure_preview(&app, &id)?;
        let sizes = doc_core::pdf::render::page_sizes(&pdf).map_err(msg)?;
        Ok(Preview { pages: sizes.len(), sizes })
    })
    .await
}

/// The line of text under a tap on a preview page (page points).
#[tauri::command]
pub async fn preview_line_at<R: Runtime>(app: AppHandle<R>, id: String, page: usize, x: f32, y: f32) -> Result<Option<String>, String> {
    blocking(move || {
        let pdf = lock(&app.state::<Shared<R>>())?.preview_path(&id).map_err(msg)?;
        if !pdf.is_file() {
            return Ok(None);
        }
        doc_core::pdf::render::line_at(&pdf, page, x, y).map_err(msg)
    })
    .await
}

/// "Save as PDF" for Word and PowerPoint documents.
#[tauri::command]
pub async fn export_office_pdf<R: Runtime>(app: AppHandle<R>, id: String, uri: String) -> Result<(), String> {
    blocking(move || {
        let pdf = ensure_preview(&app, &id)?;
        let bytes = std::fs::read(pdf).map_err(|e| e.to_string())?;
        write_and_check(&app, &uri, &bytes)
    })
    .await
}

/// Opens the PDF version of a Word/PowerPoint document as a new PDF
/// document (to combine decks, mark up slides, redact, and so on).
#[tauri::command]
pub async fn office_to_pdf_document<R: Runtime>(app: AppHandle<R>, id: String) -> Result<DocInfo, String> {
    blocking(move || {
        let pdf = ensure_preview(&app, &id)?;
        let state = app.state::<Shared<R>>();
        let (name, staging) = {
            let ws = lock(&state)?;
            (ws.name(&id).map_err(msg)?, ws.staging_dir())
        };
        let out = write_verified(&staging, ".pdf", |o| Ok(std::fs::copy(&pdf, o).map(|_| ())?), |o| {
            doc_core::pdf::page_count(o).map(|_| ())
        })
        .map_err(msg)?;
        let doc = lock(&state)?.add_converted(&with_ext(&name, "pdf"), DocKind::Pdf, out).map_err(msg);
        doc
    })
    .await
}

/// Makes an editable Word copy of a PDF and opens it as a new document.
#[tauri::command]
pub async fn pdf_to_word<R: Runtime>(app: AppHandle<R>, id: String) -> Result<DocInfo, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let (path, name, staging) = {
            let ws = lock(&state)?;
            (ws.current_path(&id).map_err(msg)?, ws.name(&id).map_err(msg)?, ws.staging_dir())
        };
        let out = doc_core::pdf::to_docx(&path, &staging).map_err(msg)?;
        let doc = lock(&state)?.add_converted(&with_ext(&name, "docx"), DocKind::Docx, out).map_err(msg);
        doc
    })
    .await
}

/// Prints slides or pages several to a sheet, with lines for notes, as a
/// new PDF document. Word and PowerPoint go through the helper first.
#[tauri::command]
pub async fn make_handouts<R: Runtime>(app: AppHandle<R>, id: String, options: doc_core::pdf::handout::Handout) -> Result<DocInfo, String> {
    blocking(move || {
        let pdf = ensure_preview(&app, &id)?;
        let state = app.state::<Shared<R>>();
        let (name, staging) = {
            let ws = lock(&state)?;
            (ws.name(&id).map_err(msg)?, ws.staging_dir())
        };
        let out = doc_core::pdf::handout::make(&pdf, &options, &staging).map_err(msg)?;
        let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
        let doc = lock(&state)?.add_converted(&format!("{stem} handouts.pdf"), DocKind::Pdf, out).map_err(msg);
        doc
    })
    .await
}

fn ensure_preview<R: Runtime>(app: &AppHandle<R>, id: &str) -> Result<std::path::PathBuf, String> {
    let state = app.state::<Shared<R>>();
    let (path, preview, kind) = {
        let ws = lock(&state)?;
        (ws.current_path(id).map_err(msg)?, ws.preview_path(id).map_err(msg)?, ws.kind(id).map_err(msg)?)
    };
    if kind == DocKind::Pdf {
        return Ok(path);
    }
    if preview.is_file() {
        return Ok(preview);
    }
    let cfg = helper::config(app)?;
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    let pdf = helper::to_pdf(&cfg, &bytes, kind.ext())?;
    let tmp = preview.with_extension("part");
    std::fs::write(&tmp, &pdf).map_err(|e| e.to_string())?;
    doc_core::pdf::page_count(&tmp).map_err(|_| "the helper's PDF does not open".to_owned())?;
    std::fs::rename(&tmp, &preview).map_err(|e| e.to_string())?;
    let _ = lock(&state)?.prune_previews(id);
    Ok(preview)
}

fn with_ext(name: &str, ext: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    format!("{stem}.{ext}")
}
