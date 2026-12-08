//! The documents open in the app, with undo history that survives crashes.
//!
//! Every document is a copy inside the app's own storage: the user's original
//! file is read once and never written. Every edit produces a new, checked
//! version file; undo and redo only move between versions, so they are
//! instant and cannot damage anything.
//!
//! The list of documents and versions is saved to `state.json` after every
//! change (written to a temp file, then renamed, so it is never half
//! written). If Android kills the app, opening the workspace again restores
//! every document at the version it was on, with its undo history.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::ooxml::{self, OfficeEdit};
use crate::pdf::markup::Markup;
use crate::pdf::ocr::{self, OcrSummary};
use crate::pdf::render::{page_sizes, PageSize};
use crate::pdf::{self};
use crate::safe_save::VerifiedOutput;

/// Versions kept per document. Older ones are deleted to bound storage.
pub const MAX_VERSIONS: usize = 20;
const STATE_FILE: &str = "state.json";

/// An edit to one document. Page numbers are 0-based.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Edit {
    /// New page order; must use every page once.
    Reorder {
        order: Vec<usize>,
    },
    Delete {
        pages: Vec<usize>,
    },
    /// Keep only these pages, in this order.
    Keep {
        pages: Vec<usize>,
    },
    Rotate {
        pages: Vec<usize>,
        degrees: i32,
    },
    Markup {
        ops: Vec<Markup>,
    },
    /// Add the pages of other open documents at the end.
    Append {
        others: Vec<String>,
    },
    Optimize,
    /// Make the file smaller. Works on PDFs, Word and PowerPoint files.
    Compress {
        #[serde(default)]
        level: crate::compress::Level,
        /// Aim for this size in MB instead: stronger levels are tried in
        /// turn until the file is at or under it.
        #[serde(default)]
        target_mb: Option<f64>,
    },
    Ocr,
    /// See-through text across the pages.
    Watermark(pdf::stamp::Watermark),
    PageNumbers(pdf::stamp::PageNumbers),
    /// Text at the top and bottom of every page.
    HeaderFooter(pdf::stamp::HeaderFooter),
    /// Hide the edges of pages (nothing is deleted).
    Crop {
        margins: pdf::pages::Margins,
        /// Empty means every page.
        #[serde(default)]
        pages: Vec<usize>,
    },
    /// Take out the author, company, attached files, scripts and other
    /// details nobody sees on the page.
    RemoveHidden,
    /// Cut the empty white edges off pages, each page by its own amount.
    /// Empty `pages` means every page.
    AutoCrop {
        #[serde(default)]
        pages: Vec<usize>,
    },
    /// Put the backs (another open document) between the fronts: front 1,
    /// back 1, front 2…
    Interleave {
        backs: String,
        #[serde(default)]
        backs_reversed: bool,
    },
    /// An empty page before page `at` (the page count adds it at the end).
    InsertBlank {
        at: usize,
    },
    /// Rebuild the file from what can be read of it.
    Repair,
    /// Edit, move or add PDF text, like text boxes.
    Text {
        edits: Vec<pdf::text_edit::TextEdit>,
    },
    /// Word or PowerPoint edit.
    Office {
        edit: OfficeEdit,
    },
}

/// What kind of document an entry is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocKind {
    #[default]
    Pdf,
    Docx,
    Pptx,
}

impl DocKind {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Docx => "docx",
            Self::Pptx => "pptx",
        }
    }

    /// Detects the kind from the file's content (not its name).
    /// Pictures are not a kind: they are turned into PDFs on import.
    pub fn detect(path: &Path) -> Option<Self> {
        if pdf::picture::is_picture(path) {
            return None;
        }
        if pdf::page_count(path).is_ok() {
            return Some(Self::Pdf);
        }
        match ooxml::kind(path)? {
            ooxml::Kind::Docx => Some(Self::Docx),
            ooxml::Kind::Pptx => Some(Self::Pptx),
        }
    }
}

