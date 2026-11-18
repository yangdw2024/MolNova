//! Error definitions for MolNova Compat crate (F7-01)

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CompatError {
    #[error("Empty content or no molecule records found")]
    EmptyContent,

    #[error("Invalid format in {format}: line {line}: {message}")]
    InvalidFormat {
        format: &'static str,
        line: usize,
        message: String,
    },

    #[error("Unsupported format: {0}")]
    UnsupportedFormat(String),

    #[error("Truncated data or unexpected EOF in {format}: expected {expected}, found {found}")]
    TruncatedData {
        format: &'static str,
        expected: String,
        found: String,
    },

    #[error("Security limit exceeded: {0}")]
    SecurityLimitExceeded(String),

    #[error("Core error during conversion: {0}")]
    CoreError(#[from] molnova_core::CoreError),

    #[error("Selection DSL error: {0}")]
    SelectionError(String),
}
