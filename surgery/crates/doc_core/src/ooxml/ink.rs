//! Handwriting (ink) in Word and PowerPoint files, made drawable.
//!
//! PowerPoint and Word store a pen stroke as
//! `<mc:AlternateContent><mc:Choice Requires="p14">` around a
//! `contentPart` (the strokes as InkML), with an `<mc:Fallback>` holding a
//! plain picture of the same strokes. LibreOffice takes the Choice, cannot
//! draw a contentPart, and drops the strokes: tested with LibreOffice 24.2,
//! where both a slide with ink and one with ink plus its fallback came out
//! with no strokes at all. Putting the Fallback picture in the Choice's place
//! makes it draw.
//!
//! This is only for drawing (pages, previews, slide pictures): it works on a
//! copy and never changes the user's file.

use std::io::{Cursor, Read, Write};

use quick_xml::events::Event;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{Error, Result};

/// A copy of the file with handwriting as pictures.
#[derive(Debug, Default)]
pub struct Drawable {
    /// The new file, or `None` when nothing needed changing.
    pub bytes: Option<Vec<u8>>,
    /// Pieces of handwriting now drawn as their picture.
    pub drawn: usize,
    /// Pieces of handwriting with no picture of them in the file: these
    /// still will not show.
    pub not_drawn: usize,
}

