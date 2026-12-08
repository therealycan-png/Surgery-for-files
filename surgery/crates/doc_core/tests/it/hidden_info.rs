//! Remove hidden info and Why is it big.

use doc_core::compress::size_report;
use doc_core::hidden;
use doc_core::ooxml::package::Package;
use mupdf::pdf::PdfDocument;

use crate::compress::{pdf_with_photo, photo};
use crate::fixtures::{file_hash, page_texts, pdf_with_pages};
use crate::office_fixtures::{docx, part, pptx};

fn labels(d: &[hidden::Detail]) -> Vec<&str> {
    d.iter().map(|d| d.label.as_str()).collect()
}

#[test]
fn a_pdf_loses_its_author_attachments_and_scripts_but_not_its_pages() {
    let dir = tempfile::tempdir().unwrap();
    let plain = pdf_with_pages(dir.path(), "a.pdf", &["First page", "Second page"]);
    let doc = PdfDocument::open(plain.to_str().unwrap()).unwrap();
    let mut info = doc.new_dict().unwrap();
    info.dict_put("Author", doc.new_string("Jane Example").unwrap()).unwrap();
    info.dict_put("Creator", doc.new_string("Word Processor 9").unwrap()).unwrap();
    info.dict_put("ModDate", doc.new_string("D:20240131120500+08'00'").unwrap()).unwrap();
    info.dict_put("Company", doc.new_string("Example School").unwrap()).unwrap();
    doc.trailer().unwrap().dict_put("Info", info).unwrap();
    let mut catalog = doc.catalog().unwrap();
    let meta = doc.new_object_from_str("<< /Type /Metadata /Subtype /XML >>").unwrap();
    catalog.dict_put("Metadata", meta).unwrap();
    let js = doc.new_object_from_str("<< /S /JavaScript /JS (app.alert\\(1\\)) >>").unwrap();
    catalog.dict_put("OpenAction", js).unwrap();
    let names = doc
        .new_object_from_str("<< /EmbeddedFiles << /Names [(a.txt) << /Type /Filespec >> (b.txt) << /Type /Filespec >>] >> >>")
        .unwrap();
    catalog.dict_put("Names", names).unwrap();
    let src = dir.path().join("details.pdf");
    doc.save(src.to_str().unwrap()).unwrap();
    let before = file_hash(&src);

    let found = hidden::find(&src).unwrap();
    assert_eq!(labels(&found), ["Author", "Made with", "Last changed", "Company", "Details for other apps (XMP)", "Attached files", "Scripts"]);
    assert_eq!(found[0].value, "Jane Example");
    assert_eq!(found[2].value, "2024-01-31 12:05");
    assert_eq!(found[5].value, "2 files");

    let (out, n) = hidden::remove(&src, dir.path()).unwrap().unwrap();
    assert_eq!(n, 7);
    assert!(hidden::find(out.path()).unwrap().is_empty());
    assert_eq!(page_texts(out.path()), ["First page", "Second page"]);
    assert_eq!(file_hash(&src), before);
    // Nothing to take out the second time.
    assert!(hidden::remove(out.path(), dir.path()).unwrap().is_none());
}

#[test]
fn word_and_powerpoint_lose_the_people_and_keep_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let src = docx(dir.path());
    let mut pkg = Package::open(&src).unwrap();
    pkg.write("docProps/core.xml", br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>Plan</dc:title><dc:creator>Jane &amp; Co</dc:creator><cp:lastModifiedBy>Sam Example</cp:lastModifiedBy><cp:revision>14</cp:revision><dcterms:created xsi:type="dcterms:W3CDTF">2024-02-01T08:30:00Z</dcterms:created><dc:description/></cp:coreProperties>"#.to_vec());
    pkg.write("docProps/app.xml", br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Template>Normal.dotm</Template><TotalTime>42</TotalTime><Pages>1</Pages><Application>Microsoft Office Word</Application><Company>Example School</Company></Properties>"#.to_vec());
    pkg.write("docProps/custom.xml", br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><property fmtid="{D5CDD505-2E9C-101B-9397-08002B2CF9AE}" pid="2" name="Client"><vt:lpwstr>Acme</vt:lpwstr></property></Properties>"#.to_vec());
    let with = dir.path().join("with.docx");
    pkg.save(&with).unwrap();

    let found = hidden::find(&with).unwrap();
    assert_eq!(
        labels(&found),
        ["Title", "Author", "Last saved by", "Times saved", "Created", "Template", "Editing time (minutes)", "Company", "Custom: Client"]
    );
    assert_eq!(found[1].value, "Jane & Co");
    assert_eq!(found[4].value, "2024-02-01 08:30");
    assert_eq!(found[8].value, "Acme");

    let (out, n) = hidden::remove(&with, dir.path()).unwrap().unwrap();
    assert_eq!(n, 9);
    assert!(hidden::find(out.path()).unwrap().is_empty());
    let app = String::from_utf8(part(out.path(), "docProps/app.xml").unwrap()).unwrap();
    assert!(app.contains("<Pages>1</Pages>") && app.contains("Microsoft Office Word") && !app.contains("School"), "{app}");
    // Everything else is byte for byte the same.
    assert_eq!(part(out.path(), "word/document.xml"), part(&with, "word/document.xml"));

    // A deck with no details has nothing to take out.
    let deck = pptx(dir.path());
    assert!(hidden::remove(&deck, dir.path()).unwrap().is_none());
}

#[test]
fn the_size_report_names_the_biggest_picture_and_its_page() {
    let dir = tempfile::tempdir().unwrap();
    let src = pdf_with_photo(dir.path());
    let r = size_report(&src).unwrap();
    assert!(r.contents.pictures * 2 > r.contents.total, "{r:?}");
    assert_eq!(r.largest.len(), 1, "{r:?}");
    assert_eq!(r.largest[0].kind, "picture");
    assert_eq!(r.largest[0].label, "2400 × 1600 picture");
    assert_eq!(r.largest[0].pages, [1]);

    // In a deck, a picture is tied to the slides that show it.
    let deck = pptx(dir.path());
    let mut pkg = Package::open(&deck).unwrap();
    let media: Vec<String> = pkg.part_names().into_iter().filter(|n| n.contains("/media/")).collect();
    pkg.write(&media[0], photo(1600, 1200));
    let big = dir.path().join("big.pptx");
    pkg.save(&big).unwrap();
    let r = size_report(&big).unwrap();
    assert_eq!(r.largest.len(), 1, "{r:?}");
    assert_eq!(r.largest[0].pages, [2]);
}
