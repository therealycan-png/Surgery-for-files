//! PDF page surgery on MuPDF.
//!
//! Every operation builds a new document, writes it through
//! [`crate::safe_save::write_verified`], and checks it page by page: each output
//! page must match the source page it came from (size and text). A result that
//! does not match is never saved.

use std::ops::Range;
use std::path::Path;

use mupdf::pdf::{InsertPdfOptions, PageSelection, PdfDocument, PdfWriteOptions};
use mupdf::{Document, TextExtractOptions};
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::safe_save::{write_verified, VerifiedOutput};

pub mod export;
pub mod handout;
pub mod markup;
pub mod ocr;
pub mod pages;
pub mod picture;
pub mod render;
pub mod stamp;
pub mod text_edit;

/// Identifies a page by its size and text, so a check can tell whether an
/// output page is the source page it should be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageFingerprint {
    /// Width and height in hundredths of a point (rounded, so float noise
    /// does not matter).
    pub size: [i64; 2],
    /// SHA-256 of the page's extracted text.
    pub text: [u8; 32],
}

impl PageFingerprint {
    /// The same page turned a quarter or three quarters: width and height swap.
    fn turned(self) -> Self {
        Self {
            size: [self.size[1], self.size[0]],
            ..self
        }
    }
}

/// Number of pages in the PDF at `path`.
pub fn page_count(path: &Path) -> Result<usize> {
    let doc = Document::open(path)?;
    usize::try_from(doc.page_count()?).map_err(|_| Error::Invalid("bad page count".into()))
}

/// Fingerprints of every page, in order.
pub fn fingerprints(path: &Path) -> Result<Vec<PageFingerprint>> {
    fingerprints_doc(&Document::open(path)?)
}

pub(crate) fn fingerprints_doc(doc: &Document) -> Result<Vec<PageFingerprint>> {
    let count = doc.page_count()?;
    let mut out = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
    for i in 0..count {
        let page = doc.load_page(i)?;
        let b = page.bounds()?;
        let text = page.text(TextExtractOptions::default())?;
        out.push(PageFingerprint {
            size: [
                ((b.x1 - b.x0) * 100.0).round() as i64,
                ((b.y1 - b.y0) * 100.0).round() as i64,
            ],
            text: Sha256::digest(normalize_text(&text).as_bytes()).into(),
        });
    }
    Ok(out)
}

/// Text order can differ slightly after a page is turned; compare words, not
/// layout.
fn normalize_text(text: &str) -> String {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    words.sort_unstable();
    words.join(" ")
}

/// All text of the PDF, page by page, with a clear marker between pages.
pub fn extract_text(path: &Path) -> Result<String> {
    let doc = Document::open(path)?;
    let mut out = String::new();
    for i in 0..doc.page_count()? {
        let text = doc.load_page(i)?.text(TextExtractOptions::default())?;
        out.push_str(&format!("--- Page {} ---\n", i + 1));
        out.push_str(text.trim_end());
        out.push_str("\n\n");
    }
    Ok(out)
}

/// Makes an editable Word copy of a PDF (MuPDF's DOCX writer). Layout is
/// approximate: text, paragraphs and pictures come across; exact positions
/// may not. The check makes sure the result opens as a Word file and holds
/// the PDF's words.
pub fn to_docx(input: &Path, staging: &Path) -> Result<VerifiedOutput> {
    let mut source_words: Vec<String> = Vec::new();
    {
        let doc = Document::open(input)?;
        for i in 0..doc.page_count()? {
            let text = doc.load_page(i)?.text(TextExtractOptions::default())?;
            source_words.extend(
                text.split_whitespace()
                    .filter(|w| w.chars().any(char::is_alphanumeric))
                    .map(str::to_owned),
            );
        }
    }
    write_verified(
        staging,
        ".docx",
        |out| {
            let doc = Document::open(input)?;
            let out = out
                .to_str()
                .ok_or_else(|| Error::Invalid("the temp path is not valid UTF-8".into()))?;
            let mut writer = mupdf::DocumentWriter::new(out, "docx", "")?;
            for i in 0..doc.page_count()? {
                let page = doc.load_page(i)?;
                let device = writer.begin_page(page.bounds()?)?;
                page.run(&device, &mupdf::Matrix::IDENTITY)?;
                writer.end_page(device)?;
            }
            drop(writer);
            Ok(())
        },
        |out| {
            if crate::ooxml::kind(out) != Some(crate::ooxml::Kind::Docx) {
                return Err(Error::Verify(
                    "the Word copy does not open as a Word file".into(),
                ));
            }
            let text = crate::ooxml::plain_text(out).map_err(|e| Error::Verify(e.to_string()))?;
            let missing = source_words
                .iter()
                .filter(|w| !text.contains(w.as_str()))
                .count();
            if !source_words.is_empty() && missing * 5 > source_words.len() {
                return Err(Error::Verify(format!(
                    "the Word copy lost {missing} of {} words",
                    source_words.len()
                )));
            }
            Ok(())
        },
    )
}

