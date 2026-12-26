// crates/stoa-vcs-engine/src/batch.rs

use serde::{Deserialize, Serialize};

use crate::pointer::is_canonical_oid;
use crate::store::LfsStore;

/// Git LFS Batch API request (`POST /objects/batch`).
#[derive(Debug, Clone, Deserialize)]
pub struct BatchRequest {
    pub operation: String,
    #[serde(default)]
    pub transfers: Vec<String>,
    pub objects: Vec<BatchObjectIn>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BatchObjectIn {
    pub oid: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BatchResponse {
    pub transfer: &'static str,
    pub objects: Vec<BatchObjectOut>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BatchObjectOut {
    pub oid: String,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<BatchActions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<BatchError>,
}

impl BatchObjectOut {
    fn unchanged(object: &BatchObjectIn) -> Self {
        Self {
            oid: object.oid.clone(),
            size: object.size,
            actions: None,
            error: None,
        }
    }

    fn with_actions(object: &BatchObjectIn, actions: BatchActions) -> Self {
        Self {
            oid: object.oid.clone(),
            size: object.size,
            actions: Some(actions),
            error: None,
        }
    }

    fn with_error(object: &BatchObjectIn, code: u16, message: &'static str) -> Self {
        Self {
            oid: object.oid.clone(),
            size: object.size,
            actions: None,
            error: Some(BatchError { code, message }),
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BatchActions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload: Option<BatchAction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download: Option<BatchAction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verify: Option<BatchAction>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BatchAction {
    pub href: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BatchError {
    pub code: u16,
    pub message: &'static str,
}

/// Plan a basic-transfer batch response from what the local store already has.
pub fn plan_batch(store: &LfsStore, base_url: &str, request: &BatchRequest) -> BatchResponse {
    let basic_supported =
        request.transfers.is_empty() || request.transfers.iter().any(|item| item == "basic");
    let base = base_url.trim_end_matches('/');
    let objects = request
        .objects
        .iter()
        .map(|object| {
            if !basic_supported {
                return BatchObjectOut::with_error(object, 422, "unsupported transfer adapter");
            }
            plan_object(store, base, &request.operation, object)
        })
        .collect();
    BatchResponse {
        transfer: "basic",
        objects,
    }
}

fn plan_object(
    store: &LfsStore,
    base: &str,
    operation: &str,
    object: &BatchObjectIn,
) -> BatchObjectOut {
    if !is_canonical_oid(&object.oid) {
        return BatchObjectOut::with_error(object, 422, "invalid object oid");
    }
    let href = format!("{base}/objects/{}", object.oid);
    let present = store.contains(&object.oid);
    match operation {
        "download" if present => BatchObjectOut::with_actions(
            object,
            BatchActions {
                upload: None,
                download: Some(BatchAction { href }),
                verify: None,
            },
        ),
        "download" => BatchObjectOut::with_error(object, 404, "object not found"),
        "upload" if present => BatchObjectOut::unchanged(object),
        "upload" => BatchObjectOut::with_actions(
            object,
            BatchActions {
                upload: Some(BatchAction { href: href.clone() }),
                download: None,
                verify: Some(BatchAction {
                    href: format!("{href}/verify"),
                }),
            },
        ),
        _ => BatchObjectOut::with_error(object, 422, "unsupported operation"),
    }
}
