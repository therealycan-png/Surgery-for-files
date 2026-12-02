use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Writes a small, valid PDF whose page `i` shows the text `labels[i]`.
/// Built by hand so tests do not depend on the code they test.
pub fn pdf_with_pages(dir: &Path, name: &str, labels: &[&str]) -> PathBuf {
    pdf_with_text(dir, name, labels, 24)
}

/// Like [`pdf_with_pages`], with a chosen font size.
pub fn pdf_with_text(dir: &Path, name: &str, labels: &[&str], size: u32) -> PathBuf {
    let n = labels.len();
    // Objects: 1 catalog, 2 pages, 3 font, then (page, content) per page.
    let mut objects: Vec<String> = Vec::new();
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".into());
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + i * 2)).collect();
    objects.push(format!(
        "<< /Type /Pages /Kids [{}] /Count {n} >>",
        kids.join(" ")
    ));
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    for (i, label) in labels.iter().enumerate() {
        let content_id = 5 + i * 2;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {content_id} 0 R >>"
        ));
        let stream = format!("BT /F1 {size} Tf 72 700 Td ({label}) Tj ET");
        objects.push(format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ));
    }

    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref_at = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for off in offsets {
        out.extend(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    let path = dir.join(name);
    fs::write(&path, out).unwrap();
    path
}

/// Text of each page, trimmed.
pub fn page_texts(path: &Path) -> Vec<String> {
    let doc = mupdf::Document::open(path).unwrap();
    (0..doc.page_count().unwrap())
        .map(|i| {
            doc.load_page(i)
                .unwrap()
                .text(mupdf::TextExtractOptions::default())
                .unwrap()
                .trim()
                .to_owned()
        })
        .collect()
}

pub fn file_hash(path: &Path) -> [u8; 32] {
    Sha256::digest(fs::read(path).unwrap()).into()
}

/// A one-page PDF that is only a picture of text (like a scan): no text layer.
pub fn scanned_pdf(dir: &Path, name: &str, words: &str) -> PathBuf {
    use mupdf::pdf::{InsertImageOptions, PageImageSource, PdfDocument};
    let source = pdf_with_text(dir, "scan-source.pdf", &[words], 36);
    let doc = mupdf::Document::open(source.as_path()).unwrap();
    let page = doc.load_page(0).unwrap();
    let scale = 300.0 / 72.0;
    let pix = page
        .to_pixmap(
            &mupdf::Matrix::new_scale(scale, scale),
            &mupdf::Colorspace::device_rgb(),
            false,
            false,
        )
        .unwrap();
    let mut out = PdfDocument::new();
    let mut p = out.new_page((612.0f32, 792.0f32)).unwrap();
    let rect = mupdf::Rect {
        x0: 0.0,
        y0: 0.0,
        x1: 612.0,
        y1: 792.0,
    };
    p.insert_image(
        &mut out,
        rect,
        PageImageSource::Pixmap(&pix),
        InsertImageOptions::default(),
    )
    .unwrap();
    let path = dir.join(name);
    out.save(path.to_str().unwrap()).unwrap();
    path
}

/// Average brightness (0 dark .. 255 light) of a region of a rendered page,
/// given as fractions of the page.
pub fn brightness(path: &Path, page: usize, region: [f32; 4]) -> f32 {
    let png = doc_core::pdf::render::page_png(path, page, 300).unwrap();
    let img = decode_png_gray(&png);
    let (w, h) = (img.0 as f32, img.1 as f32);
    let (x0, y0, x1, y1) = (
        (region[0] * w) as usize,
        (region[1] * h) as usize,
        (region[2] * w) as usize,
        (region[3] * h) as usize,
    );
    let mut sum = 0u64;
    let mut n = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            sum += img.2[y * img.0 + x] as u64;
            n += 1;
        }
    }
    sum as f32 / n.max(1) as f32
}

/// Decodes a PNG to (width, height, gray pixels) using MuPDF itself.
fn decode_png_gray(png: &[u8]) -> (usize, usize, Vec<u8>) {
    let img = mupdf::Image::from_bytes(png).unwrap();
    let pix = img.to_pixmap().unwrap();
    let (w, h, n) = (
        pix.width() as usize,
        pix.height() as usize,
        pix.n() as usize,
    );
    let stride = pix.stride() as usize;
    let s = pix.samples();
    let mut gray = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let i = y * stride + x * n;
            let v = if n >= 3 {
                (s[i] as u32 + s[i + 1] as u32 + s[i + 2] as u32) / 3
            } else {
                s[i] as u32
            };
            gray.push(v as u8);
        }
    }
    (w, h, gray)
}

/// A one-page PDF with four lines in different standard fonts and colours,
/// on a light yellow band behind the second and third lines:
/// "Quarterly Report" (Helvetica 24), "Prepared by the finance team" (Times
/// 12, red, on the band), "Total: 1,234 units" (Helvetica-Bold 12) and
/// "ID 0042" (Courier 10) to its right on the same baseline.
pub fn pdf_rich(dir: &Path, name: &str) -> PathBuf {
    let content = "1 1 0.8 rg 60 660 300 46 re f\n\
        BT /F1 24 Tf 0 0 0 rg 72 720 Td (Quarterly Report) Tj ET\n\
        BT /F2 12 Tf 0.8 0 0 rg 72 690 Td (Prepared by the finance team) Tj ET\n\
        BT /F3 12 Tf 0 0 0 rg 72 668 Td (Total: 1,234 units) Tj ET\n\
        BT /F4 10 Tf 0 0 0 rg 400 668 Td (ID 0042) Tj ET\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font \
         << /F1 5 0 R /F2 6 0 R /F3 7 0 R /F4 8 0 R >> >> /Contents 4 0 R >>"
            .to_owned(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".to_owned(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref_at = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for off in offsets {
        out.extend(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    let path = dir.join(name);
    fs::write(&path, out).unwrap();
    path
}
