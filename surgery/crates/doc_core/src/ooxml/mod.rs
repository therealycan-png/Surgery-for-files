//! Word (DOCX) and PowerPoint (PPTX) surgery, offline, in Rust.
//!
//! Edits change only the XML parts they must; every other part of the file
//! is copied byte for byte. Each result is checked before it is kept:
//! - the file reopens and every XML part in it is well formed;
//! - every part this edit did not touch is byte-identical to the original;
//! - the edit did what it says (replaced text is gone, the new text is
//!   there, slides are in the requested order, and so on).

pub mod ink;
pub mod package;
pub mod text;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use quick_xml::events::Event;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::safe_save::{write_verified, VerifiedOutput};
use package::{attr, esc, relative, Package};
use text::{placeholder_tokens, CellPos, Dialect, TextModel};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Docx,
    Pptx,
}

impl Kind {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Pptx => "pptx",
        }
    }
}

/// Word or PowerPoint? `None` for anything else.
pub fn kind(path: &Path) -> Option<Kind> {
    let mut pkg = Package::open(path).ok()?;
    let main = pkg.main_part().ok()?;
    if main.starts_with("word/") {
        Some(Kind::Docx)
    } else if main.starts_with("ppt/") {
        Some(Kind::Pptx)
    } else {
        None
    }
}

/// One editable thing in the document: a paragraph, a table cell, a slide
/// text, a speaker note, or a picture.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Item {
    /// Stable for this version of the file: `part#paragraph` or `part@relId`.
    pub id: String,
    /// paragraph, cell, header, footer, note-text (footnotes), slide, notes, image
    pub kind: &'static str,
    pub text: String,
    /// 0-based slide for PowerPoint items.
    pub slide: Option<usize>,
    pub cell: Option<CellPos>,
}

/// A slide, for the slide list.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Slide {
    pub index: usize,
    pub part: String,
    pub title: String,
    pub notes: String,
}

/// An edit to a Word or PowerPoint file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum OfficeEdit {
    /// Find and replace across the whole document (all text, headers,
    /// footers, footnotes, slides and notes), even across formatting.
    Replace {
        find: String,
        with: String,
        match_case: bool,
    },
    /// Replace one item's whole text (keeps its formatting).
    SetText { item: String, text: String },
    /// Fill `{{name}}` placeholders.
    Fill { values: BTreeMap<String, String> },
    /// PowerPoint: keep these slides (0-based), in this order.
    Slides { order: Vec<usize> },
    /// PowerPoint: replace a slide's speaker notes (lines become paragraphs).
    SetNotes { slide: usize, text: String },
    /// Swap a picture for the image file at `image` (png, jpg or jpeg).
    ReplaceImage { item: String, image: PathBuf },
    /// Word: add an empty copy of a table row after `after`.
    AddRow { table: usize, after: usize },
    /// Word: delete a table row (a table keeps at least one row).
    DeleteRow { table: usize, row: usize },
}

/// Every editable item, in reading order.
pub fn items(path: &Path) -> Result<Vec<Item>> {
    let mut pkg = Package::open(path)?;
    let mut out = Vec::new();
    for tp in text_parts(&mut pkg)? {
        let model = TextModel::parse(&pkg.read(&tp.part)?, tp.dialect)?;
        for p in 0..model.paras.len() {
            let text = model.para_text(p);
            if text.trim().is_empty() {
                continue;
            }
            let cell = model.paras[p].cell;
            out.push(Item {
                id: format!("{}#{p}", tp.part),
                kind: if cell.is_some() { "cell" } else { tp.kind },
                text,
                slide: tp.slide,
                cell,
            });
        }
        for (rid, name) in images_in(&pkg.read(&tp.part)?)? {
            out.push(Item {
                id: format!("{}@{rid}", tp.part),
                kind: "image",
                text: name,
                slide: tp.slide,
                cell: None,
            });
        }
    }
    Ok(out)
}

