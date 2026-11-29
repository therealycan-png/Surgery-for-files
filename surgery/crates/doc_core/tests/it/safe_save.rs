use std::fs;

use chrono::{FixedOffset, TimeZone};
use doc_core::safe_save::{edited_name, first_free_name, guard_not_original, write_verified};
use doc_core::Error;

#[test]
fn edited_name_keeps_the_original_name_and_extension() {
    let when = FixedOffset::east_opt(8 * 3600)
        .unwrap()
        .with_ymd_and_hms(2026, 11, 29, 14, 5, 0)
        .unwrap();
    let name = edited_name("Thesis final.v2.docx", &when);
    assert!(name.starts_with("Thesis final.v2 (edited "));
    assert!(name.ends_with(").docx"));
    assert!(
        !name.contains(':'),
        "colons are not allowed on some Android storage"
    );
}

#[test]
fn first_free_name_never_returns_a_taken_name() {
    let taken = ["a.pdf", "a 2.pdf"];
    let name = first_free_name("a.pdf", |n| taken.contains(&n));
    assert!(!taken.contains(&name.as_str()));
    assert!(name.ends_with(".pdf"));
}

#[test]
fn persist_never_replaces_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let existing = dir.path().join("out.pdf");
    fs::write(&existing, b"keep me").unwrap();
    let staged = write_verified(
        &dir.path().join("staging"),
        ".pdf",
        |p| Ok(fs::write(p, b"new result")?),
        |_| Ok(()),
    )
    .unwrap();
    let saved = staged.persist_new(dir.path(), "out.pdf", &[]).unwrap();
    assert_ne!(saved, existing);
    assert_eq!(fs::read(&existing).unwrap(), b"keep me");
    assert_eq!(fs::read(&saved).unwrap(), b"new result");
}

#[test]
fn a_failed_check_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let staging = dir.path().join("staging");
    let res = write_verified(
        &staging,
        ".pdf",
        |p| Ok(fs::write(p, b"broken")?),
        |_| Err(Error::Verify("bad".into())),
    );
    assert!(matches!(res, Err(Error::Verify(_))));
    assert_eq!(fs::read_dir(&staging).unwrap().count(), 0);
}

#[test]
fn an_empty_result_fails_the_check() {
    let dir = tempfile::tempdir().unwrap();
    let res = write_verified(&dir.path().join("s"), ".pdf", |_| Ok(()), |_| Ok(()));
    assert!(matches!(res, Err(Error::Verify(_))));
}

#[test]
fn the_guard_refuses_an_original_even_by_another_path() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("doc.pdf");
    fs::write(&original, b"x").unwrap();
    let sneaky = dir.path().join(".").join("doc.pdf");
    assert!(matches!(
        guard_not_original(&sneaky, &[&original]),
        Err(Error::WouldOverwriteOriginal(_))
    ));
}
