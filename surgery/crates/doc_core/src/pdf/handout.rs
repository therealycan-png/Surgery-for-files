//! Handouts: several slides or pages on each sheet of paper, with optional
//! lines for notes beside or under each one.
//!
//! Every source page is drawn into its place on the sheet (MuPDF runs the
//! page, annotations and handwriting included, through a PDF writer), so
//! text stays text and stays sharp at any zoom. The check proves each sheet
//! holds the words of the pages placed on it.

use std::collections::HashSet;
use std::path::Path;

use mupdf::{ColorParams, Colorspace, Document, DocumentWriter, Matrix, Rect, StrokeState, TextExtractOptions};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::safe_save::{write_verified, VerifiedOutput};

/// Paper size of the sheets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Paper {
    #[default]
    A4,
    Letter,
}

impl Paper {
    /// Width and height in points, upright.
    fn size(self) -> (f32, f32) {
        match self {
            Self::A4 => (595.28, 841.89),
            Self::Letter => (612.0, 792.0),
        }
    }
}

/// How the sheets are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Handout {
    /// Slides or pages on each sheet: 1, 2, 3, 4, 6 or 9.
    pub per_sheet: u8,
    /// Lines for notes (1, 2 or 3 per sheet only): under the slide when
    /// there is one, beside each slide otherwise.
    #[serde(default)]
    pub lines: bool,
    #[serde(default)]
    pub paper: Paper,
    /// A thin grey frame around each slide (slides with white backgrounds
    /// otherwise have no edge on paper).
    #[serde(default = "yes")]
    pub frame: bool,
}

fn yes() -> bool {
    true
}

/// Sheet margin and the space between slides, in points.
const MARGIN: f32 = 36.0;
const GAP: f32 = 14.0;
/// Space between note lines, in points (about 7.8 mm, college ruled).
const LINE_GAP: f32 = 22.0;

/// One sheet's layout: its size and, for each place, the box for the slide
/// and the boxes to rule with note lines.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub sheet: (f32, f32),
    pub slots: Vec<Rect>,
    pub notes: Vec<Rect>,
}

/// Works out where the slides go. `aspect` is width / height of the pages
/// (the first page's); the orientation giving the largest slides is used.
pub fn layout(opts: &Handout, aspect: f32) -> Result<Layout> {
    let n = opts.per_sheet;
    if ![1, 2, 3, 4, 6, 9].contains(&n) {
        return Err(Error::Invalid("pick 1, 2, 3, 4, 6 or 9 per sheet".into()));
    }
    if opts.lines && n > 3 {
        return Err(Error::Invalid("note lines fit 1, 2 or 3 per sheet".into()));
    }
    let aspect = if aspect.is_finite() && aspect > 0.05 { aspect } else { 0.75 };
    let (pw, ph) = opts.paper.size();
    if opts.lines {
        let (w, h) = (pw - 2.0 * MARGIN, ph - 2.0 * MARGIN);
        if n == 1 {
            // Slide on the top half, lines under it.
            let slot = fit(Rect { x0: MARGIN, y0: MARGIN, x1: MARGIN + w, y1: MARGIN + h * 0.48 }, aspect, true);
            let notes = Rect { x0: MARGIN, y0: slot.y1 + 24.0, x1: MARGIN + w, y1: MARGIN + h };
            return Ok(Layout { sheet: (pw, ph), slots: vec![slot], notes: vec![notes] });
        }
        // Each row: the slide on the left, lines on the right.
        let rows = f32::from(n);
        let rh = (h - GAP * (rows - 1.0)) / rows;
        let sw = w * 0.56;
        let mut slots = Vec::new();
        let mut notes = Vec::new();
        for r in 0..n {
            let y0 = MARGIN + f32::from(r) * (rh + GAP);
            let slot = fit(Rect { x0: MARGIN, y0, x1: MARGIN + sw, y1: y0 + rh }, aspect, false);
            notes.push(Rect { x0: slot.x1 + GAP, y0: slot.y0, x1: MARGIN + w, y1: slot.y1.max(slot.y0 + 3.0 * LINE_GAP) });
            slots.push(slot);
        }
        return Ok(Layout { sheet: (pw, ph), slots, notes });
    }
    let (cols, rows) = match n {
        1 => (1, 1),
        2 => (1, 2),
        3 => (1, 3),
        4 => (2, 2),
        6 => (2, 3),
        _ => (3, 3),
    };
    // Portrait, or landscape with columns and rows swapped: whichever gives
    // bigger slides.
    let portrait = grid((pw, ph), cols, rows, aspect);
    let landscape = grid((ph, pw), rows, cols, aspect);
    let area = |l: &Layout| l.slots.first().map_or(0.0, |r| (r.x1 - r.x0) * (r.y1 - r.y0));
    Ok(if area(&landscape) > area(&portrait) * 1.05 { landscape } else { portrait })
}

fn grid(sheet: (f32, f32), cols: u8, rows: u8, aspect: f32) -> Layout {
    let (cw, ch) = (
        (sheet.0 - 2.0 * MARGIN - GAP * f32::from(cols - 1)) / f32::from(cols),
        (sheet.1 - 2.0 * MARGIN - GAP * f32::from(rows - 1)) / f32::from(rows),
    );
    let mut slots = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let x0 = MARGIN + f32::from(c) * (cw + GAP);
            let y0 = MARGIN + f32::from(r) * (ch + GAP);
            slots.push(fit(Rect { x0, y0, x1: x0 + cw, y1: y0 + ch }, aspect, true));
        }
    }
    Layout { sheet, slots, notes: Vec::new() }
}

