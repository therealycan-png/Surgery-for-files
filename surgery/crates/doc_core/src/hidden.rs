//! Hidden information: the details a file carries that nobody sees on the
//! page (author, company, editing app, attached files, scripts), and taking
//! them out before sending a file to someone.

use std::path::Path;

use mupdf::pdf::{PdfDocument, PdfObject};
use quick_xml::events::Event;
use serde::Serialize;

use crate::error::{Error, Result};
use crate::ooxml::{self, package::Package};
use crate::pdf::{expect_pages, fingerprints, save};
use crate::safe_save::{write_verified, VerifiedOutput};

/// One hidden detail.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Detail {
    /// What it is, in words ("Author", "Attached files").
    pub label: String,
    /// Its value, shortened ("Jane Doe", "2 files").
    pub value: String,
}

/// The hidden details in a PDF, Word or PowerPoint file.
pub fn find(path: &Path) -> Result<Vec<Detail>> {
    if ooxml::kind(path).is_some() {
        office_find(path)
    } else {
        pdf_find(&PdfDocument::open(path)?)
    }
}

/// Takes every hidden detail out. `None` when there was nothing to take.
/// Pages, text and pictures stay exactly as they were.
pub fn remove(path: &Path, staging: &Path) -> Result<Option<(VerifiedOutput, usize)>> {
    let found = find(path)?;
    if found.is_empty() {
        return Ok(None);
    }
    let out = match ooxml::kind(path) {
        Some(kind) => office_remove(path, kind.ext(), staging)?,
        None => pdf_remove(path, staging)?,
    };
    Ok(Some((out, found.len())))
}

fn short(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > 80 {
        format!("{}…", s.chars().take(79).collect::<String>())
    } else {
        s
    }
}

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

// -------------------------------------------------------------------- PDF

const INFO_NAMES: &[(&str, &str)] = &[
    ("Title", "Title"),
    ("Author", "Author"),
    ("Subject", "Subject"),
    ("Keywords", "Keywords"),
    ("Creator", "Made with"),
    ("Producer", "Saved by"),
    ("CreationDate", "Created"),
    ("ModDate", "Last changed"),
];

fn dict(obj: &PdfObject, key: &str) -> Option<PdfObject> {
    obj.get_dict(key).ok().flatten().filter(|v| !v.is_null().unwrap_or(true))
}

/// Entries in a name tree (attached files, scripts).
fn tree_count(node: &PdfObject, depth: u8) -> usize {
    if depth > 16 {
        return 0;
    }
    let mut n = dict(node, "Names").and_then(|a| a.len().ok()).unwrap_or(0) / 2;
    if let Some(kids) = dict(node, "Kids") {
        for i in 0..kids.len().unwrap_or(0) as i32 {
            if let Ok(Some(k)) = kids.get_array(i) {
                n += tree_count(&k, depth + 1);
            }
        }
    }
    n
}

fn is_script(action: &PdfObject) -> bool {
    matches!(dict(action, "S").and_then(|s| s.as_name().ok()), Some(n) if n == b"JavaScript")
}

