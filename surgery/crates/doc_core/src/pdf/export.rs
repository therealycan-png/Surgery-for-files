//! Copies made from a PDF: password protected, unlocked, pages as pictures,
//! and the pictures stored inside it.
//!
//! These never change the open document. Each writes one checked file (a
//! PDF, a picture, or a ZIP of pictures) that the app then saves where the
//! user chooses.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;

use mupdf::pdf::{Encryption, Permission, PdfDocument, PdfWriteOptions};
use mupdf::{ColorParams, Colorspace, Device, Document, Image, ImageFormat, Matrix, Pixmap, TextPageFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::{expect_pages, fingerprints, fingerprints_doc};
use crate::compress::{draw_scaled, encode_jpeg, filter_names, is_name};
use crate::error::{Error, Result};
use crate::safe_save::{write_verified, VerifiedOutput};

/// Longest password MuPDF stores.
const MAX_PASSWORD: usize = 120;

/// The import error for a PDF that needs a password. The app recognises it
/// and asks for the password.
pub const LOCKED: &str = "This PDF is locked with a password.";

/// Whether the PDF needs a password before it can be read.
pub fn is_locked(path: &Path) -> Result<bool> {
    Ok(Document::open(path)?.needs_password()?)
}

/// A copy that needs `password` to open (AES-256). Printing and copying
/// text stay allowed for whoever has the password.
pub fn protect(input: &Path, password: &str, staging: &Path) -> Result<VerifiedOutput> {
    if password.chars().count() < 4 {
        return Err(Error::Invalid("use a password of at least 4 characters".into()));
    }
    if password.len() >= MAX_PASSWORD {
        return Err(Error::Invalid("that password is too long".into()));
    }
    let expected = fingerprints(input)?;
    write_verified(
        staging,
        ".pdf",
        |out| {
            let doc = PdfDocument::open(input)?;
            let path = out
                .to_str()
                .ok_or_else(|| Error::Invalid("the temp path is not valid UTF-8".into()))?;
            let mut options = PdfWriteOptions::default();
            options
                .set_garbage_level(3)
                .set_compress(true)
                .set_encryption(Encryption::Aes256)
                .set_owner_password(password)
                .set_user_password(password)
                .set_permissions(
                    Permission::PRINT
                        | Permission::PRINT_HQ
                        | Permission::COPY
                        | Permission::ACCESSIBILITY
                        | Permission::ANNOTATE
                        | Permission::FORM,
                );
            doc.save_with_options(path, options)?;
            Ok(())
        },
        |out| {
            let mut doc = Document::open(out)?;
            if !doc.needs_password()? {
                return Err(Error::Verify("the copy opens without the password".into()));
            }
            if !doc.authenticate(password)? {
                return Err(Error::Verify("the copy does not open with the password".into()));
            }
            if fingerprints_doc(&doc)? != expected {
                return Err(Error::Verify("the pages changed in the protected copy".into()));
            }
            Ok(())
        },
    )
}

/// An unlocked copy of a password-protected PDF.
pub fn unlock(input: &Path, password: &str, staging: &Path) -> Result<VerifiedOutput> {
    let mut doc = PdfDocument::open(
        input
            .to_str()
            .ok_or_else(|| Error::Invalid("the path is not valid UTF-8".into()))?,
    )?;
    if doc.needs_password()? && !doc.authenticate(password)? {
        return Err(Error::Invalid("that password is not right".into()));
    }
    let expected = fingerprints_doc(&doc)?;
    write_verified(
        staging,
        ".pdf",
        |out| {
            let path = out
                .to_str()
                .ok_or_else(|| Error::Invalid("the temp path is not valid UTF-8".into()))?;
            let mut options = PdfWriteOptions::default();
            options
                .set_garbage_level(3)
                .set_compress(true)
                .set_encryption(Encryption::None);
            doc.save_with_options(path, options)?;
            Ok(())
        },
        |out| {
            if Document::open(out)?.needs_password()? {
                return Err(Error::Verify("the copy still needs a password".into()));
            }
            expect_pages(out, &expected)
        },
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PictureFormat {
    #[default]
    Jpg,
    Png,
}

impl PictureFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Jpg => "jpg",
            Self::Png => "png",
        }
    }
}

/// A file made by an export: its checked temp file and the extension it
/// should be saved with ("jpg", "png", "zip"...).
pub struct Exported {
    pub output: VerifiedOutput,
    pub ext: &'static str,
    /// How many pictures are in it.
    pub count: usize,
}

/// Longest edge of a page picture, so a huge poster page cannot exhaust
/// the tablet's memory.
const MAX_EDGE: f32 = 8000.0;

