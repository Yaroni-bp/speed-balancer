//! `settings.categories` check (ARCHITECTURE §16.6): first failure wins, params never carry a path
//! or a raw entry.

use std::collections::HashMap;

use super::{BUILTIN, CategoryId, item, item_mut, normalize_ext};
use crate::api::{AppError, Categories, CategoryRejectReason, CategorySettings};
use crate::input::check_save_dir;

/// Most extensions per category.
pub const MAX_EXTENSIONS: usize = 100;
const FIELD: &str = "categories";

/// `invalid_input` {field `categories`, reason, category}.
fn reject(reason: CategoryRejectReason, id: CategoryId) -> AppError {
    AppError::invalid_input(FIELD)
        .with_param("reason", reason.as_str())
        .with_param("category", id.as_str())
}

fn index_param(index: usize) -> i64 {
    i64::try_from(index).unwrap_or(i64::MAX)
}

/// Checks every category in table order and returns the normalized copy the core stores.
pub fn validate(categories: &Categories) -> Result<Categories, AppError> {
    let mut out = categories.clone();
    let mut seen: HashMap<String, CategoryId> = HashMap::new();
    for id in BUILTIN.iter().map(|b| b.id) {
        let normalized = check_one(id, item(&categories.items, id), &mut seen)?;
        item_mut(&mut out.items, id).extensions = normalized;
    }
    Ok(out)
}

/// One category: too many entries, then each entry, then the folder.
fn check_one(
    id: CategoryId,
    settings: &CategorySettings,
    seen: &mut HashMap<String, CategoryId>,
) -> Result<Vec<String>, AppError> {
    if settings.extensions.len() > MAX_EXTENSIONS {
        return Err(reject(CategoryRejectReason::TooMany, id));
    }
    let mut normalized = Vec::with_capacity(settings.extensions.len());
    for (index, raw) in settings.extensions.iter().enumerate() {
        let ext = normalize_ext(raw)
            .filter(|_| id != CategoryId::Other)
            .ok_or_else(|| {
                reject(CategoryRejectReason::InvalidExtension, id)
                    .with_param("index", index_param(index))
            })?;
        if let Some(holder) = seen.get(&ext) {
            return Err(reject(CategoryRejectReason::Duplicate, id)
                .with_param("index", index_param(index))
                .with_param("extension", ext.as_str())
                .with_param("otherCategory", holder.as_str()));
        }
        seen.insert(ext.clone(), id);
        normalized.push(ext);
    }
    if let Some(folder) = &settings.folder {
        check_save_dir(folder).map_err(|_| reject(CategoryRejectReason::InvalidFolder, id))?;
    }
    Ok(normalized)
}
