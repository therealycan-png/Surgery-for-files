//! Watermark, page numbers, crop, blank pages and repair.

use std::fs;

use doc_core::compress::Level;
use doc_core::pdf::pages::{self, Margins};
use doc_core::pdf::render::page_sizes;
use doc_core::pdf::stamp::{self, HeaderFooter, NumberStyle, PageNumbers, Position, Watermark};
use doc_core::pdf::{self, fingerprints};
use doc_core::workspace::{self, Edit, Workspace};

use crate::fixtures::{brightness, file_hash, page_texts, pdf_rich, pdf_with_pages};

fn mark(text: &str) -> Watermark {
    serde_json::from_value(serde_json::json!({ "text": text })).unwrap()
}

fn words(s: &str) -> Vec<String> {
    let mut w: Vec<String> = s.split_whitespace().map(str::to_owned).collect();
    w.sort();
    w
}

#[test]
fn a_watermark_goes_on_every_page_and_keeps_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "a.pdf", &["First page", "Second page"]);
    let before = file_hash(&src);
    let out = stamp::watermark(&src, &mark("CONFIDENTIAL"), dir.path()).unwrap();
    let texts = page_texts(out.path());
    assert_eq!(words(&texts[0]), words("First page CONFIDENTIAL"));
    assert_eq!(words(&texts[1]), words("Second page CONFIDENTIAL"));
    // It is see-through: the middle of the page is only lightly tinted.
    let mid = brightness(out.path(), 0, [0.45, 0.45, 0.55, 0.55]);
    assert!(mid > 170.0, "{mid}");
    assert_eq!(file_hash(&src), before);
}

#[test]
fn a_watermark_can_go_on_chosen_pages_only_and_on_turned_pages() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "a.pdf", &["One", "Two", "Three"]);
    let turned = pdf::rotate(&src, &[1], 90, dir.path()).unwrap();
    let mut m = mark("DRAFT copy");
    m.pages = vec![1];
    m.diagonal = false;
    let out = stamp::watermark(turned.path(), &m, dir.path()).unwrap();
    let texts = page_texts(out.path());
    assert_eq!(texts[0].trim(), "One");
    assert_eq!(words(&texts[1]), words("Two DRAFT copy"));
    assert_eq!(texts[2].trim(), "Three");
    let fp_in = fingerprints(turned.path()).unwrap();
    let fp_out = fingerprints(out.path()).unwrap();
    assert_eq!(fp_in[0], fp_out[0]);
    assert_eq!(fp_in[2], fp_out[2]);

    // Letters the standard fonts lack are refused up front.
    assert!(stamp::watermark(&src, &mark("机密"), dir.path()).is_err());
    assert!(stamp::watermark(&src, &mark("  "), dir.path()).is_err());
}

#[test]
fn a_watermark_over_a_busy_page_leaves_every_word_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_rich(dir.path(), "r.pdf");
    let out = stamp::watermark(&src, &mark("SAMPLE"), dir.path()).unwrap();
    let t = page_texts(out.path());
    assert!(t[0].contains("Total: 1,234 units") && t[0].contains("SAMPLE"), "{t:?}");
}

#[test]
fn page_numbers_read_back_on_each_page() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "n.pdf", &["Cover", "Intro", "Body"]);
    let opts = PageNumbers {
        style: NumberStyle::PageOfTotal,
        position: Position::BottomCenter,
        start: 1,
        skip_first: true,
        size: 11.0,
    };
    let out = stamp::page_numbers(&src, &opts, dir.path()).unwrap();
    let t = page_texts(out.path());
    assert_eq!(t[0].trim(), "Cover");
    assert_eq!(words(&t[1]), words("Intro Page 1 of 2"));
    assert_eq!(words(&t[2]), words("Body Page 2 of 2"));
    // Bottom centre: the number sits low on the page.
    let low = brightness(out.path(), 1, [0.40, 0.93, 0.60, 0.97]);
    let high = brightness(out.path(), 1, [0.40, 0.03, 0.60, 0.07]);
    assert!(low < high - 2.0, "low {low} high {high}");

    let plain = PageNumbers { style: NumberStyle::Plain, position: Position::TopRight, start: 5, skip_first: false, size: 11.0 };
    let t = page_texts(stamp::page_numbers(&src, &plain, dir.path()).unwrap().path());
    assert_eq!(words(&t[2]), words("Body 7"));
    assert_eq!(stamp::number_label(NumberStyle::OfTotal, 3, 12), "3 of 12");
}

#[test]
fn crop_hides_the_edges_and_keeps_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "c.pdf", &["Keep me", "Other"]);
    let m = Margins { top: 36.0, right: 72.0, bottom: 72.0, left: 36.0 };
    let out = pages::crop(&src, m, &[0], dir.path()).unwrap();
    let sizes = page_sizes(out.path()).unwrap();
    assert!((sizes[0].width - 504.0).abs() < 0.1 && (sizes[0].height - 684.0).abs() < 0.1, "{sizes:?}");
    assert!((sizes[1].width - 612.0).abs() < 0.1);
    assert_eq!(page_texts(out.path())[0].trim(), "Keep me");

    // A turned page crops as it is shown.
    let turned = pdf::rotate(&src, &[0], 90, dir.path()).unwrap();
    let m = Margins { top: 100.0, right: 0.0, bottom: 0.0, left: 0.0 };
    let out = pages::crop(turned.path(), m, &[0], dir.path()).unwrap();
    let s = &page_sizes(out.path()).unwrap()[0];
    assert!((s.width - 792.0).abs() < 0.1 && (s.height - 512.0).abs() < 0.1, "{s:?}");

    // Cropping away almost everything is refused.
    let m = Margins { top: 400.0, right: 0.0, bottom: 380.0, left: 0.0 };
    assert!(pages::crop(&src, m, &[], dir.path()).is_err());
}