/// PowerPoint slides with titles and notes, in show order.
pub fn slides(path: &Path) -> Result<Vec<Slide>> {
    let mut pkg = Package::open(path)?;
    let pres = pkg.main_part()?;
    let mut out = Vec::new();
    for (i, part) in slide_parts(&mut pkg, &pres)?.into_iter().enumerate() {
        let model = TextModel::parse(&pkg.read(&part)?, Dialect::Drawing)?;
        let title = (0..model.paras.len())
            .map(|p| model.para_text(p))
            .find(|t| !t.trim().is_empty())
            .unwrap_or_default();
        let notes = match notes_part(&mut pkg, &part)? {
            Some(n) => notes_text(&TextModel::parse(&pkg.read(&n)?, Dialect::Drawing)?),
            None => String::new(),
        };
        out.push(Slide {
            index: i,
            part,
            title,
            notes,
        });
    }
    Ok(out)
}

/// `{{name}}` placeholders found anywhere in the document.
pub fn placeholders(path: &Path) -> Result<Vec<String>> {
    let mut seen = Vec::new();
    for item in items(path)? {
        for name in text::placeholders(&item.text) {
            if !seen.contains(&name) {
                seen.push(name);
            }
        }
    }
    Ok(seen)
}

/// Plain text of the whole document (for search checks and .txt export).
pub fn plain_text(path: &Path) -> Result<String> {
    Ok(items(path)?
        .into_iter()
        .filter(|i| i.kind != "image")
        .map(|i| i.text)
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Applies `edit`. Returns the checked result (or `None` when nothing needed
/// changing) and a sentence for the user.
pub fn apply(
    input: &Path,
    edit: &OfficeEdit,
    staging: &Path,
) -> Result<(Option<VerifiedOutput>, String)> {
    validate(edit)?;
    let ext = kind(input)
        .ok_or_else(|| Error::Invalid("this is not a Word or PowerPoint file".into()))?
        .ext();
    // Do the edit in memory first, to know whether anything changes.
    let mut pkg = Package::open(input)?;
    let (changes, summary) = perform(&mut pkg, edit)?;
    if changes == 0 {
        return Ok((None, summary));
    }
    let touched = pkg.touched();
    let expected = expectation(input, edit)?;
    let out = write_verified(
        staging,
        &format!(".{ext}"),
        |out| pkg.save(out),
        |out| verify(input, out, &touched, &expected),
    )?;
    Ok((Some(out), summary))
}

// ---------------------------------------------------------------------------

struct TextPart {
    part: String,
    dialect: Dialect,
    kind: &'static str,
    slide: Option<usize>,
}

/// The parts that carry editable text, in reading order.
fn text_parts(pkg: &mut Package) -> Result<Vec<TextPart>> {
    let main = pkg.main_part()?;
    let mut out = Vec::new();
    if main.starts_with("word/") {
        out.push(TextPart {
            part: main.clone(),
            dialect: Dialect::Word,
            kind: "paragraph",
            slide: None,
        });
        for rel in pkg.rels(&main)? {
            let kind = match rel.typ.rsplit('/').next().unwrap_or("") {
                "header" => "header",
                "footer" => "footer",
                "footnotes" | "endnotes" => "note-text",
                _ => continue,
            };
            let part = Package::target_of(&main, &rel);
            if pkg.exists(&part) {
                out.push(TextPart {
                    part,
                    dialect: Dialect::Word,
                    kind,
                    slide: None,
                });
            }
        }
    } else {
        for (i, slide) in slide_parts(pkg, &main)?.into_iter().enumerate() {
            let notes = notes_part(pkg, &slide)?;
            out.push(TextPart {
                part: slide,
                dialect: Dialect::Drawing,
                kind: "slide",
                slide: Some(i),
            });
            if let Some(n) = notes {
                out.push(TextPart {
                    part: n,
                    dialect: Dialect::Drawing,
                    kind: "notes",
                    slide: Some(i),
                });
            }
        }
    }
    Ok(out)
}

/// Slide parts in show order (from `p:sldIdLst`).
fn slide_parts(pkg: &mut Package, pres: &str) -> Result<Vec<String>> {
    let rels = pkg.rels(pres)?;
    let xml = pkg.read(pres)?;
    let mut reader = quick_xml::Reader::from_reader(xml.as_slice());
    let mut buf = Vec::new();
    let mut out = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).map_err(package::xml_err)? {
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == "p:sldId" => {
                if let Some(rid) = attr(&e, "r:id") {
                    if let Some(rel) = rels.iter().find(|r| r.id == rid) {
                        out.push(Package::target_of(pres, rel));
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

fn notes_part(pkg: &mut Package, slide: &str) -> Result<Option<String>> {
    Ok(pkg
        .rels(slide)?
        .into_iter()
        .find(|r| r.typ.ends_with("/notesSlide"))
        .map(|r| Package::target_of(slide, &r))
        .filter(|p| pkg.exists(p)))
}

/// Paragraph indices of the notes body placeholder.
fn notes_body_paras(model: &TextModel) -> Vec<usize> {
    let ev = model.events();
    let mut shape_start = None;
    let mut is_body = false;
    let mut ranges = Vec::new();
    for (i, e) in ev.iter().enumerate() {
        match e {
            Event::Start(s) if s.name().as_ref() == "p:sp" => {
                shape_start = Some(i);
                is_body = false;
            }
            Event::Empty(s) | Event::Start(s) if s.name().as_ref() == "p:ph" => {
                is_body = attr(s, "type").as_deref() == Some("body");
            }
            Event::End(s) if s.name().as_ref() == "p:sp" => {
                if let (Some(a), true) = (shape_start, is_body) {
                    ranges.push((a, i));
                }
                shape_start = None;
            }
            _ => {}
        }
    }
    ranges
        .into_iter()
        .flat_map(|(a, b)| model.paras_within(a, b))
        .collect()
}

fn notes_text(model: &TextModel) -> String {
    notes_body_paras(model)
        .into_iter()
        .map(|p| model.para_text(p))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// (relationship id, picture name) for each picture in a part.
fn images_in(xml: &[u8]) -> Result<Vec<(String, String)>> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    let mut last_name = String::new();
    loop {
        match reader.read_event_into(&mut buf).map_err(package::xml_err)? {
            Event::Empty(e) | Event::Start(e) => {
                let local = e.local_name();
                let local = local.as_ref();
                if local == "docPr" || local == "cNvPr" {
                    last_name = attr(&e, "descr")
                        .filter(|d| !d.trim().is_empty())
                        .or_else(|| attr(&e, "name"))
                        .unwrap_or_default();
                } else if local == "blip" {
                    if let Some(rid) = attr(&e, "r:embed") {
                        if !out.iter().any(|(r, _): &(String, String)| *r == rid) {
                            let name = if last_name.trim().is_empty() {
                                "Picture".to_owned()
                            } else {
                                last_name.clone()
                            };
                            out.push((rid, name));
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

fn validate(edit: &OfficeEdit) -> Result<()> {
    match edit {
        OfficeEdit::Replace { find, .. } if find.is_empty() => {
            Err(Error::Invalid("type what to find".into()))
        }
        OfficeEdit::Fill { values } if values.is_empty() => {
            Err(Error::Invalid("there is nothing to fill in".into()))
        }
        OfficeEdit::Slides { order } if order.is_empty() => Err(Error::Invalid(
            "a presentation must keep at least one slide".into(),
        )),
        OfficeEdit::ReplaceImage { image, .. } => match image
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("png" | "jpg" | "jpeg") => Ok(()),
            _ => Err(Error::Invalid("pick a PNG or JPEG picture".into())),
        },
        _ => Ok(()),
    }
}

/// Does the edit on the package in memory. Returns (number of changes, a
/// sentence for the user).
fn perform(pkg: &mut Package, edit: &OfficeEdit) -> Result<(usize, String)> {
    match edit {
        OfficeEdit::Replace {
            find,
            with,
            match_case,
        } => {
            let mut n = 0;
            for tp in text_parts(pkg)? {
                let mut m = TextModel::parse(&pkg.read(&tp.part)?, tp.dialect)?;
                n += m.replace_all(find, with, *match_case);
                if m.changed() {
                    pkg.write(&tp.part, m.to_bytes());
                }
            }
            Ok((
                n,
                if n == 0 {
                    format!("“{find}” was not found.")
                } else {
                    format!("Replaced {n} time{}.", if n == 1 { "" } else { "s" })
                },
            ))
        }
        OfficeEdit::SetText { item, text } => {
            let (part, p) = parse_item(item)?;
            let tp = text_parts(pkg)?
                .into_iter()
                .find(|t| t.part == part)
                .ok_or_else(gone)?;
            let mut m = TextModel::parse(&pkg.read(&part)?, tp.dialect)?;
            if p >= m.paras.len() {
                return Err(gone());
            }
            let changed = m.set_para_text(p, text);
            if changed {
                pkg.write(&part, m.to_bytes());
            }
            Ok((
                changed as usize,
                if changed {
                    "Text changed.".into()
                } else {
                    "The text is already like that.".into()
                },
            ))
        }
        OfficeEdit::Fill { values } => {
            let mut n = 0;
            for tp in text_parts(pkg)? {
                let mut m = TextModel::parse(&pkg.read(&tp.part)?, tp.dialect)?;
                for p in 0..m.paras.len() {
                    for (token, name) in placeholder_tokens(&m.para_text(p)) {
                        if let Some(v) = values.get(&name) {
                            n += m.replace_in_para(p, &token, v, true);
                        }
                    }
                }
                if m.changed() {
                    pkg.write(&tp.part, m.to_bytes());
                }
            }
            Ok((
                n,
                if n == 0 {
                    "None of those placeholders are in the document.".into()
                } else {
                    format!(
                        "Filled in {n} placeholder{}.",
                        if n == 1 { "" } else { "s" }
                    )
                },
            ))
        }
        OfficeEdit::Slides { order } => reorder_slides(pkg, order),
        OfficeEdit::SetNotes { slide, text } => set_notes(pkg, *slide, text),
        OfficeEdit::ReplaceImage { item, image } => replace_image(pkg, item, image),
        OfficeEdit::AddRow { table, after } => {
            table_edit(pkg, |m| m.add_row(*table, *after), "Added a row.")
        }
        OfficeEdit::DeleteRow { table, row } => {
            table_edit(pkg, |m| m.delete_row(*table, *row), "Deleted the row.")
        }
    }
}

fn table_edit(
    pkg: &mut Package,
    f: impl FnOnce(&mut TextModel) -> bool,
    done: &str,
) -> Result<(usize, String)> {
    let main = pkg.main_part()?;
    if !main.starts_with("word/") {
        return Err(Error::Invalid("tables can be edited in Word files".into()));
    }
    let mut m = TextModel::parse(&pkg.read(&main)?, Dialect::Word)?;
    if !f(&mut m) {
        return Err(Error::Invalid(
            "that table row does not exist (or it is the table's only row)".into(),
        ));
    }
    pkg.write(&main, m.to_bytes());
    Ok((1, done.into()))
}

fn reorder_slides(pkg: &mut Package, order: &[usize]) -> Result<(usize, String)> {
    let pres = pkg.main_part()?;
    if !pres.starts_with("ppt/") {
        return Err(Error::Invalid(
            "slides can be rearranged in PowerPoint files".into(),
        ));
    }
    let xml = pkg.read(&pres)?;
    // Collect the slide id elements in order.
    let mut reader = quick_xml::Reader::from_reader(xml.as_slice());
    let mut buf = Vec::new();
    let mut events: Vec<Event<'static>> = Vec::new();
    loop {
        let ev = reader.read_event_into(&mut buf).map_err(package::xml_err)?;
        if matches!(ev, Event::Eof) {
            break;
        }
        events.push(ev.into_owned());
        buf.clear();
    }
    let ids: Vec<usize> = (0..events.len())
        .filter(|&i| matches!(&events[i], Event::Empty(e) if e.name().as_ref() == "p:sldId"))
        .collect();
    let n = ids.len();
    let mut seen = BTreeSet::new();
    for &s in order {
        if s >= n || !seen.insert(s) {
            return Err(Error::Invalid(format!(
                "slide {} does not exist or is listed twice",
                s + 1
            )));
        }
    }
    if order.iter().copied().eq(0..n) {
        return Ok((0, "The slides are already in that order.".into()));
    }
    let kept: Vec<Event<'static>> = order.iter().map(|&s| events[ids[s]].clone()).collect();
    let removed_rids: Vec<String> = (0..n)
        .filter(|s| !order.contains(s))
        .filter_map(|s| match &events[ids[s]] {
            Event::Empty(e) => attr(e, "r:id"),
            _ => None,
        })
        .collect();
    let first = ids[0];
    let mut rebuilt: Vec<Event<'static>> = Vec::new();
    for (i, ev) in events.into_iter().enumerate() {
        if i == first {
            rebuilt.extend(kept.iter().cloned());
        }
        if !ids.contains(&i) {
            rebuilt.push(ev);
        }
    }
    let mut w = quick_xml::Writer::new(Vec::new());
    for ev in &rebuilt {
        w.write_event(ev.borrow())?;
    }
    pkg.write(&pres, w.into_inner());
    if !removed_rids.is_empty() {
        // Drop the relationships, then everything only they reached.
        let rels_path = package::rels_path(&pres);
        let bytes = pkg.read(&rels_path)?;
        let s = String::from_utf8(bytes).map_err(|_| Error::Invalid("bad rels".into()))?;
        let mut out = String::with_capacity(s.len());
        let mut rest = s.as_str();
        while let Some(a) = rest.find("<Relationship ") {
            let b = a
                + rest[a..]
                    .find("/>")
                    .ok_or_else(|| Error::Invalid("bad rels".into()))?
                + 2;
            let el = &rest[a..b];
            let drop = removed_rids
                .iter()
                .any(|r| el.contains(&format!("Id=\"{r}\"")));
            out.push_str(&rest[..a]);
            if !drop {
                out.push_str(el);
            }
            rest = &rest[b..];
        }
        out.push_str(rest);
        pkg.write(&rels_path, out.into_bytes());
        pkg.collect_garbage()?;
    }
    let dropped = n - order.len();
    Ok((
        1,
        if dropped > 0 {
            format!("Kept {} slides, removed {dropped}.", order.len())
        } else {
            "Slides rearranged.".into()
        },
    ))
}

fn set_notes(pkg: &mut Package, slide: usize, text: &str) -> Result<(usize, String)> {
    let pres = pkg.main_part()?;
    let slides = slide_parts(pkg, &pres)?;
    let part = slides
        .get(slide)
        .ok_or_else(|| Error::Invalid(format!("slide {} does not exist", slide + 1)))?
        .clone();
    let lines: Vec<&str> = text.lines().collect();
    let lines: Vec<&str> = if lines.is_empty() { vec![""] } else { lines };
    if let Some(np) = notes_part(pkg, &part)? {
        let mut m = TextModel::parse(&pkg.read(&np)?, Dialect::Drawing)?;
        if notes_text(&m) == text.trim() {
            return Ok((0, "The notes are already like that.".into()));
        }
        let body = notes_body_paras(&m);
        let (Some(&first), Some(&last)) = (body.first(), body.last()) else {
            return Err(Error::Invalid(
                "this slide's notes page has no text area".into(),
            ));
        };
        m.replace_paras_with_lines(first, last, &lines);
        pkg.write(&np, m.to_bytes());
        return Ok((1, "Speaker notes saved.".into()));
    }
    // No notes page yet: create one from the deck's notes master.
    let master = pkg
        .rels(&pres)?
        .into_iter()
        .find(|r| r.typ.ends_with("/notesMaster"))
        .map(|r| Package::target_of(&pres, &r))
        .ok_or_else(|| Error::Invalid("this presentation has no notes layout yet; add a note to any slide in PowerPoint once, then try again".into()))?;
    let mut n = 1;
    let np = loop {
        let p = format!("ppt/notesSlides/notesSlide{n}.xml");
        if !pkg.exists(&p) {
            break p;
        }
        n += 1;
    };
    let paras: String = lines
        .iter()
        .map(|l| {
            format!(
                "<a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t>{}</a:t></a:r></a:p>",
                esc(l)
            )
        })
        .collect();
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:notes xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp><p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes Placeholder 2\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"
    );
    pkg.write(&np, xml.into_bytes());
    pkg.add_rel(
        &np,
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster",
        &relative(&np, &master),
    )?;
    pkg.add_rel(
        &np,
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide",
        &relative(&np, &part),
    )?;
    pkg.add_rel(
        &part,
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide",
        &relative(&part, &np),
    )?;
    pkg.add_override(
        &np,
        "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml",
    )?;
    Ok((1, "Speaker notes added.".into()))
}

fn replace_image(pkg: &mut Package, item: &str, image: &Path) -> Result<(usize, String)> {
    let (part, rid) = item.split_once('@').ok_or_else(gone)?;
    let rel = pkg
        .rels(part)?
        .into_iter()
        .find(|r| r.id == rid)
        .ok_or_else(gone)?;
    let old = Package::target_of(part, &rel);
    let bytes = std::fs::read(image)?;
    let ext = image
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    let ext = if ext == "jpg" { "jpeg".to_owned() } else { ext };
    let media_dir = old.rsplit_once('/').map_or("media", |(d, _)| d).to_owned();
    let mut n = 1;
    let new_part = loop {
        let p = format!("{media_dir}/surgery-image{n}.{ext}");
        if !pkg.exists(&p) {
            break p;
        }
        n += 1;
    };
    pkg.write(&new_part, bytes);
    pkg.ensure_default_type(
        &ext,
        if ext == "png" {
            "image/png"
        } else {
            "image/jpeg"
        },
    )?;
    pkg.set_rel_target(part, rid, &relative(part, &new_part))?;
    pkg.collect_garbage()?;
    Ok((1, "Picture replaced.".into()))
}

fn parse_item(item: &str) -> Result<(String, usize)> {
    let (part, p) = item.rsplit_once('#').ok_or_else(gone)?;
    Ok((part.to_owned(), p.parse().map_err(|_| gone())?))
}

fn gone() -> Error {
    Error::Invalid("that part of the document has changed; reopen the list and try again".into())
}

// ---- checks ----

/// What the result must show, worked out from the input before saving.
enum Expect {
    TextGone {
        find: String,
        match_case: bool,
        with: String,
    },
    ItemText {
        item: String,
        text: String,
    },
    NoPlaceholders(Vec<String>),
    SlideTitles(Vec<String>),
    Notes {
        slide: usize,
        text: String,
    },
    ImageBytes {
        item: String,
        image: PathBuf,
    },
    RowDelta {
        table: usize,
        delta: isize,
        before: usize,
    },
}

fn expectation(input: &Path, edit: &OfficeEdit) -> Result<Expect> {
    Ok(match edit {
        OfficeEdit::Replace {
            find,
            with,
            match_case,
        } => Expect::TextGone {
            find: find.clone(),
            match_case: *match_case,
            with: with.clone(),
        },
        OfficeEdit::SetText { item, text } => Expect::ItemText {
            item: item.clone(),
            text: text.clone(),
        },
        OfficeEdit::Fill { values } => Expect::NoPlaceholders(values.keys().cloned().collect()),
        OfficeEdit::Slides { order } => {
            let all = slides(input)?;
            Expect::SlideTitles(order.iter().map(|&i| all[i].title.clone()).collect())
        }
        OfficeEdit::SetNotes { slide, text } => Expect::Notes {
            slide: *slide,
            text: text.trim().to_owned(),
        },
        OfficeEdit::ReplaceImage { item, image } => Expect::ImageBytes {
            item: item.clone(),
            image: image.clone(),
        },
        OfficeEdit::AddRow { table, .. } => Expect::RowDelta {
            table: *table,
            delta: 1,
            before: rows_in(input, *table)?,
        },
        OfficeEdit::DeleteRow { table, .. } => Expect::RowDelta {
            table: *table,
            delta: -1,
            before: rows_in(input, *table)?,
        },
    })
}

fn rows_in(path: &Path, table: usize) -> Result<usize> {
    let mut pkg = Package::open(path)?;
    let main = pkg.main_part()?;
    let m = TextModel::parse(&pkg.read(&main)?, Dialect::Word)?;
    Ok(m.rows.iter().filter(|r| r.table == table).count())
}

fn verify(input: &Path, out: &Path, touched: &BTreeSet<String>, expect: &Expect) -> Result<()> {
    let bad = |m: String| Err(Error::Verify(m));
    // 1. Every part opens and every XML part is well formed.
    let mut before = zip::ZipArchive::new(std::fs::File::open(input)?)
        .map_err(|e| Error::Verify(e.to_string()))?;
    let mut after = zip::ZipArchive::new(std::fs::File::open(out)?)
        .map_err(|e| Error::Verify(format!("the result does not open: {e}")))?;
    for i in 0..after.len() {
        let mut f = after
            .by_index(i)
            .map_err(|e| Error::Verify(e.to_string()))?;
        let name = f.name().to_owned();
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut f, &mut data)
            .map_err(|e| Error::Verify(format!("{name} is damaged: {e}")))?;
        if name.ends_with(".xml") || name.ends_with(".rels") {
            let mut r = quick_xml::Reader::from_reader(data.as_slice());
            let mut buf = Vec::new();
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(Event::Eof) => break,
                    Ok(_) => {}
                    Err(e) => return bad(format!("{name} is not valid XML: {e}")),
                }
                buf.clear();
            }
        }
    }
    // 2. Untouched parts are byte-identical.
    for i in 0..before.len() {
        let (name, crc, size) = {
            let f = before
                .by_index_raw(i)
                .map_err(|e| Error::Verify(e.to_string()))?;
            (f.name().to_owned(), f.crc32(), f.size())
        };
        if touched.contains(&name) {
            continue;
        }
        match after.by_name(&name) {
            Ok(f) if f.crc32() == crc && f.size() == size => {}
            Ok(_) => return bad(format!("{name} changed but should not have")),
            Err(_) => return bad(format!("{name} went missing")),
        }
    }
    // 3. The edit did what it says.
    match expect {
        Expect::TextGone {
            find,
            match_case,
            with,
        } => {
            let text = plain_text(out)?;
            let found = if *match_case {
                text.contains(find.as_str())
            } else {
                text.to_lowercase().contains(&find.to_lowercase())
            };
            let replacement_contains_find = if *match_case {
                with.contains(find.as_str())
            } else {
                with.to_lowercase().contains(&find.to_lowercase())
            };
            if found && !replacement_contains_find {
                return bad(format!("“{find}” is still in the document"));
            }
        }
        Expect::ItemText { item, text } => {
            let have = items(out)?
                .into_iter()
                .find(|i| &i.id == item)
                .map(|i| i.text)
                .unwrap_or_default();
            if have != *text && !(text.trim().is_empty() && have.is_empty()) {
                return bad("the new text did not end up in the document".into());
            }
        }
        Expect::NoPlaceholders(names) => {
            let left = placeholders(out)?;
            if let Some(n) = names.iter().find(|n| left.contains(n)) {
                return bad(format!(
                    "the placeholder {{{{{n}}}}} is still in the document"
                ));
            }
        }
        Expect::SlideTitles(titles) => {
            let have: Vec<String> = slides(out)?.into_iter().map(|s| s.title).collect();
            if &have != titles {
                return bad("the slides are not in the requested order".into());
            }
        }
        Expect::Notes { slide, text } => {
            let have = slides(out)?
                .get(*slide)
                .map(|s| s.notes.clone())
                .unwrap_or_default();
            if have != *text {
                return bad("the speaker notes did not save".into());
            }
        }
        Expect::ImageBytes { item, image } => {
            let (part, rid) = item.split_once('@').ok_or_else(gone)?;
            let mut pkg = Package::open(out)?;
            let rel = pkg
                .rels(part)?
                .into_iter()
                .find(|r| r.id == rid)
                .ok_or_else(|| Error::Verify("the picture link went missing".into()))?;
            if pkg.read(&Package::target_of(part, &rel))? != std::fs::read(image)? {
                return bad("the new picture is not in the document".into());
            }
        }
        Expect::RowDelta {
            table,
            delta,
            before,
        } => {
            let now = rows_in(out, *table)? as isize;
            if now != *before as isize + delta {
                return bad("the table row change did not happen".into());
            }
        }
    }
    Ok(())
}