/// Each chosen page (all when `pages` is empty) as a picture at `dpi`.
/// One page gives one picture; several give a ZIP named page-01.jpg...
pub fn to_pictures(
    input: &Path,
    pages: &[usize],
    dpi: u32,
    format: PictureFormat,
    staging: &Path,
) -> Result<Exported> {
    if !(36..=600).contains(&dpi) {
        return Err(Error::Invalid("pick a resolution between 36 and 600 dpi".into()));
    }
    let doc = Document::open(input)?;
    let count = doc.page_count()? as usize;
    let chosen: Vec<usize> = if pages.is_empty() {
        (0..count).collect()
    } else {
        let mut p = pages.to_vec();
        p.sort_unstable();
        p.dedup();
        if let Some(bad) = p.iter().find(|&&x| x >= count) {
            return Err(Error::Invalid(format!("page {} does not exist", bad + 1)));
        }
        p
    };
    let digits = count.to_string().len().max(2);
    let mut expect = Vec::new();
    let mut entries = Vec::new();
    for &p in &chosen {
        let page = doc.load_page(p as i32)?;
        let b = page.bounds()?;
        let mut scale = dpi as f32 / 72.0;
        let long = (b.x1 - b.x0).max(b.y1 - b.y0) * scale;
        if long > MAX_EDGE {
            scale *= MAX_EDGE / long;
        }
        let pix = page.to_pixmap(&Matrix::new_scale(scale, scale), &Colorspace::device_rgb(), false, true)?;
        let bytes = match format {
            PictureFormat::Jpg => encode_jpeg(&pix, 90)?,
            PictureFormat::Png => {
                let mut v = Vec::new();
                pix.write_to(&mut v, ImageFormat::PNG)?;
                v
            }
        };
        expect.push((pix.width(), pix.height()));
        entries.push((format!("page-{:0digits$}.{}", p + 1, format.ext()), bytes));
    }
    pack(entries, format.ext(), staging, |i, img| {
        if (img.width(), img.height()) != expect[i] {
            return Err(Error::Verify(format!("page picture {} has the wrong size", i + 1)));
        }
        Ok(())
    })
}

/// Every picture stored in the PDF, once each. Photos stored as JPEG come
/// out byte for byte as they are in the file; others are written as PNG
/// (with their see-through parts). `None` when there are no pictures.
pub fn extract_pictures(input: &Path, staging: &Path) -> Result<Option<Exported>> {
    let pdf = PdfDocument::open(
        input
            .to_str()
            .ok_or_else(|| Error::Invalid("the path is not valid UTF-8".into()))?,
    )?;
    // JPEG streams that can be handed out as they are, by size.
    let mut jpegs: BTreeMap<(u32, u32), Vec<Vec<u8>>> = BTreeMap::new();
    let count = pdf.count_objects()? as i32;
    for num in 1..count {
        let Ok(obj) = pdf.new_indirect(num, 0) else { continue };
        if !obj.is_stream().unwrap_or(false) || !is_name(&obj, "Subtype", b"Image") {
            continue;
        }
        let plain = obj.get_dict("SMask")?.is_none()
            && obj.get_dict("Mask")?.is_none()
            && obj.get_dict("Decode")?.is_none();
        if plain && filter_names(&obj)? == ["DCTDecode"] {
            if let Ok(raw) = obj.read_raw_stream() {
                if let Ok(img) = Image::from_bytes(&raw) {
                    jpegs.entry((img.width(), img.height())).or_default().push(raw);
                }
            }
        }
    }

    let doc = Document::open(input)?;
    let mut seen = BTreeSet::new();
    let mut entries = Vec::new();
    let mut expect = Vec::new();
    for p in 0..doc.page_count()? {
        let page = doc.load_page(p)?;
        let text = page.to_text_page(TextPageFlags::PRESERVE_IMAGES)?;
        for block in text.blocks() {
            let Some(image) = block.image() else { continue };
            let (w, h) = (image.width(), image.height());
            if w < 2 || h < 2 {
                continue;
            }
            let base = image.to_pixmap()?;
            let key: [u8; 32] = Sha256::new()
                .chain_update(w.to_le_bytes())
                .chain_update(h.to_le_bytes())
                .chain_update(base.samples())
                .finalize()
                .into();
            if !seen.insert(key) {
                continue;
            }
            let n = entries.len() + 1;
            let same_jpeg = image.mask().is_none().then(|| jpegs.get(&(w, h))).flatten().and_then(|list| {
                list.iter().find(|raw| {
                    Image::from_bytes(raw)
                        .and_then(|i| i.to_pixmap())
                        .is_ok_and(|px| px.samples() == base.samples())
                })
            });
            if let Some(raw) = same_jpeg {
                entries.push((format!("picture-{n:03}.jpg"), raw.clone()));
            } else {
                let pix = match image.mask() {
                    Some(mask) => with_mask(&image, &mask)?,
                    None => draw_scaled(&image, w.max(h), false)?,
                };
                let mut v = Vec::new();
                pix.write_to(&mut v, ImageFormat::PNG)?;
                entries.push((format!("picture-{n:03}.png"), v));
            }
            expect.push((w, h));
        }
    }
    if entries.is_empty() {
        return Ok(None);
    }
    let ext = if entries.len() == 1 && entries[0].0.ends_with(".jpg") { "jpg" } else { "png" };
    pack(entries, ext, staging, |i, img| {
        if (img.width(), img.height()) != expect[i] {
            return Err(Error::Verify(format!("picture {} has the wrong size", i + 1)));
        }
        Ok(())
    })
    .map(Some)
}

