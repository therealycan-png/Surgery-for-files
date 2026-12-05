//! Handwriting made drawable for LibreOffice (pages, previews, slide pictures).

use std::fs;
use std::io::Read;

use doc_core::ooxml::ink;
use doc_core::ooxml::package::Package;

use crate::office_fixtures::pptx;

/// Handwriting as PowerPoint writes it: the strokes (contentPart) in a
/// Choice, and, when `picture` is set, a Fallback picture of them.
fn ink(n: u32, picture: bool) -> String {
    let fallback = if picture {
        format!(
            r#"<mc:Fallback><p:pic><p:nvPicPr><p:cNvPr id="{id}" name="Ink {n}"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rIdInkPic{n}"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x="1828800" y="2743200"/><a:ext cx="3600000" cy="1800000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic></mc:Fallback>"#,
            id = 40 + n
        )
    } else {
        String::new()
    };
    format!(
        r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main" Requires="p14"><p:contentPart p14:bwMode="auto" r:id="rIdInk{n}"><p14:nvContentPartPr><p14:cNvPr id="{id}" name="Ink {n}"/><p14:cNvContentPartPr/><p14:nvPr/></p14:nvContentPartPr><p14:xfrm><a:off x="1828800" y="2743200"/><a:ext cx="3600000" cy="1800000"/></p14:xfrm></p:contentPart></mc:Choice>{fallback}</mc:AlternateContent>"#,
        id = 40 + n
    )
}

const INKML: &str = r##"<?xml version="1.0" encoding="UTF-8"?><inkml:ink xmlns:inkml="http://www.w3.org/2003/InkML"><inkml:trace>0 5000, 2500 0, 5000 5000</inkml:trace></inkml:ink>"##;

pub fn slide_with_ink(dir: &std::path::Path) -> std::path::PathBuf {
    let base = pptx(dir);
    let mut pkg = Package::open(&base).unwrap();
    let mut xml = String::from_utf8(pkg.read("ppt/slides/slide1.xml").unwrap()).unwrap();
    let at = xml.find("</p:spTree>").unwrap();
    xml.insert_str(at, &(ink(1, true) + &ink(2, false)));
    pkg.write("ppt/slides/slide1.xml", xml.into_bytes());
    let rels_name = "ppt/slides/_rels/slide1.xml.rels";
    let rels = if pkg.exists(rels_name) {
        String::from_utf8(pkg.read(rels_name).unwrap()).unwrap()
    } else {
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_owned()
    };
    let rels = rels.replace(
        "</Relationships>",
        r#"<Relationship Id="rIdInk1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml" Target="../ink/ink1.xml"/><Relationship Id="rIdInk2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml" Target="../ink/ink2.xml"/><Relationship Id="rIdInkPic1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/ink1.png"/></Relationships>"#,
    );
    pkg.write("ppt/slides/_rels/slide1.xml.rels", rels.into_bytes());
    pkg.write("ppt/ink/ink1.xml", INKML.as_bytes().to_vec());
    pkg.write("ppt/ink/ink2.xml", INKML.as_bytes().to_vec());
    // A red zigzag on a see-through background, like PowerPoint's own.
    let mut pix = mupdf::Pixmap::new_with_w_h(&mupdf::Colorspace::device_rgb(), 400, 200, true).unwrap();
    pix.clear().unwrap();
    {
        let s = pix.stride() as usize;
        let d = pix.samples_mut();
        for x in 0..400usize {
            let y = if (x / 100) % 2 == 0 { 190 - x % 100 * 180 / 100 } else { 10 + x % 100 * 180 / 100 };
            for dy in 0..10 {
                let o = (y + dy).min(199) * s + x * 4;
                d[o..o + 4].copy_from_slice(&[255, 0, 0, 255]);
            }
        }
    }
    let mut png = Vec::new();
    pix.write_to(&mut png, mupdf::ImageFormat::PNG).unwrap();
    pkg.write("ppt/media/ink1.png", png);
    let out = dir.join("Annotated.pptx");
    pkg.save(&out).unwrap();
    out
}

fn part(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut v = Vec::new();
    z.by_name(name).unwrap().read_to_end(&mut v).unwrap();
    v
}

