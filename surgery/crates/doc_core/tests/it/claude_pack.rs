//! Files made for Claude: text, PDF parts under a size, pictures.

use std::fs;
use std::path::Path;

use doc_core::claude::{self, Options, Source};
use doc_core::ooxml::package::Package;
use doc_core::workspace::DocKind;

use crate::compress_more::{pdf_with_image, photo_pixels};
use crate::fixtures::{file_hash, page_texts, pdf_with_pages};
use crate::office_fixtures::{docx, pptx};

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

#[test]
fn a_long_pdf_becomes_one_text_file_and_parts_of_at_most_90_pages() {
    let dir = tempfile::tempdir().unwrap();
    let labels: Vec<String> = (1..=200).map(|i| format!("Line on page {i}")).collect();
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let src = pdf_with_pages(dir.path(), "Thesis.pdf", &refs);
    let before = file_hash(&src);
    let out = dir.path().join("out");
    let src_ = Source { name: "Thesis.pdf", kind: DocKind::Pdf, file: &src, pdf: Some(&src) };
    let pack = claude::make(&src_, &Options::default(), &out, dir.path()).unwrap();

    let names: Vec<&str> = pack.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Thesis - text.md",
            "Thesis - part 1 of 3 (pages 1-67).pdf",
            "Thesis - part 2 of 3 (pages 68-134).pdf",
            "Thesis - part 3 of 3 (pages 135-200).pdf"
        ]
    );
    let text = read(&out, "Thesis - text.md");
    assert!(text.starts_with("# Thesis.pdf\n"), "{}", &text[..100]);
    assert!(text.contains("## Page 1\n\nLine on page 1\n") && text.contains("## Page 200\n\nLine on page 200"));
    let p3 = out.join("Thesis - part 3 of 3 (pages 135-200).pdf");
    let texts = page_texts(&p3);
    assert_eq!((texts.len(), texts[0].as_str()), (66, "Line on page 135"));
    assert_eq!(file_hash(&src), before, "the original is not touched");
}

#[test]
fn parts_that_are_too_big_are_compressed_then_split_until_each_fits() {
    let dir = tempfile::tempdir().unwrap();
    // 12 pages, each a very grainy 900 x 675 photo stored at high quality:
    // already small enough that no level scales it, and grain is what JPEG
    // cannot shrink, so the parts must be split to fit.
    let (w, h) = (900usize, 675usize);
    let dict = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /DCTDecode >>");
    let base = photo_pixels(w, h);
    let doc_paths: Vec<std::path::PathBuf> = (0..12u32)
        .map(|p| {
            let mut seed = 3 + p * 7919;
            let noisy: Vec<u8> = base
                .iter()
                .map(|&v| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    v / 2 + (seed >> 25) as u8
                })
                .collect();
            let mut jpg = Vec::new();
            jpeg_encoder::Encoder::new(&mut jpg, 97).encode(&noisy, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).unwrap();
            pdf_with_image(dir.path(), &format!("p{p}.pdf"), &dict, &jpg)
        })
        .collect();
    let refs: Vec<&Path> = doc_paths.iter().map(|p| p.as_path()).collect();
    let merged = doc_core::pdf::merge(&refs, dir.path()).unwrap();
    let src = dir.path().join("Photos.pdf");
    fs::copy(merged.path(), &src).unwrap();
    assert!(fs::metadata(&src).unwrap().len() > 2 << 20);

    let out = dir.path().join("out");
    let opts = Options { text: false, pdf: true, pictures: false, max_mb: 1.0, ..Options::default() };
    let s = Source { name: "Photos.pdf", kind: DocKind::Pdf, file: &src, pdf: Some(&src) };
    let pack = claude::make(&s, &opts, &out, dir.path()).unwrap();
    assert!(pack.files.len() >= 2, "{:?}", pack.files);
    let mut pages = 0;
    for f in &pack.files {
        assert!(f.bytes <= 1 << 20, "{f:?}");
        pages += doc_core::pdf::page_count(&out.join(&f.name)).unwrap();
    }
    assert_eq!(pages, 12, "every page is in exactly one part");
    assert!(pack.notes.is_empty(), "{:?}", pack.notes);
}

