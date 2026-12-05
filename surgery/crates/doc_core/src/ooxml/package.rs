//! An Office file (DOCX, PPTX) as a zip package.
//!
//! Untouched entries are copied byte for byte (no recompression), so
//! everything this app does not understand survives exactly as it was.
//! Only parts we change are rewritten.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::Path;

use quick_xml::events::{BytesStart, Event};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{Error, Result};

pub struct Package {
    archive: ZipArchive<BufReader<File>>,
    names: Vec<String>,
    changed: BTreeMap<String, Vec<u8>>,
    removed: BTreeSet<String>,
}

/// One relationship from a `.rels` part.
#[derive(Clone, Debug, PartialEq)]
pub struct Rel {
    pub id: String,
    pub typ: String,
    pub target: String,
    pub external: bool,
}

impl Package {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let archive = ZipArchive::new(BufReader::new(file))
            .map_err(|_| Error::Invalid("this is not a Word or PowerPoint file".into()))?;
        let names = (0..archive.len())
            .filter_map(|i| archive.name_for_index(i).map(str::to_owned))
            .collect();
        Ok(Self {
            archive,
            names,
            changed: BTreeMap::new(),
            removed: BTreeSet::new(),
        })
    }

    pub fn exists(&self, name: &str) -> bool {
        !self.removed.contains(name)
            && (self.changed.contains_key(name) || self.names.iter().any(|n| n == name))
    }

    /// All part names currently in the package.
    pub fn part_names(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .names
            .iter()
            .filter(|n| !self.removed.contains(*n))
            .cloned()
            .collect();
        for n in self.changed.keys() {
            if !out.contains(n) {
                out.push(n.clone());
            }
        }
        out
    }

    pub fn read(&mut self, name: &str) -> Result<Vec<u8>> {
        if self.removed.contains(name) {
            return Err(Error::Invalid(format!("part {name} was removed")));
        }
        if let Some(b) = self.changed.get(name) {
            return Ok(b.clone());
        }
        let mut f = self
            .archive
            .by_name(name)
            .map_err(|_| Error::Invalid(format!("the file is missing its part {name}")))?;
        let mut out = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut out)?;
        Ok(out)
    }

    pub fn write(&mut self, name: &str, bytes: Vec<u8>) {
        self.removed.remove(name);
        self.changed.insert(name.to_owned(), bytes);
    }

    pub fn remove(&mut self, name: &str) {
        self.changed.remove(name);
        self.removed.insert(name.to_owned());
    }

    /// Names of parts this session changed, added or removed.
    pub fn touched(&self) -> BTreeSet<String> {
        self.changed
            .keys()
            .chain(self.removed.iter())
            .cloned()
            .collect()
    }

    /// Writes the package: untouched entries raw-copied, changed ones deflated.
    pub fn save(&mut self, out: &Path) -> Result<()> {
        let file = File::create(out)?;
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let zerr =
            |e: zip::result::ZipError| Error::Invalid(format!("could not write the file: {e}"));
        // [Content_Types].xml must stay first for some readers.
        let mut order: Vec<String> = self.names.clone();
        for n in self.changed.keys() {
            if !order.contains(n) {
                order.push(n.clone());
            }
        }
        for (i, name) in order.iter().enumerate() {
            if self.removed.contains(name) {
                continue;
            }
            if let Some(bytes) = self.changed.get(name) {
                zip.start_file(name, opts).map_err(zerr)?;
                zip.write_all(bytes)?;
            } else if i < self.names.len() {
                let entry = self.archive.by_index_raw(i).map_err(zerr)?;
                zip.raw_copy_file(entry).map_err(zerr)?;
            }
        }
        zip.finish().map_err(zerr)?.sync_all()?;
        Ok(())
    }

    // ---- Open Packaging Conventions helpers ----

    /// Relationships of `part` (empty when it has none).
    pub fn rels(&mut self, part: &str) -> Result<Vec<Rel>> {
        let path = rels_path(part);
        if !self.exists(&path) {
            return Ok(Vec::new());
        }
        parse_rels(&self.read(&path)?)
    }

    /// The part a relationship of `source` points to.
    pub fn target_of(source: &str, rel: &Rel) -> String {
        resolve(source, &rel.target)
    }

    /// The main document part (word/document.xml, ppt/presentation.xml, ...).
    pub fn main_part(&mut self) -> Result<String> {
        self.rels("")?
            .into_iter()
            .find(|r| r.typ.ends_with("/officeDocument"))
            .map(|r| resolve("", &r.target))
            .ok_or_else(|| Error::Invalid("this is not a Word or PowerPoint file".into()))
    }

    /// Rewrites the target of relationship `id` in `part`'s rels.
    pub fn set_rel_target(&mut self, part: &str, id: &str, target: &str) -> Result<()> {
        let path = rels_path(part);
        let bytes = self.read(&path)?;
        let out = map_elements(&bytes, |e| {
            if e.local_name().as_ref() == "Relationship" && attr(e, "Id").as_deref() == Some(id) {
                let mut n = BytesStart::new("Relationship");
                for a in e.attributes().flatten() {
                    if a.key.as_ref() == "Target" {
                        n.push_attribute(("Target", target));
                    } else {
                        n.push_attribute(a);
                    }
                }
                Some(n)
            } else {
                None
            }
        })?;
        self.write(&path, out);
        Ok(())
    }

    /// Adds a relationship and returns its new id.
    pub fn add_rel(&mut self, part: &str, typ: &str, target: &str) -> Result<String> {
        let path = rels_path(part);
        let existing = self.rels(part)?;
        let mut n = existing.len() + 1;
        let id = loop {
            let id = format!("rIdS{n}");
            if !existing.iter().any(|r| r.id == id) {
                break id;
            }
            n += 1;
        };
        let line = format!(
            "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"/>",
            esc(&id),
            esc(typ),
            esc(target)
        );
        let bytes = if self.exists(&path) {
            let s = String::from_utf8(self.read(&path)?)
                .map_err(|_| Error::Invalid("bad rels part".into()))?;
            let at = s
                .rfind("</Relationships>")
                .ok_or_else(|| Error::Invalid("bad rels part".into()))?;
            format!("{}{}{}", &s[..at], line, &s[at..]).into_bytes()
        } else {
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{line}</Relationships>"
            )
            .into_bytes()
        };
        self.write(&path, bytes);
        Ok(id)
    }

    /// Makes sure `[Content_Types].xml` knows the file extension `ext`.
    pub fn ensure_default_type(&mut self, ext: &str, mime: &str) -> Result<()> {
        let ct = "[Content_Types].xml";
        let s = String::from_utf8(self.read(ct)?)
            .map_err(|_| Error::Invalid("bad content types".into()))?;
        let lower = s.to_ascii_lowercase();
        if lower.contains(&format!("extension=\"{}\"", ext.to_ascii_lowercase())) {
            return Ok(());
        }
        let at = s
            .rfind("</Types>")
            .ok_or_else(|| Error::Invalid("bad content types".into()))?;
        let line = format!(
            "<Default Extension=\"{}\" ContentType=\"{}\"/>",
            esc(ext),
            esc(mime)
        );
        self.write(ct, format!("{}{}{}", &s[..at], line, &s[at..]).into_bytes());
        Ok(())
    }

    /// Adds an `Override` content type for a new part.
    pub fn add_override(&mut self, part: &str, mime: &str) -> Result<()> {
        let ct = "[Content_Types].xml";
        let s = String::from_utf8(self.read(ct)?)
            .map_err(|_| Error::Invalid("bad content types".into()))?;
        let at = s
            .rfind("</Types>")
            .ok_or_else(|| Error::Invalid("bad content types".into()))?;
        let line = format!(
            "<Override PartName=\"/{}\" ContentType=\"{}\"/>",
            esc(part),
            esc(mime)
        );
        self.write(ct, format!("{}{}{}", &s[..at], line, &s[at..]).into_bytes());
        Ok(())
    }

    /// Removes every part no relationship reaches any more (with its rels and
    /// content-type override), so deleting slides leaves no orphans behind.
    pub fn collect_garbage(&mut self) -> Result<()> {
        let mut reachable: BTreeSet<String> = BTreeSet::new();
        let mut queue = vec![String::new()];
        while let Some(part) = queue.pop() {
            for rel in self.rels(&part)? {
                if rel.external {
                    continue;
                }
                let t = resolve(&part, &rel.target);
                if self.exists(&t) && reachable.insert(t.clone()) {
                    queue.push(t);
                }
            }
        }
        let keep = |n: &str| {
            n == "[Content_Types].xml"
                || reachable.contains(n)
                || n.ends_with('/')
                || (n.ends_with(".rels")
                    && (n == "_rels/.rels" || reachable.contains(&source_of_rels(n))))
        };
        let gone: Vec<String> = self.part_names().into_iter().filter(|n| !keep(n)).collect();
        if gone.is_empty() {
            return Ok(());
        }
        for n in &gone {
            self.remove(n);
        }
        // Drop their content-type overrides.
        let ct = "[Content_Types].xml";
        let bytes = self.read(ct)?;
        let gone_set: BTreeSet<String> = gone.iter().map(|n| format!("/{n}")).collect();
        let out = filter_elements(&bytes, |e| {
            !(e.local_name().as_ref() == "Override"
                && attr(e, "PartName").is_some_and(|p| gone_set.contains(&p)))
        })?;
        self.write(ct, out);
        Ok(())
    }
}

