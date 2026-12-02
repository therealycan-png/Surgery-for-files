//! JPG and PNG pictures become PDF pages that can be stitched together.
//! The two small JPGs in tests/data were generated (a blue picture with a
//! white block in its top-left corner); one carries a phone's "turned" tag.

use std::fs;
use std::path::{Path, PathBuf};

use doc_core::pdf::{self, picture};
use doc_core::workspace::{self, DocKind, Edit, Workspace};

use crate::fixtures::{brightness, file_hash, page_texts, pdf_with_pages};

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
}

fn size(path: &Path) -> (f32, f32) {
    let doc = mupdf::Document::open(path).unwrap();
    let b = doc.load_page(0).unwrap().bounds().unwrap();
    (b.x1 - b.x0, b.y1 - b.y0)
}

fn png(dir: &Path, name: &str, w: i32, h: i32) -> PathBuf {
    let mut pix =
        mupdf::Pixmap::new_with_w_h(&mupdf::Colorspace::device_rgb(), w, h, false).unwrap();
    pix.clear_with(255).unwrap();
    pix.set_rect(mupdf::IRect::new(0, 0, w, h / 2), mupdf::Pixel::rgb(0, 0, 0))
        .unwrap();
    let path = dir.join(name);
    pix.save_as(path.to_str().unwrap(), mupdf::ImageFormat::PNG)
        .unwrap();
    path
}

#[test]
fn a_jpg_becomes_an_a4_wide_page_without_recompression() {
    let dir = tempfile::tempdir().unwrap();
    let src = data("photo.jpg");
    let before = file_hash(&src);
    let out = picture::to_pdf(&src, dir.path()).unwrap();
    let (w, h) = size(out.path());
    assert_eq!((w.round(), (h * 2.0).round()), (595.0, 595.0));
    // The white block stays in the top-left corner.
    assert!(brightness(out.path(), 0, [0.02, 0.04, 0.2, 0.2]) > 230.0);
    assert!(brightness(out.path(), 0, [0.6, 0.5, 0.95, 0.95]) < 150.0);
    // The JPG's own data is inside the PDF, byte for byte.
    let jpg = fs::read(&src).unwrap();
    let pdf_bytes = fs::read(out.path()).unwrap();
    let scan = &jpg[jpg.len() - 200..jpg.len() - 2];
    assert!(pdf_bytes.windows(scan.len()).any(|w| w == scan));
    assert_eq!(file_hash(&src), before);
}

#[test]
fn a_sideways_phone_photo_stands_up() {
    let dir = tempfile::tempdir().unwrap();
    let out = picture::to_pdf(&data("photo-turned.jpg"), dir.path()).unwrap();
    let (w, h) = size(out.path());
    // Turned a quarter: 200 wide, 400 tall, so the page is twice as tall.
    assert_eq!((w.round(), (h / 2.0).round()), (595.0, 595.0));
    // Turned clockwise: the white block moves to the top-right corner.
    assert!(brightness(out.path(), 0, [0.8, 0.02, 0.98, 0.2]) > 230.0);
    assert!(brightness(out.path(), 0, [0.02, 0.02, 0.2, 0.2]) < 150.0);
}

#[test]
fn a_png_and_a_very_long_screenshot_fit_on_pages() {
    let dir = tempfile::tempdir().unwrap();
    let out = picture::to_pdf(&png(dir.path(), "shot.png", 300, 200), dir.path()).unwrap();
    assert_eq!(size(out.path()).0.round(), 595.0);
    assert!(brightness(out.path(), 0, [0.1, 0.1, 0.9, 0.4]) < 30.0);
    assert!(brightness(out.path(), 0, [0.1, 0.6, 0.9, 0.9]) > 225.0);

    // 100 x 20000 pixels would be 119000 points tall at A4 width: too tall
    // for PDF readers, so the page is made narrower instead.
    let long = picture::to_pdf(&png(dir.path(), "long.png", 100, 20_000), dir.path()).unwrap();
    let (w, h) = size(long.path());
    assert!(h <= 14_400.5 && (w * 200.0 - h).abs() < 1.0, "{w} x {h}");
}

#[test]
fn pictures_are_recognised_by_content_not_name() {
    let dir = tempfile::tempdir().unwrap();
    let renamed = dir.path().join("photo.pdf");
    fs::copy(data("photo.jpg"), &renamed).unwrap();
    assert!(picture::is_picture(&renamed));
    assert_eq!(workspace::DocKind::detect(&renamed), None);
    let fake = dir.path().join("fake.jpg");
    fs::write(&fake, b"not a picture at all").unwrap();
    assert!(!picture::is_picture(&fake));
    assert!(picture::to_pdf(&fake, dir.path()).is_err());
    // A JPG header with nothing usable after it is refused, not saved.
    let broken = dir.path().join("broken.jpg");
    fs::write(&broken, [0xFF, 0xD8, 0xFF, 0xE0, 0, 0, 0, 0, 0, 0]).unwrap();
    assert!(picture::to_pdf(&broken, dir.path()).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn photos_and_a_pdf_stitch_into_one_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    let photo = data("photo.jpg");
    let before = file_hash(&photo);
    let a = ws
        .import("IMG_0001.jpg", fs::File::open(&photo).unwrap())
        .unwrap();
    assert_eq!(
        (a.kind, a.pages, a.name.as_str(), a.picture),
        (DocKind::Pdf, 1, "IMG_0001.pdf", true)
    );
    let b = ws
        .import(
            "IMG_0002.JPG",
            fs::File::open(data("photo-turned.jpg")).unwrap(),
        )
        .unwrap();
    let report = pdf_with_pages(dir.path(), "report.pdf", &["R1", "R2"]);
    let c = ws
        .import("report.pdf", fs::File::open(&report).unwrap())
        .unwrap();

    let e = Edit::Append {
        others: vec![b.id.clone(), c.id.clone()],
    };
    let job = ws.begin(&a.id, &e).unwrap();
    let result = workspace::run(&job, &e);
    let done = ws.finish(job, result).unwrap();
    assert_eq!(done.doc.pages, 4);
    let path = ws.current_path(&a.id).unwrap();
    assert_eq!(page_texts(&path)[2..], ["R1", "R2"]);
    // Landscape photo, then the turned (portrait) one, then the PDF pages.
    let sizes = pdf::render::page_sizes(&path).unwrap();
    assert!(sizes[0].height < sizes[0].width && sizes[1].height > sizes[1].width);
    assert_eq!(file_hash(&photo), before);
}
