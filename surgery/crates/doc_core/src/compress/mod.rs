//! Making files smaller: PDFs, Word and PowerPoint files, and pictures.
//!
//! Four levels, the same for every kind of file:
//! - **Light**: lossless. Unused data is dropped and streams are packed
//!   tighter; pictures are not touched.
//! - **Recommended**: pictures larger than 1800 pixels on their long edge
//!   are scaled down, and photos are stored as JPEG at quality 72.
//! - **Strong**: the same with 1100 pixels and quality 50.
//! - **Smallest**: 900 pixels and quality 40, for when the size matters
//!   more than the pictures.
//!
//! Text and drawings are never touched, so they stay sharp. A picture that
//! is not a photo (a screenshot, a chart, a scan of text) only becomes a
//! JPEG when the JPEG still looks the same up close ([`is_photo`]);
//! otherwise it stays lossless, only scaled down.
//!
//! A picture is only replaced when the new one is clearly smaller. Every
//! result is checked before it is kept: for PDFs, the same pages with the
//! same text that look the same; for Word and PowerPoint, every part other
//! than the pictures byte for byte the same, and every picture still opens
//! with the same shape. A result that is not smaller is not kept.
//!
//! [`to_size`] aims for a size: it tries stronger levels in turn and keeps
//! the first result under it. [`contents`] says what a file is made of, so
//! a file that cannot get smaller says why (for example, a video inside).

mod contents;
mod office;
mod pdf;

use std::fs;
use std::path::Path;

use mupdf::{ColorParams, Colorspace, Device, Image, ImageFormat, Matrix, Pixmap};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::pdf::picture::jpeg_orientation;
use crate::safe_save::{write_verified, VerifiedOutput};

pub use contents::{contents, size_report, BigItem, Contents, SizeReport};
pub use office::office;
pub use pdf::pdf;
pub(crate) use pdf::{filter_names, is_name};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Light,
    #[default]
    Recommended,
    Strong,
    Smallest,
}

impl Level {
    /// Longest picture edge kept, in pixels; `None` leaves pictures alone.
    pub fn max_edge(self) -> Option<u32> {
        match self {
            Self::Light => None,
            Self::Recommended => Some(1800),
            Self::Strong => Some(1100),
            Self::Smallest => Some(900),
        }
    }

    pub fn quality(self) -> u8 {
        match self {
            Self::Light => 90,
            Self::Recommended => 72,
            Self::Strong => 50,
            Self::Smallest => 40,
        }
    }

