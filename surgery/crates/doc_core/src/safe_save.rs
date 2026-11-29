//! The only way `doc_core` writes a result.
//!
//! 1. The result is written to a temp file in a staging directory.
//! 2. A check reopens and inspects that temp file.
//! 3. Only a result that passed is moved to its final place, under a new name.
//!    An existing file is never replaced, and an input file is never a target.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeZone};

use crate::error::{Error, Result};

/// Builds the name for an edited copy, e.g. `report (edited 2026-11-29 14.05).pdf`.
///
/// Dots in the time keep the name valid on every file system Android can mount.
pub fn edited_name<Tz: TimeZone>(original_file_name: &str, when: &DateTime<Tz>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let (stem, ext) = split_name(original_file_name);
    let stamp = when.format("%Y-%m-%d %H.%M");
    match ext {
        Some(ext) => format!("{stem} (edited {stamp}).{ext}"),
        None => format!("{stem} (edited {stamp})"),
    }
}

/// Returns `name`, or `name 2`, `name 3`, ... (before the extension) for the first
/// one `exists` reports as free. `exists` is a closure so Android's document
/// provider can answer it as well as a plain directory.
pub fn first_free_name(name: &str, mut exists: impl FnMut(&str) -> bool) -> String {
    if !exists(name) {
        return name.to_owned();
    }
    let (stem, ext) = split_name(name);
    let mut n = 2u32;
    loop {
        let candidate = match ext {
            Some(ext) => format!("{stem} {n}.{ext}"),
            None => format!("{stem} {n}"),
        };
        if !exists(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

fn split_name(name: &str) -> (&str, Option<&str>) {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => (&name[..i], Some(&name[i + 1..])),
        _ => (name, None),
    }
}

/// A result that was written and passed its check, waiting in staging.
#[derive(Debug)]
pub struct VerifiedOutput {
    temp: tempfile::TempPath,
}

impl VerifiedOutput {
    /// Path of the verified temp file. Android copies from here into the
    /// document the user chose.
    pub fn path(&self) -> &Path {
        &self.temp
    }

    /// Moves the verified file into `dir` under a free version of `name`.
    /// `originals` are the input files: the target may never be one of them.
    pub fn persist_new(self, dir: &Path, name: &str, originals: &[&Path]) -> Result<PathBuf> {
        let name = first_free_name(name, |candidate| dir.join(candidate).exists());
        let target = dir.join(&name);
        guard_not_original(&target, originals)?;
        // `persist_noclobber` fails rather than replace a file that appeared meanwhile.
        match self.temp.persist_noclobber(&target) {
            Ok(()) => Ok(target),
            Err(e) if e.error.kind() == std::io::ErrorKind::CrossesDevices => {
                // Staging on another file system: copy, then never replace.
                let mut out = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)?;
                let mut src = fs::File::open(&e.path)?;
                std::io::copy(&mut src, &mut out)?;
                out.sync_all()?;
                Ok(target)
            }
            Err(e) => Err(Error::Io(e.error)),
        }
    }
}

/// Writes a result through the staging, check and save steps.
///
/// `write` puts the result at the given temp path. `verify` reopens it and
/// returns an error if anything is wrong. A failed check deletes the temp file.
pub fn write_verified(
    staging_dir: &Path,
    suffix: &str,
    write: impl FnOnce(&Path) -> Result<()>,
    verify: impl FnOnce(&Path) -> Result<()>,
) -> Result<VerifiedOutput> {
    fs::create_dir_all(staging_dir)?;
    let temp = tempfile::Builder::new()
        .prefix(".surgery-")
        .suffix(suffix)
        .tempfile_in(staging_dir)?
        .into_temp_path();
    write(&temp)?;
    if fs::metadata(&temp)?.len() == 0 {
        return Err(Error::Verify("the result is empty".into()));
    }
    verify(&temp)?;
    Ok(VerifiedOutput { temp })
}

/// Fails when `target` is the same file as any of `originals`.
pub fn guard_not_original(target: &Path, originals: &[&Path]) -> Result<()> {
    let target_real = canonical_or_self(target);
    for original in originals {
        if canonical_or_self(original) == target_real {
            return Err(Error::WouldOverwriteOriginal(
                original.display().to_string(),
            ));
        }
    }
    Ok(())
}

fn canonical_or_self(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}