/// `word/document.xml` -> `word/_rels/document.xml.rels`; "" -> `_rels/.rels`.
pub fn rels_path(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None if part.is_empty() => "_rels/.rels".to_owned(),
        None => format!("_rels/{part}.rels"),
    }
}

pub fn source_of_rels(rels: &str) -> String {
    let (dir, file) = rels.rsplit_once("_rels/").unwrap_or(("", rels));
    let file = file.strip_suffix(".rels").unwrap_or(file);
    format!("{dir}{file}")
}

/// Resolves a relationship target against the source part's folder.
pub fn resolve(source: &str, target: &str) -> String {
    if let Some(abs) = target.strip_prefix('/') {
        return abs.to_owned();
    }
    let base = source.rsplit_once('/').map_or("", |(d, _)| d);
    let mut parts: Vec<&str> = if base.is_empty() {
        Vec::new()
    } else {
        base.split('/').collect()
    };
    for seg in target.split('/') {
        match seg {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// The path to use in a `.rels` Target to point from `source` to `target`.
pub fn relative(source: &str, target: &str) -> String {
    let base: Vec<&str> = source
        .rsplit_once('/')
        .map_or(Vec::new(), |(d, _)| d.split('/').collect());
    let tgt: Vec<&str> = target.split('/').collect();
    let common = base.iter().zip(&tgt).take_while(|(a, b)| a == b).count();
    let mut out: Vec<String> = std::iter::repeat_n("..".to_owned(), base.len() - common).collect();
    out.extend(tgt[common..].iter().map(|s| (*s).to_owned()));
    out.join("/")
}

pub fn parse_rels(bytes: &[u8]) -> Result<Vec<Rel>> {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).map_err(xml_err)? {
            Event::Empty(e) | Event::Start(e) if e.local_name().as_ref() == "Relationship" => {
                out.push(Rel {
                    id: attr(&e, "Id").unwrap_or_default(),
                    typ: attr(&e, "Type").unwrap_or_default(),
                    target: attr(&e, "Target").unwrap_or_default(),
                    external: attr(&e, "TargetMode").as_deref() == Some("External"),
                });
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

/// Value of attribute `name` (exact qualified name), unescaped.
pub fn attr(e: &BytesStart<'_>, name: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .map(|a| {
            quick_xml::escape::unescape(&a.value)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| a.value.to_string())
        })
}

/// Rewrites elements for which `f` returns a replacement start tag.
fn map_elements(
    bytes: &[u8],
    mut f: impl FnMut(&BytesStart<'_>) -> Option<BytesStart<'static>>,
) -> Result<Vec<u8>> {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut writer = quick_xml::Writer::new(Vec::new());
    let mut buf = Vec::new();
    loop {
        let ev = reader.read_event_into(&mut buf).map_err(xml_err)?;
        match ev {
            Event::Eof => break,
            Event::Empty(ref e) => match f(e) {
                Some(n) => writer.write_event(Event::Empty(n))?,
                None => writer.write_event(ev.borrow())?,
            },
            Event::Start(ref e) => match f(e) {
                Some(n) => writer.write_event(Event::Start(n))?,
                None => writer.write_event(ev.borrow())?,
            },
            _ => writer.write_event(ev.borrow())?,
        }
        buf.clear();
    }
    Ok(writer.into_inner())
}

/// Drops empty elements for which `keep` returns false.
fn filter_elements(bytes: &[u8], mut keep: impl FnMut(&BytesStart<'_>) -> bool) -> Result<Vec<u8>> {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut writer = quick_xml::Writer::new(Vec::new());
    let mut buf = Vec::new();
    loop {
        let ev = reader.read_event_into(&mut buf).map_err(xml_err)?;
        match ev {
            Event::Eof => break,
            Event::Empty(ref e) if !keep(e) => {}
            _ => writer.write_event(ev.borrow())?,
        }
        buf.clear();
    }
    Ok(writer.into_inner())
}

pub fn esc(s: &str) -> String {
    quick_xml::escape::escape(s).into_owned()
}

pub fn xml_err(e: quick_xml::Error) -> Error {
    Error::Invalid(format!("the file contains XML this app cannot read: {e}"))
}