/// The picture with its see-through layer (a PDF soft mask) as alpha.
fn with_mask(image: &Image, mask: &Image) -> Result<Pixmap> {
    let (w, h) = (image.width() as i32, image.height() as i32);
    let draw = |img: &Image, cs: &Colorspace| -> Result<Pixmap> {
        let mut pix = Pixmap::new_with_w_h(cs, w, h, false)?;
        pix.clear_with(255)?;
        {
            let device = Device::from_pixmap(&pix)?;
            device.fill_image(img, &Matrix::new_scale(w as f32, h as f32), 1.0, ColorParams::default())?;
        }
        Ok(pix)
    };
    let color = draw(image, &Colorspace::device_rgb())?;
    // The mask has a single channel, possibly at another size: sample it.
    let alpha = mask.to_pixmap()?;
    if alpha.n() != 1 {
        return draw_scaled(image, image.width().max(image.height()), false);
    }
    let (mw, mh) = (alpha.width() as usize, alpha.height() as usize);
    let mut out = Pixmap::new_with_w_h(&Colorspace::device_rgb(), w, h, true)?;
    let (cs, as_, os) = (color.stride() as usize, alpha.stride() as usize, out.stride() as usize);
    let (csm, asm) = (color.samples().to_vec(), alpha.samples().to_vec());
    let dst = out.samples_mut();
    for y in 0..h as usize {
        let my = (y * mh / h as usize).min(mh - 1);
        for x in 0..w as usize {
            let mx = (x * mw / w as usize).min(mw - 1);
            let a = asm[my * as_ + mx] as u32;
            let c = &csm[y * cs + x * 3..y * cs + x * 3 + 3];
            let d = &mut dst[y * os + x * 4..y * os + x * 4 + 4];
            // MuPDF keeps colours multiplied by alpha; PNG output undoes it.
            for i in 0..3 {
                d[i] = ((c[i] as u32 * a + 127) / 255) as u8;
            }
            d[3] = a as u8;
        }
    }
    Ok(out)
}

/// One picture as itself, or several in a ZIP. Every picture is decoded
/// again from what was written and checked.
pub(crate) fn pack(
    entries: Vec<(String, Vec<u8>)>,
    single_ext: &'static str,
    staging: &Path,
    check: impl Fn(usize, &Image) -> Result<()>,
) -> Result<Exported> {
    let count = entries.len();
    if count == 1 {
        let (name, bytes) = &entries[0];
        let ext = if name.ends_with(".jpg") { "jpg" } else { single_ext };
        let output = write_verified(
            staging,
            &format!(".{ext}"),
            |out| Ok(fs::write(out, bytes)?),
            |out| check(0, &Image::from_bytes(&fs::read(out)?)?),
        )?;
        return Ok(Exported { output, ext, count });
    }
    let zip_err = |e: zip::result::ZipError| Error::Invalid(format!("could not write the ZIP: {e}"));
    let output = write_verified(
        staging,
        ".zip",
        |out| {
            let mut zip = ZipWriter::new(fs::File::create(out)?);
            // Pictures are already compressed; storing them is faster.
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            for (name, bytes) in &entries {
                zip.start_file(name.as_str(), opts).map_err(zip_err)?;
                zip.write_all(bytes)?;
            }
            zip.finish().map_err(zip_err)?.flush()?;
            Ok(())
        },
        |out| {
            let mut zip = ZipArchive::new(Cursor::new(fs::read(out)?)).map_err(zip_err)?;
            if zip.len() != count {
                return Err(Error::Verify("the ZIP is missing pictures".into()));
            }
            for i in 0..count {
                let mut f = zip.by_index(i).map_err(zip_err)?;
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut f, &mut bytes)?;
                check(i, &Image::from_bytes(&bytes)?)?;
            }
            Ok(())
        },
    )?;
    Ok(Exported { output, ext: "zip", count })
}
