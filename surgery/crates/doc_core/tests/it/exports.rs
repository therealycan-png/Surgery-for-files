//! Protect, unlock, pages as pictures, extract pictures.

use std::fs;
use std::io::{Cursor, Read};

use doc_core::pdf::export::{self, PictureFormat};
use mupdf::pdf::{InsertImageOptions, PageImageSource, PdfDocument};
use mupdf::Document;

use crate::fixtures::{file_hash, page_texts, pdf_with_pages};

#[test]
fn a_protected_copy_needs_the_password_and_unlocks_again() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "p.pdf", &["Secret one", "Secret two"]);
    let before = file_hash(&src);
    assert!(export::protect(&src, "abc", dir.path()).is_err(), "too short");

    let locked = export::protect(&src, "tablet-2026", dir.path()).unwrap();
    assert!(export::is_locked(locked.path()).unwrap());
    let raw = fs::read(locked.path()).unwrap();
    assert!(!raw.windows(6).any(|w| w == b"Secret"), "text must be encrypted");
    let mut doc = Document::open(locked.path().to_str().unwrap()).unwrap();
    assert!(!doc.authenticate("wrong").unwrap());

    assert!(export::unlock(locked.path(), "wrong", dir.path()).is_err());
    let open = export::unlock(locked.path(), "tablet-2026", dir.path()).unwrap();
    assert!(!export::is_locked(open.path()).unwrap());
    assert_eq!(page_texts(open.path()), ["Secret one", "Secret two"]);
    assert_eq!(file_hash(&src), before);
}

#[test]
fn pages_become_pictures_one_file_or_a_zip() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "i.pdf", &["A", "B", "C"]);

    let one = export::to_pictures(&src, &[1], 144, PictureFormat::Png, dir.path()).unwrap();
    assert_eq!((one.ext, one.count), ("png", 1));
    let img = mupdf::Image::from_bytes(&fs::read(one.output.path()).unwrap()).unwrap();
    assert_eq!((img.width(), img.height()), (1224, 1584)); // 8.5 x 11 in at 144 dpi

    let all = export::to_pictures(&src, &[], 72, PictureFormat::Jpg, dir.path()).unwrap();
    assert_eq!((all.ext, all.count), ("zip", 3));
    let mut zip = zip::ZipArchive::new(Cursor::new(fs::read(all.output.path()).unwrap())).unwrap();
    let names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    assert!(names.contains(&"page-01.jpg".to_owned()) && names.contains(&"page-03.jpg".to_owned()), "{names:?}");
    let mut jpg = Vec::new();
    zip.by_name("page-02.jpg").unwrap().read_to_end(&mut jpg).unwrap();
    assert!(jpg.starts_with(&[0xFF, 0xD8]));

    assert!(export::to_pictures(&src, &[5], 72, PictureFormat::Jpg, dir.path()).is_err());
    assert!(export::to_pictures(&src, &[], 2000, PictureFormat::Jpg, dir.path()).is_err());
}

#[test]
fn stored_pictures_come_out_once_each_and_photos_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let base = pdf_with_pages(dir.path(), "x.pdf", &["Has pictures", "Same photo again"]);
    assert!(export::extract_pictures(&base, dir.path()).unwrap().is_none());

    let jpg = fs::read(env!("CARGO_MANIFEST_DIR").to_owned() + "/tests/data/photo.jpg").unwrap();
    let mut pix = mupdf::Pixmap::new_with_w_h(&mupdf::Colorspace::device_rgb(), 64, 48, true).unwrap();
    pix.clear().unwrap();
    pix.set_rect(mupdf::IRect::new(0, 0, 32, 48), mupdf::Pixel::rgba(0, 90, 200, 255)).unwrap();
    let mut png = Vec::new();
    pix.write_to(&mut png, mupdf::ImageFormat::PNG).unwrap();

    let mut doc = PdfDocument::open(base.to_str().unwrap()).unwrap();
    for p in 0..2 {
        let mut page = doc.load_pdf_page(p).unwrap();
        let r = mupdf::Rect { x0: 72.0, y0: 200.0, x1: 272.0, y1: 300.0 };
        page.insert_image(&mut doc, r, PageImageSource::Bytes { data: &jpg, format_hint: Some("jpeg") }, InsertImageOptions::default()).unwrap();
    }
    let mut page = doc.load_pdf_page(0).unwrap();
    let r = mupdf::Rect { x0: 300.0, y0: 200.0, x1: 364.0, y1: 248.0 };
    page.insert_image(&mut doc, r, PageImageSource::Bytes { data: &png, format_hint: Some("png") }, InsertImageOptions::default()).unwrap();
    let with = dir.path().join("with.pdf");
    doc.save(with.to_str().unwrap()).unwrap();

    let out = export::extract_pictures(&with, dir.path()).unwrap().unwrap();
    assert_eq!((out.ext, out.count), ("zip", 2), "the photo used twice comes out once");
    let mut zip = zip::ZipArchive::new(Cursor::new(fs::read(out.output.path()).unwrap())).unwrap();
    let mut names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    names.sort();
    let jpg_name = names.iter().find(|n| n.ends_with(".jpg")).expect("photo kept as JPEG").clone();
    let png_name = names.iter().find(|n| n.ends_with(".png")).expect("drawing as PNG").clone();
    let mut got = Vec::new();
    zip.by_name(&jpg_name).unwrap().read_to_end(&mut got).unwrap();
    assert_eq!(got, jpg, "the photo is exactly the one stored");
    let mut p = Vec::new();
    zip.by_name(&png_name).unwrap().read_to_end(&mut p).unwrap();
    let px = mupdf::Image::from_bytes(&p).unwrap().to_pixmap().unwrap();
    assert!(px.alpha(), "see-through parts are kept");
    assert_eq!(px.pixel(60, 40).unwrap().components()[3], 0);
    let solid = px.pixel(10, 10).unwrap().components().to_vec();
    assert_eq!(solid[3], 255);
    assert!(solid[0] < 20 && solid[2] > 180, "{solid:?}");
}

#[test]
fn opening_a_locked_pdf_asks_for_the_password() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "p.pdf", &["Locked text"]);
    let locked = export::protect(&src, "pass-1234", dir.path()).unwrap();
    let mut ws = doc_core::workspace::Workspace::open(&dir.path().join("ws"), None).unwrap();
    let err = ws.import("l.pdf", fs::File::open(locked.path()).unwrap()).unwrap_err();
    assert_eq!(err.to_string(), export::LOCKED);
    assert!(ws.documents().unwrap().is_empty());
    let open = export::unlock(locked.path(), "pass-1234", dir.path()).unwrap();
    let info = ws.import("l.pdf", fs::File::open(open.path()).unwrap()).unwrap();
    assert_eq!(page_texts(&ws.current_path(&info.id).unwrap()), ["Locked text"]);
}
