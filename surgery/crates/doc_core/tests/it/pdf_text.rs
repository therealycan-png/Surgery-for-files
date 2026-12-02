//! Editing PDF text like text boxes: replace, move, delete and add lines.

use std::fs;

use doc_core::pdf::text_edit::{self, Family, TextEdit, TextLine};
use doc_core::pdf::{self};
use doc_core::workspace::{self, Edit, Workspace};

use crate::fixtures::{brightness, file_hash, pdf_rich};

fn line<'a>(lines: &'a [TextLine], text: &str) -> &'a TextLine {
    lines
        .iter()
        .find(|l| l.text == text)
        .unwrap_or_else(|| panic!("no line {text:?} in {:?}", lines.iter().map(|l| &l.text).collect::<Vec<_>>()))
}

/// An edit that replaces `l` in place with `text`, keeping its look.
fn replace(l: &TextLine, text: &str) -> TextEdit {
    TextEdit {
        page: 0,
        from: Some(l.rect),
        text: text.into(),
        at: [l.rect[0], l.rect[1]],
        width: 0.0,
        size: l.size,
        color: l.color,
        family: l.family,
        bold: l.bold,
        italic: l.italic,
        ascent: Some(l.ascent),
    }
}

/// Line texts top to bottom, left to right (new text is drawn last, so the
/// PDF's own order can differ from what is seen).
fn texts(lines: &[TextLine]) -> Vec<&str> {
    let mut v: Vec<&TextLine> = lines.iter().collect();
    v.sort_by_key(|l| ((l.rect[1] + l.ascent).round() as i32, l.rect[0] as i32));
    v.into_iter().map(|l| l.text.as_str()).collect()
}

#[test]
fn lines_come_with_their_font_size_and_colour() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_rich(dir.path(), "r.pdf");
    let lines = text_edit::text_lines(&src, 0).unwrap();
    assert_eq!(
        texts(&lines),
        ["Quarterly Report", "Prepared by the finance team", "Total: 1,234 units", "ID 0042"]
    );
    let title = line(&lines, "Quarterly Report");
    assert_eq!((title.size, title.family, title.bold), (24.0, Family::Sans, false));
    let by = line(&lines, "Prepared by the finance team");
    assert_eq!((by.family, by.font.as_str()), (Family::Serif, "Times-Roman"));
    assert!(by.color[0] > 0.7 && by.color[1] < 0.1, "{:?}", by.color);
    assert!(line(&lines, "Total: 1,234 units").bold);
    assert_eq!(line(&lines, "ID 0042").family, Family::Mono);
}

#[test]
fn replacing_a_line_keeps_everything_else() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_rich(dir.path(), "r.pdf");
    let before = file_hash(&src);
    let lines = text_edit::text_lines(&src, 0).unwrap();
    let by = line(&lines, "Prepared by the finance team");
    let out = text_edit::apply(&src, &[replace(by, "Prepared by the audit team")], dir.path()).unwrap();

    let after = text_edit::text_lines(out.path(), 0).unwrap();
    assert_eq!(
        texts(&after),
        ["Quarterly Report", "Prepared by the audit team", "Total: 1,234 units", "ID 0042"]
    );
    let new = line(&after, "Prepared by the audit team");
    // Same place, size, family and colour.
    assert!((new.rect[0] - by.rect[0]).abs() < 0.5 && (new.rect[3] - by.rect[3]).abs() < 2.0);
    assert_eq!((new.size, new.family), (12.0, Family::Serif));
    assert!(new.color[0] > 0.7 && new.color[1] < 0.1);
    // The yellow band behind it is still there (right of the text).
    let band = brightness(out.path(), 0, [0.45, 0.115, 0.55, 0.125]);
    assert!(band > 200.0 && band < 254.0, "{band}");
    assert_eq!(file_hash(&src), before);
}

