//! Editing the text of a PDF in place, like text boxes in a design app.
//!
//! [`text_lines`] lists every line of text on a page with its box, font,
//! size and colour. [`apply`] replaces lines (or adds new text): the old
//! line's letters are removed from the page (the background, pictures and
//! drawings under them stay), then the new text is drawn in the closest
//! standard font (Helvetica, Times or Courier, bold or italic as needed),
//! at the size and colour asked for, wrapped to the box width.
//!
//! The check afterwards proves that every other word on the page is still
//! there, in the same place, that the old text is gone, and that the new text
//! reads back exactly. Other pages must be unchanged.

use std::collections::BTreeMap;
use std::path::Path;

use mupdf::pdf::{
    InsertFontOptions, PdfDocument, PdfRedactImageMethod, PdfRedactLineArtMethod,
    PdfRedactOptions, PdfRedactTextMethod,
};
use mupdf::{Document, Font, Matrix, Point, Rect, TextExtractOptions, TextPageFlags};
use serde::{Deserialize, Serialize};

use super::{expect_pages_except, fingerprints, save};
use crate::error::{Error, Result};
use crate::safe_save::{write_verified, VerifiedOutput};

/// Line spacing, as a multiple of the font size.
pub const LINE_GAP: f32 = 1.2;
const MIN_SIZE: f32 = 2.0;
const MAX_SIZE: f32 = 400.0;

/// Font family of a line, as close as the standard fonts get.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    #[default]
    Sans,
    Serif,
    Mono,
}

/// One line of text on a page, in page points (top-left origin).
#[derive(Clone, Debug, Serialize)]
pub struct TextLine {
    pub rect: [f32; 4],
    /// Distance from the top of `rect` to the baseline.
    pub ascent: f32,
    pub text: String,
    pub size: f32,
    pub color: [f32; 3],
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
    /// The font the PDF uses, for showing to the user.
    pub font: String,
}

/// One change: replace a line (or add text when `from` is empty).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextEdit {
    pub page: usize,
    /// Box of the original line to take away. `None` adds new text.
    #[serde(default)]
    pub from: Option<[f32; 4]>,
    /// The new text; empty deletes the line. Line breaks are kept.
    pub text: String,
    /// Left and top of the new text box.
    pub at: [f32; 2],
    /// Box width: longer text wraps onto more lines. 0 means no wrapping.
    #[serde(default)]
    pub width: f32,
    pub size: f32,
    pub color: [f32; 3],
    #[serde(default)]
    pub family: Family,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    /// Distance from the top of the box to the first baseline. Defaults to
    /// what the font needs.
    #[serde(default)]
    pub ascent: Option<f32>,
}

/// Every horizontal line of text on `page` (0-based).
pub fn text_lines(path: &Path, page: usize) -> Result<Vec<TextLine>> {
    let doc = Document::open(path)?;
    let index = page_index(&doc, page)?;
    let tp = doc.load_page(index)?.to_text_page(TextPageFlags::empty())?;
    // The JSON form has each line's font; the line walk has its colours and
    // letters. Both list the same lines in the same order.
    let json: serde_json::Value = serde_json::from_str(&tp.to_json(1.0)?)
        .map_err(|e| Error::Invalid(format!("could not read the page's text: {e}")))?;
    let fonts: Vec<&serde_json::Value> = json["blocks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "text")
        .flat_map(|b| b["lines"].as_array().into_iter().flatten())
        .collect();
    let mut out = Vec::new();
    let mut i = 0;
    for block in tp.blocks() {
        if block.r#type() != mupdf::text_page::TextBlockType::Text {
            continue;
        }
        for line in block.lines() {
            let info = fonts.get(i).copied();
            i += 1;
            let chars: Vec<_> = line.chars().collect();
            let Some(first) = chars.first() else { continue };
            let text: String = chars.iter().filter_map(|c| c.char()).collect();
            let q = first.quad();
            let horizontal = (q.ul.y - q.ur.y).abs() < 0.5 && q.ur.x > q.ul.x;
            if text.trim().is_empty() || !horizontal || line.wmode() != mupdf::WriteMode::Horizontal {
                continue;
            }
            let b = line.bounds();
            let font = info.map(|f| &f["font"]);
            let name = font
                .and_then(|f| f["name"].as_str())
                .unwrap_or("")
                .to_owned();
            let family = match font.and_then(|f| f["family"].as_str()) {
                Some("serif") => Family::Serif,
                Some("monospace") => Family::Mono,
                _ => guess_family(&name),
            };
            let lower = name.to_ascii_lowercase();
            let bold = font.and_then(|f| f["weight"].as_str()) == Some("bold")
                || lower.contains("bold")
                || lower.contains("black")
                || lower.contains("heavy");
            let italic = font.and_then(|f| f["style"].as_str()) == Some("italic")
                || lower.contains("italic")
                || lower.contains("oblique");
            let argb = first.argb();
            let channel = |shift: u32| ((argb >> shift) & 0xFF) as f32 / 255.0;
            out.push(TextLine {
                rect: [b.x0, b.y0, b.x1, b.y1],
                ascent: (first.origin().y - b.y0).max(0.0),
                text: text.trim_end().to_owned(),
                size: first.size(),
                color: [channel(16), channel(8), channel(0)],
                family,
                bold,
                italic,
                font: clean_font_name(&name),
            });
        }
    }
    Ok(out)
}

