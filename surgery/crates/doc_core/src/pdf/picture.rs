//! Pictures (JPG and PNG) as PDF pages, so photos and screenshots can be
//! stitched together with each other and with PDFs.
//!
//! Each picture becomes one page, the width of an A4 page, its height
//! following the picture so nothing is cropped or padded. The picture's own
//! compressed data goes into the PDF as it is (a JPG is not re-compressed), and
//! a phone photo's "turn this way" tag is applied, so it stands the right way
//! up. The result is checked by drawing both and comparing them.

use std::fs;
use std::path::Path;

use mupdf::{Colorspace, Document, DocumentWriter, Matrix, Rect};

use crate::error::{Error, Result};
use crate::safe_save::{write_verified, VerifiedOutput};

/// Page width for pictures: A4, in points.
pub const PAGE_WIDTH: f32 = 595.0;
/// Longest page edge PDF readers reliably accept (200 inches).
const MAX_EDGE: f32 = 14_400.0;
/// Width of the small drawings compared by the check.
const CHECK_PX: f32 = 96.0;
/// Largest average difference (0..255 per colour) the check allows. The
/// picture data is copied, not re-compressed, so real results are near 0.
const MAX_DIFF: f64 = 6.0;

/// The MIME type of a picture this app can turn into a page, by its first
/// bytes; `None` for anything else.
/// The EXIF orientation of a JPEG (1 = upright, 3 = upside down, 6 = turn a
/// quarter clockwise to show, 8 = a quarter anticlockwise; 2, 4, 5, 7 are
/// mirrored). 1 when the file has no such tag.
pub fn jpeg_orientation(bytes: &[u8]) -> u16 {
    let mut i = 2;
    while i + 4 <= bytes.len() && bytes.starts_with(&[0xFF, 0xD8]) {
        if bytes[i] != 0xFF {
            break;
        }
        let marker = bytes[i + 1];
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if marker == 0xDA || len < 2 {
            break; // picture data starts; no more headers
        }
        let seg = &bytes[(i + 4).min(bytes.len())..(i + 2 + len).min(bytes.len())];
        if marker == 0xE1 && seg.starts_with(b"Exif\0\0") {
            if let Some(o) = exif_orientation(&seg[6..]) {
                return o;
            }
        }
        i += 2 + len;
    }
    1
}

fn exif_orientation(t: &[u8]) -> Option<u16> {
    let le = match t.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<u16> {
        let b = t.get(o..o + 2)?;
        Some(if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    };
    let u32_at = |o: usize| -> Option<u32> {
        let b = t.get(o..o + 4)?;
        let a = [b[0], b[1], b[2], b[3]];
        Some(if le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) })
    };
    let ifd = u32_at(4)? as usize;
    let n = u16_at(ifd)? as usize;
    for k in 0..n.min(64) {
        let e = ifd + 2 + k * 12;
        if u16_at(e)? == 0x0112 {
            let v = u16_at(e + 8)?;
            return (1..=8).contains(&v).then_some(v);
        }
    }
    None
}

pub fn picture_type(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else {
        None
    }
}

/// Whether the file is a JPG or PNG picture.
pub fn is_picture(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 8];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && picture_type(&head).is_some()
}

/// Makes a PDF with the picture as its page. `input` is only read.
pub fn to_pdf(input: &Path, staging: &Path) -> Result<VerifiedOutput> {
    let bytes = fs::read(input)?;
    let mime = picture_type(&bytes)
        .ok_or_else(|| Error::Invalid("this is not a JPG or PNG picture".into()))?;
    let source = Document::from_bytes(&bytes, mime)
        .map_err(|e| Error::Invalid(format!("the picture could not be read: {e}")))?;
    let count = source.page_count()?;
    if count < 1 {
        return Err(Error::Invalid("the picture is empty".into()));
    }
    write_verified(
        staging,
        ".pdf",
        |out| {
            let out = out
                .to_str()
                .ok_or_else(|| Error::Invalid("the temp path is not valid UTF-8".into()))?;
            let mut writer = DocumentWriter::new(out, "pdf", "compress")?;
            for i in 0..count {
                let page = source.load_page(i)?;
                let (scale, media) = fit(page.bounds()?)?;
                let device = writer.begin_page(media)?;
                page.run(&device, &Matrix::new_scale(scale, scale))?;
                writer.end_page(device)?;
            }
            // Dropping the writer finishes the file.
            drop(writer);
            Ok(())
        },
        |out| check(&source, out),
    )
}

/// Scale and page box for a picture page with bounds `b`.
fn fit(b: Rect) -> Result<(f32, Rect)> {
    let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
    if !(w > 0.0 && h > 0.0) {
        return Err(Error::Invalid("the picture has no size".into()));
    }
    let mut scale = PAGE_WIDTH / w;
    if h * scale > MAX_EDGE {
        // A very tall picture (a long screenshot): narrower page instead.
        scale = MAX_EDGE / h;
    }
    Ok((
        scale,
        Rect {
            x0: 0.0,
            y0: 0.0,
            x1: w * scale,
            y1: h * scale,
        },
    ))
}

/// The result must have one page per picture page, of the right size, that
/// looks like the picture.
fn check(source: &Document, out: &Path) -> Result<()> {
    let result = Document::open(out)
        .map_err(|e| Error::Verify(format!("the result does not open: {e}")))?;
    if !result.is_pdf() || result.page_count()? != source.page_count()? {
        return Err(Error::Verify("the result has the wrong number of pages".into()));
    }
    for i in 0..source.page_count()? {
        let (src, got) = (source.load_page(i)?, result.load_page(i)?);
        let (_, want) = fit(src.bounds()?)?;
        let b = got.bounds()?;
        if (b.x1 - b.x0 - want.x1).abs() > 0.5 || (b.y1 - b.y0 - want.y1).abs() > 0.5 {
            return Err(Error::Verify(format!("page {} has the wrong size", i + 1)));
        }
        let diff = difference(&small(&src)?, &small(&got)?);
        if diff > MAX_DIFF {
            return Err(Error::Verify(format!(
                "page {} does not look like the picture (difference {diff:.1})",
                i + 1
            )));
        }
    }
    Ok(())
}

/// A small RGB drawing of a page, about `CHECK_PX` wide.
fn small(page: &mupdf::Page) -> Result<mupdf::Pixmap> {
    let b = page.bounds()?;
    let s = CHECK_PX / (b.x1 - b.x0);
    Ok(page.to_pixmap(&Matrix::new_scale(s, s), &Colorspace::device_rgb(), false, false)?)
}

/// Average difference per colour over the area both drawings share.
fn difference(a: &mupdf::Pixmap, b: &mupdf::Pixmap) -> f64 {
    let (w, h) = (a.width().min(b.width()), a.height().min(b.height()));
    // Ignore the outer row and column: rounding can differ there by a pixel.
    if w < 3 || h < 3 {
        return 0.0;
    }
    let row = |p: &mupdf::Pixmap, y: u32| {
        let start = y as usize * p.stride() as usize;
        p.samples()[start..start + p.width() as usize * p.n() as usize].to_vec()
    };
    let (na, nb) = (a.n() as usize, b.n() as usize);
    let (mut sum, mut count) = (0u64, 0u64);
    for y in 1..h - 1 {
        let (ra, rb) = (row(a, y), row(b, y));
        for x in 1..(w - 1) as usize {
            for c in 0..3 {
                sum += u64::from(ra[x * na + c].abs_diff(rb[x * nb + c]));
                count += 1;
            }
        }
    }
    sum as f64 / count.max(1) as f64
}