#[test]
fn a_blank_page_goes_where_asked() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "b.pdf", &["A", "B"]);
    let out = pages::insert_blank(&src, 1, dir.path()).unwrap();
    let t = page_texts(out.path());
    assert_eq!(t.len(), 3);
    assert_eq!((t[0].trim(), t[1].trim(), t[2].trim()), ("A", "", "B"));
    let end = pages::insert_blank(&src, 2, dir.path()).unwrap();
    assert_eq!(page_texts(end.path())[2].trim(), "");
    assert!(pages::insert_blank(&src, 3, dir.path()).is_err());
}

#[test]
fn repair_rebuilds_a_file_with_a_broken_index() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "ok.pdf", &["Alpha", "Beta"]);
    // Ruin the cross-reference table and trailer offsets.
    let mut bytes = fs::read(&src).unwrap();
    let at = bytes.windows(4).rposition(|w| w == b"xref").unwrap();
    bytes.truncate(at);
    bytes.extend_from_slice(b"xref\n0 1\n0000000000 65535 f \ntrailer\n<< >>\nstartxref\n99999\n%%EOF\n");
    let broken = dir.path().join("broken.pdf");
    fs::write(&broken, &bytes).unwrap();

    let (out, lost) = pages::repair(&broken, dir.path()).unwrap();
    assert_eq!(lost, 0);
    assert_eq!(page_texts(out.path()), ["Alpha", "Beta"]);
    // The rebuilt file has a proper index again.
    let fixed = fs::read(out.path()).unwrap();
    assert!(fixed.windows(9).any(|w| w == b"startxref"));
}

#[test]
fn the_workspace_runs_the_new_tools_and_undoes_them() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "w.pdf", &["One", "Two"]);
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    let id = ws.import("w.pdf", fs::File::open(&src).unwrap()).unwrap().id;
    let edits: Vec<Edit> = [
        r#"{"op":"watermark","text":"COPY"}"#,
        r#"{"op":"page_numbers","style":"page-of-total"}"#,
        r#"{"op":"crop","margins":{"top":10,"right":10,"bottom":10,"left":10}}"#,
        r#"{"op":"insert_blank","at":2}"#,
        r#"{"op":"repair"}"#,
    ]
    .iter()
    .map(|j| serde_json::from_str(j).unwrap())
    .collect();
    for e in &edits {
        let job = ws.begin(&id, e).unwrap();
        let r = workspace::run(&job, e);
        ws.finish(job, r).unwrap_or_else(|err| panic!("{e:?}: {err}"));
    }
    let t = page_texts(&ws.current_path(&id).unwrap());
    assert_eq!(t.len(), 3);
    assert_eq!(words(&t[0]), words("One COPY Page 1 of 2"));
    for _ in &edits {
        ws.undo(&id).unwrap();
    }
    assert_eq!(page_texts(&ws.current_path(&id).unwrap()), ["One", "Two"]);
}

#[test]
fn compress_runs_on_pdfs_and_word_files_through_the_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["Small"]);
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    let id = ws.import("s.pdf", fs::File::open(&src).unwrap()).unwrap().id;
    let e = Edit::Compress { level: Level::Strong, target_mb: None };
    let job = ws.begin(&id, &e).unwrap();
    let r = workspace::run(&job, &e);
    let outcome = ws.finish(job, r).unwrap();
    // A tiny text PDF has nothing to shrink, and says so.
    assert!(outcome.message.is_some());

    let docx = crate::office_fixtures::docx(dir.path());
    let did = ws.import("d.docx", fs::File::open(&docx).unwrap()).unwrap().id;
    let job = ws.begin(&did, &e).unwrap();
    let r = workspace::run(&job, &e);
    ws.finish(job, r).unwrap();
    // Page tools are still refused on Word files.
    assert!(ws.begin(&did, &Edit::Repair).is_err());
}

#[test]
fn a_header_and_footer_go_on_every_page_but_the_cover() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "a.pdf", &["Cover", "Intro", "Body"]);
    let before = file_hash(&src);
    let opts = HeaderFooter {
        top: ["Biology 101".into(), String::new(), "{page} / {pages}".into()],
        bottom: [String::new(), "Notes   by me".into(), String::new()],
        size: 9.0,
        skip_first: true,
    };
    let out = stamp::header_footer(&src, &opts, dir.path()).unwrap();
    let t = page_texts(out.path());
    assert_eq!(t[0].trim(), "Cover");
    assert_eq!(words(&t[1]), words("Intro Biology 101 2 / 3 Notes by me"));
    assert_eq!(words(&t[2]), words("Body Biology 101 3 / 3 Notes by me"));
    // The header is at the top and the footer at the bottom.
    let top = brightness(out.path(), 1, [0.03, 0.02, 0.30, 0.07]);
    let bottom = brightness(out.path(), 1, [0.40, 0.93, 0.60, 0.98]);
    let middle = brightness(out.path(), 1, [0.40, 0.50, 0.60, 0.55]);
    assert!(top < middle - 1.0 && bottom < middle - 1.0, "top {top} bottom {bottom} middle {middle}");
    assert_eq!(file_hash(&src), before);

    // Through the workspace, as the app sends it.
    let edit: Edit = serde_json::from_str(r#"{"op":"header_footer","bottom":["","","{page}"]}"#).unwrap();
    assert!(matches!(edit, Edit::HeaderFooter(_)));
    let empty = HeaderFooter { size: 9.0, ..Default::default() };
    assert!(stamp::header_footer(&src, &empty, dir.path()).is_err());
}
