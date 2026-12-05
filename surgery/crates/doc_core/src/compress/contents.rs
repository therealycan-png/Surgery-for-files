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
