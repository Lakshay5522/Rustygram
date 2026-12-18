//! Error type shared by the core. Everything that can fail returns `Result`
//! and is converted to a `{"type":"error"}` or `{"type":"fatal"}` event at the
//! boundary, so failures are always visible in the app log instead of being
//! swallowed.

use std::fmt;

#[derive(Debug)]
pub enum CoreError {
    Td(String),
    Json(serde_json::Error),
    Io(std::io::Error),
    Config(String),
    Other(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::Td(m) => write!(f, "tdlib: {m}"),
            CoreError::Json(e) => write!(f, "json: {e}"),
            CoreError::Io(e) => write!(f, "io: {e}"),
            CoreError::Config(m) => write!(f, "config: {m}"),
            CoreError::Other(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<serde_json::Error> for CoreError {
    fn from(e: serde_json::Error) -> Self {
        CoreError::Json(e)
    }
}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> Self {
        CoreError::Io(e)
    }
}
