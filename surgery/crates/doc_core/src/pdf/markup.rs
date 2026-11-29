//! Pen, highlight, notes and true redaction.
//!
//! Coordinates are page points as the page is shown: origin at the top left,
//! rotation applied, the same space as [`super::render::page_sizes`]. The UI
//! converts touches with that, so markup lands where it was drawn.
//!
//! Pen, highlight and notes are standard PDF annotations: other PDF apps show
//! and edit them. Redaction is permanent: the text, image pixels and drawings
//! under the box are removed from the file, and a black box is drawn. The
//! check afterwards proves no text is left under any redaction box.

use std::collections::BTreeMap;
use std::path::Path;

use mupdf::color::AnnotationColor;
use mupdf::pdf::{
    PdfDocument, PdfRedactImageMethod, PdfRedactLineArtMethod, PdfRedactOptions,
    PdfRedactTextMethod,
};
use mupdf::{Document, Point, Rect, TextExtractOptions};
use serde::{Deserialize, Serialize};

use super::{expect_pages_except, fingerprints, save};
use crate::error::{Error, Result};
use crate::safe_save::{write_verified, VerifiedOutput};

/// One markup action. `page` is 0-based. Colours are RGB from 0 to 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Markup {
    /// Pen strokes, each a list of [x, y] points.
    Ink {
        page: usize,
        strokes: Vec<Vec<[f32; 2]>>,
        color: [f32; 3],
        width: f32,
    },
    /// Highlighter over rectangles [x0, y0, x1, y1].
    Highlight {
        page: usize,
        rects: Vec<[f32; 4]>,
        color: [f32; 3],
    },
    /// A sticky note at [x, y].
    Note {
        page: usize,
        at: [f32; 2],
        text: String,
    },
    /// Permanent removal of everything under each rectangle.
    Redact { page: usize, rects: Vec<[f32; 4]> },
}

impl Markup {
    pub fn page(&self) -> usize {
        match self {
            Self::Ink { page, .. }
            | Self::Highlight { page, .. }
            | Self::Note { page, .. }
            | Self::Redact { page, .. } => *page,
        }
    }
}

