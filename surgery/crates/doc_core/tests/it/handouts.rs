//! Handouts: several slides per sheet, with note lines (1.5.1).

use doc_core::pdf::handout::{self, Handout, Paper};
use doc_core::pdf::render::page_sizes;

use crate::fixtures::{brightness, page_texts, pdf_with_pages};

fn opts(per_sheet: u8, lines: bool) -> Handout {
    Handout { per_sheet, lines, paper: Paper::A4, frame: true }
}

#[test]
fn four_wide_slides_go_landscape_two_tall_ones_stay_portrait() {
    let wide = 16.0 / 9.0;
    let four = handout::layout(&opts(4, false), wide).unwrap();
    assert!(four.sheet.0 > four.sheet.1, "2 x 2 wide slides are bigger on a landscape sheet");
    assert_eq!(four.slots.len(), 4);
    let two = handout::layout(&opts(2, false), wide).unwrap();
    assert!(two.sheet.0 < two.sheet.1);
    for l in [&four, &two] {
        for r in &l.slots {
            assert!(((r.x1 - r.x0) / (r.y1 - r.y0) - wide).abs() < 0.01, "slides keep their shape");
            assert!(r.x0 >= 35.0 && r.y0 >= 35.0 && r.x1 <= l.sheet.0 - 35.0 && r.y1 <= l.sheet.1 - 35.0);
        }
    }
    let three = handout::layout(&opts(3, true), wide).unwrap();
    assert_eq!((three.slots.len(), three.notes.len()), (3, 3));
    for (s, n) in three.slots.iter().zip(&three.notes) {
        assert!(n.x0 > s.x1, "lines beside each slide");
    }
    assert!(handout::layout(&opts(6, true), wide).is_err(), "no lines with 6 per sheet");
    assert!(handout::layout(&opts(5, false), wide).is_err());
}

#[test]
fn sheets_hold_their_slides_text_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let labels = ["Alpha one", "Bravo two", "Charlie three", "Delta four", "Echo five", "Foxtrot six", "Golf seven"];
    let src = pdf_with_pages(dir.path(), "deck.pdf", &labels);
    let out = handout::make(&src, &opts(4, false), dir.path()).unwrap();
    let texts = page_texts(out.path());
    assert_eq!(texts.len(), 2);
    for (i, l) in labels.iter().enumerate() {
        assert!(texts[i / 4].contains(l), "sheet {} has {l}: {:?}", i / 4 + 1, texts[i / 4]);
    }
    // Letter pages are taller than wide, so 4 per sheet stays portrait.
    let s = &page_sizes(out.path()).unwrap()[0];
    assert!((s.width - 595.28).abs() < 1.0 && (s.height - 841.89).abs() < 1.0, "{s:?}");

    let lined = handout::make(&src, &opts(3, true), dir.path()).unwrap();
    assert_eq!(page_texts(lined.path()).len(), 3);
    // The note area (right side of the first row) has ruled lines: not blank.
    let lines = brightness(lined.path(), 0, [0.62, 0.06, 0.94, 0.30]);
    let margin = brightness(lined.path(), 0, [0.0, 0.0, 0.05, 0.04]);
    assert!(lines < margin, "lines darken the note area ({lines} vs {margin})");
    if let Ok(dir) = std::env::var("HANDOUT_OUT") {
        let rich = crate::fixtures::pdf_rich(std::path::Path::new(&dir), "rich.pdf");
        for (name, o) in [("h4", opts(4, false)), ("h3", opts(3, true)), ("h1", opts(1, true)), ("h6", opts(6, false))] {
            let made = handout::make(&rich, &o, std::path::Path::new(&dir)).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), doc_core::pdf::render::page_png(made.path(), 0, 900).unwrap()).unwrap();
        }
        for (name, o) in [("d4", opts(4, false)), ("d3", opts(3, true))] {
            let made = handout::make(&src, &o, std::path::Path::new(&dir)).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), doc_core::pdf::render::page_png(made.path(), 0, 900).unwrap()).unwrap();
        }
    }
}
