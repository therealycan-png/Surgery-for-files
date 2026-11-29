//! "Make searchable": offline OCR for scanned pages.
//!
//! Only pages that have no text are read. Each one is rendered and passed to
//! Tesseract (inside MuPDF); the words it finds are then written onto the
//! ORIGINAL page as invisible text at the right positions. The page looks
//! exactly as before (no re-encoding, no size blow-up), and its text can now
//! be searched, selected, copied and redacted. Pages that already have text
//! are not touched.

use std::path::Path;

use mupdf::pdf::{InsertFontOptions, PdfDocument};
use mupdf::{Document, DocumentWriter, Matrix, Point, TextExtractOptions};
use serde::Serialize;

use super::{expect_pages_except, fingerprints, save};
use crate::error::{Error, Result};
use crate::safe_save::{write_verified, VerifiedOutput};

/// Render resolution for OCR. 300 dpi is Tesseract's sweet spot.
const OCR_DPI: u32 = 300;

/// Tesseract's image library (Leptonica) refuses to run on two threads at
/// once, so OCR jobs take turns. Everything else stays parallel.
static OCR_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// What OCR did.
#[derive(Debug, Serialize)]
pub struct OcrSummary {
    /// Pages that had no text and were read.
    pub pages_read: usize,
    /// Words found and added, over all pages.
    pub words_added: usize,
}

/// Reads every page without text. `tessdata_dir` holds `<lang>.traineddata`.
/// Returns `None` when every page already has text.
pub fn make_searchable(
    input: &Path,
    tessdata_dir: &Path,
    lang: &str,
    staging: &Path,
) -> Result<Option<(VerifiedOutput, OcrSummary)>> {
    if !lang
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '+')
        || lang.is_empty()
    {
        return Err(Error::Invalid("unknown OCR language".into()));
    }
    for l in lang.split('+') {
        if !tessdata_dir.join(format!("{l}.traineddata")).is_file() {
            return Err(Error::Invalid(format!(
                "the OCR language data for '{l}' is missing"
            )));
        }
    }
    let datadir = tessdata_dir
        .to_str()
        .filter(|s| !s.contains(','))
        .ok_or_else(|| Error::Invalid("the OCR data folder path is not usable".into()))?;

    // 1. Which pages need reading?
    let doc = Document::open(input)?;
    let mut targets = Vec::new();
    for i in 0..doc.page_count()? {
        if doc
            .load_page(i)?
            .text(TextExtractOptions::default())?
            .trim()
            .is_empty()
        {
            targets.push(i as usize);
        }
    }
    if targets.is_empty() {
        return Ok(None);
    }

    // 2. OCR each of them into word boxes, one OCR job at a time.
    std::fs::create_dir_all(staging)?;
    let _turn = OCR_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut found: Vec<(usize, Vec<mupdf::TextWord>)> = Vec::new();
    for &p in &targets {
        let page = doc.load_page(p as i32)?;
        let tmp = tempfile::Builder::new()
            .suffix(".pdf")
            .tempfile_in(staging)?
            .into_temp_path();
        let tmp_str = tmp
            .to_str()
            .ok_or_else(|| Error::Invalid("bad temp path".into()))?;
        {
            let options = format!("resolution={OCR_DPI},ocr-language={lang},ocr-datadir={datadir}");
            let mut writer = DocumentWriter::with_ocr(tmp_str, &options)?;
            let device = writer.begin_page(page.bounds()?)?;
            page.run(&device, &Matrix::IDENTITY)?;
            writer.end_page(device)?;
        }
        let ocr_doc = Document::open(tmp_str)?;
        let words: Vec<_> = ocr_doc
            .load_page(0)?
            .words(TextExtractOptions::default())?
            .into_iter()
            .filter(|w| !w.text.trim().is_empty())
            .collect();
        found.push((p, words));
    }
    drop(_turn);
    let words_added: usize = found.iter().map(|(_, w)| w.len()).sum();
    let summary = OcrSummary {
        pages_read: targets.len(),
        words_added,
    };
    if words_added == 0 {
        // Nothing readable: do not produce a "new" file that is the same.
        return Err(Error::Invalid(
            "no readable text was found on the scanned pages".into(),
        ));
    }

    // 3. Write the words invisibly onto the original pages.
    let source = fingerprints(input)?;
    let with_words: Vec<usize> = found
        .iter()
        .filter(|(_, w)| !w.is_empty())
        .map(|(p, _)| *p)
        .collect();
    let out = write_verified(
        staging,
        ".pdf",
        |out| {
            let mut pdf = PdfDocument::open(input)?;
            for (p, words) in &found {
                if words.is_empty() {
                    continue;
                }
                let mut page = pdf.load_pdf_page(*p as i32)?;
                let (font, _, _) =
                    page.insert_font(&mut pdf, &InsertFontOptions::new("Helvetica"))?;
                let to_user = page
                    .ctm()?
                    .invert()
                    .ok_or_else(|| Error::Invalid("this page cannot be mapped".into()))?;
                let mut stream = String::from("q\n");
                for w in words {
                    stream.push_str(&invisible_word(&font, w, &to_user));
                }
                stream.push_str("Q\n");
                page.insert_contents(&mut pdf, stream.as_bytes(), true)?;
            }
            save(&pdf, out)
        },
        |out| {
            expect_pages_except(out, &source, &targets)?;
            let doc = Document::open(out)?;
            for &p in &with_words {
                if doc
                    .load_page(p as i32)?
                    .text(TextExtractOptions::default())?
                    .trim()
                    .is_empty()
                {
                    return Err(Error::Verify(format!(
                        "page {} is still not searchable",
                        p + 1
                    )));
                }
            }
            Ok(())
        },
    )?;
    Ok(Some((out, summary)))
}

/// One word as invisible text (render mode 3), stretched to the box the OCR
/// found, in the page's own coordinate system.
fn invisible_word(font: &str, w: &mupdf::TextWord, to_user: &Matrix) -> String {
    let b = w.bounds;
    let size = ((b.y1 - b.y0) * 0.9).max(1.0);
    let chars = w.text.chars().count().max(1) as f32;
    // Helvetica's average glyph is about half an em wide.
    let stretch = ((b.x1 - b.x0) / (0.5 * chars * size)).clamp(0.2, 5.0);
    let base = b.y1 - 0.2 * size;
    let map = |x: f32, y: f32| to_user.clone() * Point::new(x, y);
    let o = map(b.x0, base);
    let x = map(b.x0 + size * stretch, base);
    let y = map(b.x0, base - size);
    format!(
        "BT 3 Tr /{font} 1 Tf {:.4} {:.4} {:.4} {:.4} {:.3} {:.3} Tm ({}) Tj ET\n",
        x.x - o.x,
        x.y - o.y,
        y.x - o.x,
        y.y - o.y,
        o.x,
        o.y,
        pdf_string(&w.text)
    )
}

/// Escapes text for a PDF literal string in a Latin (WinAnsi) font.
fn pdf_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            c if (c as u32) < 0x100 => out.push_str(&format!("\\{:03o}", c as u32)),
            _ => out.push('?'),
        }
    }
    out
}
