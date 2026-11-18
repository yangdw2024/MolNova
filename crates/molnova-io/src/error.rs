//! IO Error types

use thiserror::Error;

pub type ParseResult<T> = std::result::Result<T, ParseError>;

#[derive(Error, Debug)]
#[error("Malformed {format} at {path}:{line}:{column} ({field}): {message}")]
pub struct ContextualParseError {
    pub format: &'static str,
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub field: String,
    pub raw_record: String,
    pub message: String,
}

#[derive(Error, Debug)]
pub enum ParseError {
    #[error("Malformed {format} at line {line}: {field} — {message}")]
    Malformed {
        format: &'static str,
        line: usize,
        field: String,
        message: String,
    },

    #[error("{0}")]
    Contextual(#[from] Box<ContextualParseError>),

    #[error("Unsupported format: {0}")]
    Unsupported(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Empty file: {0}")]
    EmptyFile(String),

    #[error("Hybrid36 decode error: {0}")]
    Hybrid36(String),

    #[error("Serial sequence error at line {line} (ordinal {ordinal}): {message}")]
    SerialSequence {
        line: usize,
        ordinal: usize,
        raw: String,
        message: String,
    },
}

impl ParseError {
    pub fn malformed(
        format: &'static str,
        line: usize,
        field: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::Malformed {
            format,
            line,
            field: field.into(),
            message: message.into(),
        }
    }

    pub fn contextual(
        format: &'static str,
        path: impl Into<String>,
        line: usize,
        column: usize,
        field: impl Into<String>,
        raw_record: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::Contextual(Box::new(ContextualParseError {
            format,
            path: path.into(),
            line,
            column,
            field: field.into(),
            raw_record: raw_record.into(),
            message: message.into(),
        }))
    }
}
