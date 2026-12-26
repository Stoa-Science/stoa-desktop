// crates/stoa-vcs-engine/src/store.rs

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::pointer::{is_canonical_oid, pointer_for_bytes, sha256_hex, LfsPointer};

static PARTIAL_SEQ: AtomicU64 = AtomicU64::new(0);
const STREAM_CHUNK_BYTES: usize = 64 * 1024;

/// Content-addressed Git LFS object store. Objects live beside the Git directory
/// so a derivative study can copy references without copying the bytes twice.
#[derive(Debug, Clone)]
pub struct LfsStore {
    root: PathBuf,
}

impl LfsStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Checked path for a canonical 64-hex SHA-256 oid. Rejects path traversal and non-hex input.
    pub fn checked_path_for(&self, oid: &str) -> Result<PathBuf> {
        if !is_canonical_oid(oid) {
            return Err(Error::InvalidOid(oid.to_string()));
        }
        Ok(self.root.join(&oid[..2]).join(&oid[2..4]).join(oid))
    }

    pub fn contains(&self, oid: &str) -> bool {
        let Ok(path) = self.checked_path_for(oid) else {
            return false;
        };
        path.is_file()
    }

    fn has_expected_size(path: &Path, expected_size: u64) -> bool {
        fs::metadata(path)
            .map(|meta| meta.is_file() && meta.len() == expected_size)
            .unwrap_or(false)
    }

    fn create_temp_file(&self, dir: &Path) -> Result<(PathBuf, File)> {
        fs::create_dir_all(dir)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        for _ in 0..32 {
            let seq = PARTIAL_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = dir.join(format!(
                ".partial.{}.{stamp}.{seq}",
                std::process::id()
            ));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => return Ok((candidate, file)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(Error::Io(error)),
            }
        }
        Err(Error::Io(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not allocate temporary object path",
        )))
    }

    fn commit_temp_file(&self, temporary: &Path, target: &Path, expected_size: u64) -> Result<()> {
        if Self::has_expected_size(target, expected_size) {
            let _ = fs::remove_file(temporary);
            return Ok(());
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        if let Err(error) = fs::rename(temporary, target) {
            let _ = fs::remove_file(temporary);
            if Self::has_expected_size(target, expected_size) {
                return Ok(());
            }
            return Err(Error::Io(error));
        }
        Ok(())
    }

    /// Write bytes if this oid is not already stored with matching length. Returns the pointer.
    pub fn put(&self, bytes: &[u8]) -> Result<LfsPointer> {
        let pointer = pointer_for_bytes(bytes);
        let path = self.checked_path_for(&pointer.oid)?;
        if Self::has_expected_size(&path, pointer.size) {
            return Ok(pointer);
        }
        let parent = path.parent().unwrap_or(&self.root);
        let (temporary, mut file) = self.create_temp_file(parent)?;
        let write_result = (|| -> io::Result<()> {
            file.write_all(bytes)?;
            file.flush()?;
            file.sync_all()?;
            Ok(())
        })();
        drop(file);
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temporary);
            return Err(Error::Io(error));
        }
        self.commit_temp_file(&temporary, &path, pointer.size)?;
        Ok(pointer)
    }

    /// Stream a regular file into the store in constant memory while hashing SHA-256.
    pub fn put_file(&self, source: &Path) -> Result<LfsPointer> {
        let link_meta = fs::symlink_metadata(source)?;
        if !link_meta.file_type().is_file() {
            return Err(Error::UnsafePath(source.to_string_lossy().to_string()));
        }
        let mut reader = File::open(source)?;
        let meta_before = reader.metadata()?;
        if !meta_before.file_type().is_file() {
            return Err(Error::UnsafePath(source.to_string_lossy().to_string()));
        }
        let expected_before = meta_before.len();
        let modified_before = meta_before.modified().ok();

        let (temporary, mut writer) = self.create_temp_file(&self.root)?;
        let stream_result = (|| -> Result<LfsPointer> {
            let mut hasher = Sha256::new();
            let mut buffer = vec![0u8; STREAM_CHUNK_BYTES];
            let mut total: u64 = 0;

            loop {
                let count = reader.read(&mut buffer)?;
                if count == 0 {
                    break;
                }
                hasher.update(&buffer[..count]);
                writer.write_all(&buffer[..count])?;
                total = total
                    .checked_add(count as u64)
                    .ok_or_else(|| Error::Io(io::Error::other("file size overflow")))?;
            }
            writer.flush()?;
            writer.sync_all()?;

            let meta_after = reader.metadata()?;
            if total != expected_before
                || meta_after.len() != expected_before
                || meta_after.modified().ok() != modified_before
            {
                return Err(Error::Io(io::Error::other(
                    "file changed while saving snapshot",
                )));
            }

            Ok(LfsPointer {
                oid: hex::encode(hasher.finalize()),
                size: total,
            })
        })();
        drop(writer);

        let pointer = match stream_result {
            Ok(pointer) => pointer,
            Err(error) => {
                let _ = fs::remove_file(&temporary);
                return Err(error);
            }
        };

        let target = self.checked_path_for(&pointer.oid)?;
        self.commit_temp_file(&temporary, &target, pointer.size)?;
        Ok(pointer)
    }

    pub fn get(&self, oid: &str) -> Result<Vec<u8>> {
        let path = self.checked_path_for(oid)?;
        let bytes = fs::read(&path).map_err(|_| Error::MissingObject {
            oid: oid.to_string(),
        })?;
        if sha256_hex(&bytes) != oid {
            return Err(Error::MissingObject {
                oid: oid.to_string(),
            });
        }
        Ok(bytes)
    }
}
