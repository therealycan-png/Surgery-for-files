use doc_core::pdf;
use doc_core::pdf::markup::{self, Markup};

use crate::fixtures::{brightness, file_hash, page_texts, pdf_with_pages};

/// Where the fixture's text sits, in page points (top-left origin): the label
/// starts at x=72 with its baseline 92 points from the top.
const LABEL_BOX: [f32; 4] = [60.0, 60.0, 400.0, 110.0];

#[test]
fn redaction_removes_the_text_for_real() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["SECRET 1234", "Keep me"]);
    let ops = [Markup::Redact {
        page: 0,
        rects: vec![LABEL_BOX],
    }];
    let out = markup::apply(&src, &ops, &dir.path().join("staging")).unwrap();
    let texts = page_texts(out.path());
    assert!(
        !texts[0].contains("SECRET"),
        "redacted text is still extractable: {:?}",
        texts[0]
    );
    assert_eq!(texts[1], "Keep me");
    // And it is visibly blacked out.
    let region = [0.1, 0.08, 0.5, 0.13];
    assert!(brightness(out.path(), 0, region) < brightness(&src, 0, region) - 40.0);
}

#[test]
fn pen_ink_lands_where_it_was_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1"]);
    // A thick stroke across the lower-right quarter (page is 612 x 792).
    let stroke: Vec<[f32; 2]> = (0..20)
        .map(|i| [350.0 + i as f32 * 10.0, 600.0 + i as f32 * 5.0])
        .collect();
    let ops = [Markup::Ink {
        page: 0,
        strokes: vec![stroke],
        color: [0.0, 0.0, 0.8],
        width: 6.0,
    }];
    let out = markup::apply(&src, &ops, &dir.path().join("staging")).unwrap();
    let lower_right = [0.55, 0.74, 0.95, 0.9];
    let upper_left = [0.05, 0.25, 0.4, 0.45];
    assert!(brightness(out.path(), 0, lower_right) < brightness(&src, 0, lower_right) - 2.0);
    assert!((brightness(out.path(), 0, upper_left) - brightness(&src, 0, upper_left)).abs() < 0.5);
    assert_eq!(page_texts(out.path()), ["P1"]);
}

#[test]
fn highlight_and_note_are_kept_as_real_annotations() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1", "P2"]);
    let ops = [
        Markup::Highlight {
            page: 1,
            rects: vec![LABEL_BOX],
            color: [1.0, 0.9, 0.0],
        },
        Markup::Note {
            page: 1,
            at: [500.0, 50.0],
            text: "Check this".into(),
        },
    ];
    let out = markup::apply(&src, &ops, &dir.path().join("staging")).unwrap();
    let doc = mupdf::pdf::PdfDocument::open(out.path().to_str().unwrap()).unwrap();
    assert_eq!(doc.load_pdf_page(1).unwrap().annotations().count(), 2);
    assert_eq!(doc.load_pdf_page(0).unwrap().annotations().count(), 0);
    assert_eq!(page_texts(out.path()), ["P1", "P2"]);
}

#[test]
fn invalid_markup_is_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1"]);
    let staging = dir.path().join("staging");
    for bad in [
        Markup::Redact {
            page: 0,
            rects: vec![[10.0, 10.0, 5.0, 20.0]],
        },
        Markup::Ink {
            page: 0,
            strokes: vec![],
            color: [0.0; 3],
            width: 2.0,
        },
        Markup::Ink {
            page: 0,
            strokes: vec![vec![[f32::NAN, 1.0]]],
            color: [0.0; 3],
            width: 2.0,
        },
        Markup::Note {
            page: 5,
            at: [1.0, 1.0],
            text: "x".into(),
        },
    ] {
        assert!(markup::apply(&src, &[bad], &staging).is_err());
    }
    assert!(!staging.exists() || std::fs::read_dir(&staging).unwrap().count() == 0);
}

#[test]
fn markup_never_changes_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["SECRET"]);
    let before = file_hash(&src);
    let ops = [Markup::Redact {
        page: 0,
        rects: vec![LABEL_BOX],
    }];
    markup::apply(&src, &ops, &dir.path().join("staging")).unwrap();
    assert_eq!(file_hash(&src), before);
    assert!(pdf::extract_text(&src).unwrap().contains("SECRET"));
}

#[test]
fn markup_ops_round_trip_as_json_for_the_journal() {
    let op = Markup::Ink {
        page: 2,
        strokes: vec![vec![[1.0, 2.0]]],
        color: [0.1, 0.2, 0.3],
        width: 1.5,
    };
    let json = serde_json::to_string(&op).unwrap();
    assert!(json.contains("\"kind\":\"ink\""));
    assert_eq!(serde_json::from_str::<Markup>(&json).unwrap(), op);
}
