// crates/stoa-vcs-engine/src/pointer.rs

use crate::error::{Error, Result};
use sha2::{Digest, Sha256};

/// Header line required on every Git LFS v1 pointer file.
pub const POINTER_HEADER: &str = "version https://git-lfs.github.com/spec/v1";

/// Git LFS spec caps pointer files at 1024 bytes.
pub const MAX_POINTER_BYTES: usize = 1024;

/// A Git LFS pointer. The oid is the hex SHA-256 of the real bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsPointer {
    pub oid: String,
    pub size: u64,
}

/// True when `oid` is a 64-character lowercase hexadecimal SHA-256 digest.
pub fn is_canonical_oid(oid: &str) -> bool {
    oid.len() == 64
        && oid
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// True when `oid` is a 64-character ASCII hexadecimal SHA-256 digest (any case).
pub fn is_valid_oid(oid: &str) -> bool {
    oid.len() == 64 && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Hash bytes the way Git LFS does: SHA-256, lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn encode_pointer(pointer: &LfsPointer) -> String {
    format!(
        "{POINTER_HEADER}\noid sha256:{}\nsize {}\n",
        pointer.oid, pointer.size
    )
}

pub fn pointer_for_bytes(bytes: &[u8]) -> LfsPointer {
    LfsPointer {
        oid: sha256_hex(bytes),
        size: bytes.len() as u64,
    }
}

/// Parse a pointer file. Anything else is not an LFS pointer.
pub fn parse_pointer(text: &str) -> Result<LfsPointer> {
    if text.is_empty() || text.len() > MAX_POINTER_BYTES {
        return Err(Error::BadPointer);
    }
    let mut oid = None;
    let mut size = None;
    let mut saw_version = false;
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        if line == POINTER_HEADER {
            saw_version = true;
            continue;
        }
        if let Some(rest) = line.strip_prefix("oid sha256:") {
            if !is_valid_oid(rest) || oid.is_some() {
                return Err(Error::BadPointer);
            }
            oid = Some(rest.to_ascii_lowercase());
            continue;
        }
        if let Some(rest) = line.strip_prefix("size ") {
            if size.is_some() {
                return Err(Error::BadPointer);
            }
            size = Some(rest.parse::<u64>().map_err(|_| Error::BadPointer)?);
            continue;
        }
        return Err(Error::BadPointer);
    }
    if !saw_version {
        return Err(Error::BadPointer);
    }
    Ok(LfsPointer {
        oid: oid.ok_or(Error::BadPointer)?,
        size: size.ok_or(Error::BadPointer)?,
    })
}
