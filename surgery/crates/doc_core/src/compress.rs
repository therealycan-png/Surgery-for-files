//! Making files smaller: PDFs, Word and PowerPoint files, and pictures.
//!
//! Three levels, the same for every kind of file:
//! - **Light**: lossless. Unused data is dropped and streams are packed
//!   tighter; pictures are not touched.
//! - **Recommended**: pictures larger than 1800 pixels on their long edge
//!   are scaled down and stored as JPEG at quality 72. Text and drawings are
//!   never touched, so they stay sharp.
//! - **Strong**: the same with 1100 pixels and quality 50.
//!
//! A picture is only replaced when the new one is clearly smaller. Every
//! result is checked before it is kept: for PDFs, the same pages with the
//! same text that look the same; for Word and PowerPoint, every part other
//! than the pictures byte for byte the same, and every picture still opens
//! with the same shape. A result that is not smaller is not kept.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use mupdf::pdf::{PdfDocument, PdfObject, PdfWriteOptions};
use mupdf::{Buffer, ColorParams, Colorspace, Device, Document, Image, ImageFormat, Matrix, Pixmap};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::ooxml::package::Package;
use crate::pdf::picture::jpeg_orientation;
use crate::pdf::{expect_pages, fingerprints};
use crate::safe_save::{write_verified, VerifiedOutput};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Light,
    #[default]
    Recommended,
    Strong,
}

impl Level {
    /// Longest picture edge kept, in pixels; `None` leaves pictures alone.
    pub fn max_edge(self) -> Option<u32> {
        match self {
            Self::Light => None,
            Self::Recommended => Some(1800),
            Self::Strong => Some(1100),
        }
    }

    pub fn quality(self) -> u8 {
        match self {
            Self::Light => 90,
            Self::Recommended => 72,
            Self::Strong => 50,
        }
    }
}

/// Sizes before and after, in bytes.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Saving {
    pub before: u64,
    pub after: u64,
}

impl Saving {
    pub fn message(self) -> String {
        let pct = 100 - (self.after * 100 / self.before.max(1));
        format!(
            "{} → {} ({pct}% smaller).",
            human(self.before),
            human(self.after)
        )
    }
}

pub fn human(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1 << 20) as f64),
        b if b >= 1 << 10 => format!("{} KB", b >> 10),
        b => format!("{b} bytes"),
    }
}

// ---------------------------------------------------------------- pictures

/// A picture made smaller, in the same format (JPEG stays JPEG, PNG stays
/// PNG). `None` when it is already as small as this level makes it.
pub fn picture_bytes(bytes: &[u8], level: Level) -> Result<Option<Vec<u8>>> {
    let Some(max) = level.max_edge() else {
        return Ok(None);
    };
    let jpeg = bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
    let png = bytes.starts_with(&[0x89, b'P', b'N', b'G']);
    if !jpeg && !png {
        return Ok(None);
    }
    let image = Image::from_bytes(bytes)
        .map_err(|e| Error::Invalid(format!("a picture could not be read: {e}")))?;
    let out = if jpeg {
        // A phone's "turned" tag is not kept in the new file, so the turn
        // is drawn into the pixels. Mirrored photos are left alone.
        let turn = jpeg_orientation(bytes);
        if ![1, 3, 6, 8].contains(&turn) {
            return Ok(None);
        }
        let pix = draw_oriented(&image, max, false, turn)?;
        encode_jpeg(&pix, level.quality())?
    } else {
        // PNGs stay PNG (they may be see-through); only their size changes.
        let (w, h) = (image.width(), image.height());
        if w.max(h) <= max {
            return Ok(None);
        }
        let alpha = image.to_pixmap()?.alpha();
        let pix = draw_scaled(&image, max, alpha)?;
        let mut v = Vec::new();
        pix.write_to(&mut v, ImageFormat::PNG)?;
        v
    };
    Ok((out.len() * 10 < bytes.len() * 9).then_some(out))
}

/// Compresses a JPG or PNG file into `staging`. `None` if not smaller.
pub fn picture(input: &Path, level: Level, staging: &Path) -> Result<Option<(VerifiedOutput, Saving)>> {
    let bytes = fs::read(input)?;
    let suffix = if bytes.starts_with(&[0x89, b'P']) { ".png" } else { ".jpg" };
    let Some(small) = picture_bytes(&bytes, level)? else {
        return Ok(None);
    };
    let before = upright_shape(&bytes)?;
    let out = write_verified(
        staging,
        suffix,
        |out| Ok(fs::write(out, &small)?),
        |out| same_shape(before, upright_shape(&fs::read(out)?)?),
    )?;
    let saving = Saving { before: bytes.len() as u64, after: small.len() as u64 };
    Ok(Some((out, saving)))
}

