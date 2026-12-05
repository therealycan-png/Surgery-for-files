//! Compressing the pictures inside Word and PowerPoint files.
//!
//! JPEG photos are scaled down and stored again. PNG, TIFF and BMP pictures
//! that are photos become JPEGs; when a picture changes type its part gets
//! a new name, and every link to it (in the `.rels` parts) and the content
//! types are updated to match. Pictures that are not photos, or that are
//! see-through, stay lossless (PNG) and are only scaled down.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use mupdf::{Image, ImageFormat};
use quick_xml::events::Event;

use super::{
    draw_scaled, encode_jpeg, grey_if_grey, is_opaque, is_photo, picture_bytes, same_shape, shape, Level,
    Saving,
};
use crate::error::{Error, Result};
use crate::ooxml::package::{attr, parse_rels, relative, resolve, source_of_rels, Package};
use crate::pdf::picture::jpeg_orientation;
use crate::safe_save::{write_verified, VerifiedOutput};

const CONTENT_TYPES: &str = "[Content_Types].xml";

/// Compresses the pictures inside a Word or PowerPoint file. Light only
/// repacks the ZIP. `None` when nothing got smaller.
pub fn office(input: &Path, level: Level, staging: &Path) -> Result<Option<(VerifiedOutput, Saving)>> {
    let before = fs::metadata(input)?.len();
    let mut pkg = Package::open(input)?;
    let overrides = override_names(&pkg.read(CONTENT_TYPES)?)?;
    let names = pkg.part_names();
    let taken: BTreeSet<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
    let mut new_names = BTreeSet::new();
    // Old picture name -> (new name, old bytes).
    let mut changed: BTreeMap<String, (String, Vec<u8>)> = BTreeMap::new();
    if let Some(max) = level.max_edge() {
        for name in &names {
            let lower = name.to_ascii_lowercase();
            if !["word/media/", "ppt/media/", "xl/media/"].iter().any(|p| lower.starts_with(p)) {
                continue;
            }
            let Some((stem, ext)) = name.rsplit_once('.') else { continue };
            let ext = ext.to_ascii_lowercase();
            if !["jpg", "jpeg", "png", "tif", "tiff", "bmp"].contains(&ext.as_str()) {
                continue;
            }
            let bytes = pkg.read(name)?;
            // A failure on one odd picture leaves that picture as it was.
            let Ok(Some((small, new_ext))) = smaller(&bytes, &ext, max, level) else {
                continue;
            };
            let new_name = if new_ext == ext {
                name.clone()
            } else if overrides.contains(name) {
                // A part with its own content type entry keeps its type.
                continue;
            } else {
                free_name(stem, new_ext, &taken, &new_names)
            };
            new_names.insert(new_name.to_ascii_lowercase());
            pkg.write(&new_name, small);
            changed.insert(name.clone(), (new_name, bytes));
        }
    }
    if changed.is_empty() && level != Level::Light {
        return Ok(None);
    }
    let renamed: BTreeMap<String, String> = changed
        .iter()
        .filter(|(old, (new, _))| *old != new)
        .map(|(old, (new, _))| (old.clone(), new.clone()))
        .collect();
    relink(&mut pkg, &names, &renamed)?;
    let suffix = if input.extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx")) { ".pptx" } else { ".docx" };
    let out = write_verified(staging, suffix, |out| pkg.save(out), |out| check(input, out, &changed, &renamed))?;
    let after = fs::metadata(out.path())?.len();
    Ok((after < before).then_some((out, Saving { before, after })))
}

/// The picture made smaller and its new extension; `None` to leave it.
fn smaller(bytes: &[u8], ext: &str, max: u32, level: Level) -> Result<Option<(Vec<u8>, &'static str)>> {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        // Word and PowerPoint do not all read a photo's turn tag the same
        // way; a tagged photo is left exactly as it is.
        if jpeg_orientation(bytes) != 1 {
            return Ok(None);
        }
        let keep = if ext == "jpeg" { "jpeg" } else { "jpg" };
        return Ok(picture_bytes(bytes, level)?.map(|b| (b, keep)));
    }
    let image = Image::from_bytes(bytes)?;
    let (w, h) = (image.width(), image.height());
    let opaque = is_opaque(&image.to_pixmap()?);
    let shrinks = w.max(h) > max;
    let pix = grey_if_grey(draw_scaled(&image, max, !opaque)?)?;
    if opaque {
        let jpeg = encode_jpeg(&pix, level.quality())?;
        if jpeg.len() * 10 < bytes.len() * 7 && is_photo(&pix)? {
            return Ok(Some((jpeg, "jpeg")));
        }
    }
    // Not a photo, or see-through: lossless PNG, scaled down. TIFF and BMP
    // become PNG whenever that is smaller.
    if !shrinks && ext == "png" {
        return Ok(None);
    }
    let mut png = Vec::new();
    pix.write_to(&mut png, ImageFormat::PNG)?;
    let worth = if ext == "png" { png.len() * 10 < bytes.len() * 9 } else { png.len() < bytes.len() };
    Ok(worth.then_some((png, "png")))
}

