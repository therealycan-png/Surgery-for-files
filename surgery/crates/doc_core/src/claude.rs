//! Files any Claude chat reads easily: the Claude app, Claude Code, Cowork.
//!
//! A document becomes a small set of plain files, each under a size limit:
//! - **Text** (Markdown): every page or slide in order, with speaker notes,
//!   tables as tables, and where the pictures are. Smallest, and the
//!   easiest for Claude to read; split into parts when very long.
//! - **PDF parts**: how the pages look, at most 90 pages and the size
//!   limit each. Parts that are too big are compressed (the lightest level
//!   that fits), and split again if that is not enough.
//! - **Pictures**: each page as a JPEG, or, for a Word or PowerPoint file
//!   that could not be turned into a PDF, the pictures inside it.
//!
//! Nothing is sent anywhere from here; the files are made and checked, and
//! the app then shares them, saves them to a folder, or copies the text.

use std::collections::BTreeMap;
use std::fs;
use std::ops::Range;
use std::path::Path;

use mupdf::{Colorspace, Document, Image, ImageFormat, Matrix};
use serde::{Deserialize, Serialize};

use crate::compress::{self, draw_scaled, encode_jpeg, human, is_opaque};
use crate::error::{Error, Result};
use crate::ooxml::{self, package::Package};
use crate::pdf::{self, fingerprints};
use crate::safe_save::VerifiedOutput;
use crate::workspace::DocKind;

/// At most this many pages in one PDF part (Claude reads how each page
/// looks for PDFs up to 100 pages).
pub const MAX_PAGES: usize = 90;
/// At most this many characters in one text part (about 50,000 words).
pub const MAX_TEXT_CHARS: usize = 200_000;
/// Long edge of page pictures, in pixels: as sharp as Claude uses.
pub const PICTURE_EDGE: u32 = 1568;

#[derive(Clone, Debug, Deserialize)]
pub struct Options {
    #[serde(default = "yes")]
    pub text: bool,
    #[serde(default = "yes")]
    pub pdf: bool,
    #[serde(default)]
    pub pictures: bool,
    /// Largest file, in MB.
    #[serde(default = "default_mb")]
    pub max_mb: f64,
    /// Long edge of page pictures, in pixels (default [`PICTURE_EDGE`]).
    #[serde(default)]
    pub picture_edge: Option<u32>,
    /// Page pictures as PNG (sharp lines, larger) instead of JPG.
    #[serde(default)]
    pub png: bool,
}

fn yes() -> bool {
    true
}
fn default_mb() -> f64 {
    25.0
}

impl Default for Options {
    fn default() -> Self {
        Self { text: true, pdf: true, pictures: false, max_mb: default_mb(), picture_edge: None, png: false }
    }
}

/// What to make the files from.
pub struct Source<'a> {
    /// The document's name, e.g. "Defense slides.pptx".
    pub name: &'a str,
    pub kind: DocKind,
    /// The document itself.
    pub file: &'a Path,
    /// A PDF of it: the file itself for PDFs; for Word and PowerPoint, one
    /// made by the helper, when it could.
    pub pdf: Option<&'a Path>,
}

