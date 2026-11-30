use std::collections::BTreeMap;

use doc_core::ooxml::{self, Kind, OfficeEdit};
use doc_core::Error;

use crate::fixtures::file_hash;
use crate::office_fixtures::{docx, part, pptx, PNG_A, PNG_B, UNKNOWN};

fn apply(
    input: &std::path::Path,
    edit: OfficeEdit,
    staging: &std::path::Path,
) -> (std::path::PathBuf, String) {
    let (out, msg) = ooxml::apply(input, &edit, staging).unwrap();
    let out = out.expect("the edit should change something");
    let kept = staging.join(format!("result-{}", rand_name()));
    std::fs::copy(out.path(), &kept).unwrap();
    (kept, msg)
}

fn rand_name() -> String {
    format!("{:?}.bin", std::time::Instant::now()).replace(|c: char| !c.is_alphanumeric(), "")
}

#[test]
fn kinds_are_detected() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(ooxml::kind(&docx(dir.path())), Some(Kind::Docx));
    assert_eq!(ooxml::kind(&pptx(dir.path())), Some(Kind::Pptx));
    let junk = dir.path().join("junk.docx");
    std::fs::write(&junk, b"not a zip").unwrap();
    assert_eq!(ooxml::kind(&junk), None);
}

#[test]
fn items_join_text_split_across_formatting_runs() {
    let dir = tempfile::tempdir().unwrap();
    let items = ooxml::items(&docx(dir.path())).unwrap();
    let texts: Vec<(&str, &str)> = items.iter().map(|i| (i.kind, i.text.as_str())).collect();
    assert!(texts.contains(&("paragraph", "Hello {{name}}, welcome")));
    assert!(texts.contains(&("paragraph", "Dear Sir & Madam")));
    assert!(texts.contains(&("header", "Header {{company}}")));
    assert!(texts.contains(&("image", "Logo")));
    let price = items.iter().find(|i| i.text == "10").unwrap();
    assert_eq!((price.kind, price.cell), ("cell", Some((0, 1, 1))));
    assert_eq!(
        ooxml::placeholders(&docx(dir.path())).unwrap(),
        ["name", "company"]
    );
}