/// Turns `pages` by `degrees` (a multiple of 90; positive is clockwise).
pub fn rotate(
    input: &Path,
    pages: &[usize],
    degrees: i32,
    staging: &Path,
) -> Result<VerifiedOutput> {
    if degrees % 90 != 0 {
        return Err(Error::Invalid(
            "pages can only be turned in quarter turns".into(),
        ));
    }
    if pages.is_empty() {
        return Err(Error::Invalid("pick at least one page to turn".into()));
    }
    let source = fingerprints(input)?;
    let quarter = (degrees / 90).rem_euclid(2) == 1;
    let mut expected = source.clone();
    for &p in pages {
        let fp = source
            .get(p)
            .ok_or_else(|| Error::Invalid(format!("page {} does not exist", p + 1)))?;
        expected[p] = if quarter { fp.turned() } else { *fp };
    }
    write_verified(
        staging,
        ".pdf",
        |out| {
            let doc = PdfDocument::open(input)?;
            for &p in pages {
                let mut page = doc.load_pdf_page(p as i32)?;
                let now = page.rotation()?;
                page.set_rotation((now + degrees).rem_euclid(360))?;
            }
            save(&doc, out)
        },
        |out| expect_pages(out, &expected),
    )
}

/// Rewrites the file without changing any page: drops unused and duplicate
/// objects and compresses streams, fonts and uncompressed images losslessly.
/// Returns `None` when that would not make the file smaller.
pub fn optimize(input: &Path, staging: &Path) -> Result<Option<VerifiedOutput>> {
    let before = std::fs::metadata(input)?.len();
    let expected = fingerprints(input)?;
    let out = write_verified(
        staging,
        ".pdf",
        |out| {
            let doc = PdfDocument::open(input)?;
            let out = out
                .to_str()
                .ok_or_else(|| Error::Invalid("the temp path is not valid UTF-8".into()))?;
            let mut options = PdfWriteOptions::default();
            options
                .set_garbage_level(3)
                .set_compress(true)
                .set_compress_fonts(true)
                .set_compress_images(true);
            doc.save_with_options(out, options)?;
            Ok(())
        },
        |out| expect_pages(out, &expected),
    )?;
    let after = std::fs::metadata(out.path())?.len();
    Ok((after < before).then_some(out))
}

/// Joins `inputs` in order into one PDF.
pub fn merge(inputs: &[&Path], staging: &Path) -> Result<VerifiedOutput> {
    if inputs.len() < 2 {
        return Err(Error::Invalid("pick at least two PDFs to merge".into()));
    }
    let mut expected = Vec::new();
    for input in inputs {
        expected.extend(fingerprints(input)?);
    }
    write_verified(
        staging,
        ".pdf",
        |out| {
            let mut dst = PdfDocument::new();
            for input in inputs {
                let src = PdfDocument::open(*input)?;
                dst.insert_pdf(&src, InsertPdfOptions::default())?;
            }
            save(&dst, out)
        },
        |out| expect_pages(out, &expected),
    )
}

