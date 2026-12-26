// crates/stoa-vcs-engine/src/workspace.rs

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use gix::bstr::BStr;
use gix::objs::tree::{Entry, EntryKind};
use serde::Serialize;

use crate::error::{Error, Result};
use crate::gitattributes::{attributes_body, should_use_lfs};
use crate::pointer::{encode_pointer, parse_pointer, MAX_POINTER_BYTES, POINTER_HEADER};
use crate::store::LfsStore;

/// One file the editor wants stored in the workspace.
#[derive(Debug, Clone)]
pub struct SnapshotFile {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// Content source for a workspace snapshot entry.
#[derive(Debug, Clone)]
pub enum SnapshotSource {
    /// Small in-memory file (for example, manuscript text or `.gitattributes`).
    Inline(Vec<u8>),
    /// Regular file on disk streamed directly into LFS without buffering in RAM.
    File(PathBuf),
}

/// One file entry passed to `save_snapshot_entries` or `publish_revision_entries`.
#[derive(Debug, Clone)]
pub struct SnapshotEntry {
    pub path: String,
    pub source: SnapshotSource,
}

/// A large file stored beside the revision as a content-addressed object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrackedLargeFile {
    pub path: String,
    pub oid: String,
    pub size_bytes: u64,
}

/// Result of a silent snapshot. The hash is a revision identifier, not a prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Revision {
    pub commit_hash: String,
    pub parent_hash: Option<String>,
    pub is_milestone: bool,
    pub lfs_objects: Vec<TrackedLargeFile>,
}

/// Create a working repository and its first revision.
pub fn init_workspace(directory: &Path) -> Result<Revision> {
    fs::create_dir_all(directory)?;
    if !directory.is_dir() {
        return Err(Error::NotADirectory(directory.to_path_buf()));
    }
    let repo = if directory.join(".git").exists() {
        gix::open(directory).map_err(|error| Error::Git(error.to_string()))?
    } else {
        gix::init(directory).map_err(|error| Error::Git(error.to_string()))?
    };
    let attributes = attributes_body();
    save_snapshot(
        &repo,
        directory,
        &[SnapshotFile {
            path: ".gitattributes".to_string(),
            bytes: attributes.into_bytes(),
        }],
        "Initialize research workspace",
        "Stoa",
        "workspace@stoa.science",
        false,
    )
}

/// Record the current manuscript and datasets as a new revision.
pub fn save_snapshot(
    repo: &gix::Repository,
    directory: &Path,
    files: &[SnapshotFile],
    message: &str,
    author_name: &str,
    author_email: &str,
    is_milestone: bool,
) -> Result<Revision> {
    let entries: Vec<SnapshotEntry> = files
        .iter()
        .map(|file| SnapshotEntry {
            path: file.path.clone(),
            source: SnapshotSource::Inline(file.bytes.clone()),
        })
        .collect();
    save_snapshot_entries(
        repo,
        directory,
        &entries,
        message,
        author_name,
        author_email,
        is_milestone,
    )
}

