//! Icons for one list (R47): one blocking task off the runtime, a 3 s budget for the whole list, entries
//! past it stay `null`. Computed results are cached by D31 key.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sb_core::api::ExcludedApp;
use sb_core::exclusions::{ExclusionKey, icon_data_url, normalize};

use crate::platform::AppsPlatform;

/// Every icon of one list arrives within this budget.
const ICON_BUDGET: Duration = Duration::from_secs(3);
/// The cache is cleared when it grows past this (200 listed + 500 "Add app" entries fit).
const MAX_CACHED: usize = 1024;

/// One row to show: identity, path and file name.
pub(super) struct Row {
    pub key: ExclusionKey,
    pub path: String,
    pub name: String,
}

type Slots = Arc<Mutex<Vec<Option<Option<String>>>>>;

#[derive(Default)]
pub(super) struct IconCache {
    urls: Mutex<HashMap<ExclusionKey, Option<String>>>,
}

impl IconCache {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<ExclusionKey, Option<String>>> {
        self.urls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Rows → `ExcludedApp` with icons from the cache or the platform, within the budget.
    pub async fn fill(&self, apps: &Arc<dyn AppsPlatform>, rows: Vec<Row>) -> Vec<ExcludedApp> {
        let cached: Vec<Option<Option<String>>> = {
            let map = self.map();
            rows.iter().map(|r| map.get(&r.key).cloned()).collect()
        };
        let todo: Vec<(usize, String)> = rows
            .iter()
            .enumerate()
            .filter(|(i, row)| cached[*i].is_none() && normalize(&row.path).is_some())
            .map(|(i, row)| (i, row.path.clone()))
            .collect();
        let fresh = extract(apps.clone(), todo, rows.len()).await;
        self.remember(&rows, &fresh);
        rows.into_iter()
            .zip(cached.into_iter().zip(fresh))
            .map(|(row, (old, new))| ExcludedApp {
                path: row.path,
                name: row.name,
                icon: old.or(new).flatten(),
            })
            .collect()
    }

    fn remember(&self, rows: &[Row], fresh: &[Option<Option<String>>]) {
        let mut map = self.map();
        if map.len() > MAX_CACHED {
            map.clear();
        }
        for (row, url) in rows.iter().zip(fresh) {
            if let Some(url) = url {
                map.insert(row.key.clone(), url.clone());
            }
        }
    }
}

/// `Some(url)` per computed slot; `None` for slots the budget did not reach.
async fn extract(
    apps: Arc<dyn AppsPlatform>,
    todo: Vec<(usize, String)>,
    len: usize,
) -> Vec<Option<Option<String>>> {
    if todo.is_empty() {
        return vec![None; len];
    }
    let slots: Slots = Arc::new(Mutex::new(vec![None; len]));
    let deadline = Instant::now() + ICON_BUDGET;
    let writer = slots.clone();
    let task = tokio::task::spawn_blocking(move || {
        for (i, path) in todo {
            if Instant::now() >= deadline {
                break;
            }
            let url = apps
                .exe_icon_png(Path::new(&path))
                .and_then(|png| icon_data_url(&png));
            writer.lock().unwrap_or_else(PoisonError::into_inner)[i] = Some(url);
        }
    });
    let finished = tokio::time::timeout(ICON_BUDGET, task).await.is_ok();
    if !finished {
        tracing::debug!("icon budget reached; remaining icons are null");
    }
    slots.lock().unwrap_or_else(PoisonError::into_inner).clone()
}