/// `stem.ext`, or `stem-2.ext`... when that name is already used.
fn free_name(stem: &str, ext: &str, taken: &BTreeSet<String>, new: &BTreeSet<String>) -> String {
    let used = |n: &str| taken.contains(&n.to_ascii_lowercase()) || new.contains(&n.to_ascii_lowercase());
    let mut name = format!("{stem}.{ext}");
    let mut i = 2;
    while used(&name) {
        name = format!("{stem}-{i}.{ext}");
        i += 1;
    }
    name
}

/// Points every link to a renamed picture at its new name, removes the old
/// parts and makes sure the new picture types are known.
fn relink(pkg: &mut Package, names: &[String], renamed: &BTreeMap<String, String>) -> Result<()> {
    if renamed.is_empty() {
        return Ok(());
    }
    for rels in names.iter().filter(|n| n.ends_with(".rels")) {
        let source = source_of_rels(rels);
        for rel in parse_rels(&pkg.read(rels)?)? {
            if rel.external {
                continue;
            }
            if let Some(new) = renamed.get(&resolve(&source, &rel.target)) {
                pkg.set_rel_target(&source, &rel.id, &relative(&source, new))?;
            }
        }
    }
    for (old, new) in renamed {
        pkg.remove(old);
        match new.rsplit_once('.').map(|(_, e)| e) {
            Some("jpeg") => pkg.ensure_default_type("jpeg", "image/jpeg")?,
            Some("png") => pkg.ensure_default_type("png", "image/png")?,
            _ => {}
        }
    }
    Ok(())
}

/// Part names with an `Override` content type.
fn override_names(ct: &[u8]) -> Result<BTreeSet<String>> {
    Ok(content_types(ct)?
        .into_iter()
        .filter_map(|(kind, key, _)| (kind == "Override").then(|| key.trim_start_matches('/').to_owned()))
        .collect())
}

/// (Default or Override, extension or part name, content type) entries.
fn content_types(ct: &[u8]) -> Result<BTreeSet<(String, String, String)>> {
    let mut reader = quick_xml::Reader::from_reader(ct);
    let mut out = BTreeSet::new();
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).map_err(crate::ooxml::package::xml_err)? {
            Event::Empty(e) | Event::Start(e) => {
                let local = e.local_name();
                let kind: String = String::from_utf8_lossy(local.as_ref().as_ref()).into_owned();
                let key = match kind.as_str() {
                    "Default" => attr(&e, "Extension").map(|x| x.to_ascii_lowercase()),
                    "Override" => attr(&e, "PartName"),
                    _ => None,
                };
                if let Some(key) = key {
                    out.insert((kind, key, attr(&e, "ContentType").unwrap_or_default()));
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

/// The result has the same parts (with renamed pictures under their new
/// names); every changed picture opens with the same shape; links only
/// changed to follow renamed pictures; content types only gained picture
/// types; everything else is byte for byte the same.
fn check(
    input: &Path,
    out: &Path,
    changed: &BTreeMap<String, (String, Vec<u8>)>,
    renamed: &BTreeMap<String, String>,
) -> Result<()> {
    let mut after = Package::open(out)?;
    let mut original = Package::open(input)?;
    let names = original.part_names();
    let want: BTreeSet<String> = names.iter().map(|n| renamed.get(n).unwrap_or(n).clone()).collect();
    let got: BTreeSet<String> = after.part_names().into_iter().collect();
    if got != want || got.len() != names.len() {
        return Err(Error::Verify("the parts of the file changed".into()));
    }
    for name in &names {
        let old = original.read(name)?;
        if let Some((new_name, old_bytes)) = changed.get(name) {
            let now = after.read(new_name)?;
            same_shape(shape(&Image::from_bytes(old_bytes)?), shape(&Image::from_bytes(&now)?))?;
            continue;
        }
        let now = after.read(name)?;
        if now == old {
            continue;
        }
        if name.ends_with(".rels") {
            let source = source_of_rels(name);
            let (a, b) = (parse_rels(&old)?, parse_rels(&now)?);
            let same = a.len() == b.len()
                && a.iter().zip(&b).all(|(x, y)| {
                    x.id == y.id
                        && x.typ == y.typ
                        && x.external == y.external
                        && (x.target == y.target
                            || (!x.external
                                && renamed.get(&resolve(&source, &x.target)) == Some(&resolve(&source, &y.target))))
                });
            if !same {
                return Err(Error::Verify(format!("{name} changed more than the picture links")));
            }
        } else if name == CONTENT_TYPES {
            let (a, b) = (content_types(&old)?, content_types(&now)?);
            let extra_ok = b.difference(&a).all(|(kind, key, _)| kind == "Default" && (key == "jpeg" || key == "png"));
            if !a.is_subset(&b) || !extra_ok {
                return Err(Error::Verify("the content types changed more than expected".into()));
            }
        } else {
            return Err(Error::Verify(format!("{name} changed but should not have")));
        }
    }
    Ok(())
}
