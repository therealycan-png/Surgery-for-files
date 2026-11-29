use std::fs;

use doc_core::{pdf, Error};

use crate::fixtures::{file_hash, page_texts, pdf_with_pages};

#[test]
fn merge_keeps_every_page_in_input_order() {
    let dir = tempfile::tempdir().unwrap();
    let a = pdf_with_pages(dir.path(), "a.pdf", &["A1", "A2"]);
    let b = pdf_with_pages(dir.path(), "b.pdf", &["B1"]);
    let out = pdf::merge(&[&a, &b], &dir.path().join("staging")).unwrap();
    assert_eq!(page_texts(out.path()), ["A1", "A2", "B1"]);
}

#[test]
fn reorder_moves_pages_without_losing_any() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1", "P2", "P3"]);
    let out = pdf::reorder(&src, &[2, 0, 1], &dir.path().join("staging")).unwrap();
    assert_eq!(page_texts(out.path()), ["P3", "P1", "P2"]);
}

#[test]
fn reorder_rejects_an_order_that_drops_or_repeats_a_page() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1", "P2", "P3"]);
    let staging = dir.path().join("staging");
    assert!(matches!(
        pdf::reorder(&src, &[0, 0, 1], &staging),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        pdf::reorder(&src, &[0, 1], &staging),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn delete_removes_only_the_chosen_pages() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1", "P2", "P3", "P4"]);
    let out = pdf::delete(&src, &[1, 3], &dir.path().join("staging")).unwrap();
    assert_eq!(page_texts(out.path()), ["P1", "P3"]);
}

#[test]
fn delete_refuses_to_leave_an_empty_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1", "P2"]);
    let res = pdf::delete(&src, &[0, 1], &dir.path().join("staging"));
    assert!(matches!(res, Err(Error::Invalid(_))));
}

#[test]
fn split_makes_one_file_per_range() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1", "P2", "P3"]);
    let parts = pdf::split(&src, &[0..1, 1..3], &dir.path().join("staging")).unwrap();
    let texts: Vec<_> = parts.iter().map(|p| page_texts(p.path())).collect();
    assert_eq!(texts, [vec!["P1"], vec!["P2", "P3"]]);
}

#[test]
fn operations_never_change_the_original_files() {
    let dir = tempfile::tempdir().unwrap();
    let a = pdf_with_pages(dir.path(), "a.pdf", &["A1", "A2"]);
    let b = pdf_with_pages(dir.path(), "b.pdf", &["B1"]);
    let before = (file_hash(&a), file_hash(&b));
    let staging = dir.path().join("staging");
    pdf::merge(&[&a, &b], &staging).unwrap();
    pdf::reorder(&a, &[1, 0], &staging).unwrap();
    pdf::delete(&a, &[0], &staging).unwrap();
    pdf::split(&a, &[0..1, 1..2], &staging).unwrap();
    assert_eq!((file_hash(&a), file_hash(&b)), before);
}

#[test]
fn a_damaged_file_is_an_error_not_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let staging = dir.path().join("staging");
    let inputs: [&[u8]; 4] = [b"", b"not a pdf", b"%PDF-1.7\n1 0 obj\n<<", &[0xff; 4096]];
    for (i, bytes) in inputs.iter().enumerate() {
        let bad = dir.path().join(format!("bad{i}.pdf"));
        fs::write(&bad, bytes).unwrap();
        assert!(
            pdf::reorder(&bad, &[0], &staging).is_err(),
            "input {i} was accepted"
        );
    }
}