/// Draws an image at most `max` pixels on its long edge, as RGB or grey
/// (or RGBA when `alpha`), converting any colour space on the way.
pub(crate) fn draw_scaled(image: &Image, max: u32, alpha: bool) -> Result<Pixmap> {
    draw_oriented(image, max, alpha, 1)
}

/// Like [`draw_scaled`], turned upright for EXIF orientation 1, 3, 6 or 8.
fn draw_oriented(image: &Image, max: u32, alpha: bool, turn: u16) -> Result<Pixmap> {
    let (w, h) = (image.width().max(1), image.height().max(1));
    let scale = (max as f32 / w.max(h) as f32).min(1.0);
    let (sw, sh) = (
        ((w as f32 * scale).round() as i32).max(1),
        ((h as f32 * scale).round() as i32).max(1),
    );
    let quarter = turn == 6 || turn == 8;
    let (tw, th) = if quarter { (sh, sw) } else { (sw, sh) };
    let (fw, fh) = (tw as f32, th as f32);
    // Maps the picture's unit square onto the target, turned.
    let place = match turn {
        3 => Matrix::new(-fw, 0.0, 0.0, -fh, fw, fh),
        6 => Matrix::new(0.0, fh, -fw, 0.0, fw, 0.0),
        8 => Matrix::new(0.0, -fh, fw, 0.0, 0.0, fh),
        _ => Matrix::new_scale(fw, fh),
    };
    let gray = image.color_space().is_some_and(|c| c.n() == 1) && !alpha;
    let cs = if gray { Colorspace::device_gray() } else { Colorspace::device_rgb() };
    let mut target = Pixmap::new_with_w_h(&cs, tw, th, alpha)?;
    if alpha {
        target.clear()?;
    } else {
        target.clear_with(255)?;
    }
    {
        let device = Device::from_pixmap(&target)?;
        device.fill_image(
            image,
            &place,
            1.0,
            ColorParams::default(),
        )?;
    }
    Ok(target)
}

/// JPEG bytes of an RGB or grey pixmap without alpha.
pub(crate) fn encode_jpeg(pix: &Pixmap, quality: u8) -> Result<Vec<u8>> {
    let (w, h, n) = (pix.width() as usize, pix.height() as usize, pix.n() as usize);
    let stride = pix.stride() as usize;
    let mut data = Vec::with_capacity(w * h * n);
    for row in pix.samples().chunks(stride).take(h) {
        data.extend_from_slice(&row[..w * n]);
    }
    let color = match n {
        1 => jpeg_encoder::ColorType::Luma,
        3 => jpeg_encoder::ColorType::Rgb,
        _ => return Err(Error::Invalid("unexpected picture colours".into())),
    };
    let (w16, h16) = (
        u16::try_from(w).map_err(|_| Error::Invalid("picture too wide".into()))?,
        u16::try_from(h).map_err(|_| Error::Invalid("picture too tall".into()))?,
    );
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, quality.clamp(1, 100))
        .encode(&data, w16, h16, color)
        .map_err(|e| Error::Invalid(format!("could not write a JPEG: {e}")))?;
    Ok(out)
}

/// Width and height of a picture file as it is shown (after any turn tag).
fn upright_shape(bytes: &[u8]) -> Result<(u32, u32)> {
    let img = Image::from_bytes(bytes)?;
    let turned = bytes.starts_with(&[0xFF, 0xD8]) && jpeg_orientation(bytes) >= 5;
    Ok(if turned { (img.height(), img.width()) } else { (img.width(), img.height()) })
}

fn shape(i: &Image) -> (u32, u32) {
    (i.width(), i.height())
}

/// Same aspect ratio, within a pixel of rounding.
fn same_shape(a: (u32, u32), b: (u32, u32)) -> Result<()> {
    let (aw, ah, bw, bh) = (a.0 as f32, a.1 as f32, b.0 as f32, b.1 as f32);
    if bw < 1.0 || bh < 1.0 || ((aw / ah) - (bw / bh)).abs() > 2.0 / bw.min(bh) + 0.01 {
        return Err(Error::Verify("a picture changed shape".into()));
    }
    Ok(())
}

// --------------------------------------------------------------------- PDF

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

