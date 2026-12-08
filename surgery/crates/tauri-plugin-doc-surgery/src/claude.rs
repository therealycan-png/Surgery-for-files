//! "Send to Claude": files any Claude chat reads easily (the Claude app,
//! Claude Code, Cowork), made from the open document, then shared, saved
//! to a folder (to attach from any chat, new or old), or copied as text.
//!
//! The files are made in the app's cache under a random token; nothing
//! leaves the device until the user shares, saves or pastes them.

use std::path::PathBuf;

use doc_core::claude::{self, Options, PackFile, Source};
use doc_core::workspace::DocKind;
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use crate::{blocking, helper, lock, msg, Shared};

#[derive(Serialize)]
pub struct ClaudePack {
    token: String,
    files: Vec<PackFile>,
    notes: Vec<String>,
    total: u64,
}

fn packs_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let dir = app.path().app_cache_dir().map_err(|e| e.to_string())?.join("for-claude");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn pack_dir<R: Runtime>(app: &AppHandle<R>, token: &str) -> Result<PathBuf, String> {
    if token.len() != 16 || !token.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("those files are gone; please make them again".into());
    }
    let dir = packs_dir(app)?.join(token);
    if !dir.is_dir() {
        return Err("those files are gone; please make them again".into());
    }
    Ok(dir)
}

/// The pack's files in order, with their paths (read back from the folder,
/// in the order the engine listed them in `order.json`).
fn files_of(dir: &std::path::Path) -> Result<Vec<(PathBuf, String, String)>, String> {
    let list: Vec<(String, String)> = serde_json::from_slice(&std::fs::read(dir.join(ORDER)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    Ok(list.into_iter().map(|(name, mime)| (dir.join("files").join(&name), name, mime)).collect())
}

const ORDER: &str = "order.json";

/// Makes the files for Claude from the open document.
#[tauri::command]
pub async fn prepare_for_claude<R: Runtime>(app: AppHandle<R>, id: String, options: Options) -> Result<ClaudePack, String> {
    blocking(move || {
        let state = app.state::<Shared<R>>();
        let (path, name, kind, staging) = {
            let ws = lock(&state)?;
            (ws.current_path(&id).map_err(msg)?, ws.name(&id).map_err(msg)?, ws.kind(&id).map_err(msg)?, ws.staging_dir())
        };
        std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        // Word and PowerPoint: a PDF through the helper shows how the pages
        // look. Without the helper the text (and pictures) still go.
        let mut notes = Vec::new();
        let mut converted = None;
        if kind != DocKind::Pdf && (options.pdf || options.pictures) {
            let made = helper::config(&app).and_then(|cfg| {
                let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                helper::to_pdf_counted(&cfg, &bytes, kind_ext(kind))
            });
            match made {
                Ok((pdf, not_drawn)) => {
                    if not_drawn > 0 {
                        notes.push(format!(
                            "{not_drawn} piece{} of handwriting could not be drawn: the file keeps only the pen strokes, with no picture of them.",
                            if not_drawn == 1 { "" } else { "s" }
                        ));
                    }
                    let tmp = tempfile::Builder::new().suffix(".pdf").tempfile_in(&staging).map_err(|e| e.to_string())?;
                    std::fs::write(tmp.path(), pdf).map_err(|e| e.to_string())?;
                    converted = Some(tmp);
                }
                // Pictures (or a PDF) alone cannot be made without it.
                Err(e) if !options.text => {
                    let what = if kind == DocKind::Pptx { "slides" } else { "pages" };
                    return Err(format!("Pictures of the {what} are made by the helper, and {e}."));
                }
                Err(e) => notes.push(format!("How the pages look is not included ({e}).")),
            }
        }
        let root = packs_dir(&app)?;
        // Only the newest pack is kept.
        if let Ok(old) = std::fs::read_dir(&root) {
            for d in old.flatten() {
                let _ = std::fs::remove_dir_all(d.path());
            }
        }
        let token = format!("{:016x}", rand_u64());
        let dir = root.join(&token);
        let pdf_path = match kind {
            DocKind::Pdf => Some(path.clone()),
            _ => converted.as_ref().map(|t| t.path().to_path_buf()),
        };
        let src = Source { name: &name, kind, file: &path, pdf: pdf_path.as_deref() };
        let mut pack = claude::make(&src, &options, &dir.join("files"), &staging).map_err(msg)?;
        // The engine's own note about the helper replaces the general one.
        if converted.is_none() && !notes.is_empty() {
            pack.notes.retain(|n| !n.contains("needs the helper"));
        }
        notes.extend(pack.notes);
        let order: Vec<(String, String)> = pack.files.iter().map(|f| (f.name.clone(), f.mime.to_owned())).collect();
        std::fs::write(dir.join(ORDER), serde_json::to_vec(&order).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let total = pack.files.iter().map(|f| f.bytes).sum();
        Ok(ClaudePack { token, files: pack.files, notes, total })
    })
    .await
}

fn kind_ext(kind: DocKind) -> &'static str {
    match kind {
        DocKind::Docx => "docx",
        DocKind::Pptx => "pptx",
        DocKind::Pdf => "pdf",
    }
}

fn rand_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    h.finish()
}

/// Opens the Android share sheet with the files (`only`: just these names).
#[tauri::command]
pub async fn share_for_claude<R: Runtime>(
    app: AppHandle<R>,
    token: String,
    only: Option<Vec<String>>,
    target: Option<String>,
    ask: Option<String>,
) -> Result<bool, String> {
    blocking(move || {
        let dir = pack_dir(&app, &token)?;
        let files: Vec<_> = files_of(&dir)?
            .into_iter()
            .filter(|(_, n, _)| only.as_ref().is_none_or(|o| o.contains(n)))
            .collect();
        if files.is_empty() {
            return Err("pick at least one file".into());
        }
        let target = target.filter(|t| t == "claude" || t == "gemini");
        android_share(&app, &files, target.as_deref(), ask.as_deref())
    })
    .await
}

#[derive(Serialize, serde::Deserialize, Default)]
pub struct Saved {
    folder: String,
    parent: String,
    count: usize,
}

/// Saves the files into a new folder inside the folder the user picked
/// (asked once, then remembered; `choose` asks again; `only`: just these
/// names, e.g. one batch).
#[tauri::command]
pub async fn save_for_claude<R: Runtime>(
    app: AppHandle<R>,
    token: String,
    folder: String,
    choose: bool,
    only: Option<Vec<String>>,
) -> Result<Saved, String> {
    blocking(move || {
        let dir = pack_dir(&app, &token)?;
        let files: Vec<_> = files_of(&dir)?
            .into_iter()
            .filter(|(_, n, _)| only.as_ref().is_none_or(|o| o.contains(n)))
            .collect();
        if files.is_empty() {
            return Err("pick at least one file".into());
        }
        let folder: String = folder
            .chars()
            .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c })
            .collect::<String>()
            .trim()
            .chars()
            .take(80)
            .collect();
        let folder = if folder.is_empty() { "For Claude".to_owned() } else { folder };
        android_save(&app, &files, &folder, choose)
    })
    .await
}

