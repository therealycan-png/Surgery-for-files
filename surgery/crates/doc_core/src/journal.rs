//! Append-only operation journal.
//!
//! Each edit is one JSON line, flushed to disk before the edit counts as done.
//! If Android kills the app, the session is rebuilt by replaying the journal.
//! A line torn by a crash mid-write is dropped on open, so the journal stays
//! readable.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub seq: u64,
    pub op: serde_json::Value,
}

#[derive(Debug)]
pub struct Journal {
    path: PathBuf,
    file: File,
    entries: Vec<Entry>,
}

impl Journal {
    /// Opens or creates the journal at `path` and loads every complete entry.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut entries = Vec::new();
        let mut good_len: u64 = 0;
        if path.exists() {
            let reader = BufReader::new(File::open(path)?);
            for line in reader.split(b'\n') {
                let line = line?;
                match serde_json::from_slice::<Entry>(&line) {
                    Ok(entry) => {
                        good_len += line.len() as u64 + 1;
                        entries.push(entry);
                    }
                    // A torn or corrupt line ends the usable journal.
                    Err(_) => break,
                }
            }
        }
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(path)?;
        // Cut off a torn tail so the next append starts on a clean line.
        if file.metadata()?.len() != good_len {
            file.set_len(good_len)?;
        }
        Ok(Self {
            path: path.to_path_buf(),
            file,
            entries,
        })
    }

    /// Records one operation and makes it durable before returning.
    pub fn append(&mut self, op: serde_json::Value) -> Result<&Entry> {
        let seq = self.entries.last().map_or(0, |e| e.seq + 1);
        let entry = Entry { seq, op };
        let mut line = serde_json::to_vec(&entry).map_err(|e| Error::Journal(e.to_string()))?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.file.sync_data()?;
        self.entries.push(entry);
        Ok(self.entries.last().expect("just pushed"))
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Removes the journal once its session has been saved or discarded.
    pub fn finish(self) -> Result<()> {
        drop(self.file);
        fs::remove_file(&self.path)?;
        Ok(())
    }
}
