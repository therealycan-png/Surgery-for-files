//! Compressing PDFs.
//!
//! Every picture is read the way a PDF viewer draws it (MuPDF draws it on
//! a page of its own), so JPEG 2000, CMYK print photos, palette pictures,
//! 16-bit pictures and pictures with odd colour settings can all be made
//! smaller, not only plain JPEGs.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;

use mupdf::pdf::{PdfDocument, PdfObject, PdfWriteOptions};
use mupdf::{Buffer, Colorspace, Document, Matrix, Pixmap, Size};

use super::{encode_jpeg, grey_if_grey, is_photo, packed_samples, Level, Saving};
use crate::error::{Error, Result};
use crate::pdf::picture::jpeg_orientation;
use crate::pdf::{expect_pages, fingerprints};
use crate::safe_save::{write_verified, VerifiedOutput};

/// Pictures smaller than this are left alone: there is little to gain.
const SMALL_PICTURE: usize = 16 * 1024;

/// Compresses a PDF. `None` when it is already as small as this level makes it.
pub fn pdf(input: &Path, level: Level, staging: &Path) -> Result<Option<(VerifiedOutput, Saving)>> {
    let before = fs::metadata(input)?.len();
    let expected = fingerprints(input)?;
    let out = write_verified(
        staging,
        ".pdf",
        |out| {
            let mut doc = PdfDocument::open(input)?;
            if let Some(max) = level.max_edge() {
                shrink_pdf_images(&mut doc, max, level.quality())?;
            }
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
        |out| {
            expect_pages(out, &expected)?;
            looks_the_same(input, out)
        },
    )?;
    let after = fs::metadata(out.path())?.len();
    // Less than 1% smaller is not worth a new version.
    Ok((after * 100 < before * 99).then_some((out, Saving { before, after })))
}

/// A smaller picture to put in place of the old one.
enum NewPicture {
    Jpeg(Vec<u8>),
    /// Lossless (Flate), for pictures that are not photos.
    Flate(Vec<u8>),
}

/// Replaces pictures in the PDF with smaller ones, in place.
fn shrink_pdf_images(doc: &mut PdfDocument, max: u32, quality: u8) -> Result<()> {
    let count = doc.count_objects()? as i32;
    // Soft masks are a picture's see-through layer: never made lossy.
    let mut masks = BTreeSet::new();
    let mut images = Vec::new();
    for num in 1..count {
        let obj = doc.new_indirect(num, 0)?;
        if !obj.is_stream().unwrap_or(false) || !is_name(&obj, "Subtype", b"Image") {
            continue;
        }
        for key in ["SMask", "Mask"] {
            if let Some(m) = obj.get_dict(key)? {
                if m.is_indirect()? {
                    masks.insert(m.as_indirect()?);
                }
            }
        }
        images.push(num);
    }
    for num in images {
        if masks.contains(&num) {
            continue;
        }
        let mut obj = doc.new_indirect(num, 0)?;
        // A failure on one odd picture leaves that picture as it was.
        let Ok(Some((new, pix))) = smaller_image(&obj, max, quality) else {
            continue;
        };
        let (filter, bytes) = match new {
            NewPicture::Jpeg(b) => ("DCTDecode", b),
            NewPicture::Flate(b) => ("FlateDecode", b),
        };
        obj.write_raw_stream_buffer(&Buffer::from_bytes(&bytes)?)?;
        obj.dict_put("Filter", PdfObject::new_name(filter)?)?;
        // The old picture's decoding settings are already drawn in.
        obj.dict_delete("DecodeParms")?;
        obj.dict_delete("Decode")?;
        obj.dict_put("Width", PdfObject::new_int(pix.width() as i32)?)?;
        obj.dict_put("Height", PdfObject::new_int(pix.height() as i32)?)?;
        obj.dict_put("BitsPerComponent", PdfObject::new_int(8)?)?;
        let cs = if pix.n() == 1 { "DeviceGray" } else { "DeviceRGB" };
        obj.dict_put("ColorSpace", PdfObject::new_name(cs)?)?;
    }
    Ok(())
}

/// The picture made smaller, with its new pixels; `None` to leave it alone.
fn smaller_image(obj: &PdfObject, max: u32, quality: u8) -> Result<Option<(NewPicture, Pixmap)>> {
    let int = |k: &str| -> Result<i32> { Ok(obj.get_dict(k)?.map(|v| v.as_int()).transpose()?.unwrap_or(0)) };
    let (w, h, bpc) = (int("Width")?, int("Height")?, int("BitsPerComponent")?);
    // Left alone: stencils (drawn in the fill colour), colour-key masks
    // (they match exact old colours), JPEG 2000 with its own see-through
    // layer, and black-and-white scans (already as small as they get).
    if w < 1
        || h < 1
        || bpc == 1
        || obj.get_dict("ImageMask")?.is_some_and(|b| b.as_bool().unwrap_or(false))
        || obj.get_dict("Mask")?.is_some_and(|m| m.is_array().unwrap_or(false))
        || obj.get_dict("SMaskInData")?.is_some_and(|v| v.as_int().unwrap_or(0) != 0)
    {
        return Ok(None);
    }
    let raw = obj.read_raw_stream()?;
    if raw.len() < SMALL_PICTURE {
        return Ok(None);
    }
    let filters = filter_names(obj)?;
    let last = filters.last().map(String::as_str);
    // A turn tag inside a PDF picture is ignored by PDF readers but not by
    // every decoder; such pictures are left alone.
    if last == Some("DCTDecode") && filters.len() == 1 && jpeg_orientation(&raw) != 1 {
        return Ok(None);
    }
    let lossy = matches!(last, Some("DCTDecode" | "JPXDecode"));
    let (w, h) = (w as u32, h as u32);
    let scale = (max as f32 / w.max(h) as f32).min(1.0);
    let tw = ((w as f32 * scale).round() as u32).max(1);
    let th = ((h as f32 * scale).round() as u32).max(1);
    let shrinks = tw < w;
    let pix = grey_if_grey(draw_pdf_image(obj, tw, th)?)?;
    let jpeg = encode_jpeg(&pix, quality)?;
    if lossy {
        // Already a photo format: keep it when clearly smaller.
        return Ok((jpeg.len() * 10 < raw.len() * 9).then_some((NewPicture::Jpeg(jpeg), pix)));
    }
    // A lossless picture becomes a JPEG only when it is a photo and the
    // JPEG is much smaller; otherwise it stays lossless, scaled down.
    if jpeg.len() * 10 < raw.len() * 7 && is_photo(&pix)? {
        return Ok(Some((NewPicture::Jpeg(jpeg), pix)));
    }
    if shrinks {
        let flate = deflate(&packed_samples(&pix))?;
        if flate.len() * 10 < raw.len() * 9 {
            return Ok(Some((NewPicture::Flate(flate), pix)));
        }
    }
    Ok(None)
}

/// Draws a PDF picture as the viewer shows it, at `w` x `h` pixels, on a
/// page of a scratch document. Its see-through layer is left out (it stays
/// in the file as it was).
fn draw_pdf_image(obj: &PdfObject, w: u32, h: u32) -> Result<Pixmap> {
    let mut scratch = PdfDocument::new();
    let copy = scratch.graft_object(obj)?;
    if let Some(mut dict) = copy.resolve()? {
        dict.dict_delete("SMask")?;
        dict.dict_delete("Mask")?;
    }
    {
        let mut page = scratch.new_page(Size { width: w as f32, height: h as f32 })?;
        let mut resources = page.resources()?;
        let mut xobjects = scratch.new_dict()?;
        xobjects.dict_put("Im0", copy)?;
        resources.dict_put("XObject", xobjects)?;
        let ops = format!("q {w} 0 0 {h} 0 0 cm /Im0 Do Q");
        page.insert_contents(&mut scratch, ops.as_bytes(), true)?;
    }
    let page = scratch.load_page(0)?;
    Ok(page.to_pixmap(&Matrix::IDENTITY, &Colorspace::device_rgb(), false, false)?)
}

fn deflate(data: &[u8]) -> Result<Vec<u8>> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(9));
    e.write_all(data)?;
    Ok(e.finish()?)
}

