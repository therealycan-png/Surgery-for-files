//! Compression of PDFs, Word/PowerPoint files and pictures.

use std::fs;
use std::path::{Path, PathBuf};

use doc_core::compress::{self, Level};
use doc_core::ooxml::package::Package;
use mupdf::pdf::{InsertImageOptions, PageImageSource, PdfDocument};

use crate::fixtures::{file_hash, page_texts, pdf_with_pages};
use crate::office_fixtures::{docx, part};

/// A photo-like JPEG (smooth colours with fine grain), as a phone makes.
fn photo(w: u16, h: u16) -> Vec<u8> {
    let mut data = Vec::with_capacity(w as usize * h as usize * 3);
    let mut seed = 12345u32;
    for y in 0..h as u32 {
        for x in 0..w as u32 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let grain = (seed >> 24) as i32 % 24 - 12;
            let px = |v: u32| (v as i32 + grain).clamp(0, 255) as u8;
            data.extend([px(x * 255 / w as u32), px(y * 255 / h as u32), px(128 + (x + y) % 64)]);
        }
    }
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 95)
        .encode(&data, w, h, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    out
}

/// A one-page PDF with a line of text and a big photo.
fn pdf_with_photo(dir: &Path) -> PathBuf {
    let text = pdf_with_pages(dir, "base.pdf", &["Report text stays"]);
    let mut doc = PdfDocument::open(text.to_str().unwrap()).unwrap();
    let mut page = doc.load_pdf_page(0).unwrap();
    let jpg = photo(2400, 1600);
    page.insert_image(
        &mut doc,
        mupdf::Rect { x0: 72.0, y0: 200.0, x1: 540.0, y1: 512.0 },
        PageImageSource::Bytes { data: &jpg, format_hint: Some("jpeg") },
        InsertImageOptions::default(),
    )
    .unwrap();
    let path = dir.join("photo.pdf");
    doc.save(path.to_str().unwrap()).unwrap();
    path
}

#[test]
fn a_pdf_with_photos_gets_much_smaller_and_keeps_its_text() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_photo(dir.path());
    let before = file_hash(&src);
    let (rec, saved) = compress::pdf(&src, Level::Recommended, dir.path()).unwrap().unwrap();
    assert!(saved.after * 2 < saved.before, "{saved:?}");
    assert_eq!(page_texts(rec.path()), ["Report text stays"]);
    let (strong, s2) = compress::pdf(&src, Level::Strong, dir.path()).unwrap().unwrap();
    assert!(s2.after < saved.after, "{s2:?} vs {saved:?}");
    assert_eq!(page_texts(strong.path()), ["Report text stays"]);
    assert!(saved.message().contains("smaller"), "{}", saved.message());
    println!("recommended: {}  strong: {}", saved.message(), s2.message());
    assert_eq!(file_hash(&src), before);
}

#[test]
fn light_compression_never_touches_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_photo(dir.path());
    let jpg = photo(2400, 1600);
    // The photo is stored as it was, so its JPEG data is still in the file.
    let probe = &jpg[jpg.len() - 300..jpg.len() - 2];
    if let Some((out, _)) = compress::pdf(&src, Level::Light, dir.path()).unwrap() {
        let bytes = fs::read(out.path()).unwrap();
        assert!(bytes.windows(probe.len()).any(|w| w == probe));
    }
}

#[test]
fn a_pdf_that_is_already_small_is_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["A", "B"]);
    let done = compress::pdf(&src, Level::Recommended, dir.path()).unwrap();
    if let Some((_, s)) = done {
        assert!(s.after < s.before);
    }
}

#[test]
fn pictures_shrink_in_their_own_format() {
    let dir = tempfile::tempdir().unwrap();
    let big = dir.path().join("big.jpg");
    fs::write(&big, photo(3000, 2000)).unwrap();
    let (out, s) = compress::picture(&big, Level::Recommended, dir.path()).unwrap().unwrap();
    assert!(out.path().to_str().unwrap().ends_with(".jpg"));
    let img = mupdf::Image::from_bytes(&fs::read(out.path()).unwrap()).unwrap();
    assert_eq!((img.width(), img.height()), (1800, 1200));
    assert!(s.after * 3 < s.before, "{s:?}");

    // A small picture is already fine.
    let small = dir.path().join("small.jpg");
    fs::write(&small, photo(400, 300)).unwrap();
    assert!(compress::picture(&small, Level::Strong, dir.path()).unwrap().is_none()
        || compress::picture(&small, Level::Strong, dir.path()).unwrap().unwrap().1.after < fs::metadata(&small).unwrap().len());

    // Not a picture.
    let txt = dir.path().join("x.jpg");
    fs::write(&txt, "hello").unwrap();
    assert!(compress::picture(&txt, Level::Strong, dir.path()).unwrap().is_none());
}

#[test]
fn see_through_pngs_stay_png_and_keep_transparency() {
    let mut pix = mupdf::Pixmap::new_with_w_h(&mupdf::Colorspace::device_rgb(), 2600, 2600, true).unwrap();
    pix.clear().unwrap();
    pix.set_rect(mupdf::IRect::new(0, 0, 1300, 1300), mupdf::Pixel::rgba(200, 30, 30, 255)).unwrap();
    let mut png = Vec::new();
    pix.write_to(&mut png, mupdf::ImageFormat::PNG).unwrap();
    let small = compress::picture_bytes(&png, Level::Recommended).unwrap().expect("smaller");
    assert!(small.starts_with(&[0x89, b'P', b'N', b'G']));
    let p = mupdf::Image::from_bytes(&small).unwrap().to_pixmap().unwrap();
    assert!(p.alpha() && p.width() == 1800);
    // The empty corner is still see-through.
    assert_eq!(p.pixel(1700, 1700).unwrap().components()[3], 0);
}

#[test]
fn word_pictures_shrink_and_everything_else_stays_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let base = docx(dir.path());
    let mut pkg = Package::open(&base).unwrap();
    pkg.write("word/media/photo.jpg", photo(2800, 2000));
    let src = dir.path().join("with-photo.docx");
    pkg.save(&src).unwrap();
    let before = file_hash(&src);

    let (out, s) = compress::office(&src, Level::Recommended, dir.path()).unwrap().unwrap();
    assert!(s.after * 2 < s.before, "{s:?}");
    for name in ["word/document.xml", "word/header1.xml", "word/media/image1.png", "[Content_Types].xml"] {
        assert_eq!(part(out.path(), name), part(&src, name), "{name}");
    }
    let photo_now = part(out.path(), "word/media/photo.jpg").unwrap();
    let img = mupdf::Image::from_bytes(&photo_now).unwrap();
    assert_eq!(img.width().max(img.height()), 1800);
    assert_eq!(file_hash(&src), before);
}
