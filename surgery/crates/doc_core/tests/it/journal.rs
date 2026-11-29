use std::fs::OpenOptions;
use std::io::Write;

use doc_core::journal::Journal;
use serde_json::json;

#[test]
fn entries_survive_a_reopen_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    {
        let mut j = Journal::open(&path).unwrap();
        j.append(json!({"op": "delete", "page": 2})).unwrap();
        j.append(json!({"op": "rotate", "page": 0})).unwrap();
    }
    let j = Journal::open(&path).unwrap();
    let ops: Vec<_> = j.entries().iter().map(|e| e.op["op"].clone()).collect();
    assert_eq!(ops, [json!("delete"), json!("rotate")]);
}

#[test]
fn a_line_torn_by_a_crash_is_dropped_and_appends_continue() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    {
        let mut j = Journal::open(&path).unwrap();
        j.append(json!({"op": "a"})).unwrap();
    }
    // Simulate the app dying halfway through writing the next line.
    OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(br#"{"seq":1,"op":{"op":"#)
        .unwrap();

    let mut j = Journal::open(&path).unwrap();
    assert_eq!(j.entries().len(), 1);
    j.append(json!({"op": "b"})).unwrap();
    drop(j);

    let j = Journal::open(&path).unwrap();
    let seqs: Vec<_> = j.entries().iter().map(|e| e.seq).collect();
    assert_eq!(seqs, [0, 1]);
}
