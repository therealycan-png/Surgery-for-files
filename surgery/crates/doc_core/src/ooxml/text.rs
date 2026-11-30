//! Paragraph text inside Office XML, edited without disturbing formatting.
//!
//! Word and PowerPoint split a paragraph's text into runs (`<w:t>` / `<a:t>`)
//! wherever formatting changes, and often in the middle of words. This model
//! joins the runs of each paragraph into one string, so a search for
//! "{{name}}" finds it even when it is split across three runs, then maps the
//! change back: replacement text takes the formatting of the run where the
//! match starts, and the rest of the matched characters are removed from the
//! following runs. Everything else in the XML is written back unchanged.

use std::collections::BTreeSet;

use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};

use super::package::xml_err;
use crate::error::Result;

/// Which XML dialect: Word (`w:p`/`w:t`) or DrawingML (`a:p`/`a:t`, used by
/// PowerPoint slides and notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Word,
    Drawing,
}

impl Dialect {
    fn p(self) -> &'static str {
        match self {
            Self::Word => "w:p",
            Self::Drawing => "a:p",
        }
    }
    fn t(self) -> &'static str {
        match self {
            Self::Word => "w:t",
            Self::Drawing => "a:t",
        }
    }
}

/// Where a paragraph sits in a Word table: (table, row, column), 0-based,
/// tables numbered in document order.
pub type CellPos = (usize, usize, usize);

#[derive(Clone, Debug)]
struct Run {
    /// Index of the `<w:t>` start (or empty) event.
    start: usize,
    /// Index of its end event (same as start for `<w:t/>`).
    end: usize,
    text: String,
}

#[derive(Clone, Debug)]
pub struct Para {
    runs: Vec<usize>,
    pub cell: Option<CellPos>,
    /// Event index of `<w:p>` / `<a:p>` and of its end.
    pub start: usize,
    pub end: usize,
}

/// A table row's event range, for adding and deleting rows.
#[derive(Clone, Debug)]
pub struct Row {
    pub table: usize,
    pub row: usize,
    start: usize,
    end: usize,
}

pub struct TextModel {
    dialect: Dialect,
    events: Vec<Event<'static>>,
    runs: Vec<Run>,
    pub paras: Vec<Para>,
    pub rows: Vec<Row>,
    dirty: BTreeSet<usize>,
}

impl TextModel {
    pub fn parse(bytes: &[u8], dialect: Dialect) -> Result<Self> {
        let mut reader = quick_xml::Reader::from_reader(bytes);
        let mut buf = Vec::new();
        let mut events = Vec::new();
        loop {
            let ev = reader.read_event_into(&mut buf).map_err(xml_err)?;
            if matches!(ev, Event::Eof) {
                break;
            }
            events.push(ev.into_owned());
            buf.clear();
        }
        let mut m = Self {
            dialect,
            events,
            runs: Vec::new(),
            paras: Vec::new(),
            rows: Vec::new(),
            dirty: BTreeSet::new(),
        };
        m.index();
        Ok(m)
    }

