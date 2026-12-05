//! Compression of the pictures the first version skipped: lossless photos,
//! JPEG 2000, CMYK print photos, PNG/TIFF photos in Word and PowerPoint;
//! aiming for a size; and saying what a file is made of.

use std::fs;
use std::path::{Path, PathBuf};

use doc_core::compress::{self, Level};
use doc_core::ooxml::package::Package;
use mupdf::pdf::PdfDocument;
use mupdf::{Buffer, Colorspace, Document, Matrix, Pixmap};

use crate::fixtures::{file_hash, page_texts, pdf_with_pages};
use crate::office_fixtures::{docx, part, pptx};

/// Smooth colours with fine grain, like a photo: RGB samples.
pub fn photo_pixels(w: usize, h: usize) -> Vec<u8> {
    let mut data = Vec::with_capacity(w * h * 3);
    let mut seed = 777u32;
    for y in 0..h {
        for x in 0..w {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let grain = (seed >> 24) as i32 % 16 - 8;
            let px = |v: usize| (v as i32 + grain).clamp(0, 255) as u8;
            let wave = ((x as f32 / 37.0).sin() * (y as f32 / 23.0).cos() * 60.0) as i32;
            data.extend([px(x * 255 / w), px(y * 255 / h), (140 + wave + grain).clamp(0, 255) as u8]);
        }
    }
    data
}

/// Dark "words" of sharp strokes on a light background, like a screenshot.
fn screenshot_pixels(w: usize, h: usize) -> Vec<u8> {
    let mut data = vec![246u8; w * h * 3];
    let mut seed = 99u32;
    for band in (8..h.saturating_sub(16)).step_by(18) {
        let mut x = 10;
        while x + 40 < w {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let word = 12 + (seed >> 26) as usize;
            for gx in (x..x + word).step_by(3) {
                for y in band..band + 11 {
                    if (seed >> (gx % 17)) & 1 == 1 || y == band + 10 {
                        let i = (y * w + gx) * 3;
                        data[i..i + 3].copy_from_slice(&[30, 30, 40]);
                    }
                }
            }
            x += word + 8;
        }
    }
    data
}

fn png(w: usize, h: usize, rgb: &[u8]) -> Vec<u8> {
    let mut pix = Pixmap::new_with_w_h(&Colorspace::device_rgb(), w as i32, h as i32, false).unwrap();
    let stride = pix.stride() as usize;
    let dst = pix.samples_mut();
    for y in 0..h {
        dst[y * stride..y * stride + w * 3].copy_from_slice(&rgb[y * w * 3..(y + 1) * w * 3]);
    }
    let mut out = Vec::new();
    pix.write_to(&mut out, mupdf::ImageFormat::PNG).unwrap();
    out
}

/// A one-page PDF with a caption and one picture stored exactly as given.
pub fn pdf_with_image(dir: &Path, name: &str, dict: &str, data: &[u8]) -> PathBuf {
    let base = pdf_with_pages(dir, &format!("base-{name}"), &["Caption stays"]);
    let mut doc = PdfDocument::open(base.to_str().unwrap()).unwrap();
    let d = doc.new_object_from_str(dict).unwrap();
    let img = doc.add_stream(&Buffer::from_bytes(data).unwrap(), Some(&d), true).unwrap();
    let mut page = doc.load_pdf_page(0).unwrap();
    let mut res = page.resources().unwrap();
    let mut xo = doc.new_dict().unwrap();
    xo.dict_put("Im9", img).unwrap();
    res.dict_put("XObject", xo).unwrap();
    page.insert_contents(&mut doc, b"q 468 0 0 300 72 200 cm /Im9 Do Q", true).unwrap();
    drop(page);
    let path = dir.join(name);
    doc.save(path.to_str().unwrap()).unwrap();
    path
}