/// One file made for Claude.
#[derive(Clone, Debug, Serialize)]
pub struct PackFile {
    pub name: String,
    pub mime: &'static str,
    pub bytes: u64,
    /// "Text, pages 1-90", "How pages 91-180 look", "Page 3 as a picture".
    pub what: String,
    /// text, pdf or picture.
    pub kind: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct Pack {
    pub files: Vec<PackFile>,
    /// Things the user should know (a page too big to fit, OCR missing...).
    pub notes: Vec<String>,
}

impl Pack {
    pub fn total(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }
}

/// Makes the files into `out_dir` (which should be empty) and checks them.
pub fn make(src: &Source, opts: &Options, out_dir: &Path, staging: &Path) -> Result<Pack> {
    if !(opts.max_mb.is_finite() && opts.max_mb >= 1.0) {
        return Err(Error::Invalid("the size limit must be at least 1 MB".into()));
    }
    if !opts.text && !opts.pdf && !opts.pictures {
        return Err(Error::Invalid("pick at least one kind of file".into()));
    }
    fs::create_dir_all(out_dir)?;
    let max = (opts.max_mb * f64::from(1u32 << 20)) as u64;
    let stem = safe_stem(src.name);
    let mut pack = Pack { files: Vec::new(), notes: Vec::new() };

    if opts.text {
        let sections = match src.kind {
            DocKind::Pdf => pdf_sections(src.file)?,
            DocKind::Pptx => slide_sections(src.file, photo_names(src, opts, &stem)?.as_deref())?,
            DocKind::Docx => vec![word_section(src.file)?],
        };
        if sections.iter().all(|s| s.body.trim().is_empty()) {
            pack.notes.push(match src.kind {
                DocKind::Pdf => "The pages have no text (they may be scans). Run \"Make searchable\" first, or send the PDF or page pictures so Claude reads the pages themselves.".into(),
                _ => "This file has no text.".into(),
            });
        }
        write_text(src, &stem, &sections, out_dir, &mut pack)?;
    }

    let office = src.kind != DocKind::Pdf;
    if opts.pdf && src.pdf.is_none() && office {
        pack.notes.push(
            "How the pages look is not included: turning a Word or PowerPoint file into a PDF needs the helper (Settings › Helper). The text has everything that is written in it."
                .into(),
        );
    }
    if let Some(pdf_path) = src.pdf {
        if opts.pdf {
            write_pdf_parts(pdf_path, &stem, src.kind, max, out_dir, staging, &mut pack)?;
        }
        if opts.pictures {
            write_page_pictures(pdf_path, &stem, src.kind, opts, out_dir, &mut pack)?;
        }
    } else if opts.pictures && src.kind == DocKind::Pptx {
        // The pictures inside a slide deck, cut out of their slides, lose
        // the handwriting, equations and layout around them: not useful.
        pack.notes.push(
            "Photos of the slides are not included: they need the helper (Settings › Helper). Start it, then make the files again."
                .into(),
        );
    } else if opts.pictures && office {
        write_office_pictures(src.file, &stem, src.kind, out_dir, &mut pack)?;
    }
    if pack.files.is_empty() {
        return Err(Error::Invalid("there was nothing to make".into()));
    }
    check(&pack, out_dir, max)?;
    if pack.files.len() > 20 {
        pack.notes.push(format!(
            "That is {} files. If a chat will not take them all at once, send them over a few messages, in order.",
            pack.files.len()
        ));
    }
    Ok(pack)
}

/// The name without its extension, without characters file systems refuse.
fn safe_stem(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let clean: String = stem
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    let clean = clean.trim().trim_matches('.').to_owned();
    if clean.is_empty() { "Document".into() } else { clean.chars().take(80).collect() }
}

// ------------------------------------------------------------------ text

/// One page, slide or the whole Word file, as Markdown.
struct Section {
    /// "Page 3", "Slide 2"; empty for a Word file.
    label: String,
    body: String,
}

fn pdf_sections(path: &Path) -> Result<Vec<Section>> {
    let doc = Document::open(path)?;
    let mut out = Vec::new();
    for i in 0..doc.page_count()? {
        let text = doc.load_page(i)?.text(Default::default())?;
        let body = tidy(&text);
        out.push(Section {
            label: format!("Page {}", i + 1),
            body: if body.is_empty() { "_(No text on this page. It may be a picture or a scan.)_".into() } else { body },
        });
    }
    Ok(out)
}

/// Trims each line and drops runs of empty lines.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    for line in text.lines().map(str::trim_end) {
        if line.trim().is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(line);
    }
    out
}

/// The name each slide's photo will have, when photos are made and there is
/// one per slide (LibreOffice leaves hidden slides out, which would shift
/// the numbers).
fn photo_names(src: &Source, opts: &Options, stem: &str) -> Result<Option<Vec<String>>> {
    let Some(pdf) = src.pdf.filter(|_| opts.pictures) else { return Ok(None) };
    let n = crate::pdf::page_count(pdf)?;
    if n != ooxml::slides(src.file)?.len() {
        return Ok(None);
    }
    let ext = if opts.png { "png" } else { "jpg" };
    Ok(Some((0..n).map(|i| picture_name(stem, "slide", i, n, ext)).collect()))
}

fn picture_name(stem: &str, word: &str, i: usize, n: usize, ext: &str) -> String {
    let digits = n.to_string().len().max(2);
    format!("{stem} - {word} {:0digits$}.{ext}", i + 1)
}

/// What a picture's name says. PowerPoint names shapes "Picture 4",
/// "Object 3" (an equation), "Ink 1" (handwriting); only a real
/// description is worth putting in the text.
enum Named<'a> {
    Handwriting,
    Unnamed,
    Described(&'a str),
}

