//! Offline document surgery engine for Surgery for Files.
//!
//! Pure Rust API over MuPDF (PDF) and, later, direct OOXML editing (DOCX, PPTX).
//! The Tauri plugin and the CLI both call this crate, so every feature works
//! with or without the GUI.
//!
//! Safety rule: nothing here writes over an input file. Every result goes
//! through [`safe_save`]: temp file, check, then a new file.

pub mod claude;
pub mod compress;
pub mod error;
pub mod hidden;
pub mod journal;
pub mod ooxml;
pub mod pdf;
pub mod safe_save;
pub mod workspace;

pub use error::{Error, Result};