#[test]
fn fill_replaces_placeholders_split_across_runs_and_keeps_formatting() {
    let dir = tempfile::tempdir().unwrap();
    let src = docx(dir.path());
    let before = file_hash(&src);
    let values = BTreeMap::from([
        ("name".to_owned(), "Ada".to_owned()),
        ("company".to_owned(), "Acme".to_owned()),
    ]);
    let (out, msg) = apply(&src, OfficeEdit::Fill { values }, &dir.path().join("s"));
    assert!(msg.contains("2 placeholders"), "{msg}");
    let text = ooxml::plain_text(&out).unwrap();
    assert!(
        text.contains("Hello Ada, welcome") && text.contains("Header Acme"),
        "{text}"
    );
    // "Ada" went into the bold run, where the placeholder started.
    let xml = String::from_utf8(part(&out, "word/document.xml").unwrap()).unwrap();
    assert!(
        xml.contains(r#"<w:b/></w:rPr><w:t xml:space="preserve">Hello Ada</w:t>"#),
        "{xml}"
    );
    // Untouched parts are byte-identical, and the original is unchanged.
    assert_eq!(part(&out, "custom/data.bin").unwrap(), UNKNOWN);
    assert_eq!(part(&out, "word/media/image1.png").unwrap(), PNG_A);
    assert_eq!(file_hash(&src), before);
}

#[test]
fn replace_works_everywhere_and_reports_when_nothing_matches() {
    let dir = tempfile::tempdir().unwrap();
    let src = docx(dir.path());
    let staging = dir.path().join("s");
    let (out, msg) = apply(
        &src,
        OfficeEdit::Replace {
            find: "dear sir & madam".into(),
            with: "Hi team".into(),
            match_case: false,
        },
        &staging,
    );
    assert!(msg.contains("1 time"));
    assert!(ooxml::plain_text(&out).unwrap().contains("Hi team"));
    // The ampersand is still escaped properly in the XML.
    assert!(ooxml::items(&out).is_ok());
    let (none, msg) = ooxml::apply(
        &src,
        &OfficeEdit::Replace {
            find: "zebra".into(),
            with: "x".into(),
            match_case: true,
        },
        &staging,
    )
    .unwrap();
    assert!(none.is_none() && msg.contains("not found"));
}

#[test]
fn set_text_edits_one_table_cell() {
    let dir = tempfile::tempdir().unwrap();
    let src = docx(dir.path());
    let id = ooxml::items(&src)
        .unwrap()
        .into_iter()
        .find(|i| i.text == "10")
        .unwrap()
        .id;
    let (out, _) = apply(
        &src,
        OfficeEdit::SetText {
            item: id.clone(),
            text: "12.50 <tax incl.>".into(),
        },
        &dir.path().join("s"),
    );
    let after = ooxml::items(&out).unwrap();
    assert_eq!(
        after.iter().find(|i| i.id == id).unwrap().text,
        "12.50 <tax incl.>"
    );
    assert!(after.iter().any(|i| i.text == "Paper"));
}

#[test]
fn table_rows_can_be_added_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let src = docx(dir.path());
    let staging = dir.path().join("s");
    let (added, _) = apply(&src, OfficeEdit::AddRow { table: 0, after: 1 }, &staging);
    let cells = |p: &std::path::Path| {
        ooxml::items(p)
            .unwrap()
            .into_iter()
            .filter(|i| i.kind == "cell")
            .count()
    };
    assert_eq!(cells(&added), cells(&src)); // the new row is empty
    let (deleted, _) = apply(&added, OfficeEdit::DeleteRow { table: 0, row: 1 }, &staging);
    assert!(!ooxml::plain_text(&deleted).unwrap().contains("Paper"));
    assert!(ooxml::apply(&src, &OfficeEdit::DeleteRow { table: 3, row: 0 }, &staging).is_err());
}

#[test]
fn a_picture_can_be_swapped() {
    let dir = tempfile::tempdir().unwrap();
    let src = docx(dir.path());
    let img = dir.path().join("new.png");
    std::fs::write(&img, PNG_B).unwrap();
    let id = ooxml::items(&src)
        .unwrap()
        .into_iter()
        .find(|i| i.kind == "image")
        .unwrap()
        .id;
    let (out, _) = apply(
        &src,
        OfficeEdit::ReplaceImage {
            item: id,
            image: img,
        },
        &dir.path().join("s"),
    );
    // The old picture was only used there, so it is cleaned up.
    assert!(part(&out, "word/media/image1.png").is_none());
    assert!(part(&out, "word/media/surgery-image1.png").as_deref() == Some(PNG_B));
    assert_eq!(part(&out, "custom/data.bin").unwrap(), UNKNOWN);
}

#[test]
fn slides_list_with_titles_and_notes() {
    let dir = tempfile::tempdir().unwrap();
    let s = ooxml::slides(&pptx(dir.path())).unwrap();
    let got: Vec<(&str, &str)> = s
        .iter()
        .map(|x| (x.title.as_str(), x.notes.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("Slide A", ""),
            ("Slide B", "Old notes for B"),
            ("Slide C", "")
        ]
    );
}