#[test]
fn a_line_can_be_moved_and_another_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_rich(dir.path(), "r.pdf");
    let lines = text_edit::text_lines(&src, 0).unwrap();
    let id = line(&lines, "ID 0042");
    let mut moved = replace(id, "ID 0042");
    moved.at = [72.0, 300.0];
    let mut gone = replace(line(&lines, "Quarterly Report"), "");
    gone.text.clear();
    let out = text_edit::apply(&src, &[moved, gone], dir.path()).unwrap();
    let after = text_edit::text_lines(out.path(), 0).unwrap();
    assert_eq!(
        texts(&after),
        ["Prepared by the finance team", "Total: 1,234 units", "ID 0042"]
    );
    let id = line(&after, "ID 0042");
    assert!((id.rect[0] - 72.0).abs() < 0.5 && id.rect[1] > 299.0 && id.rect[3] < 315.0, "{:?}", id.rect);
    assert_eq!(id.family, Family::Mono);
}

#[test]
fn new_text_wraps_to_its_box() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_rich(dir.path(), "r.pdf");
    let edit = TextEdit {
        page: 0,
        from: None,
        text: "Signed and checked by the team on Monday\nPage two".into(),
        at: [72.0, 400.0],
        width: 120.0,
        size: 12.0,
        color: [0.0, 0.0, 0.5],
        family: Family::Sans,
        bold: true,
        italic: true,
        ascent: None,
    };
    let out = text_edit::apply(&src, &[edit], dir.path()).unwrap();
    let after = text_edit::text_lines(out.path(), 0).unwrap();
    let new: Vec<&TextLine> = after.iter().filter(|l| l.rect[1] >= 399.0).collect();
    assert!(new.len() >= 3, "{:?}", texts(&after));
    assert!(new.iter().all(|l| l.rect[2] <= 72.0 + 121.0 && l.bold && l.italic));
    let joined: Vec<&str> = new.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(joined.join(" "), "Signed and checked by the team on Monday Page two");
}

#[test]
fn text_on_a_turned_page_stays_upright() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_rich(dir.path(), "r.pdf");
    let turned = pdf::rotate(&src, &[0], 90, dir.path()).unwrap();
    let turned = turned.persist_new(dir.path(), "turned.pdf", &[]).unwrap();
    let lines = text_edit::text_lines(&turned, 0).unwrap();
    // On a turned page the original lines run down the screen: not offered.
    assert!(lines.is_empty(), "{:?}", texts(&lines));
    let add = TextEdit {
        page: 0,
        from: None,
        text: "Reviewed".into(),
        at: [50.0, 50.0],
        width: 0.0,
        size: 14.0,
        color: [0.0; 3],
        family: Family::Sans,
        bold: false,
        italic: false,
        ascent: None,
    };
    let out = text_edit::apply(&turned, &[add], dir.path()).unwrap();
    let after = text_edit::text_lines(out.path(), 0).unwrap();
    let r = line(&after, "Reviewed");
    assert!((r.rect[0] - 50.0).abs() < 0.5 && r.rect[2] > r.rect[0] + 40.0);
}

#[test]
fn letters_the_standard_fonts_lack_are_refused_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_rich(dir.path(), "r.pdf");
    let lines = text_edit::text_lines(&src, 0).unwrap();
    let staging = dir.path().join("staging");
    fs::create_dir_all(&staging).unwrap();
    let err = text_edit::apply(&src, &[replace(&lines[0], "Total ₱500")], &staging).unwrap_err();
    assert!(err.to_string().contains('₱'), "{err}");
    assert_eq!(fs::read_dir(&staging).unwrap().count(), 0);
    // Accented letters, curly quotes and the euro sign are fine.
    assert!(text_edit::encode("Señora “Ñ” café – €5").is_ok());
}

#[test]
fn text_edits_undo_through_the_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_rich(dir.path(), "r.pdf");
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    let id = ws.import("r.pdf", fs::File::open(&src).unwrap()).unwrap().id;
    let lines = text_edit::text_lines(&ws.current_path(&id).unwrap(), 0).unwrap();
    let e = Edit::Text {
        edits: vec![replace(line(&lines, "Total: 1,234 units"), "Total: 2,000 units")],
    };
    let job = ws.begin(&id, &e).unwrap();
    let r = workspace::run(&job, &e);
    assert!(ws.finish(job, r).unwrap().doc.can_undo);
    let now = text_edit::text_lines(&ws.current_path(&id).unwrap(), 0).unwrap();
    line(&now, "Total: 2,000 units");
    ws.undo(&id).unwrap();
    let back = text_edit::text_lines(&ws.current_path(&id).unwrap(), 0).unwrap();
    line(&back, "Total: 1,234 units");
}
