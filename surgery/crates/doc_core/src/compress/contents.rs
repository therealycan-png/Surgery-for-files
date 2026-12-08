//! What a file is made of, by kind, so the app can say where the size is.

use std::fs;
use std::io::{BufReader, Read};
use std::path::Path;

use mupdf::pdf::PdfDocument;
use serde::Serialize;

use super::{human, is_name};
use crate::error::{Error, Result};

/// Bytes stored for each kind of content (as stored, compressed).
#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq, Eq)]
pub struct Contents {
    pub total: u64,
    pub pictures: u64,
    /// Videos and sounds.
    pub media: u64,
    pub fonts: u64,
    /// Files attached or embedded inside (spreadsheets in slides...).
    pub attachments: u64,
    pub other: u64,
}

/// Measures a PDF, Word or PowerPoint file.
pub fn contents(path: &Path) -> Result<Contents> {
    let total = fs::metadata(path)?.len();
    let mut head = [0u8; 4];
    BufReader::new(fs::File::open(path)?).read_exact(&mut head)?;
    let mut c = if head.starts_with(b"PK") { zip_contents(path)? } else { pdf_contents(path)? };
    c.total = total;
    let counted = c.pictures + c.media + c.fonts + c.attachments;
    c.other = total.saturating_sub(counted);
    Ok(c)
}

fn zip_contents(path: &Path) -> Result<Contents> {
    let mut zip = zip::ZipArchive::new(BufReader::new(fs::File::open(path)?))
        .map_err(|e| Error::Invalid(format!("could not read the file: {e}")))?;
    let mut c = Contents::default();
    for i in 0..zip.len() {
        let Ok(entry) = zip.by_index_raw(i) else { continue };
        let name = entry.name().to_ascii_lowercase();
        let size = entry.compressed_size();
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        let slot = if name.contains("/embeddings/") {
            &mut c.attachments
        } else if PICTURES.contains(&ext) {
            &mut c.pictures
        } else if MEDIA.contains(&ext) {
            &mut c.media
        } else if FONTS.contains(&ext) || name.contains("/fonts/") {
            &mut c.fonts
        } else {
            continue;
        };
        *slot += size;
    }
    Ok(c)
}

const PICTURES: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "tif", "tiff", "emf", "wmf", "wdp", "jxr", "svg", "webp", "heic"];
const MEDIA: &[&str] = &[
    "mp4", "m4v", "mov", "avi", "wmv", "mpg", "mpeg", "mkv", "webm", "3gp", "mp3", "m4a", "wav", "wma", "aac", "ogg", "flac", "mid", "midi",
];
const FONTS: &[&str] = &["odttf", "fntdata", "ttf", "otf", "woff", "woff2"];

fn pdf_contents(path: &Path) -> Result<Contents> {
    let doc = PdfDocument::open(path)?;
    let mut c = Contents::default();
    for num in 1..doc.count_objects()? as i32 {
        let Ok(obj) = doc.new_indirect(num, 0) else { continue };
        if !obj.is_stream().unwrap_or(false) {
            continue;
        }
        let size = obj.get_dict("Length").ok().flatten().and_then(|l| l.as_int().ok()).unwrap_or(0).max(0) as u64;
        let has = |k: &str| obj.get_dict(k).ok().flatten().is_some();
        let slot = if is_name(&obj, "Subtype", b"Image") {
            &mut c.pictures
        } else if is_name(&obj, "Type", b"EmbeddedFile") {
            &mut c.attachments
        } else if has("Length1")
            || has("Length2")
            || ["Type1C", "CIDFontType0C", "OpenType"].iter().any(|s| is_name(&obj, "Subtype", s.as_bytes()))
        {
            &mut c.fonts
        } else {
            continue;
        };
        *slot += size;
    }
    Ok(c)
}

impl Contents {
    /// One or two sentences on where the size is, for files over 2 MB.
    pub fn note(&self) -> Option<String> {
        if self.total < 2 << 20 {
            return None;
        }
        let mut parts = [
            ("pictures", self.pictures),
            ("video and sound", self.media),
            ("fonts", self.fonts),
            ("attached files", self.attachments),
            ("text, pages and the rest", self.other),
        ];
        parts.sort_by_key(|p| std::cmp::Reverse(p.1));
        let listed: Vec<String> = parts
            .iter()
            .filter(|(_, b)| *b >= 512 << 10 && *b * 20 >= self.total)
            .map(|(name, b)| format!("{name} {}", human(*b)))
            .collect();
        if listed.is_empty() {
            return None;
        }
        let mut s = format!("Inside it now: {}.", listed.join(", "));
        if self.media * 10 >= self.total * 3 {
            s.push_str(" Video and sound can't be made smaller here; to go further, take videos out of the file or shorten them.");
        } else if self.attachments * 10 >= self.total * 3 {
            s.push_str(" Files attached inside it are kept as they are.");
        }
        Some(s)
    }
}

/// One big thing inside a file.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct BigItem {
    /// "picture", "video and sound", "font" or "attached file".
    pub kind: &'static str,
    /// What it is, in words ("2400 × 1800 picture", "image3.png").
    pub label: String,
    pub size: u64,
    /// 1-based pages or slides that show it (empty when not known).
    pub pages: Vec<usize>,
}

/// Where a file's size is: the totals by kind and the biggest items.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct SizeReport {
    pub contents: Contents,
    pub largest: Vec<BigItem>,
}

/// How many of the biggest items the report lists.
const LARGEST: usize = 8;

