//! Page previews for the UI: PNG images and page sizes.

use std::path::Path;

use mupdf::pixmap::ImageFormat;
use mupdf::{Colorspace, Document, Matrix};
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
