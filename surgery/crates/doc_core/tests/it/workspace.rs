use std::fs;

use doc_core::pdf::markup::Markup;
use doc_core::workspace::{self, Edit, Workspace, MAX_VERSIONS};
use doc_core::Error;

use crate::fixtures::{file_hash, page_texts, pdf_with_pages, scanned_pdf};

fn edit(ws: &mut Workspace, id: &str, e: Edit) -> doc_core::Result<workspace::EditOutcome> {
    let job = ws.begin(id, &e)?;
    let result = workspace::run(&job, &e);
    ws.finish(job, result)
}

#[test]
fn import_copies_the_file_and_leaves_the_original_alone() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "Report.pdf", &["P1", "P2"]);
    let before = file_hash(&src);
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    let doc = ws
        .import("Report.pdf", fs::File::open(&src).unwrap())
        .unwrap();
    assert_eq!(
        (doc.pages, doc.name.as_str(), doc.can_undo),
        (2, "Report.pdf", false)
    );
    edit(&mut ws, &doc.id, Edit::Delete { pages: vec![0] }).unwrap();
    assert_eq!(file_hash(&src), before);
}

#[test]
fn edits_undo_and_redo_move_between_checked_versions() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1", "P2", "P3"]);
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    let id = ws
        .import("s.pdf", fs::File::open(&src).unwrap())
        .unwrap()
        .id;
    let v0 = ws.document(&id).unwrap().version;
    let out = edit(
        &mut ws,
        &id,
        Edit::Reorder {
            order: vec![2, 1, 0],
        },
    )
    .unwrap();
    assert!(out.doc.can_undo && out.doc.version != v0);
    assert_eq!(
        page_texts(&ws.current_path(&id).unwrap()),
        ["P3", "P2", "P1"]
    );
    let undone = ws.undo(&id).unwrap();
    assert_eq!((undone.version, undone.can_redo), (v0, true));
    assert_eq!(
        page_texts(&ws.current_path(&id).unwrap()),
        ["P1", "P2", "P3"]
    );
    ws.redo(&id).unwrap();
    assert_eq!(
        page_texts(&ws.current_path(&id).unwrap()),
        ["P3", "P2", "P1"]
    );
}

#[test]
fn a_new_edit_after_undo_drops_the_redo_history() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1", "P2"]);
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    let id = ws
        .import("s.pdf", fs::File::open(&src).unwrap())
        .unwrap()
        .id;
    edit(&mut ws, &id, Edit::Delete { pages: vec![0] }).unwrap();
    ws.undo(&id).unwrap();
    let out = edit(
        &mut ws,
        &id,
        Edit::Rotate {
            pages: vec![0],
            degrees: 90,
        },
    )
    .unwrap();
    assert!(!out.doc.can_redo);
}

#[test]
fn the_workspace_survives_a_restart_with_its_history() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1", "P2"]);
    let root = dir.path().join("ws");
    let id = {
        let mut ws = Workspace::open(&root, None).unwrap();
        let id = ws
            .import("s.pdf", fs::File::open(&src).unwrap())
            .unwrap()
            .id;
        edit(&mut ws, &id, Edit::Delete { pages: vec![1] }).unwrap();
        id
        // dropped without any shutdown, like Android killing the app
    };
    let mut ws = Workspace::open(&root, None).unwrap();
    let docs = ws.documents().unwrap();
    assert_eq!((docs.len(), docs[0].pages, docs[0].can_undo), (1, 1, true));
    assert_eq!(ws.undo(&id).unwrap().pages, 2);
}

#[test]
fn a_file_that_is_not_a_pdf_is_refused_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    let res = ws.import("notes.pdf", &b"hello, not a pdf"[..]);
    assert!(matches!(res, Err(Error::Invalid(m)) if m.contains("notes.pdf")));
    assert!(ws.documents().unwrap().is_empty());
}

#[test]
fn a_busy_document_refuses_a_second_change() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1", "P2"]);
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    let id = ws
        .import("s.pdf", fs::File::open(&src).unwrap())
        .unwrap()
        .id;
    let e = Edit::Delete { pages: vec![0] };
    let job = ws.begin(&id, &e).unwrap();
    assert!(ws.begin(&id, &e).is_err());
    assert!(ws.undo(&id).is_err());
    let result = workspace::run(&job, &e);
    ws.finish(job, result).unwrap();
    assert!(ws.begin(&id, &e).is_ok());
}

#[test]
fn a_failed_edit_keeps_the_document_and_frees_it() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1"]);
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    let id = ws
        .import("s.pdf", fs::File::open(&src).unwrap())
        .unwrap()
        .id;
    let v = ws.document(&id).unwrap().version;
    assert!(edit(&mut ws, &id, Edit::Delete { pages: vec![0] }).is_err());
    assert_eq!(ws.document(&id).unwrap().version, v);
    assert!(edit(
        &mut ws,
        &id,
        Edit::Rotate {
            pages: vec![0],
            degrees: 90
        }
    )
    .is_ok());
}