#[test]
fn slides_come_with_their_titles_notes_and_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let base = pptx(dir.path());
    let mut pkg = Package::open(&base).unwrap();
    let mut pix = mupdf::Pixmap::new_with_w_h(&mupdf::Colorspace::device_rgb(), 2400, 1600, false).unwrap();
    {
        let s = pix.stride() as usize;
        let rgb = photo_pixels(2400, 1600);
        let d = pix.samples_mut();
        for y in 0..1600 {
            d[y * s..y * s + 2400 * 3].copy_from_slice(&rgb[y * 2400 * 3..(y + 1) * 2400 * 3]);
        }
    }
    let mut png = Vec::new();
    pix.write_to(&mut png, mupdf::ImageFormat::PNG).unwrap();
    pkg.write("ppt/media/onlyB.png", png);
    let src = dir.path().join("Defense.pptx");
    pkg.save(&src).unwrap();

    let out = dir.path().join("out");
    let opts = Options { pictures: true, ..Options::default() };
    let s = Source { name: "Defense.pptx", kind: DocKind::Pptx, file: &src, pdf: None };
    let pack = claude::make(&s, &opts, &out, dir.path()).unwrap();
    let names: Vec<&str> = pack.files.iter().map(|f| f.name.as_str()).collect();
    // Without the helper there are no slide photos, and pictures cut out of
    // their slides are not offered instead.
    assert_eq!(names, ["Defense - text.md"]);
    let text = read(&out, "Defense - text.md");
    assert!(text.contains("PowerPoint, 3 slides"), "{text}");
    assert!(text.contains("## Slide 2: Slide B\n\nRevenue grew"), "{text}");
    assert!(text.contains("**Speaker notes:**\nOld notes for B"), "{text}");
    assert!(text.contains("_Pictures on this slide: Chart photo_"), "{text}");
    // Without a PDF, the user is told how the slides' look can be added.
    assert!(pack.notes.iter().any(|n| n.contains("Photos of the slides") && n.contains("helper")), "{:?}", pack.notes);
}

#[test]
fn word_tables_become_tables_and_headers_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let src = docx(dir.path());
    let out = dir.path().join("out");
    let opts = Options { pdf: false, ..Options::default() };
    let s = Source { name: "letter.docx", kind: DocKind::Docx, file: &src, pdf: None };
    let pack = claude::make(&s, &opts, &out, dir.path()).unwrap();
    let text = read(&out, &pack.files[0].name);
    assert!(text.contains("Dear Sir & Madam"), "{text}");
    assert!(text.contains("| Item | Price |\n| --- | --- |\n| Paper | 10 |"), "{text}");
    assert!(text.contains("_[Picture: Logo]_"), "{text}");
    assert!(text.contains("**Page headers:**\nHeader {{company}}"), "{text}");
}

#[test]
fn very_long_text_is_cut_into_parts_at_paragraph_breaks() {
    let dir = tempfile::tempdir().unwrap();
    let base = docx(dir.path());
    let mut pkg = Package::open(&base).unwrap();
    let para = "This sentence is part of a very long chapter. ".repeat(20);
    let body: String = (0..600).map(|i| format!("<w:p><w:r><w:t>{i}: {para}</w:t></w:r></w:p>")).collect();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
    );
    pkg.write("word/document.xml", xml.into_bytes());
    let src = dir.path().join("Book.docx");
    pkg.save(&src).unwrap();
    let out = dir.path().join("out");
    let opts = Options { pdf: false, ..Options::default() };
    let s = Source { name: "Book.docx", kind: DocKind::Docx, file: &src, pdf: None };
    let pack = claude::make(&s, &opts, &out, dir.path()).unwrap();
    assert!(pack.files.len() >= 3, "{:?}", pack.files);
    let mut all = String::new();
    for (k, f) in pack.files.iter().enumerate() {
        assert_eq!(f.name, format!("Book - text part {} of {}.md", k + 1, pack.files.len()));
        let t = read(&out, &f.name);
        assert!(t.len() <= claude::MAX_TEXT_CHARS + 400);
        assert!(t.starts_with("# Book.docx\n\n_Part "), "{}", &t[..80]);
        all.push_str(&t);
    }
    for i in [0, 299, 599] {
        assert!(all.contains(&format!("{i}: This sentence")), "paragraph {i} is somewhere");
    }
}