fn pdf_find(doc: &PdfDocument) -> Result<Vec<Detail>> {
    let mut out = Vec::new();
    let trailer = doc.trailer()?;
    if let Some(info) = dict(&trailer, "Info") {
        for (key, label) in INFO_NAMES {
            let Some(v) = dict(&info, key) else { continue };
            let text = v.as_string().unwrap_or_default();
            let text = if key.ends_with("Date") { pdf_date(&text) } else { short(&text) };
            if !text.is_empty() {
                out.push(Detail { label: (*label).into(), value: text });
            }
        }
        // Other entries some apps add (company, source file...).
        let n = info.dict_len().unwrap_or(0);
        for i in 0..n as i32 {
            let Ok(Some(k)) = info.get_dict_key(i) else { continue };
            let key = String::from_utf8_lossy(&k.as_name().unwrap_or_default()).into_owned();
            if INFO_NAMES.iter().any(|(n, _)| *n == key) || key == "Trapped" {
                continue;
            }
            let text = info.get_dict_val(i).ok().flatten().and_then(|v| v.as_string().ok()).map(|s| short(&s)).unwrap_or_default();
            if !text.is_empty() {
                out.push(Detail { label: key, value: text });
            }
        }
    }
    let catalog = doc.catalog()?;
    if let Some(m) = dict(&catalog, "Metadata") {
        let size = m.read_raw_stream().map(|b| b.len()).unwrap_or(0);
        out.push(Detail { label: "Details for other apps (XMP)".into(), value: crate::compress::human(size as u64) });
    }
    if dict(&catalog, "PieceInfo").is_some() {
        out.push(Detail { label: "Editing app data".into(), value: "Saved by the app that made it".into() });
    }
    let names = dict(&catalog, "Names");
    if let Some(files) = names.as_ref().and_then(|n| dict(n, "EmbeddedFiles")) {
        let n = tree_count(&files, 0).max(1);
        out.push(Detail { label: "Attached files".into(), value: plural(n, "file") });
    }
    let mut scripts = names.as_ref().and_then(|n| dict(n, "JavaScript")).map(|j| tree_count(&j, 0).max(1)).unwrap_or(0);
    if dict(&catalog, "OpenAction").is_some_and(|a| is_script(&a)) {
        scripts += 1;
    }
    if dict(&catalog, "AA").is_some() {
        scripts += 1;
    }
    if scripts > 0 {
        out.push(Detail { label: "Scripts".into(), value: format!("{} that run when the file opens or closes", plural(scripts, "script")) });
    }
    Ok(out)
}

/// `D:20240131120000+08'00'` → `2024-01-31 12:00`.
fn pdf_date(s: &str) -> String {
    let d: String = s.trim_start_matches("D:").chars().take_while(char::is_ascii_digit).collect();
    if d.len() >= 12 {
        format!("{}-{}-{} {}:{}", &d[0..4], &d[4..6], &d[6..8], &d[8..10], &d[10..12])
    } else if d.len() >= 8 {
        format!("{}-{}-{}", &d[0..4], &d[4..6], &d[6..8])
    } else {
        short(s)
    }
}

fn pdf_remove(input: &Path, staging: &Path) -> Result<VerifiedOutput> {
    let expected = fingerprints(input)?;
    write_verified(
        staging,
        ".pdf",
        |out| {
            let doc = PdfDocument::open(input)?;
            doc.trailer()?.dict_delete("Info")?;
            let mut catalog = doc.catalog()?;
            catalog.dict_delete("Metadata")?;
            catalog.dict_delete("PieceInfo")?;
            catalog.dict_delete("AA")?;
            if dict(&catalog, "OpenAction").is_some_and(|a| is_script(&a)) {
                catalog.dict_delete("OpenAction")?;
            }
            if let Some(mut names) = dict(&catalog, "Names") {
                names.dict_delete("EmbeddedFiles")?;
                names.dict_delete("JavaScript")?;
            }
            save(&doc, out)
        },
        |out| {
            expect_pages(out, &expected)?;
            let left = pdf_find(&PdfDocument::open(out)?)?;
            if let Some(d) = left.first() {
                return Err(Error::Verify(format!("{} is still in the file", d.label)));
            }
            Ok(())
        },
    )
}

// ----------------------------------------------------------------- Office

const CORE: &str = "docProps/core.xml";
const APP: &str = "docProps/app.xml";
const CUSTOM: &str = "docProps/custom.xml";

/// app.xml entries that name people or places.
const APP_PERSONAL: &[(&str, &str)] = &[
    ("Company", "Company"),
    ("Manager", "Manager"),
    ("Template", "Template"),
    ("HyperlinkBase", "Link base"),
    ("TotalTime", "Editing time (minutes)"),
];

fn core_label(local: &str) -> String {
    match local {
        "creator" => "Author",
        "lastModifiedBy" => "Last saved by",
        "title" => "Title",
        "subject" => "Subject",
        "keywords" => "Keywords",
        "description" => "Comments",
        "category" => "Category",
        "contentStatus" => "Status",
        "lastPrinted" => "Last printed",
        "created" => "Created",
        "modified" => "Last changed",
        "revision" => "Times saved",
        "language" => "Language",
        "identifier" => "Identifier",
        "version" => "Version",
        other => other,
    }
    .into()
}