/// What the UI needs to show a document.
#[derive(Clone, Debug, Serialize)]
pub struct DocInfo {
    pub id: String,
    pub name: String,
    pub kind: DocKind,
    /// PDF pages or PowerPoint slides; 0 for Word.
    pub pages: usize,
    pub sizes: Vec<PageSize>,
    /// Changes every edit, undo and redo: the UI's cache key for previews.
    pub version: u64,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Made from a JPG or PNG picture when it was opened.
    pub picture: bool,
    /// Size of the current version, in bytes.
    pub bytes: u64,
}

/// The result of an edit: the document, plus a sentence for the user when
/// the edit had nothing to do (for example, OCR on a file that has text).
#[derive(Debug, Serialize)]
pub struct EditOutcome {
    pub doc: DocInfo,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct State {
    next_id: u64,
    next_version: u64,
    docs: Vec<DocRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DocRecord {
    id: String,
    name: String,
    #[serde(default)]
    kind: DocKind,
    /// File names inside the document's folder, oldest first.
    versions: Vec<String>,
    /// Version stamps, parallel to `versions`.
    stamps: Vec<u64>,
    current: usize,
    #[serde(default)]
    picture: bool,
}

pub struct Workspace {
    root: PathBuf,
    tessdata: Option<PathBuf>,
    state: State,
    busy: Vec<String>,
}

/// Paths an edit runs on, taken while the workspace is locked so the slow
/// work can run without holding the lock.
pub struct Job {
    pub id: String,
    pub input: PathBuf,
    pub staging: PathBuf,
    pub others: Vec<PathBuf>,
    pub tessdata: Option<PathBuf>,
}

impl Workspace {
    /// Opens (or creates) the workspace at `root`. Documents whose files have
    /// gone missing are dropped from the list instead of failing.
    pub fn open(root: &Path, tessdata: Option<PathBuf>) -> Result<Self> {
        fs::create_dir_all(root)?;
        let state_path = root.join(STATE_FILE);
        let mut state: State = match fs::read(&state_path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(e) => return Err(e.into()),
        };
        state.docs.retain(|d| {
            d.current < d.versions.len()
                && d.versions.len() == d.stamps.len()
                && root.join(&d.id).join(&d.versions[d.current]).is_file()
        });
        let ws = Self {
            root: root.to_path_buf(),
            tessdata,
            state,
            busy: Vec::new(),
        };
        ws.save_state()?;
        Ok(ws)
    }

    pub fn documents(&self) -> Result<Vec<DocInfo>> {
        self.state.docs.iter().map(|d| self.info(d)).collect()
    }

    pub fn document(&self, id: &str) -> Result<DocInfo> {
        self.info(self.record(id)?)
    }

    /// Copies a document in. `src` is read once and never written.
    pub fn import(&mut self, name: &str, mut src: impl Read) -> Result<DocInfo> {
        let id = self.new_id();
        let dir = self.root.join(&id);
        fs::create_dir_all(&dir)?;
        let incoming = dir.join("incoming");
        let staging = self.staging_dir();
        let result = (|| -> Result<(DocKind, String, String, bool)> {
            let mut out = fs::File::create(&incoming)?;
            std::io::copy(&mut src, &mut out)?;
            out.sync_all()?;
            drop(out);
            // A JPG or PNG becomes a one-page PDF, so it can be stitched
            // with other pictures and PDFs.
            if pdf::picture::is_picture(&incoming) {
                fs::create_dir_all(&staging)?;
                let pdf = pdf::picture::to_pdf(&incoming, &staging)?;
                let saved = pdf.persist_new(&dir, "v0.pdf", &[])?;
                fs::remove_file(&incoming)?;
                let (stem, _) = split_ext(name);
                return Ok((DocKind::Pdf, file_name(&saved)?, format!("{stem}.pdf"), true));
            }
            // Decide by content; refuse anything else now, with a clear message.
            let kind = DocKind::detect(&incoming).ok_or_else(|| {
                Error::Invalid(format!(
                    "'{name}' is not a PDF, Word, PowerPoint, JPG or PNG file this app can open"
                ))
            })?;
            if kind == DocKind::Pdf && pdf::export::is_locked(&incoming)? {
                return Err(Error::Invalid(pdf::export::LOCKED.into()));
            }
            let file = format!("v0.{}", kind.ext());
            fs::rename(&incoming, dir.join(&file))?;
            Ok((kind, file, name.to_owned(), false))
        })();
        let (kind, file, name, picture) = match result {
            Ok(v) => v,
            Err(e) => {
                let _ = fs::remove_dir_all(&dir);
                return Err(e);
            }
        };
        let stamp = self.new_stamp();
        self.state.docs.push(DocRecord {
            id: id.clone(),
            name: clean_name(&name),
            kind,
            versions: vec![file],
            stamps: vec![stamp],
            current: 0,
            picture,
        });
        self.save_state()?;
        self.document(&id)
    }

    /// Path of the document's current version (read-only use).
    pub fn current_path(&self, id: &str) -> Result<PathBuf> {
        let d = self.record(id)?;
        Ok(self.root.join(&d.id).join(&d.versions[d.current]))
    }

    /// Where edits write their checked results before they are kept.
    pub fn staging_dir(&self) -> PathBuf {
        self.root.join("staging")
    }

    /// Where the PDF preview of the document's CURRENT version lives (for
    /// Word and PowerPoint, made by the helper). It may not exist yet.
    pub fn preview_path(&self, id: &str) -> Result<PathBuf> {
        let d = self.record(id)?;
        Ok(self.root.join(&d.id).join(format!("preview-{}.pdf", d.stamps[d.current])))
    }

    /// Keeps only the current version's preview, to save space.
    pub fn prune_previews(&self, id: &str) -> Result<()> {
        let keep = self.preview_path(id)?;
        for entry in fs::read_dir(self.root.join(id))?.flatten() {
            let p = entry.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with("preview-") && p != keep {
                let _ = fs::remove_file(p);
            }
        }
        Ok(())
    }

    pub fn kind(&self, id: &str) -> Result<DocKind> {
        Ok(self.record(id)?.kind)
    }

    pub fn name(&self, id: &str) -> Result<String> {
        Ok(self.record(id)?.name.clone())
    }

    /// Marks the document busy and returns what an edit needs.
    pub fn begin(&mut self, id: &str, edit: &Edit) -> Result<Job> {
        if self.busy.iter().any(|b| b == id) {
            return Err(Error::Invalid(
                "this document is still busy with the last change".into(),
            ));
        }
        let input = self.current_path(id)?;
        let kind = self.record(id)?.kind;
        match (kind, edit) {
            (DocKind::Pdf, Edit::Office { .. }) => {
                return Err(Error::Invalid(
                    "that tool works on Word and PowerPoint files".into(),
                ))
            }
            (DocKind::Docx | DocKind::Pptx, e)
                if !matches!(e, Edit::Office { .. } | Edit::Compress { .. } | Edit::RemoveHidden) =>
            {
                return Err(Error::Invalid("that tool works on PDFs".into()))
            }
            _ => {}
        }
        let others = match edit {
            Edit::Append { others } => {
                if others.is_empty() {
                    return Err(Error::Invalid("pick at least one document to add".into()));
                }
                others
                    .iter()
                    .map(|o| self.current_path(o))
                    .collect::<Result<Vec<_>>>()?
            }
            Edit::Interleave { backs, .. } => vec![self.current_path(backs)?],
            _ => Vec::new(),
        };
        self.busy.push(id.to_owned());
        Ok(Job {
            id: id.to_owned(),
            input,
            staging: self.staging_dir(),
            others,
            tessdata: self.tessdata.clone(),
        })
    }

    /// Ends a job. On success the result becomes the new current version and
    /// any redo history is dropped.
    pub fn finish(
        &mut self,
        job: Job,
        result: Result<(Option<VerifiedOutput>, Option<String>)>,
    ) -> Result<EditOutcome> {
        self.busy.retain(|b| *b != job.id);
        let (output, message) = result?;
        if let Some(output) = output {
            self.push_version(&job.id, output)?;
        }
        Ok(EditOutcome {
            doc: self.document(&job.id)?,
            message,
        })
    }

    /// Adds verified results as new documents (used by split).
    pub fn add_results(
        &mut self,
        base_name: &str,
        outputs: Vec<VerifiedOutput>,
    ) -> Result<Vec<DocInfo>> {
        let mut infos = Vec::new();
        for (i, out) in outputs.into_iter().enumerate() {
            let id = self.new_id();
            let dir = self.root.join(&id);
            fs::create_dir_all(&dir)?;
            let saved = out.persist_new(&dir, "v0.pdf", &[])?;
            let file = file_name(&saved)?;
            let stamp = self.new_stamp();
            let (stem, ext) = split_ext(base_name);
            self.state.docs.push(DocRecord {
                id: id.clone(),
                name: format!("{stem} (part {}){ext}", i + 1),
                kind: DocKind::Pdf,
                versions: vec![file],
                stamps: vec![stamp],
                current: 0,
                picture: false,
            });
            infos.push(id);
        }
        self.save_state()?;
        infos.iter().map(|id| self.document(id)).collect()
    }

    /// Adds a converted result (for example the Word copy of a PDF) as a new
    /// document named `name`.
    pub fn add_converted(
        &mut self,
        name: &str,
        kind: DocKind,
        output: VerifiedOutput,
    ) -> Result<DocInfo> {
        let id = self.new_id();
        let dir = self.root.join(&id);
        fs::create_dir_all(&dir)?;
        let saved = output.persist_new(&dir, &format!("v0.{}", kind.ext()), &[])?;
        let file = file_name(&saved)?;
        let stamp = self.new_stamp();
        self.state.docs.push(DocRecord {
            id: id.clone(),
            name: clean_name(name),
            kind,
            versions: vec![file],
            stamps: vec![stamp],
            current: 0,
            picture: false,
        });
        self.save_state()?;
        self.document(&id)
    }

    pub fn undo(&mut self, id: &str) -> Result<DocInfo> {
        self.not_busy(id)?;
        let d = self.record_mut(id)?;
        if d.current == 0 {
            return Err(Error::Invalid("there is nothing to undo".into()));
        }
        d.current -= 1;
        self.save_state()?;
        self.document(id)
    }

    pub fn redo(&mut self, id: &str) -> Result<DocInfo> {
        self.not_busy(id)?;
        let d = self.record_mut(id)?;
        if d.current + 1 >= d.versions.len() {
            return Err(Error::Invalid("there is nothing to redo".into()));
        }
        d.current += 1;
        self.save_state()?;
        self.document(id)
    }

    /// Removes the document and all its versions from the app's storage.
    /// The user's original file is not affected.
    pub fn close(&mut self, id: &str) -> Result<()> {
        self.not_busy(id)?;
        let i = self
            .state
            .docs
            .iter()
            .position(|d| d.id == id)
            .ok_or_else(|| Error::Invalid("that document is not open".into()))?;
        self.state.docs.remove(i);
        self.save_state()?;
        let _ = fs::remove_dir_all(self.root.join(id));
        Ok(())
    }

    // ---- private ----

    fn push_version(&mut self, id: &str, output: VerifiedOutput) -> Result<()> {
        let dir = self.root.join(id);
        let stamp = self.new_stamp();
        let ext = self.record(id)?.kind.ext();
        let saved = output.persist_new(&dir, &format!("v{stamp}.{ext}"), &[])?;
        let file = file_name(&saved)?;
        let root = self.root.clone();
        let d = self.record_mut(id)?;
        // A new edit after undo drops the redo history.
        for old in d.versions.drain(d.current + 1..) {
            let _ = fs::remove_file(root.join(id).join(old));
        }
        d.stamps.truncate(d.current + 1);
        d.versions.push(file);
        d.stamps.push(stamp);
        while d.versions.len() > MAX_VERSIONS {
            let old = d.versions.remove(0);
            d.stamps.remove(0);
            let _ = fs::remove_file(root.join(id).join(old));
        }
        d.current = d.versions.len() - 1;
        self.save_state()
    }

    fn info(&self, d: &DocRecord) -> Result<DocInfo> {
        let path = self.root.join(&d.id).join(&d.versions[d.current]);
        let (pages, sizes) = match d.kind {
            DocKind::Pdf => {
                let sizes = page_sizes(&path)?;
                (sizes.len(), sizes)
            }
            DocKind::Pptx => (ooxml::slides(&path)?.len(), Vec::new()),
            DocKind::Docx => (0, Vec::new()),
        };
        Ok(DocInfo {
            id: d.id.clone(),
            name: d.name.clone(),
            kind: d.kind,
            pages,
            sizes,
            version: d.stamps[d.current],
            can_undo: d.current > 0,
            can_redo: d.current + 1 < d.versions.len(),
            picture: d.picture,
            bytes: std::fs::metadata(&path).map_or(0, |m| m.len()),
        })
    }

    fn record(&self, id: &str) -> Result<&DocRecord> {
        self.state
            .docs
            .iter()
            .find(|d| d.id == id)
            .ok_or_else(|| Error::Invalid("that document is not open".into()))
    }

    fn record_mut(&mut self, id: &str) -> Result<&mut DocRecord> {
        self.state
            .docs
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or_else(|| Error::Invalid("that document is not open".into()))
    }

    fn not_busy(&self, id: &str) -> Result<()> {
        if self.busy.iter().any(|b| b == id) {
            Err(Error::Invalid(
                "this document is still busy with the last change".into(),
            ))
        } else {
            Ok(())
        }
    }

    fn new_id(&mut self) -> String {
        self.state.next_id += 1;
        format!("d{}", self.state.next_id)
    }

    fn new_stamp(&mut self) -> u64 {
        self.state.next_version += 1;
        self.state.next_version
    }

    /// Writes state.json via a temp file and rename, so it is never half written.
    fn save_state(&self) -> Result<()> {
        let tmp = self.root.join(".state.json.tmp");
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(
                &serde_json::to_vec(&self.state).map_err(|e| Error::Journal(e.to_string()))?,
            )?;
            f.sync_all()?;
        }
        fs::rename(&tmp, self.root.join(STATE_FILE))?;
        Ok(())
    }
}

/// Runs an edit outside the workspace lock. Returns the checked result, or
/// `None` plus a message when there was nothing to change.
pub fn run(job: &Job, edit: &Edit) -> Result<(Option<VerifiedOutput>, Option<String>)> {
    let input = job.input.as_path();
    let staging = job.staging.as_path();
    Ok(match edit {
        Edit::Reorder { order } => (Some(pdf::reorder(input, order, staging)?), None),
        Edit::Delete { pages } => (Some(pdf::delete(input, pages, staging)?), None),
        Edit::Keep { pages } => (Some(pdf::select(input, pages, staging)?), None),
        Edit::Rotate { pages, degrees } => {
            (Some(pdf::rotate(input, pages, *degrees, staging)?), None)
        }
        Edit::Markup { ops } => (Some(pdf::markup::apply(input, ops, staging)?), None),
        Edit::Text { edits } => (Some(pdf::text_edit::apply(input, edits, staging)?), None),
        Edit::Append { .. } => {
            let mut all: Vec<&Path> = vec![input];
            all.extend(job.others.iter().map(PathBuf::as_path));
            (Some(pdf::merge(&all, staging)?), None)
        }
        Edit::Optimize => match pdf::optimize(input, staging)? {
            Some(out) => (Some(out), None),
            None => (
                None,
                Some(
                    "This file is already as small as it can be made without losing quality."
                        .into(),
                ),
            ),
        },
        Edit::Compress { level, target_mb } => compress_edit(input, *level, *target_mb, staging)?,
        Edit::Watermark(mark) => (Some(pdf::stamp::watermark(input, mark, staging)?), None),
        Edit::PageNumbers(opts) => (Some(pdf::stamp::page_numbers(input, opts, staging)?), None),
        Edit::HeaderFooter(opts) => (Some(pdf::stamp::header_footer(input, opts, staging)?), None),
        Edit::Crop { margins, pages } => {
            (Some(pdf::pages::crop(input, *margins, pages, staging)?), None)
        }
        Edit::RemoveHidden => match crate::hidden::remove(input, staging)? {
            Some((out, n)) => (Some(out), Some(format!("Took out {n} hidden detail{}. The pages are unchanged.", if n == 1 { "" } else { "s" }))),
            None => (None, Some("This file has no hidden details to take out.".into())),
        },
        Edit::AutoCrop { pages } => match pdf::pages::auto_crop(input, pages, staging)? {
            Some((out, n)) => (Some(out), Some(format!("Cropped the empty edges of {n} page{}.", if n == 1 { "" } else { "s" }))),
            None => (None, Some("No page has empty edges to cut.".into())),
        },
        Edit::Interleave { backs_reversed, .. } => {
            let backs = job
                .others
                .first()
                .ok_or_else(|| Error::Invalid("pick the file with the backs".into()))?;
            (Some(pdf::interleave(input, backs, *backs_reversed, staging)?), None)
        }
        Edit::InsertBlank { at } => (Some(pdf::pages::insert_blank(input, *at, staging)?), None),
        Edit::Repair => {
            let (out, lost) = pdf::pages::repair(input, staging)?;
            let msg = if lost == 0 {
                "The file was rebuilt. Every page reads and draws.".to_owned()
            } else {
                format!("The file was rebuilt. {lost} page(s) could not be read at all and were left out; Undo brings the old file back.")
            };
            (Some(out), Some(msg))
        }
        Edit::Office { edit } => {
            ooxml::apply(input, edit, staging).map(|(out, msg)| (out, Some(msg)))?
        }
        Edit::Ocr => {
            let tessdata = job
                .tessdata
                .as_deref()
                .ok_or_else(|| Error::Invalid("OCR is not set up on this device".into()))?;
            match ocr::make_searchable(input, tessdata, "eng", staging)? {
                Some((out, OcrSummary { pages_read, words_added })) => (
                    Some(out),
                    Some(format!("Read {pages_read} scanned page(s) and added {words_added} words. The pages look the same; their text can now be searched and copied.")),
                ),
                None => (None, Some("Every page already has text, so there was nothing to read.".into())),
            }
        }
    })
}

fn file_name(p: &Path) -> Result<String> {
    p.file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
        .ok_or_else(|| Error::Invalid("bad version file name".into()))
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Keeps a document name safe to show and to reuse as a file name.
fn clean_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "document.pdf".to_owned()
    } else {
        trimmed.chars().take(120).collect()
    }
}