/// Applies `edits` and returns the checked result. `input` is only read.
pub fn apply(input: &Path, edits: &[TextEdit], staging: &Path) -> Result<VerifiedOutput> {
    if edits.is_empty() {
        return Err(Error::Invalid("there is no text change to make".into()));
    }
    let source = fingerprints(input)?;
    let mut by_page: BTreeMap<usize, Vec<&TextEdit>> = BTreeMap::new();
    for e in edits {
        if e.page >= source.len() {
            return Err(Error::Invalid(format!("page {} does not exist", e.page + 1)));
        }
        if !(MIN_SIZE..=MAX_SIZE).contains(&e.size) {
            return Err(Error::Invalid(format!(
                "text size must be between {MIN_SIZE} and {MAX_SIZE}"
            )));
        }
        if e.from.is_none() && e.text.trim().is_empty() {
            return Err(Error::Invalid("the new text box is empty".into()));
        }
        encode(&e.text)?; // refuse letters the standard fonts lack, up front
        by_page.entry(e.page).or_default().push(e);
    }
    let pages: Vec<usize> = by_page.keys().copied().collect();

    // What the check expects: other words stay, the new words appear.
    let before = Document::open(input)?;
    let mut expect = BTreeMap::new();
    for (&p, list) in &by_page {
        let words = before
            .load_page(p as i32)?
            .words(TextExtractOptions::default())?;
        let kept: Vec<Word> = words
            .iter()
            .filter(|w| !list.iter().any(|e| e.from.is_some_and(|r| inside(&w.bounds, r))))
            .map(Word::from)
            .collect();
        let mut new_words: Vec<String> = list
            .iter()
            .flat_map(|e| e.text.split_whitespace().map(str::to_owned))
            .collect();
        new_words.sort();
        expect.insert(p, (kept, new_words));
    }

    write_verified(
        staging,
        ".pdf",
        |out| {
            let mut pdf = PdfDocument::open(input)?;
            for (&p, list) in &by_page {
                let mut page = pdf.load_pdf_page(p as i32)?;
                // 1. Take the old letters away. Only text goes: the
                //    background, pictures and lines under it stay.
                let mut removing = false;
                for r in list.iter().filter_map(|e| e.from) {
                    page.add_redact_annotation(removal_box(r))?;
                    removing = true;
                }
                if removing {
                    page.apply_redactions_with_options(PdfRedactOptions {
                        black_boxes: false,
                        image_method: PdfRedactImageMethod::None,
                        line_art: PdfRedactLineArtMethod::None,
                        text: PdfRedactTextMethod::Remove,
                    })?;
                }
                // 2. Draw the new text.
                let to_user = page
                    .ctm()?
                    .invert()
                    .ok_or_else(|| Error::Invalid("this page cannot be mapped".into()))?;
                let mut stream = String::new();
                for e in list.iter().filter(|e| !e.text.trim().is_empty()) {
                    let base = base14(e.family, e.bold, e.italic);
                    let (res, _, _) =
                        page.insert_font(&mut pdf, &InsertFontOptions::new(base))?;
                    stream.push_str(&draw(e, &res, &Font::new(base)?, &to_user)?);
                }
                if !stream.is_empty() {
                    page.insert_contents(&mut pdf, stream.as_bytes(), true)?;
                }
                page.update()?;
            }
            save(&pdf, out)
        },
        |out| {
            expect_pages_except(out, &source, &pages)?;
            let after = Document::open(out)?;
            for (&p, (kept, new_words)) in &expect {
                let mut words: Vec<Word> = after
                    .load_page(p as i32)?
                    .words(TextExtractOptions::default())?
                    .iter()
                    .map(Word::from)
                    .collect();
                for k in kept {
                    let Some(i) = words.iter().position(|w| w.same(k)) else {
                        return Err(Error::Verify(format!(
                            "other text on page {} would have changed (\"{}\"), so nothing was changed",
                            p + 1,
                            k.text
                        )));
                    };
                    words.swap_remove(i);
                }
                let mut got: Vec<String> = words.into_iter().map(|w| w.text).collect();
                got.sort();
                if &got != new_words {
                    return Err(Error::Verify(format!(
                        "the text on page {} did not come out as typed, so nothing was changed",
                        p + 1
                    )));
                }
            }
            Ok(())
        },
    )
}