/// The top-level children of `xml`'s root: (local name, text, byte span).
fn children(xml: &[u8]) -> Result<Vec<(String, String, std::ops::Range<usize>)>> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let mut out = Vec::new();
    let mut current: Option<(String, String, usize)> = None;
    loop {
        let before = reader.buffer_position() as usize;
        let ev = reader.read_event_into(&mut buf).map_err(ooxml::package::xml_err)?;
        let after = reader.buffer_position() as usize;
        match ev {
            Event::Start(e) => {
                depth += 1;
                if depth == 2 {
                    let local = e.local_name().into_inner().to_owned();
                    // Custom properties carry their name in an attribute.
                    let local = ooxml::package::attr(&e, "name").unwrap_or(local);
                    current = Some((local, String::new(), before));
                }
            }
            Event::Empty(e) => {
                if depth == 1 {
                    let local = e.local_name().into_inner().to_owned();
                    out.push((local, String::new(), before..after));
                }
            }
            Event::Text(t) => {
                if let Some(c) = current.as_mut() {
                    c.1.push_str(&t.xml10_content());
                }
            }
            Event::GeneralRef(r) => {
                if let Some(c) = current.as_mut() {
                    if let Ok(Some(ch)) = r.resolve_char_ref() {
                        c.1.push(ch);
                    } else if let Some(s) = quick_xml::escape::resolve_predefined_entity(&r) {
                        c.1.push_str(s);
                    }
                }
            }
            Event::End(_) => {
                if depth == 2 {
                    if let Some((name, text, start)) = current.take() {
                        out.push((name, text.trim().to_owned(), start..after));
                    }
                }
                depth = depth.saturating_sub(1);
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

/// `xml` without the given top-level children.
fn without(xml: &[u8], drop: &[std::ops::Range<usize>]) -> Vec<u8> {
    let mut out = Vec::with_capacity(xml.len());
    let mut at = 0;
    for r in drop {
        out.extend_from_slice(&xml[at..r.start]);
        at = r.end;
    }
    out.extend_from_slice(&xml[at..]);
    out
}

fn office_find(path: &Path) -> Result<Vec<Detail>> {
    let mut pkg = Package::open(path)?;
    let mut out = Vec::new();
    if pkg.exists(CORE) {
        for (name, text, _) in children(&pkg.read(CORE)?)? {
            if !text.is_empty() {
                let value = if matches!(name.as_str(), "created" | "modified" | "lastPrinted") {
                    text.replace('T', " ").trim_end_matches('Z').chars().take(16).collect()
                } else {
                    short(&text)
                };
                out.push(Detail { label: core_label(&name), value });
            }
        }
    }
    if pkg.exists(APP) {
        for (name, text, _) in children(&pkg.read(APP)?)? {
            if let Some((_, label)) = APP_PERSONAL.iter().find(|(n, _)| *n == name) {
                if !text.is_empty() && !(name == "TotalTime" && text == "0") {
                    out.push(Detail { label: (*label).into(), value: short(&text) });
                }
            }
        }
    }
    if pkg.exists(CUSTOM) {
        for (name, text, _) in children(&pkg.read(CUSTOM)?)? {
            out.push(Detail { label: format!("Custom: {name}"), value: short(&text) });
        }
    }
    Ok(out)
}

fn office_remove(input: &Path, ext: &str, staging: &Path) -> Result<VerifiedOutput> {
    let mut pkg = Package::open(input)?;
    for part in [CORE, CUSTOM] {
        if pkg.exists(part) {
            let xml = pkg.read(part)?;
            let drop: Vec<_> = children(&xml)?.into_iter().map(|c| c.2).collect();
            pkg.write(part, without(&xml, &drop));
        }
    }
    if pkg.exists(APP) {
        let xml = pkg.read(APP)?;
        let drop: Vec<_> = children(&xml)?
            .into_iter()
            .filter(|c| APP_PERSONAL.iter().any(|(n, _)| *n == c.0))
            .map(|c| c.2)
            .collect();
        pkg.write(APP, without(&xml, &drop));
    }
    let text = ooxml::plain_text(input)?;
    write_verified(
        staging,
        &format!(".{ext}"),
        |out| pkg.save(out),
        |out| {
            if ooxml::plain_text(out)? != text {
                return Err(Error::Verify("the text changed".into()));
            }
            if let Some(d) = office_find(out)?.first() {
                return Err(Error::Verify(format!("{} is still in the file", d.label)));
            }
            Ok(())
        },
    )
}