/// Applies `ops` to `input` and returns the checked result.
pub fn apply(input: &Path, ops: &[Markup], staging: &Path) -> Result<VerifiedOutput> {
    if ops.is_empty() {
        return Err(Error::Invalid("there is no markup to save".into()));
    }
    let source = fingerprints(input)?;
    let mut per_page: BTreeMap<usize, Vec<&Markup>> = BTreeMap::new();
    for op in ops {
        if op.page() >= source.len() {
            return Err(Error::Invalid(format!(
                "page {} does not exist",
                op.page() + 1
            )));
        }
        validate(op)?;
        per_page.entry(op.page()).or_default().push(op);
    }
    let redactions: BTreeMap<usize, Vec<Rect>> = ops
        .iter()
        .filter_map(|op| match op {
            Markup::Redact { page, rects } => Some((*page, rects.iter().map(to_rect).collect())),
            _ => None,
        })
        .fold(
            BTreeMap::new(),
            |mut acc, (page, rects): (usize, Vec<Rect>)| {
                acc.entry(page).or_insert_with(Vec::new).extend(rects);
                acc
            },
        );
    let annotated: Vec<usize> = per_page.keys().copied().collect();
    let expected_annots: BTreeMap<usize, usize> = per_page
        .iter()
        .map(|(p, ops)| {
            (
                *p,
                ops.iter()
                    .filter(|o| !matches!(o, Markup::Redact { .. }))
                    .count(),
            )
        })
        .collect();

    write_verified(
        staging,
        ".pdf",
        |out| {
            let doc = PdfDocument::open(input)?;
            for (&p, ops) in &per_page {
                let mut page = doc.load_pdf_page(p as i32)?;
                let mut has_redaction = false;
                for op in ops {
                    match op {
                        Markup::Ink {
                            strokes,
                            color,
                            width,
                            ..
                        } => {
                            let strokes = strokes.iter().map(|s| {
                                s.iter()
                                    .map(|[x, y]| Point::new(*x, *y))
                                    .collect::<Vec<_>>()
                            });
                            let mut a = page.add_ink_annotation(strokes)?;
                            a.set_color(rgb(color))?;
                            a.set_border_width(*width)?;
                        }
                        Markup::Highlight { rects, color, .. } => {
                            let quads: Vec<mupdf::Quad> =
                                rects.iter().map(|r| to_rect(r).into()).collect();
                            let mut a = page.add_highlight_annotation(quads)?;
                            a.set_color(rgb(color))?;
                        }
                        Markup::Note {
                            at: [x, y], text, ..
                        } => {
                            let r = Rect {
                                x0: *x,
                                y0: *y,
                                x1: x + 20.0,
                                y1: y + 20.0,
                            };
                            page.add_text_annotation(r, text)?;
                        }
                        Markup::Redact { rects, .. } => {
                            for r in rects {
                                page.add_redact_annotation(to_rect(r))?;
                            }
                            has_redaction = true;
                        }
                    }
                }
                if has_redaction {
                    page.apply_redactions_with_options(PdfRedactOptions {
                        black_boxes: true,
                        image_method: PdfRedactImageMethod::Pixels,
                        line_art: PdfRedactLineArtMethod::RemoveIfCovered,
                        text: PdfRedactTextMethod::Remove,
                    })?;
                }
                page.update()?;
            }
            save(&doc, out)
        },
        |out| {
            // Pages nobody touched must be exactly as they were.
            expect_pages_except(out, &source, &annotated)?;
            let doc = Document::open(out)?;
            let pdf = PdfDocument::open(out)?;
            for (&p, &want) in &expected_annots {
                let have = pdf.load_pdf_page(p as i32)?.annotations().count();
                if have < want {
                    return Err(Error::Verify(format!(
                        "page {} should have {want} new markups but has {have}",
                        p + 1
                    )));
                }
            }
            // No text may remain under any redaction box.
            for (&p, rects) in &redactions {
                let words = doc
                    .load_page(p as i32)?
                    .words(TextExtractOptions::default())?;
                for w in words {
                    let cx = (w.bounds.x0 + w.bounds.x1) / 2.0;
                    let cy = (w.bounds.y0 + w.bounds.y1) / 2.0;
                    if rects
                        .iter()
                        .any(|r| cx >= r.x0 && cx <= r.x1 && cy >= r.y0 && cy <= r.y1)
                    {
                        return Err(Error::Verify(format!(
                            "text is still under a redaction box on page {}",
                            p + 1
                        )));
                    }
                }
            }
            Ok(())
        },
    )
}

fn validate(op: &Markup) -> Result<()> {
    let finite = |v: &[f32]| v.iter().all(|x| x.is_finite());
    let ok = match op {
        Markup::Ink {
            strokes,
            color,
            width,
            ..
        } => {
            !strokes.is_empty()
                && strokes
                    .iter()
                    .all(|s| !s.is_empty() && s.iter().all(|p| finite(p)))
                && finite(color)
                && width.is_finite()
                && *width > 0.0
        }
        Markup::Highlight { rects, color, .. } => {
            !rects.is_empty()
                && rects
                    .iter()
                    .all(|r| finite(r) && r[2] > r[0] && r[3] > r[1])
                && finite(color)
        }
        Markup::Note { at, .. } => finite(at),
        Markup::Redact { rects, .. } => {
            !rects.is_empty()
                && rects
                    .iter()
                    .all(|r| finite(r) && r[2] > r[0] && r[3] > r[1])
        }
    };
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(
            "a markup has an empty or invalid shape".into(),
        ))
    }
}

fn to_rect(r: &[f32; 4]) -> Rect {
    Rect {
        x0: r[0],
        y0: r[1],
        x1: r[2],
        y1: r[3],
    }
}

fn rgb(c: &[f32; 3]) -> AnnotationColor {
    AnnotationColor::Rgb {
        red: c[0].clamp(0.0, 1.0),
        green: c[1].clamp(0.0, 1.0),
        blue: c[2].clamp(0.0, 1.0),
    }
}
