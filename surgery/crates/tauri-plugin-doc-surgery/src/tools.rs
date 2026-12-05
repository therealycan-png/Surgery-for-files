//! Tools that make a new file instead of a new version: a protected copy,
//! pages as pictures, the pictures inside a PDF, compressed photos, and
//! other file types turned into PDFs.
//!
//! A file to save is prepared first (made and checked in app storage), so
//! the "Save as" dialog can offer the right name and type. Then
//! `save_prepared` writes it to the place the user picked.

use std::io::Read;

use doc_core::compress::{self, Level};
use doc_core::pdf::export::{self, Exported, PictureFormat};
use doc_core::safe_save::write_verified;
use doc_core::workspace::{DocInfo, DocKind};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime};

use crate::{blocking, display_name, helper, lock, msg, open_read, write_and_check, Shared};

/// File types the helper (LibreOffice in Termux) turns into PDFs.
const CONVERTIBLE: &[&str] = &[
    "doc", "docx", "odt", "rtf", "txt", "xls", "xlsx", "ods", "csv", "ppt", "pptx", "odp", "odg", "html", "htm",
];

#[derive(Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum ExportJob {
    Protect {
        password: String,
    },
    Pictures {
        #[serde(default)]
        pages: Vec<usize>,
        dpi: u32,
        format: PictureFormat,
    },
    ExtractPictures,
}

/// A checked file waiting for the user to pick where to save it.
#[derive(Serialize)]
pub struct Ready {
    token: String,
    /// Suggested file name, with the right extension.
    name: String,
    mime: &'static str,
    count: usize,
    message: Option<String>,
}

fn mime(ext: &str) -> &'static str {
    match ext {
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "png" => "image/png",
        _ => "image/jpeg",
    }
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// Keeps a prepared file in app storage under a random token.
fn keep<R: Runtime>(app: &AppHandle<R>, e: Exported, name: String, message: Option<String>) -> Result<Ready, String> {
    let dir = ready_dir(app)?;
    // Only one prepared file is kept at a time.
    if let Ok(old) = std::fs::read_dir(&dir) {
        for f in old.flatten() {
            let _ = std::fs::remove_file(f.path());
        }
    }
    let token = format!("{:016x}.{}", rand_u64(), e.ext);
    e.output.persist_new(&dir, &token, &[]).map_err(msg)?;
    Ok(Ready { token, name, mime: mime(e.ext), count: e.count, message })
}

fn ready_dir<R: Runtime>(app: &AppHandle<R>) -> Result<std::path::PathBuf, String> {
    let dir = lock(&app.state::<Shared<R>>())?.staging_dir().join("ready");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn rand_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    h.finish()
}

/// Makes the file for an export tool from the open document.
#[tauri::command]
pub async fn prepare_export<R: Runtime>(app: AppHandle<R>, id: String, job: ExportJob) -> Result<Ready, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let (path, name, kind, staging) = {
            let ws = lock(&state)?;
            (ws.current_path(&id).map_err(msg)?, ws.name(&id).map_err(msg)?, ws.kind(&id).map_err(msg)?, ws.staging_dir())
        };
        if kind != DocKind::Pdf {
            return Err("that tool works on PDFs".into());
        }
        let base = stem(&name).to_owned();
        match job {
            ExportJob::Protect { password } => {
                let out = export::protect(&path, &password, &staging).map_err(msg)?;
                let e = Exported { output: out, ext: "pdf", count: 1 };
                keep(&app, e, format!("{base} (protected).pdf"), None)
            }
            ExportJob::Pictures { pages, dpi, format } => {
                let e = export::to_pictures(&path, &pages, dpi, format, &staging).map_err(msg)?;
                let n = if pages.len() == 1 { format!("{base} page {}", pages[0] + 1) } else { format!("{base} pages") };
                let file = format!("{n}.{}", e.ext);
                keep(&app, e, file, None)
            }
            ExportJob::ExtractPictures => {
                let e = export::extract_pictures(&path, &staging)
                    .map_err(msg)?
                    .ok_or("This PDF has no pictures stored in it.")?;
                let message = Some(format!("Found {} picture(s).", e.count));
                let file = format!("{base} pictures.{}", e.ext);
                keep(&app, e, file, message)
            }
        }
    })
    .await
}