/// The PDF drawing commands for one text box.
fn draw(e: &TextEdit, res: &str, font: &Font, to_user: &Matrix) -> Result<String> {
    let lines = wrap(&e.text, e.width, e.size, font)?;
    let ascent = e.ascent.unwrap_or(font.ascender() * e.size);
    let [r, g, b] = e.color.map(|c| c.clamp(0.0, 1.0));
    let mut s = format!("q BT /{res} 1 Tf {r:.3} {g:.3} {b:.3} rg\n");
    for (i, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let base = e.at[1] + ascent + i as f32 * e.size * LINE_GAP;
        // The text's own axes, mapped into the page's PDF coordinates (this
        // also handles turned pages).
        let map = |x: f32, y: f32| to_user.clone() * Point::new(x, y);
        let o = map(e.at[0], base);
        let x = map(e.at[0] + e.size, base);
        let y = map(e.at[0], base - e.size);
        s.push_str(&format!(
            "{:.4} {:.4} {:.4} {:.4} {:.3} {:.3} Tm <{}> Tj\n",
            x.x - o.x,
            x.y - o.y,
            y.x - o.x,
            y.y - o.y,
            o.x,
            o.y,
            hex(&encode(line)?)
        ));
    }
    s.push_str("ET Q\n");
    Ok(s)
}

/// How wide `text` is at `size`, in points.
pub fn text_width(text: &str, size: f32, font: &Font) -> Result<f32> {
    let mut w = 0.0;
    for c in text.chars() {
        let g = font.encode_character(c as i32)?;
        w += font.advance_glyph(g)?;
    }
    Ok(w * size)
}

/// Splits text into lines no wider than `width` (0: only at line breaks).
pub fn wrap(text: &str, width: f32, size: f32, font: &Font) -> Result<Vec<String>> {
    let advance = |s: &str| -> Result<f32> {
        let mut w = 0.0;
        for c in s.chars() {
            let g = font.encode_character(c as i32)?;
            w += font.advance_glyph(g)?;
        }
        Ok(w * size)
    };
    let mut out = Vec::new();
    for para in text.replace("\r\n", "\n").split('\n') {
        let para = para.replace('\t', "    ");
        if width <= 0.0 {
            out.push(para.trim_end().to_owned());
            continue;
        }
        let mut line = String::new();
        for word in para.split(' ') {
            let candidate = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if line.is_empty() || advance(&candidate)? <= width + 0.01 {
                line = candidate;
            } else {
                out.push(std::mem::take(&mut line));
                line = word.to_owned();
            }
        }
        out.push(line.trim_end().to_owned());
    }
    Ok(out)
}

/// The standard PDF font for a family and style.
pub fn base14(family: Family, bold: bool, italic: bool) -> &'static str {
    match (family, bold, italic) {
        (Family::Sans, false, false) => "Helvetica",
        (Family::Sans, true, false) => "Helvetica-Bold",
        (Family::Sans, false, true) => "Helvetica-Oblique",
        (Family::Sans, true, true) => "Helvetica-BoldOblique",
        (Family::Serif, false, false) => "Times-Roman",
        (Family::Serif, true, false) => "Times-Bold",
        (Family::Serif, false, true) => "Times-Italic",
        (Family::Serif, true, true) => "Times-BoldItalic",
        (Family::Mono, false, false) => "Courier",
        (Family::Mono, true, false) => "Courier-Bold",
        (Family::Mono, false, true) => "Courier-Oblique",
        (Family::Mono, true, true) => "Courier-BoldOblique",
    }
}

