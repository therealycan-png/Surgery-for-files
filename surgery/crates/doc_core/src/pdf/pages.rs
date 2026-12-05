//! Page tools: crop, insert a blank page, repair.

use std::path::Path;

use mupdf::pdf::{PdfDocument, PdfWriteOptions};
use mupdf::{Colorspace, Document, Matrix, Rect, TextExtractOptions};
use serde::{Deserialize, Serialize};

use super::{expect_pages_except, fingerprints, save, PageFingerprint};
use crate::error::{Error, Result};
use crate::safe_save::{write_verified, VerifiedOutput};

/// Space to cut off each side, in points, as the page is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Margins {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// Smallest page side a crop may leave, in points (about 2.5 cm).
const MIN_SIDE: f32 = 72.0;

/// Sets what part of each chosen page is shown and printed. Nothing is
/// deleted: the cut-off parts are only hidden, so an undo or a later crop
/// can bring them back.
pub fn crop(input: &Path, margins: Margins, pages: &[usize], staging: &Path) -> Result<VerifiedOutput> {
    let Margins { top, right, bottom, left } = margins;
    if [top, right, bottom, left].iter().any(|m| !m.is_finite() || *m < 0.0) {
        return Err(Error::Invalid("margins cannot be negative".into()));
    }
    if top + right + bottom + left < 0.5 {
        return Err(Error::Invalid("set at least one margin to crop".into()));
    }
    let source = fingerprints(input)?;
    let doc = Document::open(input)?;
    let chosen = chosen(pages, source.len())?;
    let mut boxes = Vec::new();
    let mut expected = source.clone();
    for &p in &chosen {
        let b = doc.load_page(p as i32)?.bounds()?;
        let r = Rect {
            x0: b.x0 + left,
            y0: b.y0 + top,
            x1: b.x1 - right,
            y1: b.y1 - bottom,
        };
        if r.x1 - r.x0 < MIN_SIDE || r.y1 - r.y0 < MIN_SIDE {
            return Err(Error::Invalid(format!(
                "the margins leave almost nothing of page {}",
                p + 1
            )));
        }
        expected[p].size = [hundredths(r.x1 - r.x0), hundredths(r.y1 - r.y0)];
        boxes.push((p, r));
    }
    write_verified(
        staging,
        ".pdf",
        |out| {
            let pdf = PdfDocument::open(input)?;
            for &(p, r) in &boxes {
                let page = pdf.load_pdf_page(p as i32)?;
                // The box is given as the page is shown; the file wants it
                // in the page's own (unturned, y up) space.
                let to_user = page
                    .ctm()?
                    .invert()
                    .ok_or_else(|| Error::Invalid("this page cannot be mapped".into()))?;
                let user = transform(r, &to_user);
                // Never reach past the paper itself.
                let media = page.media_box()?;
                let user = Rect {
                    x0: user.x0.max(media.x0),
                    y0: user.y0.max(media.y0),
                    x1: user.x1.min(media.x1),
                    y1: user.y1.min(media.y1),
                };
                set_box(&pdf, &page.object(), "CropBox", user)?;
                // A trim or art box larger than the new crop would confuse
                // printers; they are dropped (the crop box covers them).
                let mut obj = page.object();
                obj.dict_delete("TrimBox")?;
                obj.dict_delete("ArtBox")?;
                obj.dict_delete("BleedBox")?;
            }
            save(&pdf, out)
        },
        |out| {
            let got = fingerprints(out)?;
            if got.len() != expected.len() {
                return Err(Error::Verify("the page count changed".into()));
            }
            for (i, (g, e)) in got.iter().zip(&expected).enumerate() {
                if !chosen.contains(&i) {
                    if g != e {
                        return Err(Error::Verify(format!("page {} changed but should not have", i + 1)));
                    }
                    continue;
                }
                if (g.size[0] - e.size[0]).abs() > 2 || (g.size[1] - e.size[1]).abs() > 2 {
                    return Err(Error::Verify(format!("page {} did not get the new size", i + 1)));
                }
            }
            Ok(())
        },
    )
}

fn set_box(pdf: &PdfDocument, page: &mupdf::pdf::PdfObject, key: &str, r: Rect) -> Result<()> {
    let mut arr = pdf.new_array()?;
    for v in [r.x0, r.y0, r.x1, r.y1] {
        arr.array_push(pdf.new_real(v)?)?;
    }
    let mut page = page.clone();
    page.dict_put(key, arr)?;
    Ok(())
}

