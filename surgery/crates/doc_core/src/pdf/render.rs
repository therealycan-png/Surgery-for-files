//! Page previews for the UI: PNG images and page sizes.

use std::path::Path;

use mupdf::pixmap::ImageFormat;
use mupdf::{Colorspace, Document, Matrix, TextPageFlags};
use serde::Serialize;

use crate::error::{Error, Result};

/// Largest preview edge in pixels. Bigger previews cost memory and time
/// without looking sharper on a tablet screen.
const MAX_EDGE_PX: u32 = 4096;

/// A page's size in points (1/72 inch), as the page is shown (rotation
/// applied). The UI maps touches to page coordinates with this.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

/// Sizes of every page, in order.
pub fn page_sizes(path: &Path) -> Result<Vec<PageSize>> {
    let doc = Document::open(path)?;
    (0..doc.page_count()?)
        .map(|i| {
            let b = doc.load_page(i)?.bounds()?;
            Ok(PageSize {
                width: b.x1 - b.x0,
                height: b.y1 - b.y0,
            })
        })
        .collect()
}

/// Renders page `index` (0-based) as a PNG about `width_px` pixels wide, with
/// annotations drawn, so the preview shows what the saved file will show.
pub fn page_png(path: &Path, index: usize, width_px: u32) -> Result<Vec<u8>> {
    if width_px == 0 {
        return Err(Error::Invalid("preview width must be above zero".into()));
    }
    let doc = Document::open(path)?;
    let count = doc.page_count()?;
    let i = i32::try_from(index)
        .ok()
        .filter(|i| *i < count)
        .ok_or_else(|| {
            Error::Invalid(format!(
                "page {} does not exist (the file has {count})",
                index + 1
            ))
        })?;
    let page = doc.load_page(i)?;
    let b = page.bounds()?;
    let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
    if w <= 0.0 || h <= 0.0 {
        return Err(Error::Invalid(format!("page {} has no size", index + 1)));
    }
    let mut scale = width_px.min(MAX_EDGE_PX) as f32 / w;
    if h * scale > MAX_EDGE_PX as f32 {
        scale = MAX_EDGE_PX as f32 / h;
    }
    let pixmap = page.to_pixmap(
        &Matrix::new_scale(scale, scale),
        &Colorspace::device_rgb(),
        false,
        true,
    )?;
    let mut png = Vec::new();
    pixmap.write_to(&mut png, ImageFormat::PNG)?;
    Ok(png)
}

/// The line of text at point (x, y) of page `index` (page points, top-left
/// origin), or the nearest line within 12 points. Used to turn a tap on a
/// Word or slide preview into "edit this text".
pub fn line_at(path: &Path, index: usize, x: f32, y: f32) -> Result<Option<String>> {
    let doc = Document::open(path)?;
    let i = i32::try_from(index).map_err(|_| Error::Invalid("bad page".into()))?;
    if i >= doc.page_count()? {
        return Err(Error::Invalid(format!("page {} does not exist", index + 1)));
    }
    let tp = doc.load_page(i)?.to_text_page(TextPageFlags::empty())?;
    let mut best: Option<(f32, String)> = None;
    for block in tp.blocks() {
        for line in block.lines() {
            let b = line.bounds();
            let dx = if x < b.x0 { b.x0 - x } else if x > b.x1 { x - b.x1 } else { 0.0 };
            let dy = if y < b.y0 { b.y0 - y } else if y > b.y1 { y - b.y1 } else { 0.0 };
            let d = dx.hypot(dy);
            if d > 12.0 {
                continue;
            }
            let text: String = line.chars().filter_map(|c| c.char()).collect();
            if text.trim().is_empty() {
                continue;
            }
            if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                best = Some((d, text.trim().to_owned()));
            }
        }
    }
    Ok(best.map(|(_, t)| t))
}