/// The text in the standard fonts' encoding (Windows-1252), or a clear
/// error naming the first letter they cannot show.
pub fn encode(text: &str) -> Result<Vec<u8>> {
    const HIGH: [(char, u8); 27] = [
        ('€', 0x80), ('‚', 0x82), ('ƒ', 0x83), ('„', 0x84), ('…', 0x85), ('†', 0x86),
        ('‡', 0x87), ('ˆ', 0x88), ('‰', 0x89), ('Š', 0x8A), ('‹', 0x8B), ('Œ', 0x8C),
        ('Ž', 0x8E), ('‘', 0x91), ('’', 0x92), ('“', 0x93), ('”', 0x94), ('•', 0x95),
        ('–', 0x96), ('—', 0x97), ('˜', 0x98), ('™', 0x99), ('š', 0x9A), ('›', 0x9B),
        ('œ', 0x9C), ('ž', 0x9E), ('Ÿ', 0x9F),
    ];
    text.chars()
        .filter(|c| *c != '\n' && *c != '\r')
        .map(|c| match c {
            '\t' => Ok(b' '),
            ' '..='~' => Ok(c as u8),
            '\u{A0}'..='\u{FF}' => Ok(c as u32 as u8),
            _ => HIGH
                .iter()
                .find(|(h, _)| *h == c)
                .map(|(_, b)| *b)
                .ok_or_else(|| {
                    Error::Invalid(format!(
                        "\"{c}\" cannot be written with the standard PDF fonts yet"
                    ))
                }),
        })
        .collect()
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// The area cleared for a line: its box, trimmed top and bottom so the
/// letters of the lines above and below are never caught.
fn removal_box(r: [f32; 4]) -> Rect {
    let h = r[3] - r[1];
    Rect {
        x0: r[0] - 0.5,
        y0: r[1] + 0.25 * h,
        x1: r[2] + 0.5,
        y1: r[3] - 0.25 * h,
    }
}

/// Whether a word's centre lies in a line box.
fn inside(b: &Rect, r: [f32; 4]) -> bool {
    let (cx, cy) = ((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0);
    cx >= r[0] && cx <= r[2] && cy >= r[1] && cy <= r[3]
}

fn page_index(doc: &Document, page: usize) -> Result<i32> {
    let count = doc.page_count()?;
    i32::try_from(page)
        .ok()
        .filter(|&p| p < count)
        .ok_or_else(|| Error::Invalid(format!("page {} does not exist", page + 1)))
}

fn guess_family(name: &str) -> Family {
    let n = name.to_ascii_lowercase();
    if ["courier", "mono", "consol", "code"].iter().any(|k| n.contains(k)) {
        Family::Mono
    } else if ["times", "serif", "georgia", "garamond", "cambria", "roman", "book"]
        .iter()
        .any(|k| n.contains(k))
        && !n.contains("sans")
    {
        Family::Serif
    } else {
        Family::Sans
    }
}

/// "ABCDEF+Calibri-Bold" → "Calibri-Bold".
fn clean_font_name(name: &str) -> String {
    match name.split_once('+') {
        Some((tag, rest)) if tag.len() == 6 && tag.chars().all(|c| c.is_ascii_uppercase()) => {
            rest.to_owned()
        }
        _ => name.to_owned(),
    }
}

/// A word and where it is, for comparing before and after.
#[derive(Debug)]
pub(crate) struct Word {
    pub(crate) text: String,
    x: f32,
    y: f32,
}

impl From<&mupdf::TextWord> for Word {
    fn from(w: &mupdf::TextWord) -> Self {
        Self {
            text: w.text.clone(),
            x: w.bounds.x0,
            y: w.bounds.y1,
        }
    }
}

impl Word {
    pub(crate) fn same(&self, other: &Word) -> bool {
        self.text == other.text && (self.x - other.x).abs() < 1.5 && (self.y - other.y).abs() < 1.5
    }
}
