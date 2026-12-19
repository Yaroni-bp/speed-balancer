//! Bulk actions (L14, ARCHITECTURE §15.3): which states an action applies to, the delete rule and
//! the `ids` limits of `download_bulk`.

use std::collections::HashSet;

use crate::api::{AppError, BulkAction, DownloadId, DownloadState};

/// Most ids one `download_bulk` call may carry (contract: 1..10000).
pub const MAX_IDS: usize = 10_000;

/// Whether `action` applies to an item in `state`; the engine skips the item otherwise.
pub fn applies(state: DownloadState, action: BulkAction) -> bool {
    match action {
        // Probing is a queued item that has just started: the row's pause stops it too.
        BulkAction::Pause => matches!(
            state,
            DownloadState::Queued | DownloadState::Probing | DownloadState::Downloading
        ),
        BulkAction::Resume => state == DownloadState::Paused,
        BulkAction::Remove => true,
    }
}

/// Whether bulk remove deletes the item's partial data. Finished data is user data (A20):
/// `checking` only follows `completed` (ARCHITECTURE §6), so it keeps its files too.
pub fn delete_files(state: DownloadState) -> bool {
    match state {
        DownloadState::Completed | DownloadState::Seeding | DownloadState::Checking => false,
        DownloadState::Queued
        | DownloadState::Probing
        | DownloadState::Downloading
        | DownloadState::Paused
        | DownloadState::Waiting
        | DownloadState::Error => true,
    }
}

/// The ids to process in request order, each once; empty or more than `MAX_IDS` → `invalid_input`.
pub fn unique_ids(ids: &[DownloadId]) -> Result<Vec<DownloadId>, AppError> {
    if ids.is_empty() || ids.len() > MAX_IDS {
        return Err(AppError::invalid_input("ids"));
    }
    let mut seen = HashSet::with_capacity(ids.len());
    Ok(ids
        .iter()
        .filter(|id| seen.insert(id.as_str()))
        .cloned()
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{DownloadBulkReq, ErrorCode};
    use DownloadState::*;

    const ALL: [DownloadState; 9] = [
        Queued,
        Probing,
        Downloading,
        Paused,
        Waiting,
        Checking,
        Completed,
        Error,
        Seeding,
    ];

    #[test]
    fn applies_table_for_every_state_and_action() {
        for state in ALL {
            let pause = matches!(state, Queued | Probing | Downloading);
            assert_eq!(applies(state, BulkAction::Pause), pause, "pause {state:?}");
            let resume = state == Paused;
            assert_eq!(
                applies(state, BulkAction::Resume),
                resume,
                "resume {state:?}"
            );
            assert!(applies(state, BulkAction::Remove), "remove {state:?}");
        }
    }

    #[test]
    fn finished_data_is_never_deleted_partial_data_always_is() {
        for state in [Completed, Seeding, Checking] {
            assert!(!delete_files(state), "{state:?} must keep its files");
        }
        for state in [Queued, Probing, Downloading, Paused, Error, Waiting] {
            assert!(delete_files(state), "{state:?} must lose its partial file");
        }
    }

    #[test]
    fn ids_are_deduplicated_in_order_and_limited() {
        let ids = ["b", "a", "b", "c", "a"].map(String::from);
        assert_eq!(unique_ids(&ids).unwrap(), ["b", "a", "c"].map(String::from));
        let max: Vec<String> = (0..MAX_IDS).map(|i| i.to_string()).collect();
        assert_eq!(unique_ids(&max).unwrap().len(), MAX_IDS);
        let too_many: Vec<String> = (0..=MAX_IDS).map(|i| i.to_string()).collect();
        for bad in [&too_many[..], &[]] {
            let err = unique_ids(bad).unwrap_err();
            assert_eq!(err, AppError::invalid_input("ids"));
            assert_eq!(err.code, ErrorCode::InvalidInput);
        }
    }

    #[test]
    fn request_has_no_file_deletion_field() {
        let ok = serde_json::json!({"ids": ["a"], "action": "remove"});
        assert!(serde_json::from_value::<DownloadBulkReq>(ok).is_ok());
        let extra = serde_json::json!({"ids": ["a"], "action": "remove", "deleteFiles": false});
        assert!(serde_json::from_value::<DownloadBulkReq>(extra).is_err());
    }
}