pub fn deflate(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

/// Filter and width of every picture in a PDF.
fn pictures_in(path: &Path) -> Vec<(String, i32)> {
    let doc = PdfDocument::open(path.to_str().unwrap()).unwrap();
    let mut out = Vec::new();
    for n in 1..doc.count_objects().unwrap() as i32 {
        let o = doc.new_indirect(n, 0).unwrap();
        let is_img = o.get_dict("Subtype").unwrap().is_some_and(|s| s.as_name().unwrap() == b"Image");
        if o.is_stream().unwrap() && is_img {
            let f = o.get_dict("Filter").unwrap().map(|f| String::from_utf8_lossy(&f.as_name().unwrap()).into_owned());
            out.push((f.unwrap_or_default(), o.get_dict("Width").unwrap().unwrap().as_int().unwrap()));
        }
    }
    out
}

/// Mean colour difference of the picture's area, drawn at 72 dpi.
fn picture_area_difference(a: &Path, b: &Path) -> f64 {
    let draw = |p: &Path| {
        let d = Document::open(p.to_str().unwrap()).unwrap();
        d.load_page(0).unwrap().to_pixmap(&Matrix::IDENTITY, &Colorspace::device_rgb(), false, false).unwrap()
    };
    let (pa, pb) = (draw(a), draw(b));
    let (sa, sb, na, nb) = (pa.stride() as usize, pb.stride() as usize, pa.n() as usize, pb.n() as usize);
    let (mut sum, mut n) = (0u64, 0u64);
    // The picture fills x 72..540, y (from the top) 292..592.
    for y in 300..584 {
        for x in 80..532 {
            for c in 0..3 {
                sum += u64::from(pa.samples()[y * sa + x * na + c].abs_diff(pb.samples()[y * sb + x * nb + c]));
                n += 1;
            }
        }
    }
    sum as f64 / n as f64
}

#[test]
fn a_lossless_photo_becomes_a_jpeg_even_when_it_is_not_too_big() {
    let dir = tempfile::tempdir().unwrap();
    let (w, h) = (1500, 1000);
    let dict = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /FlateDecode >>");
    let src = pdf_with_image(dir.path(), "flate-photo.pdf", &dict, &deflate(&photo_pixels(w, h)));
    let before = file_hash(&src);
    let (out, s) = compress::pdf(&src, Level::Recommended, dir.path()).unwrap().unwrap();
    assert!(s.after * 3 < s.before, "{s:?}");
    assert_eq!(pictures_in(out.path()), [("DCTDecode".to_owned(), 1500)], "same size, now a JPEG");
    assert_eq!(page_texts(out.path()), ["Caption stays"]);
    assert!(picture_area_difference(&src, out.path()) < 4.0);
    assert_eq!(file_hash(&src), before);
}

#[test]
fn a_screenshot_with_text_never_becomes_a_jpeg() {
    let dir = tempfile::tempdir().unwrap();
    let (w, h) = (1500, 1000);
    let dict = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /FlateDecode >>");
    let shot = screenshot_pixels(w, h);
    assert!(!compress::is_photo(&mupdf::Image::from_bytes(&png(w, h, &shot)).unwrap().to_pixmap().unwrap()).unwrap());
    let src = pdf_with_image(dir.path(), "shot.pdf", &dict, &deflate(&shot));
    // Not too big for Recommended: left exactly as it is.
    if let Some((out, _)) = compress::pdf(&src, Level::Recommended, dir.path()).unwrap() {
        assert_eq!(pictures_in(out.path()), [("FlateDecode".to_owned(), 1500)]);
    }
    // Too big for Strong: scaled down, but still lossless.
    let (out, _) = compress::pdf(&src, Level::Strong, dir.path()).unwrap().unwrap();
    assert_eq!(pictures_in(out.path()), [("FlateDecode".to_owned(), 1100)]);
}

#[test]
fn jpeg_2000_pictures_shrink() {
    let dir = tempfile::tempdir().unwrap();
    let jp2 = fs::read(env!("CARGO_MANIFEST_DIR").to_owned() + "/tests/data/photo.jp2").unwrap();
    let dict = "<< /Type /XObject /Subtype /Image /Width 2400 /Height 1200 /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /JPXDecode >>";
    let src = pdf_with_image(dir.path(), "jpx.pdf", dict, &jp2);
    let (out, s) = compress::pdf(&src, Level::Recommended, dir.path()).unwrap().unwrap();
    assert!(s.after < s.before, "{s:?}");
    assert_eq!(pictures_in(out.path()), [("DCTDecode".to_owned(), 1800)]);
    assert!(picture_area_difference(&src, out.path()) < 5.0);
}

#[test]
fn cmyk_print_photos_with_inverted_colours_keep_their_colours() {
    let dir = tempfile::tempdir().unwrap();
    let (w, h) = (2400u16, 1500u16);
    let rgb = photo_pixels(w as usize, h as usize);
    // Stored inverted, as print programs do, with a Decode array to undo it.
    let mut cmyk = Vec::with_capacity(rgb.len() / 3 * 4);
    for p in rgb.chunks(3) {
        let (c, m, y) = (255 - p[0], 255 - p[1], 255 - p[2]);
        cmyk.extend([255 - c, 255 - m, 255 - y, 255]);
    }
    let mut jpg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpg, 92).encode(&cmyk, w, h, jpeg_encoder::ColorType::Cmyk).unwrap();
    let dict = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /BitsPerComponent 8 /ColorSpace /DeviceCMYK /Decode [1 0 1 0 1 0 1 0] /Filter /DCTDecode >>");
    let src = pdf_with_image(dir.path(), "cmyk.pdf", &dict, &jpg);
    let (out, s) = compress::pdf(&src, Level::Recommended, dir.path()).unwrap().unwrap();
    assert!(s.after * 2 < s.before, "{s:?}");
    assert_eq!(pictures_in(out.path()), [("DCTDecode".to_owned(), 1800)]);
    let diff = picture_area_difference(&src, out.path());
    assert!(diff < 5.0, "colours moved by {diff}");
}

