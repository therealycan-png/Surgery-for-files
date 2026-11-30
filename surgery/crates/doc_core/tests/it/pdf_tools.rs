use doc_core::{pdf, Error};

use crate::fixtures::{file_hash, page_texts, pdf_with_pages};

#[test]
fn rotate_turns_only_the_chosen_pages_and_keeps_their_text() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1", "P2"]);
    let out = pdf::rotate(&src, &[0], 90, &dir.path().join("staging")).unwrap();
    let sizes = pdf::render::page_sizes(out.path()).unwrap();
    assert!(
        sizes[0].width > sizes[0].height,
        "page 1 should now be landscape"
    );
    assert!(
        sizes[1].height > sizes[1].width,
        "page 2 should still be portrait"
    );
    assert_eq!(page_texts(out.path()), ["P1", "P2"]);
}

#[test]
fn rotate_rejects_turns_that_are_not_quarter_turns() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1"]);
    let res = pdf::rotate(&src, &[0], 45, &dir.path().join("staging"));
    assert!(matches!(res, Err(Error::Invalid(_))));
}

#[test]
fn preview_is_a_png_of_the_requested_width() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1"]);
    let png = pdf::render::page_png(&src, 0, 400).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let img = mupdf::Image::from_bytes(&png).unwrap();
    assert!(
        (398..=402).contains(&img.width()),
        "width was {}",
        img.width()
    );
}

#[test]
fn preview_of_a_missing_page_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1"]);
    assert!(matches!(
        pdf::render::page_png(&src, 3, 400),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn optimize_shrinks_an_uncompressed_file_without_changing_pages() {
    let dir = tempfile::tempdir().unwrap();
    let long = "Lorem ipsum dolor sit amet ".repeat(40);
    let labels: Vec<&str> = std::iter::repeat_n(long.as_str(), 6).collect();
    let src = pdf_with_pages(dir.path(), "big.pdf", &labels);
    let before = std::fs::metadata(&src).unwrap().len();
    let out = pdf::optimize(&src, &dir.path().join("staging"))
        .unwrap()
        .expect("should shrink");
    assert!(std::fs::metadata(out.path()).unwrap().len() < before);
    assert_eq!(page_texts(out.path()), page_texts(&src));
}

#[test]
fn extract_text_marks_every_page() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["Alpha", "Beta"]);
    let text = pdf::extract_text(&src).unwrap();
    let a = text.find("--- Page 1 ---").unwrap();
    let b = text.find("--- Page 2 ---").unwrap();
    assert!(a < text.find("Alpha").unwrap() && text.find("Alpha").unwrap() < b);
    assert!(b < text.find("Beta").unwrap());
}

#[test]
fn tools_never_change_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1", "P2"]);
    let before = file_hash(&src);
    let staging = dir.path().join("staging");
    pdf::rotate(&src, &[1], 180, &staging).unwrap();
    let _ = pdf::optimize(&src, &staging).unwrap();
    pdf::extract_text(&src).unwrap();
    pdf::render::page_png(&src, 0, 200).unwrap();
    assert_eq!(file_hash(&src), before);
}

#[test]
fn a_pdf_becomes_an_editable_word_file_with_its_text() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(
        dir.path(),
        "s.pdf",
        &["Quarterly report", "Second page text"],
    );
    let out = pdf::to_docx(&src, &dir.path().join("staging")).unwrap();
    assert_eq!(
        doc_core::ooxml::kind(out.path()),
        Some(doc_core::ooxml::Kind::Docx)
    );
    let text = doc_core::ooxml::plain_text(out.path()).unwrap();
    assert!(
        text.contains("Quarterly report") && text.contains("Second page text"),
        "{text}"
    );
}

#[test]
fn a_tap_finds_the_line_of_text_under_it() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["Tap this line"]);
    // The label sits at x=72, baseline 92 points from the top.
    assert_eq!(pdf::render::line_at(&src, 0, 100.0, 85.0).unwrap().as_deref(), Some("Tap this line"));
    assert_eq!(pdf::render::line_at(&src, 0, 300.0, 600.0).unwrap(), None);
}
