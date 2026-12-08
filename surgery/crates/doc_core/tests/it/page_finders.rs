//! Auto-crop, front and back scans, and search (1.5.0).

use doc_core::pdf::markup::{self, Markup};
use doc_core::pdf::pages;
use doc_core::pdf::render::page_sizes;
use doc_core::pdf::{self, interleave_order};

use crate::fixtures::{page_texts, pdf_with_pages};

#[test]
fn auto_crop_cuts_each_page_to_its_content_and_skips_blank_pages() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "a.pdf", &["Keep me", "", "Other words here"]);
    let found = pages::find_margins(&src, &[]).unwrap();
    assert_eq!(found.iter().map(|f| f.page).collect::<Vec<_>>(), vec![0, 2], "the blank page is left alone");
    // Text sits at x = 72, baseline 92 pt from the top: the crop keeps 10 pt around it.
    let m = found[0].margins;
    assert!((m.left - 62.0).abs() < 4.0, "{m:?}");
    // The text is shorter than the smallest crop (72 pt), so room is kept above and below.
    assert!(m.top > 30.0 && m.top < 80.0, "{m:?}");
    assert!(m.bottom > 650.0, "{m:?}");

    let (out, n) = pages::auto_crop(&src, &[], dir.path()).unwrap().expect("pages to crop");
    assert_eq!(n, 2);
    let sizes = page_sizes(out.path()).unwrap();
    assert!(sizes[0].width < 200.0 && (sizes[0].height - 73.0).abs() < 1.0, "{sizes:?}");
    assert!((sizes[1].width - 612.0).abs() < 0.1, "blank page unchanged");
    assert_eq!(page_texts(out.path()), vec!["Keep me", "", "Other words here"]);

    // A page already tight has nothing to cut.
    assert!(pages::auto_crop(out.path(), &[0], dir.path()).unwrap().is_none());
}

#[test]
fn front_and_back_scans_go_in_reading_order() {
    assert_eq!(interleave_order(3, 3, false), vec![0, 3, 1, 4, 2, 5]);
    assert_eq!(interleave_order(3, 3, true), vec![0, 5, 1, 4, 2, 3]);
    assert_eq!(interleave_order(3, 2, false), vec![0, 3, 1, 4, 2]);
    assert_eq!(interleave_order(1, 3, false), vec![0, 1, 2, 3]);

    let dir = tempfile::tempdir().unwrap();
    let fronts = pdf_with_pages(dir.path(), "f.pdf", &["Front 1", "Front 2", "Front 3"]);
    let backs = pdf_with_pages(dir.path(), "b.pdf", &["Back 3", "Back 2", "Back 1"]);
    let out = pdf::interleave(&fronts, &backs, true, dir.path()).unwrap();
    assert_eq!(page_texts(out.path()), vec!["Front 1", "Back 1", "Front 2", "Back 2", "Front 3", "Back 3"]);
}

#[test]
fn search_finds_every_hit_in_any_case_and_its_boxes_redact_it() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["Hello world", "nothing", "say HELLO hello"]);
    let hits = pdf::search(&src, "hello").unwrap();
    assert_eq!(hits.iter().map(|h| (h.page, h.rects.len())).collect::<Vec<_>>(), vec![(0, 1), (2, 2)]);
    for r in hits.iter().flat_map(|h| &h.rects) {
        assert!(r[0] >= 60.0 && r[2] > r[0] && r[3] > r[1] && r[1] > 60.0 && r[3] < 110.0, "{r:?}");
    }
    assert!(pdf::search(&src, "absent").unwrap().is_empty());
    assert!(pdf::search(&src, "  ").is_err());

    let ops: Vec<Markup> = hits.iter().map(|h| Markup::Redact { page: h.page, rects: h.rects.clone() }).collect();
    let out = markup::apply(&src, &ops, dir.path()).unwrap();
    assert!(pdf::search(out.path(), "hello").unwrap().is_empty(), "every hit is gone");
    let texts = page_texts(out.path());
    assert!(texts[0].contains("world") && texts[1] == "nothing" && texts[2].contains("say"), "{texts:?}");
}