#[test]
fn old_versions_are_trimmed_to_bound_storage() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "s.pdf", &["P1"]);
    let root = dir.path().join("ws");
    let mut ws = Workspace::open(&root, None).unwrap();
    let id = ws
        .import("s.pdf", fs::File::open(&src).unwrap())
        .unwrap()
        .id;
    for _ in 0..MAX_VERSIONS + 3 {
        edit(
            &mut ws,
            &id,
            Edit::Rotate {
                pages: vec![0],
                degrees: 90,
            },
        )
        .unwrap();
    }
    let files = fs::read_dir(root.join(&id)).unwrap().count();
    assert!(files <= MAX_VERSIONS, "{files} version files kept");
    assert!(ws.document(&id).unwrap().can_undo);
}

#[test]
fn append_and_markup_work_through_the_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let a = pdf_with_pages(dir.path(), "a.pdf", &["A1"]);
    let b = pdf_with_pages(dir.path(), "b.pdf", &["B1", "B2"]);
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    let ia = ws.import("a.pdf", fs::File::open(&a).unwrap()).unwrap().id;
    let ib = ws.import("b.pdf", fs::File::open(&b).unwrap()).unwrap().id;
    let out = edit(&mut ws, &ia, Edit::Append { others: vec![ib] }).unwrap();
    assert_eq!(out.doc.pages, 3);
    let ops = vec![Markup::Note {
        page: 2,
        at: [10.0, 10.0],
        text: "hi".into(),
    }];
    edit(&mut ws, &ia, Edit::Markup { ops }).unwrap();
    assert_eq!(
        page_texts(&ws.current_path(&ia).unwrap()),
        ["A1", "B1", "B2"]
    );
}

#[test]
fn ocr_and_optimize_explain_when_there_is_nothing_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let tess = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/tessdata");
    let src = pdf_with_pages(dir.path(), "s.pdf", &["Has text"]);
    let mut ws = Workspace::open(&dir.path().join("ws"), Some(tess.clone())).unwrap();
    let id = ws
        .import("s.pdf", fs::File::open(&src).unwrap())
        .unwrap()
        .id;
    let out = edit(&mut ws, &id, Edit::Ocr).unwrap();
    assert!(!out.doc.can_undo && out.message.unwrap().contains("already has text"));
    // And OCR on a scan makes a new version with a summary.
    let scan = scanned_pdf(dir.path(), "scan.pdf", "PLAIN WORDS HERE");
    let sid = ws
        .import("scan.pdf", fs::File::open(&scan).unwrap())
        .unwrap()
        .id;
    let out = edit(&mut ws, &sid, Edit::Ocr).unwrap();
    assert!(out.doc.can_undo && out.message.unwrap().contains("words"));
}

#[test]
fn split_results_become_new_documents_and_close_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_pages(dir.path(), "Thesis.pdf", &["P1", "P2", "P3"]);
    let root = dir.path().join("ws");
    let mut ws = Workspace::open(&root, None).unwrap();
    let id = ws
        .import("Thesis.pdf", fs::File::open(&src).unwrap())
        .unwrap()
        .id;
    let parts = doc_core::pdf::split(
        &ws.current_path(&id).unwrap(),
        &[0..1, 1..3],
        &root.join("staging"),
    )
    .unwrap();
    let docs = ws.add_results("Thesis.pdf", parts).unwrap();
    assert_eq!(
        docs.iter()
            .map(|d| (d.name.as_str(), d.pages))
            .collect::<Vec<_>>(),
        [("Thesis (part 1).pdf", 1), ("Thesis (part 2).pdf", 2)]
    );
    ws.close(&docs[0].id).unwrap();
    assert!(!root.join(&docs[0].id).exists());
    assert_eq!(ws.documents().unwrap().len(), 2);
}

#[test]
fn word_and_powerpoint_documents_work_through_the_workspace() {
    use doc_core::ooxml::OfficeEdit;
    use doc_core::workspace::DocKind;
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(&dir.path().join("ws"), None).unwrap();
    // Named .pdf on purpose: the kind comes from the content, not the name.
    let w = ws
        .import(
            "letter.pdf",
            fs::File::open(crate::office_fixtures::docx(dir.path())).unwrap(),
        )
        .unwrap();
    let p = ws
        .import(
            "deck.pptx",
            fs::File::open(crate::office_fixtures::pptx(dir.path())).unwrap(),
        )
        .unwrap();
    assert_eq!((w.kind, w.pages), (DocKind::Docx, 0));
    assert_eq!((p.kind, p.pages), (DocKind::Pptx, 3));
    let out = edit(
        &mut ws,
        &p.id,
        Edit::Office {
            edit: OfficeEdit::Slides { order: vec![1] },
        },
    )
    .unwrap();
    assert_eq!(out.doc.pages, 1);
    assert!(ws.current_path(&p.id).unwrap().extension().unwrap() == "pptx");
    assert!(edit(
        &mut ws,
        &w.id,
        Edit::Rotate {
            pages: vec![0],
            degrees: 90
        }
    )
    .is_err());
    let none = edit(
        &mut ws,
        &w.id,
        Edit::Office {
            edit: OfficeEdit::Replace {
                find: "zzz".into(),
                with: "y".into(),
                match_case: true,
            },
        },
    )
    .unwrap();
    assert!(!none.doc.can_undo && none.message.unwrap().contains("not found"));
    assert_eq!(ws.undo(&p.id).unwrap().pages, 3);
}