fn named(name: &str) -> Named<'_> {
    let t = name.trim();
    let base = t.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    if base.eq_ignore_ascii_case("ink") {
        return Named::Handwriting;
    }
    const PLAIN: &[&str] = &[
        "", "picture", "object", "textbox", "text box", "content placeholder", "group", "rectangle", "graphic", "image",
        "screen recording", "chart", "table", "freeform", "oval", "straight connector", "straight arrow connector", "shape",
        "placeholder", "title", "subtitle", "diagram", "equation", "video", "audio", "media", "online media", "drawing",
        "imagen", "grafik", "bild",
    ];
    if PLAIN.iter().any(|p| base.eq_ignore_ascii_case(p)) {
        Named::Unnamed
    } else {
        Named::Described(t)
    }
}

/// Lines that are screen-reader links, not slide text.
fn is_noise(text: &str) -> bool {
    text.trim().eq_ignore_ascii_case("jump to long description")
}

fn slide_sections(path: &Path, photos: Option<&[String]>) -> Result<Vec<Section>> {
    let slides = ooxml::slides(path)?;
    let items = ooxml::items(path)?;
    let mut out = Vec::new();
    for s in &slides {
        let mut body = String::new();
        let mut described = Vec::new();
        let (mut ink, mut unnamed) = (0usize, 0usize);
        let mut cells: Vec<&ooxml::Item> = Vec::new();
        for item in items.iter().filter(|i| i.slide == Some(s.index)) {
            match item.kind {
                "notes" => {}
                "image" => match named(&item.text) {
                    Named::Handwriting => ink += 1,
                    Named::Unnamed => unnamed += 1,
                    Named::Described(d) => {
                        if !is_noise(d) {
                            described.push(d.to_owned());
                        }
                    }
                },
                _ if item.cell.is_some() => cells.push(item),
                _ => {
                    if (item.text.trim() == s.title.trim() && body.is_empty()) || is_noise(&item.text) {
                        continue;
                    }
                    push_para(&mut body, &item.text);
                }
            }
        }
        if !cells.is_empty() {
            push_para(&mut body, &table(&cells));
        }
        if !described.is_empty() {
            push_para(&mut body, &format!("_Pictures on this slide: {}_", described.join("; ")));
        }
        let mut only_seen = Vec::new();
        if ink > 0 {
            only_seen.push("handwriting".to_owned());
        }
        if unnamed > 0 {
            only_seen.push(format!("{unnamed} picture{} or equation{} with no description", plural(unnamed), plural(unnamed)));
        }
        if !only_seen.is_empty() {
            let what = only_seen.join(", and ");
            push_para(
                &mut body,
                &match photos.and_then(|p| p.get(s.index)) {
                    Some(photo) => format!("_Only in the photo of this slide ({photo}): {what}._"),
                    None => format!("_Not in this text: {what}. Make photos of the slides to include them._"),
                },
            );
        }
        if !s.notes.trim().is_empty() {
            push_para(&mut body, &format!("**Speaker notes:**\n{}", s.notes.trim()));
        }
        let title = s.title.trim();
        out.push(Section {
            label: if title.is_empty() { format!("Slide {}", s.index + 1) } else { format!("Slide {}: {title}", s.index + 1) },
            body: if body.is_empty() { "_(No other text on this slide.)_".into() } else { body },
        });
    }
    Ok(out)
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn word_section(path: &Path) -> Result<Section> {
    let items = ooxml::items(path)?;
    let mut body = String::new();
    let mut extra: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut i = 0;
    while i < items.len() {
        let item = &items[i];
        match (item.kind, item.cell) {
            (_, Some((t, _, _))) => {
                let start = i;
                while i < items.len() && items[i].cell.is_some_and(|c| c.0 == t) {
                    i += 1;
                }
                let cells: Vec<&ooxml::Item> = items[start..i].iter().collect();
                push_para(&mut body, &table(&cells));
                continue;
            }
            ("image", _) => push_para(
                &mut body,
                &match named(&item.text) {
                    Named::Handwriting => "_[Handwriting]_".to_owned(),
                    Named::Unnamed => "_[Picture]_".to_owned(),
                    Named::Described(d) => format!("_[Picture: {d}]_"),
                },
            ),
            ("header" | "footer" | "note-text", _) => extra.entry(item.kind).or_default().push(item.text.clone()),
            _ => push_para(&mut body, &item.text),
        }
        i += 1;
    }
    for (kind, lines) in extra {
        let title = match kind {
            "header" => "Page headers",
            "footer" => "Page footers",
            _ => "Footnotes",
        };
        push_para(&mut body, &format!("**{title}:**\n{}", lines.join("\n")));
    }
    Ok(Section { label: String::new(), body })
}

fn push_para(body: &mut String, text: &str) {
    let t = text.trim();
    if t.is_empty() {
        return;
    }
    if !body.is_empty() {
        body.push_str("\n\n");
    }
    body.push_str(t);
}

/// Table cells as a Markdown table.
fn table(cells: &[&ooxml::Item]) -> String {
    let mut rows: BTreeMap<usize, BTreeMap<usize, String>> = BTreeMap::new();
    for c in cells {
        if let Some((_, r, col)) = c.cell {
            let slot = rows.entry(r).or_default().entry(col).or_default();
            if !slot.is_empty() {
                slot.push(' ');
            }
            slot.push_str(&c.text.replace('|', "\\|").replace('\n', " "));
        }
    }
    let cols = rows.values().filter_map(|r| r.keys().max()).max().map_or(0, |m| m + 1);
    let mut out = String::new();
    for (n, row) in rows.values().enumerate() {
        let line: Vec<String> = (0..cols).map(|c| row.get(&c).cloned().unwrap_or_default()).collect();
        out.push_str(&format!("| {} |\n", line.join(" | ")));
        if n == 0 {
            out.push_str(&format!("|{}\n", " --- |".repeat(cols.max(1))));
        }
    }
    out.trim_end().to_owned()
}

fn write_text(src: &Source, stem: &str, sections: &[Section], out_dir: &Path, pack: &mut Pack) -> Result<()> {
    let unit = match src.kind {
        DocKind::Pdf => "pages",
        DocKind::Pptx => "slides",
        DocKind::Docx => "",
    };
    // Group whole sections into parts under the limit; one very long
    // section (a long Word file) is cut at paragraph breaks.
    let mut chunks: Vec<(Range<usize>, String)> = Vec::new();
    let mut cur = String::new();
    let mut start = 0;
    for (i, s) in sections.iter().enumerate() {
        let piece = if s.label.is_empty() { s.body.clone() } else { format!("## {}\n\n{}\n\n", s.label, s.body) };
        if !cur.is_empty() && cur.len() + piece.len() > MAX_TEXT_CHARS {
            chunks.push((start..i, std::mem::take(&mut cur)));
            start = i;
        }
        if piece.len() > MAX_TEXT_CHARS {
            for cut in cut_text(&piece, MAX_TEXT_CHARS) {
                chunks.push((i..i + 1, cut));
            }
            start = i + 1;
            continue;
        }
        cur.push_str(&piece);
    }
    if !cur.is_empty() || chunks.is_empty() {
        chunks.push((start..sections.len(), cur));
    }
    let n = chunks.len();
    let kind = match src.kind {
        DocKind::Pdf => "PDF",
        DocKind::Pptx => "PowerPoint",
        DocKind::Docx => "Word document",
    };
    for (k, (range, body)) in chunks.into_iter().enumerate() {
        let span = if unit.is_empty() || range.is_empty() {
            String::new()
        } else if range.len() == 1 {
            format!(", {} {}", &unit[..unit.len() - 1], range.start + 1)
        } else {
            format!(", {unit} {}-{}", range.start + 1, range.end)
        };
        let part = if n > 1 { format!("Part {} of {n}{span}. ", k + 1) } else { String::new() };
        let count = if unit.is_empty() { String::new() } else { format!(", {} {unit}", sections.len()) };
        let head = format!(
            "# {}\n\n_{part}The text of a {kind}{count}, in order. Made by Surgery for Files for reading by Claude._\n\n",
            src.name.trim()
        );
        let name = if n > 1 { format!("{stem} - text part {} of {n}.md", k + 1) } else { format!("{stem} - text.md") };
        let data = format!("{head}{}\n", body.trim_end());
        fs::write(out_dir.join(&name), &data)?;
        let what = if n > 1 { format!("Text, part {} of {n}{span}", k + 1) } else { "All the text".into() };
        pack.files.push(PackFile { name, mime: "text/markdown", bytes: data.len() as u64, what, kind: "text" });
    }
    Ok(())
}

/// Cuts text at paragraph breaks (or line breaks, or anywhere) into pieces
/// of at most `max` bytes.
fn cut_text(text: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while rest.len() > max {
        let mut at = max;
        while !rest.is_char_boundary(at) {
            at -= 1;
        }
        let window = &rest[..at];
        let cut = window.rfind("\n\n").or_else(|| window.rfind('\n')).filter(|&c| c > max / 2).unwrap_or(at);
        out.push(rest[..cut].trim_end().to_owned());
        rest = rest[cut..].trim_start();
    }
    if !rest.trim().is_empty() {
        out.push(rest.to_owned());
    }
    out
}

// ------------------------------------------------------------------- PDF

fn write_pdf_parts(pdf_path: &Path, stem: &str, kind: DocKind, max: u64, out_dir: &Path, staging: &Path, pack: &mut Pack) -> Result<()> {
    let total = pdf::page_count(pdf_path)?;
    if total == 0 {
        return Err(Error::Invalid("the PDF has no pages".into()));
    }
    // First cut: equal parts of at most MAX_PAGES pages.
    let count = total.div_ceil(MAX_PAGES);
    let per = total.div_ceil(count);
    let mut queue: Vec<Range<usize>> = (0..count).map(|i| i * per..((i + 1) * per).min(total)).collect();
    // None: the whole PDF as it is.
    let mut done: Vec<(Range<usize>, Option<VerifiedOutput>)> = Vec::new();
    let whole = fs::metadata(pdf_path)?.len();
    let size = |o: &Option<VerifiedOutput>| fs::metadata(o.as_ref().map_or(pdf_path, |v| v.path())).map(|m| m.len());
    while let Some(range) = queue.first().cloned() {
        queue.remove(0);
        let mut file = if range.len() == total {
            None
        } else {
            let pages: Vec<usize> = range.clone().collect();
            Some(pdf::select(pdf_path, &pages, staging)?)
        };
        if size(&file)? > max {
            let aimed = compress::to_size(file.as_ref().map_or(pdf_path, |v| v.path()), max, staging)?;
            if let Some((out, _)) = aimed.out {
                file = Some(out);
            }
        }
        if size(&file)? > max && range.len() > 1 {
            // Still too big: halve it and try each half.
            let mid = range.start + range.len() / 2;
            queue.insert(0, mid..range.end);
            queue.insert(0, range.start..mid);
            continue;
        }
        if size(&file)? > max {
            pack.notes.push(format!(
                "Page {} is {} even at the smallest; it may be too big for a chat.",
                range.start + 1,
                human(size(&file)?)
            ));
        }
        done.push((range, file));
    }
    done.sort_by_key(|(r, _)| r.start);
    let n = done.len();
    let source_prints = fingerprints(pdf_path)?;
    for (k, (range, file)) in done.into_iter().enumerate() {
        let (one, many) = if kind == DocKind::Pptx { ("slide", "slides") } else { ("page", "pages") };
        let span = if range.len() == 1 { format!("{one} {}", range.start + 1) } else { format!("{many} {}-{}", range.start + 1, range.end) };
        let name = if n == 1 { format!("{stem}.pdf") } else { format!("{stem} - part {} of {n} ({span}).pdf", k + 1) };
        let dest = out_dir.join(&name);
        fs::copy(file.as_ref().map_or(pdf_path, |v| v.path()), &dest)?;
        drop(file);
        let bytes = fs::metadata(&dest)?.len();
        let what = if n == 1 {
            let every = if kind == DocKind::Pptx { "every slide" } else { "every page" };
            if bytes < whole { format!("How {every} looks (made smaller)") } else { format!("How {every} looks") }
        } else if range.len() == 1 {
            format!("How {span} looks")
        } else {
            format!("How {span} look")
        };
        // The part has exactly these pages, with the same text.
        if fingerprints(&dest)? != source_prints[range.clone()] {
            return Err(Error::Verify(format!("{name} does not have the right pages")));
        }
        pack.files.push(PackFile { name, mime: "application/pdf", bytes, what, kind: "pdf" });
    }
    Ok(())
}

/// Long edges the picture size may be set to.
pub const PICTURE_EDGES: std::ops::RangeInclusive<u32> = 600..=4000;

fn write_page_pictures(pdf_path: &Path, stem: &str, kind: DocKind, opts: &Options, out_dir: &Path, pack: &mut Pack) -> Result<()> {
    let edge = opts.picture_edge.unwrap_or(PICTURE_EDGE);
    if !PICTURE_EDGES.contains(&edge) {
        return Err(Error::Invalid(format!("the picture size must be {} to {} pixels", PICTURE_EDGES.start(), PICTURE_EDGES.end())));
    }
    let doc = Document::open(pdf_path)?;
    let n = doc.page_count()?;
    let word = if kind == DocKind::Pptx { "slide" } else { "page" };
    let (ext, mime) = if opts.png { ("png", "image/png") } else { ("jpg", "image/jpeg") };
    for i in 0..n {
        let page = doc.load_page(i)?;
        let b = page.bounds()?;
        let long = (b.x1 - b.x0).max(b.y1 - b.y0).max(1.0);
        let s = edge as f32 / long;
        let pix = page.to_pixmap(&Matrix::new_scale(s, s), &Colorspace::device_rgb(), false, true)?;
        let data = if opts.png {
            let mut v = Vec::new();
            pix.write_to(&mut v, ImageFormat::PNG)?;
            v
        } else {
            encode_jpeg(&pix, if edge > PICTURE_EDGE { 88 } else { 82 })?
        };
        let name = picture_name(stem, word, i as usize, n as usize, ext);
        fs::write(out_dir.join(&name), &data)?;
        let what = format!("Photo of {word} {}", i + 1);
        pack.files.push(PackFile { name, mime, bytes: data.len() as u64, what, kind: "picture" });
    }
    Ok(())
}

/// The pictures inside a Word or PowerPoint file, made a sensible size,
/// named by the slide they are on.
fn write_office_pictures(file: &Path, stem: &str, kind: DocKind, out_dir: &Path, pack: &mut Pack) -> Result<()> {
    let mut pkg = Package::open(file)?;
    let items = ooxml::items(file)?;
    let mut seen = BTreeMap::new();
    let mut n = 0;
    for item in items.iter().filter(|i| i.kind == "image") {
        let Some((part, rid)) = item.id.split_once('@') else { continue };
        let Some(rel) = pkg.rels(part)?.into_iter().find(|r| r.id == rid && !r.external) else { continue };
        let target = Package::target_of(part, &rel);
        if seen.contains_key(&target) || !pkg.exists(&target) {
            continue;
        }
        let bytes = pkg.read(&target)?;
        let Ok(image) = Image::from_bytes(&bytes) else { continue };
        let Ok(full) = image.to_pixmap() else { continue };
        let opaque = is_opaque(&full);
        let pix = draw_scaled(&image, PICTURE_EDGE, !opaque)?;
        let (data, ext, mime) = if opaque {
            (encode_jpeg(&pix, 85)?, "jpg", "image/jpeg")
        } else {
            let mut v = Vec::new();
            pix.write_to(&mut v, ImageFormat::PNG)?;
            (v, "png", "image/png")
        };
        n += 1;
        let place = match (kind, item.slide) {
            (DocKind::Pptx, Some(s)) => format!("slide {} ", s + 1),
            _ => String::new(),
        };
        let name = format!("{stem} - {place}picture {n}.{ext}");
        fs::write(out_dir.join(&name), &data)?;
        let what = format!("Picture on {}", if place.is_empty() { "the page".into() } else { place.trim().to_owned() });
        pack.files.push(PackFile { name, mime, bytes: data.len() as u64, what, kind: "picture" });
        seen.insert(target, ());
    }
    if n == 0 {
        pack.notes.push("There are no pictures inside this file.".into());
    }
    Ok(())
}


// ------------------------------------------------------------------ check

/// Every file is there, opens, and (except a page noted as too big) fits.
fn check(pack: &Pack, out_dir: &Path, max: u64) -> Result<()> {
    for f in &pack.files {
        let path = out_dir.join(&f.name);
        let len = fs::metadata(&path).map_err(|_| Error::Verify(format!("{} was not written", f.name)))?.len();
        if len == 0 || len != f.bytes {
            return Err(Error::Verify(format!("{} is not complete", f.name)));
        }
        match f.kind {
            "text" => {
                String::from_utf8(fs::read(&path)?).map_err(|_| Error::Verify(format!("{} is not readable text", f.name)))?;
                if len > max {
                    return Err(Error::Verify(format!("{} is too big", f.name)));
                }
            }
            "pdf" => {
                Document::open(path.as_path()).map_err(|_| Error::Verify(format!("{} does not open", f.name)))?;
            }
            _ => {
                Image::from_bytes(&fs::read(&path)?).map_err(|_| Error::Verify(format!("{} does not open", f.name)))?;
            }
        }
    }
    Ok(())
}