#[test]
fn a_photo_png_in_word_becomes_a_jpeg_and_every_link_follows() {
    let dir = tempfile::tempdir().unwrap();
    let base = docx(dir.path());
    let mut pkg = Package::open(&base).unwrap();
    pkg.write("word/media/image1.png", png(1600, 1200, &photo_pixels(1600, 1200)));
    let src = dir.path().join("photo-png.docx");
    pkg.save(&src).unwrap();
    let before = file_hash(&src);

    let (out, s) = compress::office(&src, Level::Recommended, dir.path()).unwrap().unwrap();
    assert!(s.after * 3 < s.before, "{s:?}");
    assert!(part(out.path(), "word/media/image1.png").is_none(), "old part is gone");
    let now = part(out.path(), "word/media/image1.jpeg").expect("new JPEG part");
    let img = mupdf::Image::from_bytes(&now).unwrap();
    assert_eq!((img.width(), img.height()), (1600, 1200));
    let rels = String::from_utf8(part(out.path(), "word/_rels/document.xml.rels").unwrap()).unwrap();
    assert!(rels.contains(r#"Id="rIdImg""#) && rels.contains(r#"Target="media/image1.jpeg""#), "{rels}");
    assert!(rels.contains(r#"Target="../custom/data.bin""#) && rels.contains(r#"Target="header1.xml""#), "{rels}");
    let ct = String::from_utf8(part(out.path(), "[Content_Types].xml").unwrap()).unwrap();
    assert!(ct.contains(r#"Extension="jpeg" ContentType="image/jpeg""#), "{ct}");
    for name in ["word/document.xml", "word/header1.xml", "custom/data.bin"] {
        assert_eq!(part(out.path(), name), part(&src, name), "{name}");
    }
    assert_eq!(file_hash(&src), before);
}

#[test]
fn a_screenshot_png_in_powerpoint_stays_png_and_only_gets_smaller() {
    let dir = tempfile::tempdir().unwrap();
    let base = pptx(dir.path());
    let mut pkg = Package::open(&base).unwrap();
    pkg.write("ppt/media/onlyB.png", png(3600, 2000, &screenshot_pixels(3600, 2000)));
    let src = dir.path().join("shot.pptx");
    pkg.save(&src).unwrap();

    let (out, _) = compress::office(&src, Level::Recommended, dir.path()).unwrap().unwrap();
    let now = part(out.path(), "ppt/media/onlyB.png").expect("still a PNG under its name");
    assert!(now.starts_with(b"\x89PNG"));
    let img = mupdf::Image::from_bytes(&now).unwrap();
    assert_eq!(img.width(), 1800);
    assert_eq!(part(out.path(), "ppt/slides/_rels/slide2.xml.rels"), part(&src, "ppt/slides/_rels/slide2.xml.rels"));
}

#[test]
fn aiming_for_a_size_tries_stronger_levels_until_it_fits() {
    let dir = tempfile::tempdir().unwrap();
    let (w, h) = (3000, 2000);
    let mut jpg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpg, 95)
        .encode(&photo_pixels(w, h), w as u16, h as u16, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let dict = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /DCTDecode >>");
    let src = pdf_with_image(dir.path(), "big.pdf", &dict, &jpg);
    let rec = compress::pdf(&src, Level::Recommended, dir.path()).unwrap().unwrap().1.after;
    let strong = compress::pdf(&src, Level::Strong, dir.path()).unwrap().unwrap().1.after;
    assert!(strong < rec);

    let aimed = compress::to_size(&src, (rec + strong) / 2, dir.path()).unwrap();
    assert!(aimed.reached);
    assert_eq!(aimed.level, Level::Strong);
    let (out, s) = aimed.out.unwrap();
    assert!(s.after <= (rec + strong) / 2);
    assert_eq!(page_texts(out.path()), ["Caption stays"]);

    // Out of reach: the smallest it can make, and it says so.
    let aimed = compress::to_size(&src, 1000, dir.path()).unwrap();
    assert!(!aimed.reached);
    assert_eq!(aimed.level, Level::Smallest);
    assert!(aimed.out.unwrap().1.after < strong);

    // Already under: nothing to do.
    let aimed = compress::to_size(&src, 1 << 30, dir.path()).unwrap();
    assert!(aimed.reached && aimed.out.is_none());
}

#[test]
fn a_file_says_what_it_is_made_of() {
    let dir = tempfile::tempdir().unwrap();
    let base = pptx(dir.path());
    let mut pkg = Package::open(&base).unwrap();
    let mut seed = 5u32;
    let video: Vec<u8> = (0..6 << 20)
        .map(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 24) as u8
        })
        .collect();
    pkg.write("ppt/media/media1.mp4", video);
    pkg.write("ppt/media/photo.png", png(1200, 800, &photo_pixels(1200, 800)));
    let src = dir.path().join("talk.pptx");
    pkg.save(&src).unwrap();
    let c = compress::contents(&src).unwrap();
    assert!(c.media >= 6 << 20, "{c:?}");
    assert!(c.pictures > 100 << 10, "{c:?}");
    let note = c.note().unwrap();
    assert!(note.contains("video and sound 6.0 MB") && note.contains("can't be made smaller"), "{note}");

    let (w, h) = (1500, 1000);
    let dict = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /FlateDecode >>");
    let pdf = pdf_with_image(dir.path(), "p.pdf", &dict, &deflate(&photo_pixels(w, h)));
    let c = compress::contents(&pdf).unwrap();
    assert!(c.pictures * 10 > c.total * 9, "{c:?}");
}

#[test]
fn aiming_for_a_size_through_the_workspace_says_what_happened() {
    use doc_core::workspace::{self, Edit, Workspace};
    let dir = tempfile::tempdir().unwrap();
    let (w, h) = (3000, 2000);
    let mut jpg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpg, 95)
        .encode(&photo_pixels(w, h), w as u16, h as u16, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let dict = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /DCTDecode >>");
    let src = pdf_with_image(dir.path(), "big.pdf", &dict, &jpg);
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    let info = ws.import("big.pdf", fs::File::open(&src).unwrap()).unwrap();
    assert_eq!(info.bytes, fs::metadata(&src).unwrap().len());

    let run = |ws: &mut Workspace, mb: f64| {
        let e = Edit::Compress { level: Level::Recommended, target_mb: Some(mb) };
        let job = ws.begin(&info.id, &e).unwrap();
        let r = workspace::run(&job, &e);
        ws.finish(job, r).unwrap()
    };
    let done = run(&mut ws, 1.0);
    let msg = done.message.unwrap();
    assert!(msg.contains("smaller, Recommended level)."), "{msg}");
    assert!(done.doc.bytes < 1 << 20);
    let again = run(&mut ws, 5.0);
    assert!(again.message.unwrap().starts_with("This file is already under 5.0 MB"));
}
