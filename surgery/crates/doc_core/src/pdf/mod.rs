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

/// Identifies a page by its size and text, so a check can tell whether an
/// output page is the source page it should be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageFingerprint([u8; 32]);

/// Number of pages in the PDF at `path`.
pub fn page_count(path: &Path) -> Result<usize> {
    let doc = Document::open(path)?;
    usize::try_from(doc.page_count()?).map_err(|_| Error::Invalid("bad page count".into()))
}

/// Fingerprints of every page, in order.
pub fn fingerprints(path: &Path) -> Result<Vec<PageFingerprint>> {
    let doc = Document::open(path)?;
    let count = doc.page_count()?;
    let mut out = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
    for i in 0..count {
        let page = doc.load_page(i)?;
        let b = page.bounds()?;
        let text = page.text(TextExtractOptions::default())?;
        let mut h = Sha256::new();
        for v in [b.x0, b.y0, b.x1, b.y1] {
            // Round to a hundredth of a point so float noise does not matter.
            h.update(((v * 100.0).round() as i64).to_le_bytes());
        }
        h.update(text.as_bytes());
        out.push(PageFingerprint(h.finalize().into()));
    }
    Ok(out)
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

fn save(doc: &PdfDocument, out: &Path) -> Result<()> {
    let out = out
        .to_str()
        .ok_or_else(|| Error::Invalid("the temp path is not valid UTF-8".into()))?;
    let mut options = PdfWriteOptions::default();
    // Drop objects no page uses any more, and compress streams.
    options.set_garbage(true).set_compress(true);
    doc.save_with_options(out, options)?;
    Ok(())
}

fn expect_pages(out: &Path, expected: &[PageFingerprint]) -> Result<()> {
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