/// Compresses picked JPG and PNG files: one picture, or a ZIP of all.
#[tauri::command]
pub async fn compress_pictures<R: Runtime>(app: AppHandle<R>, uris: Vec<String>, level: Level) -> Result<Ready, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let staging = lock(&state)?.staging_dir();
        std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        let mut temps = Vec::new();
        let mut inputs = Vec::new();
        for uri in &uris {
            let name = display_name(&app, &state, uri);
            let tmp = tempfile::NamedTempFile::new_in(&staging).map_err(|e| e.to_string())?;
            let mut src = open_read(&app, uri)?;
            std::io::copy(&mut src, &mut tmp.as_file()).map_err(|e| e.to_string())?;
            inputs.push((name, tmp.path().to_path_buf()));
            temps.push(tmp);
        }
        let (e, saving) = compress::pictures(&inputs, level, &staging)
            .map_err(msg)?
            .ok_or("These pictures are already as small as this level can make them.")?;
        let name = if e.count == 1 {
            format!("{} (compressed).{}", stem(&inputs[0].0), e.ext)
        } else {
            "Pictures (compressed).zip".to_owned()
        };
        drop(temps);
        keep(&app, e, name, Some(saving.message()))
    })
    .await
}

/// Writes the prepared file into the new document the user just created.
#[tauri::command]
pub async fn save_prepared<R: Runtime>(app: AppHandle<R>, token: String, uri: String) -> Result<(), String> {
    blocking(move || {
        if token.is_empty() || !token.chars().all(|c| c.is_ascii_alphanumeric() || c == '.') || token.starts_with('.') {
            return Err("that file is no longer ready; please run the tool again".into());
        }
        let path = ready_dir(&app)?.join(&token);
        let bytes = std::fs::read(&path).map_err(|_| "that file is no longer ready; please run the tool again".to_owned())?;
        write_and_check(&app, &uri, &bytes)?;
        let _ = std::fs::remove_file(path);
        Ok(())
    })
    .await
}

/// Opens a password-protected PDF: an unlocked copy goes into the app.
#[tauri::command]
pub async fn open_locked<R: Runtime>(app: AppHandle<R>, uri: String, password: String) -> Result<DocInfo, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let name = display_name(&app, &state, &uri);
        let staging = lock(&state)?.staging_dir();
        std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        let tmp = tempfile::Builder::new().suffix(".pdf").tempfile_in(&staging).map_err(|e| e.to_string())?;
        let mut src = open_read(&app, &uri)?;
        std::io::copy(&mut src, &mut tmp.as_file()).map_err(|e| e.to_string())?;
        let open = export::unlock(tmp.path(), &password, &staging).map_err(msg)?;
        let file = std::fs::File::open(open.path()).map_err(|e| e.to_string())?;
        let info = lock(&state)?.import(&name, file).map_err(msg);
        info
    })
    .await
}

/// Turns other files (Excel, OpenDocument, RTF, text, web pages, old
/// Office files...) into PDFs through the helper, and opens them.
#[tauri::command]
pub async fn convert_to_pdf<R: Runtime>(app: AppHandle<R>, uris: Vec<String>) -> Result<Vec<DocInfo>, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let cfg = helper::config(&app)?;
        let mut opened = Vec::new();
        for uri in uris {
            let name = display_name(&app, &state, &uri);
            let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
            if !CONVERTIBLE.contains(&ext.as_str()) {
                return Err(format!("'{name}' is not a type that can be turned into a PDF here"));
            }
            let mut bytes = Vec::new();
            open_read(&app, &uri)?.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            let pdf = helper::to_pdf(&cfg, &bytes, &ext)?;
            let staging = lock(&state)?.staging_dir();
            let out = write_verified(&staging, ".pdf", |o| Ok(std::fs::write(o, &pdf)?), |o| {
                doc_core::pdf::page_count(o).and_then(|n| {
                    if n == 0 {
                        Err(doc_core::Error::Verify("the PDF has no pages".into()))
                    } else {
                        Ok(())
                    }
                })
            })
            .map_err(msg)?;
            let info = lock(&state)?.add_converted(&format!("{}.pdf", stem(&name)), DocKind::Pdf, out).map_err(msg)?;
            opened.push(info);
        }
        Ok(opened)
    })
    .await
}