/// Record a revision from inline and disk-backed entries, streaming LFS files in constant memory.
pub fn save_snapshot_entries(
    repo: &gix::Repository,
    directory: &Path,
    entries: &[SnapshotEntry],
    message: &str,
    author_name: &str,
    author_email: &str,
    is_milestone: bool,
) -> Result<Revision> {
    let lfs_root = directory.join(".git").join("stoa-lfs");
    let store = LfsStore::new(&lfs_root);
    let mut safe_files = Vec::with_capacity(entries.len());
    let mut lfs_objects = Vec::new();
    for entry in entries {
        let relative = safe_relative(&entry.path)?;
        ensure_no_symlinks(directory, &relative)?;
        let worktree_path = directory.join(&relative);
        if let Some(parent) = worktree_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let relative_path = relative.to_string_lossy().replace('\\', "/");
        let git_bytes = match &entry.source {
            SnapshotSource::Inline(bytes) => {
                let blob_bytes = if should_use_lfs(&relative_path, bytes.len() as u64) {
                    let pointer = store.put(bytes)?;
                    lfs_objects.push(TrackedLargeFile {
                        path: relative_path.clone(),
                        oid: pointer.oid.clone(),
                        size_bytes: pointer.size,
                    });
                    encode_pointer(&pointer).into_bytes()
                } else {
                    bytes.clone()
                };
                // The worktree keeps the real bytes. Git stores either the text or the LFS pointer.
                fs::write(&worktree_path, bytes)?;
                blob_bytes
            }
            SnapshotSource::File(source_path) => {
                let meta = fs::symlink_metadata(source_path)?;
                if !meta.file_type().is_file() {
                    return Err(Error::UnsafePath(
                        source_path.to_string_lossy().to_string(),
                    ));
                }
                let size = meta.len();
                let same_file = is_same_regular_file(source_path, &worktree_path, &lfs_root);
                if should_use_lfs(&relative_path, size) {
                    let pointer = store.put_file(source_path)?;
                    if !same_file {
                        fs::copy(source_path, &worktree_path)?;
                    }
                    lfs_objects.push(TrackedLargeFile {
                        path: relative_path.clone(),
                        oid: pointer.oid.clone(),
                        size_bytes: pointer.size,
                    });
                    encode_pointer(&pointer).into_bytes()
                } else {
                    let bytes = fs::read(source_path)?;
                    if !same_file {
                        fs::write(&worktree_path, &bytes)?;
                    }
                    bytes
                }
            }
        };
        safe_files.push((relative_path, git_bytes));
    }

    let tree_id = write_tree(repo, &safe_files)?;
    let (parents, parent_hash) = match repo.head_id() {
        Ok(id) => {
            let id = id.detach();
            let hash = id.to_hex().to_string();
            (vec![id], Some(hash))
        }
        Err(_) => (Vec::new(), None),
    };
    let summary = if is_milestone {
        format!("{message}\n\nStoa-Milestone: true\n")
    } else {
        message.to_string()
    };
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let time = format!("{seconds} +0000");
    let clean_name = sanitize_actor_field(author_name, "Researcher");
    let clean_email = sanitize_actor_field(author_email, "workspace@stoa.science");
    let signature = signature(&clean_name, &clean_email, &time);
    let commit = repo
        .commit_as(
            signature,
            signature,
            "HEAD",
            summary.as_str(),
            tree_id,
            parents,
        )
        .map_err(|error| Error::Git(error.to_string()))?;
    Ok(Revision {
        commit_hash: commit.detach().to_hex().to_string(),
        parent_hash,
        is_milestone,
        lfs_objects,
    })
}

/// Publish a revision from a directory that is already a workspace.
pub fn publish_revision(
    directory: &Path,
    files: &[SnapshotFile],
    message: &str,
    author_name: &str,
    author_email: &str,
    is_milestone: bool,
) -> Result<Revision> {
    let repo = gix::open(directory).map_err(|error| Error::Git(error.to_string()))?;
    save_snapshot(
        &repo,
        directory,
        files,
        message,
        author_name,
        author_email,
        is_milestone,
    )
}

/// Publish a revision from inline and disk-backed entries.
pub fn publish_revision_entries(
    directory: &Path,
    entries: &[SnapshotEntry],
    message: &str,
    author_name: &str,
    author_email: &str,
    is_milestone: bool,
) -> Result<Revision> {
    let repo = gix::open(directory).map_err(|error| Error::Git(error.to_string()))?;
    save_snapshot_entries(
        &repo,
        directory,
        entries,
        message,
        author_name,
        author_email,
        is_milestone,
    )
}

/// Confirm every LFS pointer in the latest revision has its bytes in the store.
pub fn sync_lfs_objects(directory: &Path) -> Result<Vec<String>> {
    let repo = gix::open(directory).map_err(|error| Error::Git(error.to_string()))?;
    let store = LfsStore::new(directory.join(".git").join("stoa-lfs"));
    let Ok(head) = repo.head_id() else {
        return Ok(Vec::new());
    };
    let tree = repo
        .find_commit(head)
        .map_err(|error| Error::Git(error.to_string()))?
        .tree()
        .map_err(|error| Error::Git(error.to_string()))?;
    let mut recorder = gix::traverse::tree::Recorder::default();
    tree.traverse()
        .breadthfirst(&mut recorder)
        .map_err(|error| Error::Git(error.to_string()))?;
    let mut missing = Vec::new();
    for entry in recorder.records {
        if !entry.mode.is_blob() {
            continue;
        }
        let blob = repo
            .find_blob(entry.oid)
            .map_err(|error| Error::Git(error.to_string()))?;
        if blob.data.len() > MAX_POINTER_BYTES || !blob.data.starts_with(POINTER_HEADER.as_bytes())
        {
            continue;
        }
        let Ok(text) = std::str::from_utf8(&blob.data) else {
            continue;
        };
        if let Ok(pointer) = parse_pointer(text) {
            if !store.contains(&pointer.oid) {
                missing.push(pointer.oid);
            }
        }
    }
    Ok(missing)
}

