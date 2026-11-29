use std::path::PathBuf;

use doc_core::pdf::ocr;
use doc_core::{pdf, Error};

use crate::fixtures::{pdf_with_pages, scanned_pdf};

fn tessdata() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/tessdata")
}

#[test]
fn ocr_makes_a_scanned_page_searchable_without_redrawing_it() {
    let dir = tempfile::tempdir().unwrap();
    let scan = scanned_pdf(dir.path(), "scan.pdf", "HELLO OCR WORLD 42");
    assert!(pdf::extract_text(&scan)
        .unwrap()
        .replace("--- Page 1 ---", "")
        .trim()
        .is_empty());
    let (out, summary) =
        ocr::make_searchable(&scan, &tessdata(), "eng", &dir.path().join("staging"))
            .unwrap()
            .expect("the scanned page has no text, so OCR must run");
    assert_eq!(summary.pages_read, 1);
    assert!(summary.words_added >= 3);
    let text = pdf::extract_text(out.path()).unwrap().to_uppercase();
    assert!(
        text.contains("HELLO") && text.contains("WORLD"),
        "OCR text was: {text}"
    );
    // The page itself was not re-encoded: the file grew by text only.
    let grew = std::fs::metadata(out.path()).unwrap().len() as f64
        / std::fs::metadata(&scan).unwrap().len() as f64;
    assert!(grew < 1.2, "file grew {grew:.2}x");
}

#[test]
fn ocr_skips_documents_that_already_have_text() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["Already text"]);
    let res = ocr::make_searchable(&src, &tessdata(), "eng", &dir.path().join("staging")).unwrap();
    assert!(res.is_none());
}

#[test]
fn ocr_with_missing_language_data_is_a_clear_error() {
    let dir = tempfile::tempdir().unwrap();
    let scan = scanned_pdf(dir.path(), "scan.pdf", "HELLO");
    let res = ocr::make_searchable(&scan, &tessdata(), "xyz", &dir.path().join("staging"));
    assert!(matches!(res, Err(Error::Invalid(m)) if m.contains("missing")));
}

#[test]
fn two_ocr_jobs_at_the_same_time_both_succeed() {
    let dir = tempfile::tempdir().unwrap();
    let a = scanned_pdf(dir.path(), "a.pdf", "FIRST SCAN");
    let b_dir = dir.path().join("b");
    std::fs::create_dir_all(&b_dir).unwrap();
    let b = scanned_pdf(&b_dir, "b.pdf", "SECOND SCAN");
    let staging = dir.path().join("staging");
    std::thread::scope(|s| {
        let ja = s.spawn(|| ocr::make_searchable(&a, &tessdata(), "eng", &staging));
        let jb = s.spawn(|| ocr::make_searchable(&b, &tessdata(), "eng", &staging));
        assert!(ja.join().unwrap().unwrap().is_some());
        assert!(jb.join().unwrap().unwrap().is_some());
    });
}
