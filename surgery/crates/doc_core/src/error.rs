/// Every failure `doc_core` can report. Messages are plain English so the UI can
/// show them as they are.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),

    #[error("PDF engine error: {0}")]
    Pdf(#[from] mupdf::Error),

    /// The output was written but failed its check, so it was thrown away.
    #[error("the result failed its safety check and was not saved: {0}")]
    Verify(String),

    /// The request itself is wrong (bad page number, empty list, and so on).
    #[error("{0}")]
    Invalid(String),

    /// The save would have written over one of the input files.
    #[error("refusing to write over an original file: {0}")]
    WouldOverwriteOriginal(String),

    #[error("journal error: {0}")]
    Journal(String),
}

pub type Result<T> = std::result::Result<T, Error>;
