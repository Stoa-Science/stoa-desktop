// apps/desktop/src-tauri/src/assemble.rs

use std::fs;
use std::path::Path;

use stoa_vcs_engine::{SnapshotEntry, SnapshotSource};

/// A dataset already copied into the workspace folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetFile {
    pub name: String,
    pub size_bytes: u64,
}

/// Keep workspace folder names inside the app data directory.
pub fn sanitize_slug(slug: &str) -> Result<String, String> {
    let ok = !slug.is_empty()
        && slug.len() <= 80
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--")
        && slug
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-');
    if ok {
        Ok(slug.to_string())
    } else {
        Err("This project does not have a usable workspace name.".into())
    }
}

fn valid_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
}

/// Copy a researcher-selected file into `data/` without sending the bytes across the shell.
pub fn stage_dataset(workspace: &Path, source: &Path) -> Result<DatasetFile, String> {
    let meta = fs::symlink_metadata(source).map_err(|_| "Choose a file to attach.".to_string())?;
    if !meta.file_type().is_file() {
        return Err("Choose a file to attach.".into());
    }
    let name = source
        .file_name()
        .and_then(|value| value.to_str())
        .filter(|value| valid_file_name(value))
        .ok_or_else(|| "That file name cannot be stored.".to_string())?;
    let data_dir = workspace.join("data");
    if let Ok(existing) = fs::symlink_metadata(&data_dir) {
        if existing.file_type().is_symlink() {
            return Err("The dataset folder could not be created.".to_string());
        }
    }
    fs::create_dir_all(&data_dir)
        .map_err(|_| "The dataset folder could not be created.".to_string())?;
    let dest = data_dir.join(name);
    if let Ok(existing) = fs::symlink_metadata(&dest) {
        if existing.file_type().is_symlink() {
            return Err("The dataset could not be attached.".to_string());
        }
    }
    let size =
        fs::copy(source, &dest).map_err(|_| "The dataset could not be attached.".to_string())?;
    Ok(DatasetFile {
        name: name.to_string(),
        size_bytes: size,
    })
}

pub fn read_manuscript(workspace: &Path) -> String {
    let path = workspace.join("manuscript.md");
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return String::new();
    };
    if !meta.file_type().is_file() {
        return String::new();
    }
    fs::read_to_string(path).unwrap_or_default()
}

pub fn list_datasets(workspace: &Path) -> Result<Vec<DatasetFile>, String> {
    let data = workspace.join("data");
    if !data.exists() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    let entries =
        fs::read_dir(&data).map_err(|_| "The dataset list could not be read.".to_string())?;
    for entry in entries {
        let entry = entry.map_err(|_| "The dataset list could not be read.".to_string())?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|_| "The dataset list could not be read.".to_string())?;
        if !meta.file_type().is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if !valid_file_name(name) {
            continue;
        }
        files.push(DatasetFile {
            name: name.to_string(),
            size_bytes: meta.len(),
        });
    }
    files.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(files)
}

/// Manuscript text plus disk-backed dataset entries so large files stream without RAM buffering.
/// `.gitattributes` stays in the snapshot so later revisions keep the same rules.
pub fn snapshot_entries(workspace: &Path, manuscript: &str) -> Result<Vec<SnapshotEntry>, String> {
    let mut entries = Vec::new();
    let attributes = workspace.join(".gitattributes");
    if let Ok(meta) = fs::symlink_metadata(&attributes) {
        if meta.file_type().is_file() {
            let bytes = fs::read(&attributes)
                .map_err(|_| "The workspace could not be saved.".to_string())?;
            entries.push(SnapshotEntry {
                path: ".gitattributes".into(),
                source: SnapshotSource::Inline(bytes),
            });
        }
    }
    entries.push(SnapshotEntry {
        path: "manuscript.md".into(),
        source: SnapshotSource::Inline(manuscript.as_bytes().to_vec()),
    });
    for dataset in list_datasets(workspace)? {
        let path = workspace.join("data").join(&dataset.name);
        entries.push(SnapshotEntry {
            path: format!("data/{}", dataset.name),
            source: SnapshotSource::File(path),
        });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn slug_rejects_paths() {
        assert!(sanitize_slug("../outside").is_err());
        assert!(sanitize_slug("ridge-survey").is_ok());
    }

    #[test]
    fn stage_and_snapshot_include_the_dataset() {
        let workspace = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let file = source.path().join("readings.csv");
        fs::write(&file, b"site,count\nridge,3\n").unwrap();
        fs::write(
            workspace.path().join(".gitattributes"),
            b"*.csv filter=lfs\n",
        )
        .unwrap();

        let staged = stage_dataset(workspace.path(), &file).unwrap();
        assert_eq!(staged.name, "readings.csv");
        let entries = snapshot_entries(workspace.path(), "# Notes\n").unwrap();
        let paths: Vec<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![".gitattributes", "manuscript.md", "data/readings.csv"]
        );
        assert!(matches!(entries[2].source, SnapshotSource::File(_)));
    }
}