fn transform(r: Rect, m: &Matrix) -> Rect {
    let pts = [
        m.clone() * mupdf::Point::new(r.x0, r.y0),
        m.clone() * mupdf::Point::new(r.x1, r.y0),
        m.clone() * mupdf::Point::new(r.x0, r.y1),
        m.clone() * mupdf::Point::new(r.x1, r.y1),
    ];
    Rect {
        x0: pts.iter().map(|p| p.x).fold(f32::MAX, f32::min),
        y0: pts.iter().map(|p| p.y).fold(f32::MAX, f32::min),
        x1: pts.iter().map(|p| p.x).fold(f32::MIN, f32::max),
        y1: pts.iter().map(|p| p.y).fold(f32::MIN, f32::max),
    }
}

fn hundredths(v: f32) -> i64 {
    (v * 100.0).round() as i64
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

/// Inserts an empty page before page `at` (`at` = page count adds it at the
/// end). It takes the size of the page next to it.
pub fn insert_blank(input: &Path, at: usize, staging: &Path) -> Result<VerifiedOutput> {
    let source = fingerprints(input)?;
    if at > source.len() {
        return Err(Error::Invalid(format!("page {} does not exist", at + 1)));
    }
    let doc = Document::open(input)?;
    let next_to = if at == 0 { 0 } else { at - 1 };
    let b = doc.load_page(next_to as i32)?.bounds()?;
    let size = (b.x1 - b.x0, b.y1 - b.y0);
    write_verified(
        staging,
        ".pdf",
        |out| {
            let mut pdf = PdfDocument::open(input)?;
            pdf.new_page_at(at as i32, mupdf::Size::new(size.0, size.1))?;
            save(&pdf, out)
        },
        |out| {
            let got = fingerprints(out)?;
            let mut without = got.clone();
            let blank = without.remove(at);
            if without != source {
                return Err(Error::Verify("the other pages changed".into()));
            }
            let want = [hundredths(size.0), hundredths(size.1)];
            if (blank.size[0] - want[0]).abs() > 2 || (blank.size[1] - want[1]).abs() > 2 {
                return Err(Error::Verify("the new page has the wrong size".into()));
            }
            let text = Document::open(out)?
                .load_page(at as i32)?
                .text(TextExtractOptions::default())?;
            if !text.trim().is_empty() {
                return Err(Error::Verify("the new page is not empty".into()));
            }
            Ok(())
        },
    )
}

/// Rewrites the whole file from what MuPDF can read of it, rebuilding its
/// index and dropping broken leftovers. Every page must open and draw.
pub fn repair(input: &Path, staging: &Path) -> Result<(VerifiedOutput, usize)> {
    let doc = Document::open(input)
        .map_err(|e| Error::Invalid(format!("this file is too damaged to read: {e}")))?;
    let count = doc.page_count()? as usize;
    let mut readable = Vec::new();
    for p in 0..count {
        if draws(&doc, p) {
            readable.push(p);
        }
    }
    if readable.is_empty() {
        return Err(Error::Invalid("no page of this file can be read".into()));
    }
    let lost = count - readable.len();
    let source = fingerprints_of(&doc, &readable)?;
    let out = write_verified(
        staging,
        ".pdf",
        |out| {
            let src = PdfDocument::open(input)?;
            let pdf = if lost == 0 {
                src
            } else {
                let mut dst = PdfDocument::new();
                dst.insert_pdf(
                    &src,
                    mupdf::pdf::InsertPdfOptions {
                        source_pages: mupdf::pdf::PageSelection::Pages(readable.clone()),
                        ..Default::default()
                    },
                )?;
                dst
            };
            let path = out
                .to_str()
                .ok_or_else(|| Error::Invalid("the temp path is not valid UTF-8".into()))?;
            let mut options = PdfWriteOptions::default();
            options.set_garbage_level(3).set_compress(true).set_clean(true);
            pdf.save_with_options(path, options)?;
            Ok(())
        },
        |out| {
            let doc = Document::open(out)?;
            for p in 0..doc.page_count()? as usize {
                if !draws(&doc, p) {
                    return Err(Error::Verify(format!("page {} still does not draw", p + 1)));
                }
            }
            expect_pages_except(out, &source, &[])
        },
    )?;
    Ok((out, lost))
}

fn draws(doc: &Document, p: usize) -> bool {
    (|| -> Result<()> {
        let page = doc.load_page(p as i32)?;
        page.to_pixmap(&Matrix::new_scale(0.1, 0.1), &Colorspace::device_rgb(), false, false)?;
        page.text(TextExtractOptions::default())?;
        Ok(())
    })()
    .is_ok()
}

fn fingerprints_of(doc: &Document, pages: &[usize]) -> Result<Vec<PageFingerprint>> {
    let all = super::fingerprints_doc(doc)?;
    Ok(pages.iter().map(|&p| all[p]).collect())
}