fn write_tree(repo: &gix::Repository, files: &[(String, Vec<u8>)]) -> Result<gix::ObjectId> {
    let mut root = Node::default();
    for (path, bytes) in files {
        insert_file(&mut root, path, bytes.as_slice())?;
    }
    write_node(repo, &root)
}

#[derive(Default)]
struct Node<'a> {
    files: BTreeMap<String, &'a [u8]>,
    dirs: BTreeMap<String, Node<'a>>,
}

fn insert_file<'a>(node: &mut Node<'a>, path: &str, bytes: &'a [u8]) -> Result<()> {
    let (name, rest) = match path.split_once('/') {
        Some((name, rest)) => (name, Some(rest)),
        None => (path, None),
    };
    if name.is_empty() || name == "." || name == ".." || name == ".git" {
        return Err(Error::UnsafePath(path.to_string()));
    }
    match rest {
        Some(rest) if !rest.is_empty() => {
            let child = node.dirs.entry(name.to_string()).or_default();
            insert_file(child, rest, bytes)
        }
        _ => {
            node.files.insert(name.to_string(), bytes);
            Ok(())
        }
    }
}

fn write_node(repo: &gix::Repository, node: &Node<'_>) -> Result<gix::ObjectId> {
    let mut entries = Vec::with_capacity(node.files.len() + node.dirs.len());
    for (name, bytes) in &node.files {
        let blob = repo
            .write_blob(bytes)
            .map_err(|error| Error::Git(error.to_string()))?;
        entries.push(Entry {
            mode: EntryKind::Blob.into(),
            filename: name.as_str().into(),
            oid: blob.detach(),
        });
    }
    for (name, child) in &node.dirs {
        let tree_id = write_node(repo, child)?;
        entries.push(Entry {
            mode: EntryKind::Tree.into(),
            filename: name.as_str().into(),
            oid: tree_id,
        });
    }
    entries.sort();
    let id = repo
        .write_object(&gix::objs::Tree { entries })
        .map_err(|error| Error::Git(error.to_string()))?;
    Ok(id.detach())
}

fn safe_relative(path: &str) -> Result<PathBuf> {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') || path.contains('\0') {
        return Err(Error::UnsafePath(path.to_string()));
    }
    let relative = PathBuf::from(path);
    for component in relative.components() {
        match component {
            Component::Normal(part) if part != ".git" => {}
            _ => return Err(Error::UnsafePath(path.to_string())),
        }
    }
    Ok(relative)
}

fn is_same_regular_file(source: &Path, target: &Path, lfs_root: &Path) -> bool {
    let Ok(target_meta) = fs::symlink_metadata(target) else {
        return false;
    };
    if !target_meta.file_type().is_file() {
        return false;
    }
    let (Ok(canon_source), Ok(canon_target)) = (fs::canonicalize(source), fs::canonicalize(target))
    else {
        return false;
    };
    if let Ok(canon_lfs) = fs::canonicalize(lfs_root) {
        if canon_source.starts_with(&canon_lfs) {
            return false;
        }
    }
    canon_source == canon_target
}

fn ensure_no_symlinks(root: &Path, relative: &Path) -> Result<()> {
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component);
        if let Ok(meta) = fs::symlink_metadata(&current) {
            if meta.file_type().is_symlink() {
                return Err(Error::UnsafePath(relative.to_string_lossy().to_string()));
            }
        }
    }
    Ok(())
}

fn sanitize_actor_field(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|character| !matches!(character, '<' | '>' | '\r' | '\n' | '\0'))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

fn signature<'a>(name: &'a str, email: &'a str, time: &'a str) -> gix::actor::SignatureRef<'a> {
    gix::actor::SignatureRef {
        name: BStr::new(name),
        email: BStr::new(email),
        time,
    }
}