#[test]
fn deleting_a_slide_removes_its_notes_and_its_picture_but_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let src = pptx(dir.path());
    let (out, msg) = apply(
        &src,
        OfficeEdit::Slides { order: vec![2, 0] },
        &dir.path().join("s"),
    );
    assert!(msg.contains("removed 1"), "{msg}");
    let titles: Vec<String> = ooxml::slides(&out)
        .unwrap()
        .into_iter()
        .map(|s| s.title)
        .collect();
    assert_eq!(titles, ["Slide C", "Slide A"]);
    assert!(part(&out, "ppt/slides/slide2.xml").is_none());
    assert!(part(&out, "ppt/notesSlides/notesSlide1.xml").is_none());
    assert!(part(&out, "ppt/media/onlyB.png").is_none());
    assert!(part(&out, "ppt/notesMasters/notesMaster1.xml").is_some());
    let ct = String::from_utf8(part(&out, "[Content_Types].xml").unwrap()).unwrap();
    assert!(
        !ct.contains("slide2.xml") && !ct.contains("notesSlide1.xml") && ct.contains("slide3.xml")
    );
}

#[test]
fn slide_order_validation() {
    let dir = tempfile::tempdir().unwrap();
    let src = pptx(dir.path());
    let staging = dir.path().join("s");
    assert!(ooxml::apply(&src, &OfficeEdit::Slides { order: vec![0, 0] }, &staging).is_err());
    assert!(ooxml::apply(&src, &OfficeEdit::Slides { order: vec![5] }, &staging).is_err());
    assert!(matches!(
        ooxml::apply(&src, &OfficeEdit::Slides { order: vec![] }, &staging),
        Err(Error::Invalid(_))
    ));
    let (same, _) = ooxml::apply(
        &src,
        &OfficeEdit::Slides {
            order: vec![0, 1, 2],
        },
        &staging,
    )
    .unwrap();
    assert!(same.is_none());
}

#[test]
fn speaker_notes_are_replaced_or_created() {
    let dir = tempfile::tempdir().unwrap();
    let src = pptx(dir.path());
    let staging = dir.path().join("s");
    let (out, _) = apply(
        &src,
        OfficeEdit::SetNotes {
            slide: 1,
            text: "First point\nSecond point".into(),
        },
        &staging,
    );
    let (out, msg) = apply(
        &out,
        OfficeEdit::SetNotes {
            slide: 2,
            text: "Say thanks".into(),
        },
        &staging,
    );
    assert!(msg.contains("added"));
    let notes: Vec<String> = ooxml::slides(&out)
        .unwrap()
        .into_iter()
        .map(|s| s.notes)
        .collect();
    assert_eq!(notes, ["", "First point\nSecond point", "Say thanks"]);
    // The slide number placeholder in the notes page was left alone.
    let n1 = String::from_utf8(part(&out, "ppt/notesSlides/notesSlide1.xml").unwrap()).unwrap();
    assert!(n1.contains("<a:t>2</a:t>"));
}

#[test]
fn replace_and_fill_reach_slides_and_notes() {
    let dir = tempfile::tempdir().unwrap();
    let src = pptx(dir.path());
    let staging = dir.path().join("s");
    let (out, _) = apply(
        &src,
        OfficeEdit::Fill {
            values: BTreeMap::from([("name".to_owned(), "everyone".to_owned())]),
        },
        &staging,
    );
    let (out, msg) = apply(
        &out,
        OfficeEdit::Replace {
            find: "notes".into(),
            with: "remarks".into(),
            match_case: true,
        },
        &staging,
    );
    assert!(msg.contains("1 time"));
    let s = ooxml::slides(&out).unwrap();
    assert_eq!(s[1].notes, "Old remarks for B");
    assert!(ooxml::plain_text(&out)
        .unwrap()
        .contains("Welcome everyone"));
}

#[test]
fn damaged_office_files_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let staging = dir.path().join("s");
    for (i, bytes) in [&b""[..], b"PK\x03\x04garbage", b"%PDF-1.7"]
        .iter()
        .enumerate()
    {
        let p = dir.path().join(format!("bad{i}.docx"));
        std::fs::write(&p, bytes).unwrap();
        assert!(ooxml::items(&p).is_err());
        assert!(ooxml::apply(
            &p,
            &OfficeEdit::Replace {
                find: "a".into(),
                with: "b".into(),
                match_case: true
            },
            &staging
        )
        .is_err());
    }
}