/// Measures a file and lists its biggest items (largest first).
pub fn size_report(path: &Path) -> Result<SizeReport> {
    let contents = contents(path)?;
    let mut head = [0u8; 4];
    BufReader::new(fs::File::open(path)?).read_exact(&mut head)?;
    let mut largest = if head.starts_with(b"PK") { zip_largest(path)? } else { pdf_largest(path)? };
    largest.sort_by_key(|i| std::cmp::Reverse(i.size));
    // Only items worth talking about: at least 50 KB.
    largest.retain(|i| i.size >= 50 << 10);
    largest.truncate(LARGEST);
    Ok(SizeReport { contents, largest })
}

fn zip_largest(path: &Path) -> Result<Vec<BigItem>> {
    use crate::ooxml::package::Package;
    // Which slides (or the document) use each media part.
    let mut used: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
    if let Ok(slides) = crate::ooxml::slides(path) {
        if let Ok(mut pkg) = Package::open(path) {
            for s in &slides {
                for rel in pkg.rels(&s.part).unwrap_or_default() {
                    if !rel.external {
                        used.entry(Package::target_of(&s.part, &rel)).or_default().push(s.index + 1);
                    }
                }
            }
        }
    }
    let mut zip = zip::ZipArchive::new(BufReader::new(fs::File::open(path)?))
        .map_err(|e| Error::Invalid(format!("could not read the file: {e}")))?;
    let mut out = Vec::new();
    for i in 0..zip.len() {
        let Ok(entry) = zip.by_index_raw(i) else { continue };
        let name = entry.name().to_owned();
        let lower = name.to_ascii_lowercase();
        let ext = lower.rsplit_once('.').map_or("", |(_, e)| e);
        let kind = if lower.contains("/embeddings/") {
            "attached file"
        } else if PICTURES.contains(&ext) {
            "picture"
        } else if MEDIA.contains(&ext) {
            "video and sound"
        } else if FONTS.contains(&ext) || lower.contains("/fonts/") {
            "font"
        } else {
            continue;
        };
        let mut pages = used.get(&name).cloned().unwrap_or_default();
        pages.sort_unstable();
        pages.dedup();
        out.push(BigItem {
            kind,
            label: name.rsplit('/').next().unwrap_or(&name).to_owned(),
            size: entry.compressed_size(),
            pages,
        });
    }
    Ok(out)
}

fn pdf_largest(path: &Path) -> Result<Vec<BigItem>> {
    use mupdf::pdf::PdfObject;
    let doc = PdfDocument::open(path)?;
    // Pages that draw each picture (directly or inside a form, one level down).
    let mut used: std::collections::BTreeMap<i32, Vec<usize>> = Default::default();
    fn xobjects(res: &PdfObject, page: usize, depth: u8, used: &mut std::collections::BTreeMap<i32, Vec<usize>>) {
        let Ok(Some(xo)) = res.get_dict("XObject") else { return };
        let Ok(n) = xo.dict_len() else { return };
        for k in 0..n as i32 {
            let Ok(Some(v)) = xo.get_dict_val(k) else { continue };
            let Ok(num) = v.as_indirect() else { continue };
            if is_name(&v, "Subtype", b"Image") {
                used.entry(num).or_default().push(page);
            } else if depth < 2 {
                if let Ok(Some(inner)) = v.get_dict("Resources") {
                    xobjects(&inner, page, depth + 1, used);
                }
            }
        }
    }
    for p in 0..doc.page_count()? {
        let Ok(page) = doc.find_page(p) else { continue };
        if let Ok(Some(res)) = page.get_dict_inheritable("Resources") {
            xobjects(&res, p as usize + 1, 0, &mut used);
        }
    }
    let mut masks = std::collections::BTreeSet::new();
    for num in 1..doc.count_objects()? as i32 {
        let Ok(obj) = doc.new_indirect(num, 0) else { continue };
        if obj.is_stream().unwrap_or(false) && is_name(&obj, "Subtype", b"Image") {
            if let Ok(Some(m)) = obj.get_dict("SMask") {
                if let Ok(n) = m.as_indirect() {
                    masks.insert(n);
                }
            }
        }
    }
    let mut out = Vec::new();
    for num in 1..doc.count_objects()? as i32 {
        let Ok(obj) = doc.new_indirect(num, 0) else { continue };
        if !obj.is_stream().unwrap_or(false) {
            continue;
        }
        let size = obj.get_dict("Length").ok().flatten().and_then(|l| l.as_int().ok()).unwrap_or(0).max(0) as u64;
        let int = |k: &str| obj.get_dict(k).ok().flatten().and_then(|v| v.as_int().ok()).unwrap_or(0);
        let (kind, label) = if is_name(&obj, "Subtype", b"Image") {
            if masks.contains(&num) {
                // The see-through part of another picture: counted in the
                // totals, not listed on its own.
                continue;
            }
            ("picture", format!("{} × {} picture", int("Width"), int("Height")))
        } else if is_name(&obj, "Type", b"EmbeddedFile") {
            ("attached file", "Attached file".to_owned())
        } else if obj.get_dict("Length1").ok().flatten().is_some()
            || obj.get_dict("Length2").ok().flatten().is_some()
            || ["Type1C", "CIDFontType0C", "OpenType"].iter().any(|s| is_name(&obj, "Subtype", s.as_bytes()))
        {
            ("font", "Font".to_owned())
        } else {
            continue;
        };
        let mut pages = used.get(&num).cloned().unwrap_or_default();
        pages.sort_unstable();
        pages.dedup();
        out.push(BigItem { kind, label, size, pages });
    }
    Ok(out)
}