/// Builds a PDF from `pages` of `input`, in the order given. Covers extracting,
/// reordering and duplicating pages. Page numbers start at 0.
pub fn select(input: &Path, pages: &[usize], staging: &Path) -> Result<VerifiedOutput> {
    if pages.is_empty() {
        return Err(Error::Invalid("pick at least one page".into()));
    }
    let source = fingerprints(input)?;
    let expected = pages
        .iter()
        .map(|&p| {
            source.get(p).copied().ok_or_else(|| {
                Error::Invalid(format!(
                    "page {} does not exist (the file has {})",
                    p + 1,
                    source.len()
                ))
            })
        })
        .collect::<Result<Vec<_>>>()?;
    write_verified(
        staging,
        ".pdf",
        |out| {
            let src = PdfDocument::open(input)?;
            let mut dst = PdfDocument::new();
            let options = InsertPdfOptions {
                source_pages: PageSelection::Pages(pages.to_vec()),
                ..InsertPdfOptions::default()
            };
            dst.insert_pdf(&src, options)?;
            save(&dst, out)
        },
        |out| expect_pages(out, &expected),
    )
}

/// Reorders every page of `input`. `order` must use each page exactly once.
pub fn reorder(input: &Path, order: &[usize], staging: &Path) -> Result<VerifiedOutput> {
    let count = page_count(input)?;
    let mut seen = vec![false; count];
    for &p in order {
        match seen.get_mut(p) {
            Some(s) if !*s => *s = true,
            Some(_) => return Err(Error::Invalid(format!("page {} is listed twice", p + 1))),
            None => return Err(Error::Invalid(format!("page {} does not exist", p + 1))),
        }
    }
    if order.len() != count {
        return Err(Error::Invalid(
            "the new order must include every page once".into(),
        ));
    }
    select(input, order, staging)
}

/// Removes `pages` from `input`. At least one page must remain.
pub fn delete(input: &Path, pages: &[usize], staging: &Path) -> Result<VerifiedOutput> {
    let count = page_count(input)?;
    let mut drop = vec![false; count];
    for &p in pages {
        *drop
            .get_mut(p)
            .ok_or_else(|| Error::Invalid(format!("page {} does not exist", p + 1)))? = true;
    }
    let keep: Vec<usize> = (0..count).filter(|&p| !drop[p]).collect();
    if keep.is_empty() {
        return Err(Error::Invalid("a PDF must keep at least one page".into()));
    }
    select(input, &keep, staging)
}

/// Puts two scans of the same sheets together in reading order: front 1,
/// back 1, front 2, back 2… `backs_reversed` is for a stack scanned the
/// other way round, so the backs come last page first. When one file has
/// more pages, its extra pages go at the end.
pub fn interleave(fronts: &Path, backs: &Path, backs_reversed: bool, staging: &Path) -> Result<VerifiedOutput> {
    let f = fingerprints(fronts)?;
    let b = fingerprints(backs)?;
    let order = interleave_order(f.len(), b.len(), backs_reversed);
    let all: Vec<PageFingerprint> = f.iter().chain(&b).copied().collect();
    let expected: Vec<PageFingerprint> = order.iter().map(|&i| all[i]).collect();
    write_verified(
        staging,
        ".pdf",
        |out| {
            let mut both = PdfDocument::new();
            both.insert_pdf(&PdfDocument::open(fronts)?, InsertPdfOptions::default())?;
            both.insert_pdf(&PdfDocument::open(backs)?, InsertPdfOptions::default())?;
            let mut dst = PdfDocument::new();
            let options = InsertPdfOptions {
                source_pages: PageSelection::Pages(order.clone()),
                ..InsertPdfOptions::default()
            };
            dst.insert_pdf(&both, options)?;
            save(&dst, out)
        },
        |out| expect_pages(out, &expected),
    )
}

/// Page order for [`interleave`], as indexes into fronts then backs.
pub fn interleave_order(fronts: usize, backs: usize, backs_reversed: bool) -> Vec<usize> {
    let back = |j: usize| fronts + if backs_reversed { backs - 1 - j } else { j };
    let mut order = Vec::with_capacity(fronts + backs);
    for i in 0..fronts.max(backs) {
        if i < fronts {
            order.push(i);
        }
        if i < backs {
            order.push(back(i));
        }
    }
    order
}