/// Runs Compress and words the result: the sizes, what is left inside a
/// big file, and why a file could not get smaller.
fn compress_edit(
    input: &Path,
    level: crate::compress::Level,
    target_mb: Option<f64>,
    staging: &Path,
) -> Result<(Option<VerifiedOutput>, Option<String>)> {
    use crate::compress::{self, contents, human, Level};
    let left = |p: &Path| contents(p).ok().and_then(|c| c.note()).map(|n| format!(" {n}")).unwrap_or_default();
    let Some(mb) = target_mb else {
        return Ok(match compress::file(input, level, staging)? {
            Some((out, saving)) => {
                let note = left(out.path());
                (Some(out), Some(format!("{}{note}", saving.message())))
            }
            None => {
                let why = match level {
                    Level::Light => "This file is already as small as it can be made without changing anything. Try Recommended to shrink its pictures.".to_owned(),
                    _ => format!("This file is already as small as {} can make it.", level.label()),
                };
                (None, Some(format!("{why}{}", left(input))))
            }
        });
    };
    if !(mb.is_finite() && mb > 0.0) {
        return Err(Error::Invalid("type a size above 0 MB".into()));
    }
    let target = (mb * f64::from(1u32 << 20)) as u64;
    let aimed = compress::to_size(input, target, staging)?;
    Ok(match aimed.out {
        Some((out, saving)) => {
            let head = if aimed.reached {
                format!("{}, {} level).", saving.message().trim_end_matches(").").trim_end_matches(')'), aimed.level.label())
            } else {
                format!(
                    "{} This is the smallest it can go here, still over {}.",
                    saving.message(),
                    human(target)
                )
            };
            let note = if aimed.reached { String::new() } else { left(out.path()) };
            (Some(out), Some(format!("{head}{note}")))
        }
        None if aimed.reached => (None, Some(format!("This file is already under {}.", human(target)))),
        None => (
            None,
            Some(format!("This file can't be made smaller here.{}", left(input))),
        ),
    })
}