    fn index(&mut self) {
        self.runs.clear();
        self.paras.clear();
        self.rows.clear();
        let (p_tag, t_tag) = (self.dialect.p(), self.dialect.t());
        let mut open_paras: Vec<usize> = Vec::new();
        // Table stack: (table index, row, col, row start, inside a cell?)
        let mut tables: Vec<(usize, isize, isize, usize)> = Vec::new();
        let mut cell_depth: Vec<bool> = Vec::new();
        let mut next_table = 0;
        let mut i = 0;
        while i < self.events.len() {
            match &self.events[i] {
                Event::Start(e) if e.name().as_ref() == p_tag => {
                    let cell = match (tables.last(), cell_depth.last()) {
                        (Some(&(t, r, c, _)), Some(true)) if r >= 0 && c >= 0 => {
                            Some((t, r as usize, c as usize))
                        }
                        _ => None,
                    };
                    self.paras.push(Para {
                        runs: Vec::new(),
                        cell,
                        start: i,
                        end: i,
                    });
                    open_paras.push(self.paras.len() - 1);
                }
                Event::End(e) if e.name().as_ref() == p_tag => {
                    if let Some(p) = open_paras.pop() {
                        self.paras[p].end = i;
                    }
                }
                Event::Start(e) if e.name().as_ref() == t_tag => {
                    let start = i;
                    let mut text = String::new();
                    let mut j = i + 1;
                    while j < self.events.len() {
                        match &self.events[j] {
                            Event::End(e) if e.name().as_ref() == t_tag => break,
                            Event::Text(t) => text.push_str(&t.xml10_content()),
                            Event::CData(c) => text.push_str(&c.xml10_content()),
                            Event::GeneralRef(r) => {
                                if let Ok(Some(ch)) = r.resolve_char_ref() {
                                    text.push(ch);
                                } else if let Some(s) =
                                    quick_xml::escape::resolve_predefined_entity(r)
                                {
                                    text.push_str(s);
                                }
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    if let Some(&p) = open_paras.last() {
                        self.runs.push(Run {
                            start,
                            end: j,
                            text,
                        });
                        self.paras[p].runs.push(self.runs.len() - 1);
                    }
                    i = j;
                }
                Event::Empty(e) if e.name().as_ref() == t_tag => {
                    if let Some(&p) = open_paras.last() {
                        self.runs.push(Run {
                            start: i,
                            end: i,
                            text: String::new(),
                        });
                        self.paras[p].runs.push(self.runs.len() - 1);
                    }
                }
                // Word tables, to label cells and to add/delete rows.
                Event::Start(e)
                    if self.dialect == Dialect::Word && e.name().as_ref() == "w:tbl" =>
                {
                    tables.push((next_table, -1, -1, 0));
                    next_table += 1;
                }
                Event::End(e) if self.dialect == Dialect::Word && e.name().as_ref() == "w:tbl" => {
                    tables.pop();
                }
                Event::Start(e) if self.dialect == Dialect::Word && e.name().as_ref() == "w:tr" => {
                    if let Some(t) = tables.last_mut() {
                        t.1 += 1;
                        t.2 = -1;
                        t.3 = i;
                    }
                }
                Event::End(e) if self.dialect == Dialect::Word && e.name().as_ref() == "w:tr" => {
                    if let Some(&(table, row, _, start)) = tables.last() {
                        self.rows.push(Row {
                            table,
                            row: row.max(0) as usize,
                            start,
                            end: i,
                        });
                    }
                }
                Event::Start(e) if self.dialect == Dialect::Word && e.name().as_ref() == "w:tc" => {
                    if let Some(t) = tables.last_mut() {
                        t.2 += 1;
                    }
                    cell_depth.push(true);
                }
                Event::End(e) if self.dialect == Dialect::Word && e.name().as_ref() == "w:tc" => {
                    cell_depth.pop();
                }
                _ => {}
            }
            i += 1;
        }
    }

    pub fn para_text(&self, p: usize) -> String {
        self.paras[p]
            .runs
            .iter()
            .map(|&r| self.runs[r].text.as_str())
            .collect()
    }

    /// Replaces the whole paragraph text; it takes the first run's formatting.
    pub fn set_para_text(&mut self, p: usize, text: &str) -> bool {
        let runs = self.paras[p].runs.clone();
        let Some((&first, rest)) = runs.split_first() else {
            return false;
        };
        if self.para_text(p) == text {
            return false;
        }
        self.runs[first].text = text.to_owned();
        self.dirty.insert(first);
        for &r in rest {
            if !self.runs[r].text.is_empty() {
                self.runs[r].text.clear();
                self.dirty.insert(r);
            }
        }
        true
    }

    /// Replaces every match of `find` in every paragraph. Returns how many.
    pub fn replace_all(&mut self, find: &str, with: &str, match_case: bool) -> usize {
        if find.is_empty() {
            return 0;
        }
        (0..self.paras.len())
            .map(|p| self.replace_in_para(p, find, with, match_case))
            .sum()
    }

    pub fn replace_in_para(&mut self, p: usize, find: &str, with: &str, match_case: bool) -> usize {
        let runs = self.paras[p].runs.clone();
        if runs.is_empty() {
            return 0;
        }
        let mut chars: Vec<Vec<char>> = runs
            .iter()
            .map(|&r| self.runs[r].text.chars().collect())
            .collect();
        let fold = |c: char| {
            if match_case {
                c
            } else {
                c.to_lowercase().next().unwrap_or(c)
            }
        };
        let needle: Vec<char> = find.chars().map(fold).collect();
        let flat: Vec<char> = chars.iter().flatten().map(|&c| fold(c)).collect();
        // Non-overlapping matches, left to right.
        let mut matches = Vec::new();
        let mut i = 0;
        while i + needle.len() <= flat.len() {
            if flat[i..i + needle.len()] == needle[..] {
                matches.push(i);
                i += needle.len();
            } else {
                i += 1;
            }
        }
        if matches.is_empty() {
            return 0;
        }
        // Apply from the last match so earlier offsets stay valid.
        for &m in matches.iter().rev() {
            let end = m + needle.len();
            let mut offset = 0;
            let mut placed = false;
            for (k, run) in chars.iter_mut().enumerate() {
                let (a, b) = (offset, offset + run.len());
                offset = b;
                let s = m.max(a);
                let e = end.min(b);
                if s >= e {
                    // Zero-width overlap: still place the replacement if the
                    // match starts exactly at this run's end and nothing else will.
                    continue;
                }
                let (ls, le) = (s - a, e - a);
                let insert: Vec<char> = if placed {
                    Vec::new()
                } else {
                    with.chars().collect()
                };
                placed = true;
                run.splice(ls..le, insert);
                self.dirty.insert(runs[k]);
            }
        }
        for (k, &r) in runs.iter().enumerate() {
            self.runs[r].text = chars[k].iter().collect();
        }
        matches.len()
    }

    /// Duplicates a table row (text emptied) after `row` of `table`.
    pub fn add_row(&mut self, table: usize, after: usize) -> bool {
        let Some(r) = self
            .rows
            .iter()
            .find(|r| r.table == table && r.row == after)
            .cloned()
        else {
            return false;
        };
        self.flush();
        let mut copy: Vec<Event<'static>> = self.events[r.start..=r.end].to_vec();
        // Empty the text of the copy.
        let t_tag = self.dialect.t();
        let mut out = Vec::with_capacity(copy.len());
        let mut inside_t = false;
        for ev in copy.drain(..) {
            match &ev {
                Event::Start(e) if e.name().as_ref() == t_tag => {
                    inside_t = true;
                    out.push(ev);
                }
                Event::End(e) if e.name().as_ref() == t_tag => {
                    inside_t = false;
                    out.push(ev);
                }
                _ if inside_t => {}
                _ => out.push(ev),
            }
        }
        let at = r.end + 1;
        self.events.splice(at..at, out);
        self.index();
        true
    }

    pub fn delete_row(&mut self, table: usize, row: usize) -> bool {
        let Some(r) = self
            .rows
            .iter()
            .find(|r| r.table == table && r.row == row)
            .cloned()
        else {
            return false;
        };
        if self.rows.iter().filter(|x| x.table == table).count() <= 1 {
            return false; // a table needs at least one row
        }
        self.flush();
        self.events.drain(r.start..=r.end);
        self.index();
        true
    }

    /// Replaces paragraphs `first..=last` (siblings) with one paragraph per
    /// line, each a copy of paragraph `first` (keeping its formatting).
    pub fn replace_paras_with_lines(&mut self, first: usize, last: usize, lines: &[&str]) {
        self.flush();
        let (a, b) = (self.paras[first].start, self.paras[last].end);
        let template: Vec<Event<'static>> = self.events[a..=self.paras[first].end].to_vec();
        let t_tag = self.dialect.t();
        let mut out = Vec::new();
        for line in lines {
            let mut placed = false;
            let mut inside_t = false;
            for ev in &template {
                match ev {
                    Event::Start(e) if e.name().as_ref() == t_tag => {
                        inside_t = true;
                        out.push(ev.clone());
                        if !placed {
                            out.push(Event::Text(BytesText::new(line).into_owned()));
                            placed = true;
                        }
                    }
                    Event::End(e) if e.name().as_ref() == t_tag => {
                        inside_t = false;
                        out.push(ev.clone());
                    }
                    _ if inside_t => {}
                    _ => out.push(ev.clone()),
                }
            }
        }
        self.events.splice(a..=b, out);
        self.index();
    }

    /// Paragraphs whose start lies inside events `[from, to]`.
    pub fn paras_within(&self, from: usize, to: usize) -> Vec<usize> {
        (0..self.paras.len())
            .filter(|&p| self.paras[p].start >= from && self.paras[p].end <= to)
            .collect()
    }

    /// Read-only access to events for structure scans.
    pub fn events(&self) -> &[Event<'static>] {
        &self.events
    }

    /// Applies text changes to the event list (needed before structural edits).
    fn flush(&mut self) {
        if self.dirty.is_empty() {
            return;
        }
        let bytes = self.to_bytes();
        let mut fresh = Self::parse(&bytes, self.dialect).expect("our own output parses");
        std::mem::swap(&mut self.events, &mut fresh.events);
        self.dirty.clear();
        self.index();
    }

    pub fn changed(&self) -> bool {
        !self.dirty.is_empty()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = quick_xml::Writer::new(Vec::new());
        let dirty: std::collections::BTreeMap<usize, &Run> = self
            .dirty
            .iter()
            .map(|&r| (self.runs[r].start, &self.runs[r]))
            .collect();
        let mut i = 0;
        while i < self.events.len() {
            if let Some(run) = dirty.get(&i) {
                let (Event::Start(e) | Event::Empty(e)) = &self.events[i] else {
                    unreachable!("a run starts with its start tag")
                };
                let mut start = BytesStart::new(e.name().as_ref().to_owned());
                for a in e.attributes().flatten() {
                    if a.key.as_ref() != "xml:space" {
                        start.push_attribute(a);
                    }
                }
                if self.dialect == Dialect::Word {
                    start.push_attribute(("xml:space", "preserve"));
                }
                let name = start.name().as_ref().to_owned();
                let _ = w.write_event(Event::Start(start));
                let _ = w.write_event(Event::Text(BytesText::new(&run.text)));
                let _ = w.write_event(Event::End(BytesEnd::new(name)));
                i = run.end + 1;
                continue;
            }
            let _ = w.write_event(self.events[i].borrow());
            i += 1;
        }
        w.into_inner()
    }
}

/// `{{name}}` placeholders in `text`, in order, without duplicates.
pub fn placeholders(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, name) in placeholder_tokens(text) {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// Every placeholder occurrence as (exact text incl. braces, name).
pub fn placeholder_tokens(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(a) = rest.find("{{") {
        let after = &rest[a + 2..];
        let Some(b) = after.find("}}") else { break };
        let name = after[..b].trim();
        if !name.is_empty()
            && name.len() <= 60
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || " _.-".contains(c))
        {
            out.push((format!("{{{{{}}}}}", &after[..b]), name.to_owned()));
        }
        rest = &after[b + 2..];
    }
    out
}