/// The largest box of `aspect` inside `cell`, centred (or at the top left
/// when `centre` is false).
fn fit(cell: Rect, aspect: f32, centre: bool) -> Rect {
    let (cw, ch) = (cell.x1 - cell.x0, cell.y1 - cell.y0);
    let (w, h) = if cw / ch > aspect { (ch * aspect, ch) } else { (cw, cw / aspect) };
    let (x0, y0) = if centre { (cell.x0 + (cw - w) / 2.0, cell.y0 + (ch - h) / 2.0) } else { (cell.x0, cell.y0 + (ch - h) / 2.0) };
    Rect { x0, y0, x1: x0 + w, y1: y0 + h }
}

/// Makes the handout PDF from every page of `input`.
pub fn make(input: &Path, opts: &Handout, staging: &Path) -> Result<VerifiedOutput> {
    let doc = Document::open(input)?;
    let count = usize::try_from(doc.page_count()?).unwrap_or(0);
    if count == 0 {
        return Err(Error::Invalid("this file has no pages".into()));
    }
    let first = doc.load_page(0)?.bounds()?;
    let lay = layout(opts, (first.x1 - first.x0) / (first.y1 - first.y0))?;
    let per = lay.slots.len();
    let sheets = count.div_ceil(per);
    // Words of each source page, to check each sheet afterwards.
    let mut page_words: Vec<HashSet<String>> = Vec::with_capacity(count);
    for i in 0..count {
        page_words.push(words(&doc.load_page(i as i32)?.text(TextExtractOptions::default())?));
    }
    drop(doc);
    write_verified(
        staging,
        ".pdf",
        |out| {
            let doc = Document::open(input)?;
            let out = out.to_str().ok_or_else(|| Error::Invalid("the temp path is not valid UTF-8".into()))?;
            let mut writer = DocumentWriter::new(out, "pdf", "compress")?;
            let grey = Colorspace::device_gray();
            let frame = stroke(0.6)?;
            let rule = stroke(0.5)?;
            for s in 0..sheets {
                let device = writer.begin_page(Rect { x0: 0.0, y0: 0.0, x1: lay.sheet.0, y1: lay.sheet.1 })?;
                for (k, slot) in lay.slots.iter().enumerate() {
                    let i = s * per + k;
                    if i >= count {
                        break;
                    }
                    let page = doc.load_page(i as i32)?;
                    let b = page.bounds()?;
                    let place = fit(*slot, (b.x1 - b.x0) / (b.y1 - b.y0), true);
                    let scale = (place.x1 - place.x0) / (b.x1 - b.x0);
                    let ctm = Matrix::new(scale, 0.0, 0.0, scale, place.x0 - b.x0 * scale, place.y0 - b.y0 * scale);
                    let mut clip = mupdf::Path::new()?;
                    clip.rect(place.x0, place.y0, place.x1, place.y1)?;
                    device.clip_path(&clip, false, &Matrix::IDENTITY)?;
                    page.run(&device, &ctm)?;
                    device.pop_clip()?;
                    if opts.frame {
                        device.stroke_path(&clip, &frame, &Matrix::IDENTITY, &grey, &[0.7], 1.0, ColorParams::default())?;
                    }
                    if let Some(notes) = lay.notes.get(k) {
                        let mut lines = mupdf::Path::new()?;
                        let mut y = notes.y0 + LINE_GAP;
                        while y <= notes.y1 + 0.5 {
                            lines.move_to(notes.x0, y)?;
                            lines.line_to(notes.x1, y)?;
                            y += LINE_GAP;
                        }
                        device.stroke_path(&lines, &rule, &Matrix::IDENTITY, &grey, &[0.6], 1.0, ColorParams::default())?;
                    }
                }
                writer.end_page(device)?;
            }
            drop(writer);
            Ok(())
        },
        |out| {
            let got = Document::open(out).map_err(|e| Error::Verify(format!("the handout does not open: {e}")))?;
            if usize::try_from(got.page_count()?).unwrap_or(0) != sheets {
                return Err(Error::Verify(format!("expected {sheets} sheets")));
            }
            for s in 0..sheets {
                let sheet = got.load_page(s as i32)?;
                let b = sheet.bounds()?;
                if ((b.x1 - b.x0) - lay.sheet.0).abs() > 1.0 || ((b.y1 - b.y0) - lay.sheet.1).abs() > 1.0 {
                    return Err(Error::Verify(format!("sheet {} is not the paper size", s + 1)));
                }
                let have = words(&sheet.text(TextExtractOptions::default())?);
                let want: HashSet<&String> = page_words[s * per..((s + 1) * per).min(count)].iter().flatten().collect();
                let missing = want.iter().filter(|w| !have.contains(w.as_str())).count();
                // Allow a little for words a font draws differently.
                if missing > 0 && missing * 20 > want.len() {
                    return Err(Error::Verify(format!("sheet {} lost {missing} of {} words", s + 1, want.len())));
                }
            }
            Ok(())
        },
    )
}

fn stroke(width: f32) -> Result<StrokeState> {
    use mupdf::{LineCap, LineJoin};
    Ok(StrokeState::new(LineCap::Butt, LineCap::Butt, LineCap::Butt, LineJoin::Miter, width, 10.0, 0.0, &[])?)
}

fn words(text: &str) -> HashSet<String> {
    text.split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .map(str::to_lowercase)
        .collect()
}