pub(crate) fn filter_names(obj: &PdfObject) -> Result<Vec<String>> {
    let name = |o: &PdfObject| -> Result<String> { Ok(String::from_utf8_lossy(&o.as_name()?).into_owned()) };
    Ok(match obj.get_dict("Filter")? {
        None => Vec::new(),
        Some(f) if f.is_name()? => vec![name(&f)?],
        Some(f) if f.is_array()? => {
            let mut v = Vec::new();
            for i in 0..f.len()? as i32 {
                if let Some(x) = f.get_array(i)? {
                    v.push(name(&x)?);
                }
            }
            v
        }
        Some(_) => vec!["?".into()],
    })
}

pub(crate) fn is_name(obj: &PdfObject, key: &str, want: &[u8]) -> bool {
    matches!(obj.get_dict(key), Ok(Some(v)) if v.is_name().unwrap_or(false) && v.as_name().ok().as_deref() == Some(want))
}

/// Every page drawn small looks the same before and after.
fn looks_the_same(a: &Path, b: &Path) -> Result<()> {
    const WIDTH: f32 = 72.0;
    const MAX_DIFF: f64 = 14.0;
    let (da, db) = (Document::open(a)?, Document::open(b)?);
    for i in 0..da.page_count()? {
        let draw = |d: &Document| -> Result<Pixmap> {
            let page = d.load_page(i)?;
            let bounds = page.bounds()?;
            let s = WIDTH / (bounds.x1 - bounds.x0).max(1.0);
            Ok(page.to_pixmap(&Matrix::new_scale(s, s), &Colorspace::device_rgb(), false, false)?)
        };
        let (pa, pb) = (draw(&da)?, draw(&db)?);
        let diff = mean_difference(&pa, &pb);
        if diff > MAX_DIFF {
            return Err(Error::Verify(format!(
                "page {} would look different after compressing (difference {diff:.1})",
                i + 1
            )));
        }
    }
    Ok(())
}

fn mean_difference(a: &Pixmap, b: &Pixmap) -> f64 {
    let (w, h) = (a.width().min(b.width()) as usize, a.height().min(b.height()) as usize);
    let (sa, sb) = (a.stride() as usize, b.stride() as usize);
    let (na, nb) = (a.n() as usize, b.n() as usize);
    let (pa, pb) = (a.samples(), b.samples());
    let (mut sum, mut count) = (0u64, 0u64);
    for y in 0..h {
        for x in 0..w {
            for c in 0..3 {
                sum += u64::from(pa[y * sa + x * na + c].abs_diff(pb[y * sb + x * nb + c]));
                count += 1;
            }
        }
    }
    sum as f64 / count.max(1) as f64
}
