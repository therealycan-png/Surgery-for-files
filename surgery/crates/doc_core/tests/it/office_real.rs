//! Real-world round trip with LibreOffice (skipped where it is not
//! installed): LibreOffice re-saves our fixtures (adding themes, masters,
//! styles and its own run splitting), our engine edits them, and
//! LibreOffice must still open the results and render the right text.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use doc_core::ooxml::{self, OfficeEdit};
use doc_core::pdf;

use crate::office_fixtures::{docx, pptx};

fn soffice() -> Option<&'static str> {
    Command::new("soffice")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|_| "soffice")
}

/// Converts `file` with LibreOffice; returns the new file.
fn convert(bin: &str, file: &Path, to: &str, outdir: &Path) -> PathBuf {
    std::fs::create_dir_all(outdir).unwrap();
    let profile = outdir.join("lo-profile");
    let status = Command::new(bin)
        .arg(format!(
            "-env:UserInstallation=file://{}",
            profile.display()
        ))
        .args(["--headless", "--norestore", "--convert-to", to, "--outdir"])
        .arg(outdir)
        .arg(file)
        .status()
        .unwrap();
    assert!(status.success(), "LibreOffice failed on {}", file.display());
    let ext = to.split(':').next().unwrap();
    let out = outdir.join(file.with_extension(ext).file_name().unwrap());
    assert!(out.is_file(), "LibreOffice produced no {}", out.display());
    out
}

fn keep(out: doc_core::safe_save::VerifiedOutput, to: &Path) -> PathBuf {
    std::fs::copy(out.path(), to).unwrap();
    to.to_path_buf()
}

#[test]
fn word_files_saved_by_libreoffice_round_trip() {
    let Some(lo) = soffice() else {
        return eprintln!("LibreOffice not installed; skipped");
    };
    let dir = tempfile::tempdir().unwrap();
    let real = convert(
        lo,
        &docx(dir.path()),
        "docx:MS Word 2007 XML",
        &dir.path().join("lo1"),
    );
    let items = ooxml::items(&real).unwrap();
    assert!(
        items.iter().any(|i| i.text.contains("{{name}}")),
        "{items:?}"
    );
    let staging = dir.path().join("s");
    let values = BTreeMap::from([
        ("name".to_owned(), "Ada".to_owned()),
        ("company".to_owned(), "Acme".to_owned()),
    ]);
    let (out, _) = ooxml::apply(&real, &OfficeEdit::Fill { values }, &staging).unwrap();
    let filled = keep(out.unwrap(), &dir.path().join("filled.docx"));
    let price = ooxml::items(&filled)
        .unwrap()
        .into_iter()
        .find(|i| i.text == "10")
        .unwrap()
        .id;
    let (out, _) = ooxml::apply(
        &filled,
        &OfficeEdit::SetText {
            item: price,
            text: "12.50".into(),
        },
        &staging,
    )
    .unwrap();
    let edited = keep(out.unwrap(), &dir.path().join("edited.docx"));
    let (out, _) = ooxml::apply(
        &edited,
        &OfficeEdit::AddRow { table: 0, after: 1 },
        &staging,
    )
    .unwrap();
    let edited = keep(out.unwrap(), &dir.path().join("rows.docx"));
    // LibreOffice must open our result and show the new text.
    let pdf_out = convert(lo, &edited, "pdf", &dir.path().join("lo2"));
    let text = pdf::extract_text(&pdf_out).unwrap();
    assert!(
        text.contains("Hello Ada") && text.contains("12.50") && text.contains("Header Acme"),
        "{text}"
    );
    assert!(!text.contains("{{"), "{text}");
}

#[test]
fn powerpoint_files_saved_by_libreoffice_round_trip() {
    let Some(lo) = soffice() else {
        return eprintln!("LibreOffice not installed; skipped");
    };
    let dir = tempfile::tempdir().unwrap();
    let real = convert(
        lo,
        &pptx(dir.path()),
        "pptx:Impress MS PowerPoint 2007 XML",
        &dir.path().join("lo1"),
    );
    let titles: Vec<String> = ooxml::slides(&real)
        .unwrap()
        .into_iter()
        .map(|s| s.title)
        .collect();
    assert_eq!(titles, ["Slide A", "Slide B", "Slide C"]);
    let staging = dir.path().join("s");
    let (out, _) =
        ooxml::apply(&real, &OfficeEdit::Slides { order: vec![2, 0] }, &staging).unwrap();
    let kept = keep(out.unwrap(), &dir.path().join("kept.pptx"));
    let (out, _) = ooxml::apply(
        &kept,
        &OfficeEdit::SetNotes {
            slide: 1,
            text: "Remember to smile".into(),
        },
        &staging,
    )
    .unwrap();
    let noted = keep(out.unwrap(), &dir.path().join("noted.pptx"));
    let (out, _) = ooxml::apply(
        &noted,
        &OfficeEdit::Replace {
            find: "Thanks".into(),
            with: "Thank you all".into(),
            match_case: true,
        },
        &staging,
    )
    .unwrap();
    let done = keep(out.unwrap(), &dir.path().join("done.pptx"));
    assert_eq!(ooxml::slides(&done).unwrap()[1].notes, "Remember to smile");
    let pdf_out = convert(lo, &done, "pdf", &dir.path().join("lo2"));
    assert_eq!(pdf::page_count(&pdf_out).unwrap(), 2);
    let text = pdf::extract_text(&pdf_out).unwrap();
    let (c, a) = (text.find("Slide C").unwrap(), text.find("Slide A").unwrap());
    assert!(
        c < a && text.contains("Thank you all") && !text.contains("Slide B"),
        "{text}"
    );
}
