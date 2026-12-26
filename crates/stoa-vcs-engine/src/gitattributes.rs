// crates/stoa-vcs-engine/src/gitattributes.rs

/// Extensions that always travel through Git LFS.
/// The list is intentionally broad: microscopy, sequencing, models, and field recordings.
pub const LFS_EXTENSIONS: &[&str] = &[
    "bam", "fastq", "fq", "fasta", "fa", "vcf", "tif", "tiff", "png", "jpg", "jpeg", "webp", "zip",
    "gz", "h5", "hdf5", "pt", "onnx", "parquet", "feather", "nc", "nii", "mp4", "wav", "pdf",
    "csv", "tsv",
];

/// Files at least this large are stored as LFS objects even when the extension is ordinary.
pub const LFS_SIZE_THRESHOLD: u64 = 5_000_000;

/// Canonical `.gitattributes` body managed by the engine, not by a researcher.
pub fn attributes_body() -> String {
    let mut lines =
        vec!["# Managed by the Stoa workspace. Large research files use Git LFS.".to_string()];
    for extension in LFS_EXTENSIONS {
        lines.push(format!("*.{extension} filter=lfs diff=lfs merge=lfs -text"));
    }
    lines.push(String::new());
    lines.join("\n")
}

/// Decide whether a worktree file should be stored as an LFS pointer.
pub fn should_use_lfs(relative_path: &str, size_bytes: u64) -> bool {
    if relative_path == ".gitattributes" {
        return false;
    }
    if size_bytes >= LFS_SIZE_THRESHOLD {
        return true;
    }
    let extension = relative_path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    LFS_EXTENSIONS.contains(&extension.as_str())
}