    /// The next stronger level, if any.
    pub fn stronger(self) -> Option<Self> {
        match self {
            Self::Light => Some(Self::Recommended),
            Self::Recommended => Some(Self::Strong),
            Self::Strong => Some(Self::Smallest),
            Self::Smallest => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Recommended => "Recommended",
            Self::Strong => "Strong",
            Self::Smallest => "Smallest",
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
    let data = packed_samples(pix);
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

// ------------------------------------------------------------ whole files

/// Compresses a PDF, Word or PowerPoint file (picked by its extension).
/// `None` when it is already as small as this level makes it.
pub fn file(input: &Path, level: Level, staging: &Path) -> Result<Option<(VerifiedOutput, Saving)>> {
    if is_office(input) {
        office(input, level, staging)
    } else {
        pdf(input, level, staging)
    }
}

pub(crate) fn is_office(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("docx") || e.eq_ignore_ascii_case("pptx"))
}

/// The result of aiming for a size.
pub struct Aimed {
    /// The smallest checked result, if anything got smaller.
    pub out: Option<(VerifiedOutput, Saving)>,
    /// The level that made it.
    pub level: Level,
    /// Whether it is at or under the size asked for.
    pub reached: bool,
}

/// Tries Recommended, then Strong, then Smallest, and stops at the first
/// result at or under `target` bytes. When none gets there, the smallest
/// result is kept. When everything but the pictures is already over the
/// target, it goes straight to Smallest instead of trying each level.
pub fn to_size(input: &Path, target: u64, staging: &Path) -> Result<Aimed> {
    let before = fs::metadata(input)?.len();
    if before <= target {
        return Ok(Aimed { out: None, level: Level::Light, reached: true });
    }
    let inside = contents(input)?;
    let mut level = if before.saturating_sub(inside.pictures) > target {
        Level::Smallest
    } else {
        Level::Recommended
    };
    let mut best: Option<(VerifiedOutput, Saving, Level)> = None;
    loop {
        if let Some((out, saving)) = file(input, level, staging)? {
            let reached = saving.after <= target;
            if best.as_ref().is_none_or(|b| saving.after < b.1.after) {
                best = Some((out, saving, level));
            }
            if reached {
                break;
            }
        }
        match level.stronger() {
            Some(next) => level = next,
            None => break,
        }
    }
    Ok(match best {
        Some((out, saving, level)) => Aimed { reached: saving.after <= target, out: Some((out, saving)), level },
        None => Aimed { out: None, level: Level::Smallest, reached: false },
    })
}

// ---------------------------------------------------------- photo checks

/// Whether a picture is a photo: a JPEG of it still looks the same up
/// close. False for text, lines and flat colours, where JPEG leaves visible
/// smudges around every edge. The test is the same at every level (a JPEG
/// at quality 80 of the picture at most 1000 pixels across), so a picture
/// is a photo or not whatever level is picked.
///
/// Measured on real files: photos and smooth art have at most 0.02% of
/// pixels visibly off; screenshots, charts and diagrams with text 0.1% to 6%.
pub fn is_photo(pix: &Pixmap) -> Result<bool> {
    let small;
    let pix = if pix.width().max(pix.height()) > 1000 {
        small = draw_scaled(&Image::from_pixmap(pix)?, 1000, false)?;
        &small
    } else {
        pix
    };
    let jpeg = encode_jpeg(pix, 80)?;
    let back = Image::from_bytes(&jpeg)?.to_pixmap()?;
    let (w, h) = (pix.width() as usize, pix.height() as usize);
    if back.width() as usize != w || back.height() as usize != h {
        return Ok(false);
    }
    let (na, nb) = (pix.n() as usize, back.n() as usize);
    let (sa, sb) = (pix.stride() as usize, back.stride() as usize);
    let (pa, pb) = (pix.samples(), back.samples());
    let channels = na.min(nb).min(3);
    let (mut bad, mut sum) = (0u64, 0u64);
    for y in 0..h {
        for x in 0..w {
            let mut worst = 0u8;
            for c in 0..channels {
                let a = pa[y * sa + x * na + if na == 1 { 0 } else { c }];
                let b = pb[y * sb + x * nb + if nb == 1 { 0 } else { c }];
                worst = worst.max(a.abs_diff(b));
            }
            sum += u64::from(worst);
            if worst > BAD_PIXEL {
                bad += 1;
            }
        }
    }
    let n = (w * h).max(1) as f64;
    Ok((bad as f64 / n) < MAX_BAD_SHARE && (sum as f64 / n) < MAX_MEAN)
}

/// A pixel is visibly off when a colour moved by more than this (of 255).
const BAD_PIXEL: u8 = 40;
/// At most this share of pixels may be visibly off.
const MAX_BAD_SHARE: f64 = 0.0006;
/// Mean change per pixel allowed.
const MAX_MEAN: f64 = 4.0;

/// True when no pixel is see-through.
pub(crate) fn is_opaque(p: &Pixmap) -> bool {
    if !p.alpha() {
        return true;
    }
    let (n, stride, w) = (p.n() as usize, p.stride() as usize, p.width() as usize);
    p.samples()
        .chunks(stride)
        .take(p.height() as usize)
        .all(|row| row[..w * n].chunks(n).all(|px| px[n - 1] == 255))
}

/// An RGB pixmap whose pixels are all grey, as a grey pixmap.
pub(crate) fn grey_if_grey(p: Pixmap) -> Result<Pixmap> {
    if p.n() != 3 || p.alpha() {
        return Ok(p);
    }
    let (w, h, stride) = (p.width() as usize, p.height() as usize, p.stride() as usize);
    let s = p.samples();
    let grey = s.chunks(stride).take(h).all(|row| {
        row[..w * 3].chunks(3).all(|c| c[0].abs_diff(c[1]) <= 2 && c[1].abs_diff(c[2]) <= 2)
    });
    if !grey {
        return Ok(p);
    }
    let mut g = Pixmap::new_with_w_h(&Colorspace::device_gray(), w as i32, h as i32, false)?;
    let gs = g.stride() as usize;
    let dst = g.samples_mut();
    for y in 0..h {
        for x in 0..w {
            dst[y * gs + x] = s[y * stride + x * 3 + 1];
        }
    }
    Ok(g)
}

/// The rows of a pixmap without padding.
pub(crate) fn packed_samples(p: &Pixmap) -> Vec<u8> {
    let (w, h, n, stride) = (p.width() as usize, p.height() as usize, p.n() as usize, p.stride() as usize);
    let mut data = Vec::with_capacity(w * h * n);
    for row in p.samples().chunks(stride).take(h) {
        data.extend_from_slice(&row[..w * n]);
    }
    data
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
