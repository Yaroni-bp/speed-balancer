//! Download categories (L09, ARCHITECTURE §16.6): the built-in table, `classify`, `normalize_ext`,
//! `validate` and `category_dir`. Pure string work: no name or folder here ever touches the disk.

mod table;
#[cfg(test)]
mod tests;
mod validate;

pub use crate::api::CategoryId;
use crate::api::{Categories, CategoryItems, CategorySettings};
pub use table::{BUILTIN, Builtin, builtin};
pub use validate::validate;

/// Longest accepted extension (`[a-z0-9]{1,10}`).
pub const MAX_EXT_LEN: usize = 10;

/// One leading `.` stripped, ASCII-lowercased, then `[a-z0-9]{1,10}`; anything else is `None`.
pub fn normalize_ext(raw: &str) -> Option<String> {
    let ext = raw.strip_prefix('.').unwrap_or(raw).to_ascii_lowercase();
    let valid = (1..=MAX_EXT_LEN).contains(&ext.len())
        && ext
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    valid.then_some(ext)
}

/// The category of a (possibly hostile) file or torrent path, by its extension only: the text
/// after the last `/` or `\`, then after its last `.`; first matching list in table order, else `other`.
pub fn classify(file_name: &str, lists: &Categories) -> CategoryId {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or_default();
    let Some((stem, ext)) = base.rsplit_once('.') else {
        return CategoryId::Other;
    };
    if stem.is_empty() {
        return CategoryId::Other;
    }
    let Some(ext) = normalize_ext(ext) else {
        return CategoryId::Other;
    };
    BUILTIN
        .iter()
        .map(|b| b.id)
        .find(|id| item(&lists.items, *id).extensions.contains(&ext))
        .unwrap_or(CategoryId::Other)
}

/// Where items of `id` go: a set `folder` as is (already validated), else `download_dir` with one
/// trailing separator trimmed + `\` + the table folder name. Never built from a file name.
pub fn category_dir(download_dir: &str, id: CategoryId, folder: Option<&str>) -> String {
    if let Some(folder) = folder {
        return folder.to_owned();
    }
    let base = download_dir
        .strip_suffix(['\\', '/'])
        .unwrap_or(download_dir);
    format!("{base}\\{}", builtin(id).folder)
}

/// The settings of `id` (the struct has one named field per id).
pub fn item(items: &CategoryItems, id: CategoryId) -> &CategorySettings {
    match id {
        CategoryId::Video => &items.video,
        CategoryId::Audio => &items.audio,
        CategoryId::Images => &items.images,
        CategoryId::Documents => &items.documents,
        CategoryId::Archives => &items.archives,
        CategoryId::Programs => &items.programs,
        CategoryId::Other => &items.other,
    }
}

/// Mutable form of `item`.
pub fn item_mut(items: &mut CategoryItems, id: CategoryId) -> &mut CategorySettings {
    match id {
        CategoryId::Video => &mut items.video,
        CategoryId::Audio => &mut items.audio,
        CategoryId::Images => &mut items.images,
        CategoryId::Documents => &mut items.documents,
        CategoryId::Archives => &mut items.archives,
        CategoryId::Programs => &mut items.programs,
        CategoryId::Other => &mut items.other,
    }
}

/// The wire string of `id`; kept so the engine call sites stay as they are.
pub fn id_str(id: CategoryId) -> &'static str {
    id.as_str()
}