/// Replaces large pictures in the PDF with smaller JPEGs, in place.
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
        if let Ok(Some((jpeg, w, h, gray))) = smaller_image(&obj, max, quality) {
            obj.write_raw_stream_buffer(&Buffer::from_bytes(&jpeg)?)?;
            obj.dict_put("Filter", PdfObject::new_name("DCTDecode")?)?;
            obj.dict_delete("DecodeParms")?;
            obj.dict_put("Width", PdfObject::new_int(w)?)?;
            obj.dict_put("Height", PdfObject::new_int(h)?)?;
            obj.dict_put("BitsPerComponent", PdfObject::new_int(8)?)?;
            obj.dict_put(
                "ColorSpace",
                PdfObject::new_name(if gray { "DeviceGray" } else { "DeviceRGB" })?,
            )?;
        }
    }
    Ok(())
}

/// The picture as a smaller JPEG, with its new width, height and whether it
/// is grey; `None` to leave it alone.
/// New JPEG bytes, width, height, and whether it is grey.
type Smaller = (Vec<u8>, i32, i32, bool);

fn smaller_image(obj: &PdfObject, max: u32, quality: u8) -> Result<Option<Smaller>> {
    // Pictures this code cannot redraw exactly are left alone.
    if obj.get_dict("ImageMask")?.is_some_and(|b| b.as_bool().unwrap_or(false))
        || obj.get_dict("Decode")?.is_some()
        || obj.get_dict("Mask")?.is_some_and(|m| m.is_array().unwrap_or(false))
    {
        return Ok(None);
    }
    let filters = filter_names(obj)?;
    let raw = obj.read_raw_stream()?;
    let (image, from_jpeg) = match filters.as_slice() {
        // A turn tag inside a PDF picture is ignored by PDF readers but
        // not by every decoder; such pictures are left alone.
        [f] if f == "DCTDecode" && jpeg_orientation(&raw) != 1 => return Ok(None),
        [f] if f == "DCTDecode" => (Image::from_bytes(&raw)?, true),
        [f] if f == "FlateDecode" => match flate_pixmap(obj)? {
            Some(p) => (Image::from_pixmap(&p)?, false),
            None => return Ok(None),
        },
        _ => return Ok(None),
    };
    let (w, h) = (image.width(), image.height());
    // Small pictures that are already JPEG gain little; small Flate ones are
    // usually drawings or screenshots, which JPEG would blur.
    if w.max(h) <= max && !from_jpeg {
        return Ok(None);
    }
    let pix = draw_scaled(&image, max, false)?;
    let jpeg = encode_jpeg(&pix, quality)?;
    // Keep it only when clearly smaller: by a tenth for JPEGs, by half for
    // Flate pictures (which may be drawings).
    let worth = if from_jpeg { jpeg.len() * 10 < raw.len() * 9 } else { jpeg.len() * 2 < raw.len() };
    Ok(worth.then(|| (jpeg, pix.width() as i32, pix.height() as i32, pix.n() == 1)))
}

