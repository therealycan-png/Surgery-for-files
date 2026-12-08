//! Text stamped on pages: watermarks and page numbers.
//!
//! The text is added on top of the page in a standard PDF font; nothing that
//! was on the page is changed. The check reads every chosen page back: all
//! the words that were there are still there, in the same places, and the
//! stamped words are there too. Pages that were not chosen must be exactly
//! the same.

use std::collections::BTreeMap;
use std::path::Path;

use mupdf::pdf::{InsertFontOptions, PdfDocument};
use mupdf::{Document, Font, Matrix, Point, TextExtractOptions};
use serde::{Deserialize, Serialize};

use super::text_edit::{encode, hex, text_width, Word};
use super::{expect_pages_except, fingerprints, save};
use crate::error::{Error, Result};
use crate::safe_save::{write_verified, VerifiedOutput};

/// Where on the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Position {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    #[default]
    BottomCenter,
    BottomRight,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Watermark {
    pub text: String,
    /// Text size in points; shrunk when it would not fit the page.
    #[serde(default = "default_mark_size")]
    pub size: f32,
    #[serde(default = "default_mark_color")]
    pub color: [f32; 3],
    /// 0 (invisible) to 1 (solid).
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    /// Corner to corner, reading upwards; otherwise straight across.
    #[serde(default = "yes")]
    pub diagonal: bool,
    #[serde(default = "yes")]
    pub bold: bool,
    /// 0-based pages; empty means every page.
    #[serde(default)]
    pub pages: Vec<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NumberStyle {
    /// "3"
    #[default]
    Plain,
    /// "Page 3"
    Page,
    /// "3 of 12"
    OfTotal,
    /// "Page 3 of 12"
    PageOfTotal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageNumbers {
    #[serde(default)]
    pub style: NumberStyle,
    #[serde(default)]
    pub position: Position,
    /// The number the first numbered page gets.
    #[serde(default = "one")]
    pub start: usize,
    /// Leave the first page (a cover) without a number.
    #[serde(default)]
    pub skip_first: bool,
    #[serde(default = "default_number_size")]
    pub size: f32,
}

/// Text at the top and bottom of pages: left, centre and right of each.
/// `{page}` and `{pages}` become the page number and the page count (the
/// app fills in the file name and the date before sending it).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HeaderFooter {
    #[serde(default)]
    pub top: [String; 3],
    #[serde(default)]
    pub bottom: [String; 3],
    #[serde(default = "default_header_size")]
    pub size: f32,
    /// Leave the first page (a cover) plain.
    #[serde(default)]
    pub skip_first: bool,
}

fn default_header_size() -> f32 {
    9.0
}

fn default_mark_size() -> f32 {
    60.0
}
fn default_mark_color() -> [f32; 3] {
    [0.55, 0.55, 0.55]
}
fn default_opacity() -> f32 {
    0.3
}
fn default_number_size() -> f32 {
    11.0
}
fn yes() -> bool {
    true
}
fn one() -> usize {
    1
}

/// Distance of page numbers from the edge of the page, in points (about 1 cm).
const EDGE: f32 = 28.0;

/// One piece of text to draw, in the page's visible coordinates (top left
/// origin, y down, as the page is shown).
struct Stamp {
    text: String,
    font: &'static str,
    size: f32,
    color: [f32; 3],
    opacity: Option<f32>,
    /// Where the baseline starts, and the reading direction.
    origin: (f32, f32),
    dir: (f32, f32),
}

/// Adds a see-through text watermark.
pub fn watermark(input: &Path, mark: &Watermark, staging: &Path) -> Result<VerifiedOutput> {
    let text = mark.text.trim();
    if text.is_empty() {
        return Err(Error::Invalid("type the watermark text".into()));
    }
    if text.contains('\n') {
        return Err(Error::Invalid("the watermark must be one line".into()));
    }
    encode(text)?;
    if !(0.05..=1.0).contains(&mark.opacity) {
        return Err(Error::Invalid("see-through must be between 5% and 100%".into()));
    }
    if !(6.0..=300.0).contains(&mark.size) {
        return Err(Error::Invalid("watermark size must be between 6 and 300".into()));
    }
    let font_name = if mark.bold { "Helvetica-Bold" } else { "Helvetica" };
    let font = Font::new(font_name)?;
    let width_at_1 = text_width(text, 1.0, &font)?;
    let doc = Document::open(input)?;
    let count = doc.page_count()? as usize;
    let pages = chosen(&mark.pages, count)?;
    let mut stamps = BTreeMap::new();
    for &p in &pages {
        let b = doc.load_page(p as i32)?.bounds()?;
        let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
        let (dir, room) = if mark.diagonal {
            let len = (w * w + h * h).sqrt();
            ((w / len, -h / len), len * 0.75)
        } else {
            ((1.0, 0.0), w * 0.85)
        };
        let size = mark.size.min(room / width_at_1).max(4.0);
        let tw = width_at_1 * size;
        // Centre of the text box on the page centre. "Up" for the text is
        // the reading direction turned a quarter anticlockwise.
        let up = (dir.1, -dir.0);
        let half_cap = size * 0.35;
        let c = (b.x0 + w / 2.0, b.y0 + h / 2.0);
        let origin = (
            c.0 - dir.0 * tw / 2.0 - up.0 * half_cap,
            c.1 - dir.1 * tw / 2.0 - up.1 * half_cap,
        );
        stamps.insert(
            p,
            vec![Stamp {
                text: text.to_owned(),
                font: font_name,
                size,
                color: mark.color,
                opacity: (mark.opacity < 1.0).then_some(mark.opacity),
                origin,
                dir,
            }],
        );
    }
    stamp(input, &stamps, staging)
}

/// The label for a page, for example "Page 3 of 12".
pub fn number_label(style: NumberStyle, n: usize, total: usize) -> String {
    match style {
        NumberStyle::Plain => n.to_string(),
        NumberStyle::Page => format!("Page {n}"),
        NumberStyle::OfTotal => format!("{n} of {total}"),
        NumberStyle::PageOfTotal => format!("Page {n} of {total}"),
    }
}

/// Adds page numbers.
pub fn page_numbers(input: &Path, opts: &PageNumbers, staging: &Path) -> Result<VerifiedOutput> {
    if !(5.0..=48.0).contains(&opts.size) {
        return Err(Error::Invalid("number size must be between 5 and 48".into()));
    }
    let doc = Document::open(input)?;
    let count = doc.page_count()? as usize;
    let first = usize::from(opts.skip_first);
    if first >= count {
        return Err(Error::Invalid("there is no page left to number".into()));
    }
    let total = opts.start + (count - first) - 1;
    let font = Font::new("Helvetica")?;
    let mut stamps = BTreeMap::new();
    for p in first..count {
        let label = number_label(opts.style, opts.start + p - first, total);
        let b = doc.load_page(p as i32)?.bounds()?;
        let tw = text_width(&label, opts.size, &font)?;
        let x = match opts.position {
            Position::TopLeft | Position::BottomLeft => b.x0 + EDGE,
            Position::TopCenter | Position::BottomCenter => (b.x0 + b.x1 - tw) / 2.0,
            Position::TopRight | Position::BottomRight => b.x1 - EDGE - tw,
        };
        let y = match opts.position {
            Position::TopLeft | Position::TopCenter | Position::TopRight => {
                b.y0 + EDGE + opts.size * 0.75
            }
            _ => b.y1 - EDGE,
        };
        stamps.insert(
            p,
            vec![Stamp {
                text: label,
                font: "Helvetica",
                size: opts.size,
                color: [0.1, 0.1, 0.1],
                opacity: None,
                origin: (x, y),
                dir: (1.0, 0.0),
            }],
        );
    }
    stamp(input, &stamps, staging)
}

/// Adds a header and footer to every page (but the first, if asked).
pub fn header_footer(input: &Path, opts: &HeaderFooter, staging: &Path) -> Result<VerifiedOutput> {
    if !(5.0..=24.0).contains(&opts.size) {
        return Err(Error::Invalid("header and footer size must be between 5 and 24".into()));
    }
    if opts.top.iter().chain(&opts.bottom).all(|t| t.trim().is_empty()) {
        return Err(Error::Invalid("type something for the header or the footer".into()));
    }
    let doc = Document::open(input)?;
    let count = doc.page_count()? as usize;
    let first = usize::from(opts.skip_first);
    if first >= count {
        return Err(Error::Invalid("there is no page left to stamp".into()));
    }
    let font = Font::new("Helvetica")?;
    let mut stamps = BTreeMap::new();
    for p in first..count {
        let b = doc.load_page(p as i32)?.bounds()?;
        let mut list = Vec::new();
        for (row, texts) in [(0, &opts.top), (1, &opts.bottom)] {
            for (col, text) in texts.iter().enumerate() {
                let label = text.replace("{pages}", &count.to_string()).replace("{page}", &(p + 1).to_string());
                let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
                if label.is_empty() {
                    continue;
                }
                // A long text gets smaller rather than running off the page
                // (a third of the width each when all three are used).
                let room = (b.x1 - b.x0 - 2.0 * EDGE) / if texts.iter().filter(|t| !t.trim().is_empty()).count() > 1 { 3.1 } else { 1.0 };
                let mut size = opts.size;
                let mut tw = text_width(&label, size, &font)?;
                if tw > room {
                    size = (size * room / tw).max(4.0);
                    tw = text_width(&label, size, &font)?;
                }
                let x = match col {
                    0 => b.x0 + EDGE,
                    1 => (b.x0 + b.x1 - tw) / 2.0,
                    _ => b.x1 - EDGE - tw,
                };
                let y = if row == 0 { b.y0 + EDGE * 0.8 + size * 0.75 } else { b.y1 - EDGE * 0.8 };
                list.push(Stamp {
                    text: label,
                    font: "Helvetica",
                    size,
                    color: [0.25, 0.25, 0.25],
                    opacity: None,
                    origin: (x, y),
                    dir: (1.0, 0.0),
                });
            }
        }
        if !list.is_empty() {
            stamps.insert(p, list);
        }
    }
    stamp(input, &stamps, staging)
}

fn chosen(pages: &[usize], count: usize) -> Result<Vec<usize>> {
    if pages.is_empty() {
        return Ok((0..count).collect());
    }
    let mut out = pages.to_vec();
    out.sort_unstable();
    out.dedup();
    if let Some(p) = out.iter().find(|&&p| p >= count) {
        return Err(Error::Invalid(format!("page {} does not exist", p + 1)));
    }
    Ok(out)
}

/// Draws the stamps and checks every page.
fn stamp(input: &Path, stamps: &BTreeMap<usize, Vec<Stamp>>, staging: &Path) -> Result<VerifiedOutput> {
    let source = fingerprints(input)?;
    let pages: Vec<usize> = stamps.keys().copied().collect();
    let before = Document::open(input)?;
    let mut expect = BTreeMap::new();
    for (&p, list) in stamps {
        let kept: Vec<Word> = before
            .load_page(p as i32)?
            .words(TextExtractOptions::default())?
            .iter()
            .map(Word::from)
            .collect();
        let mut added: Vec<String> = list
            .iter()
            .flat_map(|s| s.text.split_whitespace().map(str::to_owned))
            .collect();
        added.sort();
        expect.insert(p, (kept, added));
    }
    write_verified(
        staging,
        ".pdf",
        |out| {
            let mut pdf = PdfDocument::open(input)?;
            for (&p, list) in stamps {
                let mut page = pdf.load_pdf_page(p as i32)?;
                let to_user = page
                    .ctm()?
                    .invert()
                    .ok_or_else(|| Error::Invalid("this page cannot be mapped".into()))?;
                // Whatever the page's own drawing leaves behind (a moved
                // origin, a colour) must not affect the stamp.
                page.wrap_contents(&mut pdf)?;
                let mut stream = String::new();
                for s in list {
                    let (res, _, _) = page.insert_font(&mut pdf, &InsertFontOptions::new(s.font))?;
                    let gs = page.register_ext_gstate(&mut pdf, None, s.opacity)?;
                    stream.push_str(&draw(s, &res, gs.as_deref(), &to_user)?);
                }
                page.insert_contents(&mut pdf, stream.as_bytes(), true)?;
                page.update()?;
            }
            save(&pdf, out)
        },
        |out| {
            expect_pages_except(out, &source, &pages)?;
            let after = Document::open(out)?;
            for (&p, (kept, added)) in &expect {
                let mut words: Vec<Word> = after
                    .load_page(p as i32)?
                    .words(TextExtractOptions::default())?
                    .iter()
                    .map(Word::from)
                    .collect();
                for k in kept {
                    let Some(i) = words.iter().position(|w| w.same(k)) else {
                        return Err(Error::Verify(format!(
                            "the text \"{}\" on page {} would have changed, so nothing was changed",
                            k.text,
                            p + 1
                        )));
                    };
                    words.swap_remove(i);
                }
                let mut got: Vec<String> = words.into_iter().map(|w| w.text).collect();
                got.sort();
                if &got != added {
                    return Err(Error::Verify(format!(
                        "the stamp on page {} did not read back as typed, so nothing was changed",
                        p + 1
                    )));
                }
            }
            Ok(())
        },
    )
}

fn draw(s: &Stamp, font: &str, gs: Option<&str>, to_user: &Matrix) -> Result<String> {
    let [r, g, b] = s.color.map(|c| c.clamp(0.0, 1.0));
    let mut out = String::from("q ");
    if let Some(gs) = gs {
        out.push_str(&format!("{gs} gs "));
    }
    let map = |x: f32, y: f32| to_user.clone() * Point::new(x, y);
    let (ox, oy) = s.origin;
    let up = (s.dir.1, -s.dir.0);
    let o = map(ox, oy);
    let x = map(ox + s.dir.0 * s.size, oy + s.dir.1 * s.size);
    let y = map(ox + up.0 * s.size, oy + up.1 * s.size);
    out.push_str(&format!(
        "BT {font} 1 Tf {r:.3} {g:.3} {b:.3} rg {:.4} {:.4} {:.4} {:.4} {:.3} {:.3} Tm <{}> Tj ET Q\n",
        x.x - o.x,
        x.y - o.y,
        y.x - o.x,
        y.y - o.y,
        o.x,
        o.y,
        hex(&encode(&s.text)?)
    ));
    Ok(out)
}
