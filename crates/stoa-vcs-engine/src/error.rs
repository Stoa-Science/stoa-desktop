// crates/stoa-vcs-engine/src/error.rs

use std::path::PathBuf;

/// Failures a researcher-facing caller can surface without a Git prompt.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("path escapes the workspace: {0}")]
    UnsafePath(String),
    #[error("workspace path is not a directory: {0}")]
    NotADirectory(PathBuf),
    #[error("git operation failed: {0}")]
    Git(String),
    #[error("invalid lfs object id: {0}")]
    InvalidOid(String),
    #[error("lfs object {oid} is missing")]
    MissingObject { oid: String },
    #[error("lfs pointer is malformed")]
    BadPointer,
    #[error("remote publishing failed: {0}")]
    Remote(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;