/// Copies one text file to the clipboard (`index` among the text files).
#[tauri::command]
pub async fn copy_for_claude<R: Runtime>(app: AppHandle<R>, token: String, name: String) -> Result<usize, String> {
    blocking(move || {
        let dir = pack_dir(&app, &token)?;
        let (path, _, mime) = files_of(&dir)?
            .into_iter()
            .find(|(_, n, _)| *n == name)
            .ok_or("that file is not in the set")?;
        if mime != "text/markdown" {
            return Err("only text can be copied".into());
        }
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        android_copy(&app, &text, &name)?;
        Ok(text.chars().count())
    })
    .await
}

#[cfg(target_os = "android")]
fn android_share<R: Runtime>(
    app: &AppHandle<R>,
    files: &[(PathBuf, String, String)],
    target: Option<&str>,
    text: Option<&str>,
) -> Result<bool, String> {
    #[derive(Serialize)]
    struct Args<'a> {
        paths: Vec<String>,
        mimes: Vec<&'a str>,
        title: &'a str,
        target: Option<&'a str>,
        text: Option<&'a str>,
    }
    #[derive(serde::Deserialize, Default)]
    struct Out {
        #[serde(default)]
        direct: bool,
    }
    let state = app.state::<Shared<R>>();
    let args = Args {
        paths: files.iter().map(|(p, _, _)| p.to_string_lossy().into_owned()).collect(),
        mimes: files.iter().map(|(_, _, m)| m.as_str()).collect(),
        title: match target {
            Some("gemini") => "Send to Gemini",
            Some("claude") => "Send to Claude",
            _ => "Send to",
        },
        target,
        text,
    };
    let out: Out = state.android.run_mobile_plugin("shareFiles", args).map_err(|e| e.to_string())?;
    Ok(out.direct)
}

#[cfg(target_os = "android")]
fn android_save<R: Runtime>(app: &AppHandle<R>, files: &[(PathBuf, String, String)], folder: &str, choose: bool) -> Result<Saved, String> {
    #[derive(Serialize)]
    struct Args<'a> {
        paths: Vec<String>,
        names: Vec<&'a str>,
        mimes: Vec<&'a str>,
        folder: &'a str,
        choose: bool,
    }
    let state = app.state::<Shared<R>>();
    let args = Args {
        paths: files.iter().map(|(p, _, _)| p.to_string_lossy().into_owned()).collect(),
        names: files.iter().map(|(_, n, _)| n.as_str()).collect(),
        mimes: files.iter().map(|(_, _, m)| m.as_str()).collect(),
        folder,
        choose,
    };
    state.android.run_mobile_plugin("saveToFolder", args).map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
fn android_copy<R: Runtime>(app: &AppHandle<R>, text: &str, label: &str) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args<'a> {
        text: &'a str,
        label: &'a str,
    }
    let state = app.state::<Shared<R>>();
    let _: serde_json::Value = state.android.run_mobile_plugin("copyText", Args { text, label }).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn android_share<R: Runtime>(_: &AppHandle<R>, _: &[(PathBuf, String, String)], _: Option<&str>, _: Option<&str>) -> Result<bool, String> {
    Err("sharing works on the tablet".into())
}

#[cfg(not(target_os = "android"))]
fn android_save<R: Runtime>(_: &AppHandle<R>, _: &[(PathBuf, String, String)], _: &str, _: bool) -> Result<Saved, String> {
    Err("saving to a folder works on the tablet".into())
}

#[cfg(not(target_os = "android"))]
fn android_copy<R: Runtime>(_: &AppHandle<R>, _: &str, _: &str) -> Result<(), String> {
    Err("copying works on the tablet".into())
}
