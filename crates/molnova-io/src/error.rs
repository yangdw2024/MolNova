//! IO Error types

use thiserror::Error;

pub type ParseResult<T> = std::result::Result<T, ParseError>;

#[derive(Error, Debug)]
pub enum ParseError {
    #[error("Malformed {format} at line {line}: {field} — {message}")]
    Malformed {
        format: &'static str,
        line: usize,
        field: String,
        message: String,
    },

    #[error("Unsupported format: {0}")]
    Unsupported(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Empty file: {0}")]
    EmptyFile(String),

    #[error("Hybrid36 decode error: {0}")]
    Hybrid36(String),
}