/// Pixels of an 8-bit RGB or grey Flate picture.
fn flate_pixmap(obj: &PdfObject) -> Result<Option<Pixmap>> {
    let int = |k: &str| -> Result<i32> {
        Ok(obj.get_dict(k)?.map(|v| v.as_int()).transpose()?.unwrap_or(0))
    };
    let (w, h, bpc) = (int("Width")?, int("Height")?, int("BitsPerComponent")?);
    if w < 1 || h < 1 || bpc != 8 {
        return Ok(None);
    }
    let n = match obj.get_dict("ColorSpace")? {
        Some(cs) if cs.is_name()? => match cs.as_name()?.as_slice() {
            b"DeviceRGB" => 3,
            b"DeviceGray" => 1,
            _ => return Ok(None),
        },
        Some(cs) if cs.is_array()? => {
            // [/ICCBased stream] with 1 or 3 colours.
            let kind = cs.get_array(0)?;
            let icc = cs.get_array(1)?;
            match (kind, icc) {
                (Some(k), Some(s)) if k.is_name()? && k.as_name()? == b"ICCBased" => {
                    match s.get_dict("N")?.map(|v| v.as_int()).transpose()? {
                        Some(1) => 1,
                        Some(3) => 3,
                        _ => return Ok(None),
                    }
                }
                _ => return Ok(None),
            }
        }
        _ => return Ok(None),
    };
    let samples = obj.read_stream()?;
    let (wu, hu) = (w as usize, h as usize);
    if samples.len() < wu * hu * n {
        return Ok(None);
    }
    let cs = if n == 1 { Colorspace::device_gray() } else { Colorspace::device_rgb() };
    let mut pix = Pixmap::new_with_w_h(&cs, w, h, false)?;
    let stride = pix.stride() as usize;
    let dst = pix.samples_mut();
    for y in 0..hu {
        dst[y * stride..y * stride + wu * n].copy_from_slice(&samples[y * wu * n..(y + 1) * wu * n]);
    }
    Ok(Some(pix))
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

// ------------------------------------------------------- Word / PowerPoint

/// Compresses the pictures inside a Word or PowerPoint file. Light only
/// repacks the ZIP. `None` when nothing got smaller.
pub fn office(input: &Path, level: Level, staging: &Path) -> Result<Option<(VerifiedOutput, Saving)>> {
    let before = fs::metadata(input)?.len();
    let mut pkg = Package::open(input)?;
    let mut changed = Vec::new();
    for name in pkg.part_names() {
        let lower = name.to_ascii_lowercase();
        let media = ["word/media/", "ppt/media/", "xl/media/"].iter().any(|p| lower.starts_with(p));
        if !media || !(lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".png")) {
            continue;
        }
        let bytes = pkg.read(&name)?;
        // Word and PowerPoint do not all read a photo's turn tag the same
        // way; a tagged photo is left exactly as it is.
        if bytes.starts_with(&[0xFF, 0xD8]) && jpeg_orientation(&bytes) != 1 {
            continue;
        }
        if let Ok(Some(small)) = picture_bytes(&bytes, level) {
            pkg.write(&name, small);
            changed.push((name, bytes));
        }
    }
    if changed.is_empty() && level != Level::Light {
        return Ok(None);
    }
    let suffix = if input.extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx")) { ".pptx" } else { ".docx" };
    let out = write_verified(
        staging,
        suffix,
        |out| pkg.save(out),
        |out| {
            let mut after = Package::open(out)?;
            let mut original = Package::open(input)?;
            let touched: BTreeSet<&str> = changed.iter().map(|(n, _)| n.as_str()).collect();
            let names = original.part_names();
            if after.part_names() != names {
                return Err(Error::Verify("the parts of the file changed".into()));
            }
            for name in names {
                let now = after.read(&name)?;
                if let Some((_, old)) = changed.iter().find(|(n, _)| *n == name) {
                    same_shape(shape(&Image::from_bytes(old)?), shape(&Image::from_bytes(&now)?))?;
                } else if !touched.contains(name.as_str()) && original.read(&name)? != now {
                    return Err(Error::Verify(format!("{name} changed but should not have")));
                }
            }
            Ok(())
        },
    )?;
    let after = fs::metadata(out.path())?.len();
    Ok((after < before).then_some((out, Saving { before, after })))
}

// ---------------------------------------------------------------- batches

/// Compresses several picture files. Pictures that cannot get smaller go in
/// unchanged, so the result always has all of them: one picture, or a ZIP.
/// `None` when not one of them got smaller.
pub fn pictures(
    inputs: &[(String, std::path::PathBuf)],
    level: Level,
    staging: &Path,
) -> Result<Option<(crate::pdf::export::Exported, Saving)>> {
    if inputs.is_empty() {
        return Err(Error::Invalid("pick at least one picture".into()));
    }
    let mut entries = Vec::new();
    let mut shapes = Vec::new();
    let (mut before, mut after) = (0u64, 0u64);
    let mut names = std::collections::BTreeSet::new();
    for (name, path) in inputs {
        let bytes = fs::read(path)?;
        let original = upright_shape(&bytes)
            .map_err(|_| Error::Invalid(format!("'{name}' is not a JPG or PNG picture")))?;
        let ext = match crate::pdf::picture::picture_type(&bytes) {
            Some(t) if t.contains("png") => "png",
            Some(_) => "jpg",
            None => return Err(Error::Invalid(format!("'{name}' is not a JPG or PNG picture"))),
        };
        let small = picture_bytes(&bytes, level)?.filter(|s| s.len() < bytes.len());
        // A new picture is upright; one kept as it was keeps its own tag.
        let original = if small.is_some() { original } else { shape(&Image::from_bytes(&bytes)?) };
        before += bytes.len() as u64;
        let data = small.unwrap_or(bytes);
        after += data.len() as u64;
        let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
        let file = crate::safe_save::first_free_name(&format!("{stem}.{ext}"), |c| names.contains(c));
        names.insert(file.clone());
        shapes.push(original);
        entries.push((file, data));
    }
    if after >= before {
        return Ok(None);
    }
    let ext = if entries[0].0.ends_with(".png") { "png" } else { "jpg" };
    let out = crate::pdf::export::pack(entries, ext, staging, |i, img| same_shape(shapes[i], shape(img)))?;
    Ok(Some((out, Saving { before, after })))
}
