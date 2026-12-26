// crates/stoa-vcs-engine/src/lib.rs
//! Hidden Git and Git LFS engine. Callers save a draft or publish a revision.
//! They never see a Git prompt.

mod batch;
mod error;
mod gitattributes;
mod http;
mod pointer;
mod remote;
mod store;
mod workspace;

pub use batch::{plan_batch, BatchRequest, BatchResponse};
pub use error::{Error, Result};
pub use gitattributes::{attributes_body, should_use_lfs, LFS_EXTENSIONS, LFS_SIZE_THRESHOLD};
pub use http::{router, store_for_project, MAX_UPLOAD_BYTES};
pub use pointer::{
    encode_pointer, is_canonical_oid, is_valid_oid, parse_pointer, pointer_for_bytes, sha256_hex,
    LfsPointer, MAX_POINTER_BYTES, POINTER_HEADER,
};
pub use remote::{
    publish_workspace_artifacts, RemoteArtifactSpec, RemotePublishConfig, RemotePublishReport,
    RemotePublishRequest,
};
pub use store::LfsStore;
pub use workspace::{
    init_workspace, publish_revision, publish_revision_entries, save_snapshot,
    save_snapshot_entries, sync_lfs_objects, Revision, SnapshotEntry, SnapshotFile, SnapshotSource,
    TrackedLargeFile,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn pointer_round_trip() {
        let pointer = pointer_for_bytes(b"microscopy");
        let text = encode_pointer(&pointer);
        assert_eq!(parse_pointer(&text).unwrap(), pointer);
    }

    #[test]
    fn large_unknown_extension_uses_lfs() {
        assert!(should_use_lfs("notes/field.bin", LFS_SIZE_THRESHOLD));
        assert!(!should_use_lfs("manuscript.md", 20));
        assert!(should_use_lfs("plate.tif", 10));
    }

    #[test]
    fn snapshot_tracks_a_dataset_as_lfs_and_keeps_history() {
        let directory = tempfile::tempdir().unwrap();
        let first = init_workspace(directory.path()).unwrap();
        assert_eq!(first.commit_hash.len(), 40);
        assert!(directory.path().join(".gitattributes").is_file());

        let second = publish_revision(
            directory.path(),
            &[
                SnapshotFile {
                    path: "manuscript.md".into(),
                    bytes: b"# Field notes\n\nThe plot was quiet.".to_vec(),
                },
                SnapshotFile {
                    path: "data/plate.tif".into(),
                    bytes: b"not-a-real-tiff-but-tracked".to_vec(),
                },
            ],
            "Save the first field notes",
            "Ada Researcher",
            "ada@example.org",
            true,
        )
        .unwrap();
        assert_ne!(first.commit_hash, second.commit_hash);
        assert_eq!(first.parent_hash, None);
        assert_eq!(
            second.parent_hash.as_deref(),
            Some(first.commit_hash.as_str())
        );
        assert!(second.is_milestone);
        assert!(second
            .lfs_objects
            .iter()
            .any(|object| object.path == "data/plate.tif"));
        assert!(directory.path().join("data/plate.tif").is_file());

        let repo = gix::open(directory.path()).unwrap();
        let blob = repo
            .head_commit()
            .unwrap()
            .tree()
            .unwrap()
            .lookup_entry_by_path("data/plate.tif")
            .unwrap()
            .expect("dataset entry")
            .object()
            .unwrap();
        let text = String::from_utf8(blob.data.clone()).unwrap();
        let pointer = parse_pointer(&text).unwrap();
        let stored = fs::read(
            directory
                .path()
                .join(".git/stoa-lfs")
                .join(&pointer.oid[..2])
                .join(&pointer.oid[2..4])
                .join(&pointer.oid),
        )
        .unwrap();
        assert_eq!(stored, b"not-a-real-tiff-but-tracked");
        assert!(sync_lfs_objects(directory.path()).unwrap().is_empty());
    }

    #[test]
    fn symlinked_workspace_directory_still_opens() {
        let parent = tempfile::tempdir().unwrap();
        let real = parent.path().join("real");
        fs::create_dir(&real).unwrap();
        let link = parent.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let revision = init_workspace(&link).unwrap();
        assert_eq!(revision.commit_hash.len(), 40);
        assert!(real.join(".git").is_dir());

        let saved = publish_revision(
            &link,
            &[SnapshotFile {
                path: "manuscript.md".into(),
                bytes: b"# Notes\n".to_vec(),
            }],
            "Save through the link",
            "Ada\nResearcher",
            "ada@example.org\r\n",
            false,
        )
        .unwrap();
        assert_ne!(saved.commit_hash, revision.commit_hash);
        let repo = gix::open(&link).unwrap();
        let commit = repo.head_commit().unwrap();
        let author = commit.author().unwrap();
        assert_eq!(author.name.to_string(), "AdaResearcher");
        assert_eq!(author.email.to_string(), "ada@example.org");
    }

    #[test]
    fn rejects_parent_paths() {
        let directory = tempfile::tempdir().unwrap();
        init_workspace(directory.path()).unwrap();
        let error = publish_revision(
            directory.path(),
            &[SnapshotFile {
                path: "../outside.md".into(),
                bytes: b"no".to_vec(),
            }],
            "bad",
            "Ada",
            "ada@example.org",
            false,
        );
        assert!(error.is_err());
    }

    #[test]
    fn batch_offers_upload_only_when_missing() {
        let directory = tempfile::tempdir().unwrap();
        let store = LfsStore::new(directory.path());
        let pointer = store.put(b"weights").unwrap();
        let request = BatchRequest {
            operation: "download".into(),
            transfers: vec!["basic".into()],
            objects: vec![crate::batch::BatchObjectIn {
                oid: pointer.oid.clone(),
                size: pointer.size,
            }],
        };
        let response = plan_batch(&store, "http://127.0.0.1:8080", &request);
        assert_eq!(response.transfer, "basic");
        assert!(response.objects[0]
            .actions
            .as_ref()
            .unwrap()
            .download
            .is_some());
    }

    /// About 50 MB, generated here. The bytes are not part of the source tree.
    #[test]
    fn fifty_megabyte_dataset_is_stored_as_an_lfs_pointer() {
        const SIZE: usize = 50 * 1000 * 1000;
        let directory = tempfile::tempdir().unwrap();
        init_workspace(directory.path()).unwrap();
        let bytes = vec![0x5Au8; SIZE];
        let digest = sha256_hex(&bytes);
        let revision = publish_revision(
            directory.path(),
            &[
                SnapshotFile {
                    path: "manuscript.md".into(),
                    bytes: b"# Field survey\n\nReadings from the ridge.".to_vec(),
                },
                SnapshotFile {
                    path: "data/field-survey.bin".into(),
                    bytes,
                },
            ],
            "Save the ridge survey",
            "Ada Researcher",
            "ada@example.org",
            false,
        )
        .unwrap();

        let tracked = revision
            .lfs_objects
            .iter()
            .find(|object| object.path == "data/field-survey.bin")
            .expect("dataset tracked");
        assert_eq!(tracked.size_bytes, SIZE as u64);
        assert_eq!(tracked.oid, digest);

        let repo = gix::open(directory.path()).unwrap();
        let blob = repo
            .head_commit()
            .unwrap()
            .tree()
            .unwrap()
            .lookup_entry_by_path("data/field-survey.bin")
            .unwrap()
            .expect("dataset entry")
            .object()
            .unwrap();
        assert!(blob.data.len() < 512);
        let pointer = parse_pointer(&String::from_utf8(blob.data.clone()).unwrap()).unwrap();
        assert_eq!(pointer.oid, tracked.oid);
        assert_eq!(pointer.size, SIZE as u64);

        let stored_path = directory
            .path()
            .join(".git/stoa-lfs")
            .join(&pointer.oid[..2])
            .join(&pointer.oid[2..4])
            .join(&pointer.oid);
        let stored = fs::read(&stored_path).unwrap();
        assert_eq!(stored.len(), SIZE);
        assert_eq!(sha256_hex(&stored), pointer.oid);
        assert_eq!(
            fs::metadata(directory.path().join("data/field-survey.bin"))
                .unwrap()
                .len(),
            SIZE as u64
        );
        assert!(sync_lfs_objects(directory.path()).unwrap().is_empty());
    }

    #[test]
    fn store_and_batch_reject_non_hex_and_traversal_oids() {
        let directory = tempfile::tempdir().unwrap();
        let store = LfsStore::new(directory.path());
        assert!(!store.contains("é"));
        assert!(!store.contains("/etc/passwd"));
        assert!(!store.contains("../../outside"));
        assert!(store.get("é").is_err());
        assert!(store.get("/etc/passwd").is_err());
        assert!(store_for_project(directory.path(), "../escape").is_err());
        assert!(store_for_project(directory.path(), "project-1").is_ok());

        let request = BatchRequest {
            operation: "download".into(),
            transfers: vec!["basic".into()],
            objects: vec![crate::batch::BatchObjectIn {
                oid: "../escape".into(),
                size: 10,
            }],
        };
        let response = plan_batch(&store, "http://127.0.0.1:8080", &request);
        assert_eq!(response.objects[0].error.as_ref().unwrap().code, 422);
    }

    #[tokio::test]
    async fn http_router_validates_oids_and_round_trips_objects() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use http_body_util::BodyExt;
        use tower::ServiceExt;

        let directory = tempfile::tempdir().unwrap();
        let app = router(LfsStore::new(directory.path()), "http://127.0.0.1:8080");
        let payload = b"field-recording-bytes";
        let oid = sha256_hex(payload);

        let bad_verify = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/objects/not-a-valid-oid/verify")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_verify.status(), StatusCode::BAD_REQUEST);

        let put = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!("/objects/{oid}"))
                    .body(Body::from(&payload[..]))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(put.status(), StatusCode::OK);

        let get = app
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(format!("/objects/{oid}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(get.status(), StatusCode::OK);
        let downloaded = get.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&downloaded[..], payload);
    }

    #[test]
    fn put_file_streams_repairs_truncated_object_and_rejects_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let store = LfsStore::new(dir.path().join("lfs"));
        let source = dir.path().join("dataset.bin");
        let payload = vec![0x42u8; 200_000];
        fs::write(&source, &payload).unwrap();

        let first = store.put_file(&source).unwrap();
        assert_eq!(first.size, payload.len() as u64);
        assert_eq!(first.oid, sha256_hex(&payload));
        assert_eq!(store.get(&first.oid).unwrap(), payload);

        // Corrupt existing stored object to a truncated file; put_file must repair it.
        let stored_path = store.checked_path_for(&first.oid).unwrap();
        fs::write(&stored_path, b"truncated").unwrap();
        let repaired = store.put_file(&source).unwrap();
        assert_eq!(repaired, first);
        assert_eq!(store.get(&first.oid).unwrap(), payload);

        // Symlinked source files are rejected.
        let link = dir.path().join("dataset-link.bin");
        std::os::unix::fs::symlink(&source, &link).unwrap();
        assert!(store.put_file(&link).is_err());
    }

    #[test]
    fn publish_revision_entries_streams_staged_worktree_file_in_place() {
        let dir = tempfile::tempdir().unwrap();
        init_workspace(dir.path()).unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();
        let staged_path = data_dir.join("spectra.tif");
        let payload = vec![0x7Au8; 160_000];
        fs::write(&staged_path, &payload).unwrap();
        let expected_oid = sha256_hex(&payload);

        let revision = publish_revision_entries(
            dir.path(),
            &[
                SnapshotEntry {
                    path: "manuscript.md".into(),
                    source: SnapshotSource::Inline(b"# Spectra\n".to_vec()),
                },
                SnapshotEntry {
                    path: "data/spectra.tif".into(),
                    source: SnapshotSource::File(staged_path.clone()),
                },
            ],
            "Publish streamed spectra",
            "Ada Researcher",
            "ada@example.org",
            true,
        )
        .unwrap();

        assert!(revision.is_milestone);
        assert_eq!(revision.lfs_objects.len(), 1);
        assert_eq!(revision.lfs_objects[0].oid, expected_oid);
        assert_eq!(revision.lfs_objects[0].size_bytes, payload.len() as u64);
        assert_eq!(fs::read(&staged_path).unwrap(), payload);
        assert!(sync_lfs_objects(dir.path()).unwrap().is_empty());
    }
}