#[test]
fn handwriting_and_unnamed_pictures_point_to_the_slide_photo() {
    let dir = tempfile::tempdir().unwrap();
    let src = crate::ink::slide_with_ink(dir.path());
    // Without photos: the text says what it is missing.
    let out = dir.path().join("text");
    let opts = Options { text: true, pdf: false, pictures: false, max_mb: 25.0, ..Options::default() };
    let s = Source { name: "Annotated.pptx", kind: DocKind::Pptx, file: &src, pdf: None };
    claude::make(&s, &opts, &out, dir.path()).unwrap();
    let text = read(&out, "Annotated - text.md");
    assert!(!text.contains("Ink 1"), "{text}");
    assert!(text.contains("_Not in this text: handwriting. Make photos of the slides to include them._"), "{text}");

    // With photos (a PDF of the 3 slides standing in for the helper's), the
    // text names the photo that shows them.
    let pdf = crate::fixtures::pdf_with_pages(dir.path(), "slides.pdf", &["A", "B", "C"]);
    let out = dir.path().join("photos");
    let opts = Options { text: true, pdf: false, pictures: true, max_mb: 25.0, ..Options::default() };
    let s = Source { name: "Annotated.pptx", kind: DocKind::Pptx, file: &src, pdf: Some(&pdf) };
    let pack = claude::make(&s, &opts, &out, dir.path()).unwrap();
    let names: Vec<&str> = pack.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["Annotated - text.md", "Annotated - slide 01.jpg", "Annotated - slide 02.jpg", "Annotated - slide 03.jpg"]);
    assert_eq!(pack.files[1].what, "Photo of slide 1");
    let text = read(&out, "Annotated - text.md");
    assert!(text.contains("_Only in the photo of this slide (Annotated - slide 01.jpg): handwriting._"), "{text}");
    // Slide 2's picture has a real description, which is kept.
    assert!(text.contains("_Pictures on this slide: Chart photo_"), "{text}");
}

#[test]
fn plain_shape_names_are_not_passed_off_as_descriptions() {
    let dir = tempfile::tempdir().unwrap();
    let base = pptx(dir.path());
    let mut pkg = Package::open(&base).unwrap();
    let xml = String::from_utf8(pkg.read("ppt/slides/slide2.xml").unwrap()).unwrap();
    let xml = xml.replace("name=\"Chart photo\"", "name=\"Object 3\"");
    pkg.write("ppt/slides/slide2.xml", xml.into_bytes());
    let src = dir.path().join("Plain.pptx");
    pkg.save(&src).unwrap();
    let out = dir.path().join("out");
    let opts = Options { text: true, pdf: false, pictures: false, max_mb: 25.0, ..Options::default() };
    let s = Source { name: "Plain.pptx", kind: DocKind::Pptx, file: &src, pdf: None };
    claude::make(&s, &opts, &out, dir.path()).unwrap();
    let text = read(&out, "Plain - text.md");
    assert!(!text.contains("Object 3") && !text.contains("Pictures on this slide"), "{text}");
    assert!(text.contains("_Not in this text: 1 picture or equation with no description."), "{text}");
}

#[test]
fn pictures_can_be_png_and_any_size_in_range() {
    let dir = tempfile::tempdir().unwrap();
    let src = crate::fixtures::pdf_with_pages(dir.path(), "Deck.pdf", &["One", "Two"]);
    let out = dir.path().join("out");
    let opts = Options { text: false, pdf: false, pictures: true, picture_edge: Some(2400), png: true, ..Options::default() };
    let s = Source { name: "Deck.pdf", kind: DocKind::Pdf, file: &src, pdf: Some(&src) };
    let pack = claude::make(&s, &opts, &out, dir.path()).unwrap();
    let names: Vec<&str> = pack.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["Deck - page 01.png", "Deck - page 02.png"]);
    assert!(pack.files.iter().all(|f| f.mime == "image/png"));
    let img = mupdf::Image::from_bytes(&fs::read(out.join("Deck - page 01.png")).unwrap()).unwrap();
    assert_eq!(img.width().max(img.height()), 2400);

    let bad = Options { picture_edge: Some(100), ..opts };
    assert!(claude::make(&s, &bad, &dir.path().join("bad"), dir.path()).is_err());
}