/// Puts each piece of handwriting's own picture in its place, in every XML
/// part that has handwriting. Everything else is copied as it is.
pub fn drawable(zip_bytes: &[u8]) -> Result<Drawable> {
    let zerr = |e: zip::result::ZipError| Error::Invalid(format!("could not read the file: {e}"));
    let mut zip = ZipArchive::new(Cursor::new(zip_bytes)).map_err(zerr)?;
    let mut changed = Vec::new();
    let mut result = Drawable::default();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(zerr)?;
        let name = entry.name().to_owned();
        if !name.ends_with(".xml") || name.contains("_rels/") || !(name.starts_with("ppt/") || name.starts_with("word/")) {
            continue;
        }
        let mut xml = Vec::new();
        entry.read_to_end(&mut xml)?;
        if !contains(&xml, b"contentPart") {
            continue;
        }
        let (out, drawn, not_drawn) = flatten(&xml)?;
        result.drawn += drawn;
        result.not_drawn += not_drawn;
        if drawn > 0 {
            changed.push((i, out));
        }
    }
    if changed.is_empty() {
        return Ok(result);
    }
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let werr = |e: zip::result::ZipError| Error::Invalid(format!("could not write the file: {e}"));
    for i in 0..zip.len() {
        if let Some((_, xml)) = changed.iter().find(|(j, _)| *j == i) {
            let name = zip.by_index_raw(i).map_err(zerr)?.name().to_owned();
            w.start_file(name, opts).map_err(werr)?;
            w.write_all(xml)?;
        } else {
            w.raw_copy_file(zip.by_index_raw(i).map_err(zerr)?).map_err(werr)?;
        }
    }
    result.bytes = Some(w.finish().map_err(werr)?.into_inner());
    Ok(result)
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// One XML part: (new XML, handwriting drawn, handwriting with no picture).
pub fn flatten(xml: &[u8]) -> Result<(Vec<u8>, usize, usize)> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut out = Vec::with_capacity(xml.len());
    let mut copied = 0usize; // xml[..copied] is already in `out`
    let (mut drawn, mut not_drawn) = (0, 0);
    // Inside an AlternateContent at the top: its state.
    let mut alt: Option<Alt> = None;
    let mut depth = 0usize; // element depth inside the AlternateContent
    loop {
        let before = reader.buffer_position() as usize;
        let ev = reader.read_event_into(&mut buf).map_err(super::package::xml_err)?;
        let after = reader.buffer_position() as usize;
        match ev {
            Event::Start(e) => {
                let local = e.local_name().into_inner().to_owned();
                match alt.as_mut() {
                    None if local == "AlternateContent" => {
                        alt = Some(Alt { start: before, ns: ns_decls(&e), ..Alt::default() });
                        depth = 1;
                    }
                    None => {
                        if local == "contentPart" {
                            not_drawn += 1;
                        }
                    }
                    Some(a) => {
                        depth += 1;
                        a.see(&local, depth, true, after, &e);
                    }
                }
            }
            Event::Empty(e) => {
                let local = e.local_name().into_inner().to_owned();
                match alt.as_mut() {
                    None => {
                        if local == "contentPart" {
                            not_drawn += 1;
                        }
                    }
                    Some(a) => a.see(&local, depth + 1, false, after, &e),
                }
            }
            Event::End(e) => {
                if let Some(a) = alt.as_mut() {
                    if depth == 2 && e.local_name().into_inner() == "Choice" {
                        a.in_choice = false;
                    }
                    if depth == 2 && e.local_name().into_inner() == "Fallback" {
                        a.fallback_end = Some(before);
                    }
                    depth -= 1;
                    if depth == 0 {
                        let a = alt.take().expect("inside an AlternateContent");
                        if a.ink {
                            match (a.fallback_start, a.fallback_end) {
                                (Some(s), Some(f)) if xml[s..f].iter().any(|b| !b.is_ascii_whitespace()) => {
                                    out.extend_from_slice(&xml[copied..a.start]);
                                    out.extend_from_slice(&with_ns(&xml[s..f], &a.ns)?);
                                    copied = after;
                                    drawn += 1;
                                }
                                _ => not_drawn += 1,
                            }
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    out.extend_from_slice(&xml[copied..]);
    Ok((out, drawn, not_drawn))
}

#[derive(Default)]
struct Alt {
    start: usize,
    /// Namespace declarations on the AlternateContent and its Fallback,
    /// which the Fallback's content may rely on.
    ns: Vec<(String, String)>,
    in_choice: bool,
    /// The Choice holds handwriting.
    ink: bool,
    fallback_start: Option<usize>,
    fallback_end: Option<usize>,
}

impl Alt {
    fn see(&mut self, local: &str, depth: usize, start: bool, after: usize, e: &quick_xml::events::BytesStart<'_>) {
        if depth == 2 && local == "Choice" {
            self.in_choice = start;
        } else if depth == 2 && local == "Fallback" {
            if start {
                self.fallback_start = Some(after);
                // The Fallback's own declarations win over the outer ones.
                for (k, v) in ns_decls(e) {
                    self.ns.retain(|(o, _)| *o != k);
                    self.ns.push((k, v));
                }
            }
        } else if self.in_choice && local == "contentPart" {
            self.ink = true;
        }
    }
}

fn ns_decls(e: &quick_xml::events::BytesStart<'_>) -> Vec<(String, String)> {
    e.attributes()
        .flatten()
        .filter_map(|a| {
            let k = a.key.into_inner().to_owned();
            (k.starts_with("xmlns:") && k != "xmlns:mc").then(|| (k, a.value.to_string()))
        })
        .collect()
}

/// The Fallback's content, with the namespaces declared around it copied
/// onto each of its top-level elements (where not declared already), so it
/// stays well formed in its new place.
fn with_ns(inner: &[u8], ns: &[(String, String)]) -> Result<Vec<u8>> {
    if ns.is_empty() {
        return Ok(inner.to_vec());
    }
    let mut reader = quick_xml::Reader::from_reader(inner);
    let mut buf = Vec::new();
    let mut out = Vec::with_capacity(inner.len() + 200);
    let mut copied = 0usize;
    let mut depth = 0usize;
    loop {
        let before = reader.buffer_position() as usize;
        let ev = reader.read_event_into(&mut buf).map_err(super::package::xml_err)?;
        match ev {
            Event::Start(ref e) | Event::Empty(ref e) => {
                if depth == 0 {
                    let have: Vec<String> = e.attributes().flatten().map(|a| a.key.into_inner().to_owned()).collect();
                    let at = before + 1 + e.name().into_inner().len();
                    out.extend_from_slice(&inner[copied..at]);
                    for (k, v) in ns.iter().filter(|(k, _)| !have.contains(k)) {
                        out.extend_from_slice(format!(" {k}=\"{}\"", super::package::esc(v)).as_bytes());
                    }
                    copied = at;
                }
                if matches!(ev, Event::Start(_)) {
                    depth += 1;
                }
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    out.extend_from_slice(&inner[copied..]);
    Ok(out)
}