/// Where a word or phrase appears: one page and the boxes around each hit
/// (page points as shown, top-left origin).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Hit {
    pub page: usize,
    pub rects: Vec<[f32; 4]>,
}

/// Most hits looked for on one page.
const HITS_PER_PAGE: u32 = 500;

/// Finds `needle` on every page (any letter case). A hit split over two
/// lines gives one box per line.
pub fn search(path: &Path, needle: &str) -> Result<Vec<Hit>> {
    let needle = needle.trim();
    if needle.is_empty() {
        return Err(Error::Invalid("type something to find".into()));
    }
    let doc = Document::open(path)?;
    let mut out = Vec::new();
    for i in 0..doc.page_count()? {
        let quads = doc.load_page(i)?.search(needle, HITS_PER_PAGE)?;
        let rects: Vec<[f32; 4]> = quads
            .iter()
            .map(|q| {
                let xs = [q.ul.x, q.ur.x, q.ll.x, q.lr.x];
                let ys = [q.ul.y, q.ur.y, q.ll.y, q.lr.y];
                [
                    xs.iter().copied().fold(f32::MAX, f32::min),
                    ys.iter().copied().fold(f32::MAX, f32::min),
                    xs.iter().copied().fold(f32::MIN, f32::max),
                    ys.iter().copied().fold(f32::MIN, f32::max),
                ]
            })
            .collect();
        if !rects.is_empty() {
            out.push(Hit { page: i as usize, rects });
        }
    }
    Ok(out)
}

/// Splits `input` into one PDF per range. Ranges are half-open, 0-based.
pub fn split(input: &Path, ranges: &[Range<usize>], staging: &Path) -> Result<Vec<VerifiedOutput>> {
    if ranges.is_empty() {
        return Err(Error::Invalid("pick at least one range".into()));
    }
    ranges
        .iter()
        .map(|r| {
            if r.is_empty() {
                return Err(Error::Invalid("a split part cannot be empty".into()));
            }
            let pages: Vec<usize> = r.clone().collect();
            select(input, &pages, staging)
        })
        .collect()
}

pub(crate) fn save(doc: &PdfDocument, out: &Path) -> Result<()> {
    let out = out
        .to_str()
        .ok_or_else(|| Error::Invalid("the temp path is not valid UTF-8".into()))?;
    let mut options = PdfWriteOptions::default();
    // Drop objects no page uses any more, and compress streams.
    options.set_garbage(true).set_compress(true);
    doc.save_with_options(out, options)?;
    Ok(())
}

/// Checks `out` has as many pages as `source` and that every page not listed
/// in `changed` is exactly the source page.
pub(crate) fn expect_pages_except(
    out: &Path,
    source: &[PageFingerprint],
    changed: &[usize],
) -> Result<()> {
    let got =
        fingerprints(out).map_err(|e| Error::Verify(format!("the result does not open: {e}")))?;
    if got.len() != source.len() {
        return Err(Error::Verify(format!(
            "expected {} pages, got {}",
            source.len(),
            got.len()
        )));
    }
    for (i, (g, s)) in got.iter().zip(source).enumerate() {
        if changed.contains(&i) {
            if g.size != s.size {
                return Err(Error::Verify(format!("page {} changed size", i + 1)));
            }
        } else if g != s {
            return Err(Error::Verify(format!(
                "page {} changed but should not have",
                i + 1
            )));
        }
    }
    Ok(())
}

pub(crate) fn expect_pages(out: &Path, expected: &[PageFingerprint]) -> Result<()> {
    let got =
        fingerprints(out).map_err(|e| Error::Verify(format!("the result does not open: {e}")))?;
    if got.len() != expected.len() {
        return Err(Error::Verify(format!(
            "expected {} pages, got {}",
            expected.len(),
            got.len()
        )));
    }
    if let Some(i) = got.iter().zip(expected).position(|(g, e)| g != e) {
        return Err(Error::Verify(format!(
            "page {} does not match its source page",
            i + 1
        )));
    }
    Ok(())
}