fn well_formed(xml: &[u8]) {
    let mut r = quick_xml::Reader::from_reader(xml);
    r.config_mut().check_end_names = true;
    let mut buf = Vec::new();
    loop {
        match r.read_event_into(&mut buf).expect("well-formed XML") {
            quick_xml::events::Event::Eof => break,
            _ => buf.clear(),
        }
    }
}

#[test]
fn handwriting_is_drawn_as_its_own_picture_and_the_rest_is_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let src = slide_with_ink(dir.path());
    let before = fs::read(&src).unwrap();
    let made = ink::drawable(&before).unwrap();
    assert_eq!((made.drawn, made.not_drawn), (1, 1));
    let after = made.bytes.expect("changed");

    let slide = part(&after, "ppt/slides/slide1.xml");
    well_formed(&slide);
    let s = String::from_utf8(slide.clone()).unwrap();
    assert!(s.contains(r#"<p:pic><p:nvPicPr><p:cNvPr id="41" name="Ink 1"/>"#), "{s}");
    assert!(!s.contains(r#"r:id="rIdInk1""#), "the strokes of ink 1 are replaced by their picture");
    assert!(s.contains(r#"r:id="rIdInk2""#), "ink 2 has no picture, so it stays as it was");
    assert_eq!(s.matches("AlternateContent").count(), 2, "only ink 2's AlternateContent is left");

    // Every other part is the same, byte for byte.
    let mut a = zip::ZipArchive::new(std::io::Cursor::new(&before[..])).unwrap();
    let names: Vec<String> = a.file_names().map(str::to_owned).collect();
    for n in names.iter().filter(|n| *n != "ppt/slides/slide1.xml") {
        let mut v = Vec::new();
        a.by_name(n).unwrap().read_to_end(&mut v).unwrap();
        assert_eq!(v, part(&after, n), "{n}");
    }
    // The copy still opens as a presentation, with the same slides.
    let copy = dir.path().join("copy.pptx");
    fs::write(&copy, &after).unwrap();
    assert_eq!(doc_core::ooxml::slides(&copy).unwrap().len(), 3);
    assert_eq!(fs::read(&src).unwrap(), before, "the original is not touched");
    if let Ok(out) = std::env::var("INK_OUT") {
        fs::copy(&src, format!("{out}/before.pptx")).unwrap();
        fs::copy(&copy, format!("{out}/after.pptx")).unwrap();
    }
}

#[test]
fn a_file_without_handwriting_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let made = ink::drawable(&fs::read(pptx(dir.path())).unwrap()).unwrap();
    assert!(made.bytes.is_none());
    assert_eq!((made.drawn, made.not_drawn), (0, 0));
}

#[test]
fn names_declared_around_the_picture_go_with_it() {
    // The picture uses a14:, declared only on the AlternateContent.
    let xml = br#"<p:spTree xmlns:p="p" xmlns:a="a" xmlns:r="r"><mc:AlternateContent xmlns:mc="mc" xmlns:a14="a14"><mc:Choice Requires="p14"><p:contentPart r:id="x"/></mc:Choice><mc:Fallback><p:pic><a14:hiddenFill/></p:pic><p:pic xmlns:a14="other"/></mc:Fallback></mc:AlternateContent></p:spTree>"#;
    let (out, drawn, not_drawn) = ink::flatten(xml).unwrap();
    assert_eq!((drawn, not_drawn), (1, 0));
    let s = String::from_utf8(out).unwrap();
    assert_eq!(
        s,
        r#"<p:spTree xmlns:p="p" xmlns:a="a" xmlns:r="r"><p:pic xmlns:a14="a14"><a14:hiddenFill/></p:pic><p:pic xmlns:a14="other"/></p:spTree>"#
    );
}

#[test]
fn equations_and_other_alternate_content_are_not_changed() {
    let xml = br#"<p:spTree xmlns:p="p"><mc:AlternateContent xmlns:mc="mc"><mc:Choice Requires="v"><p:graphicFrame/></mc:Choice><mc:Fallback><p:graphicFrame><p:pic/></p:graphicFrame></mc:Fallback></mc:AlternateContent></p:spTree>"#;
    let (out, drawn, not_drawn) = ink::flatten(xml).unwrap();
    assert_eq!((drawn, not_drawn, out.as_slice()), (0, 0, &xml[..]));
}
