//! The built-in category table (ARCHITECTURE §16.6): data only. Folder names are fixed English, never
//! translated, so a language switch never moves folders.

use crate::api::CategoryId;

/// One built-in category: its id, folder name under `downloadDir` and default extension list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Builtin {
    pub id: CategoryId,
    pub folder: &'static str,
    pub extensions: &'static [&'static str],
}

/// Fixed order everywhere (validation, menus) = this order; `other` is the fallback and has no list.
pub const BUILTIN: [Builtin; 7] = [
    Builtin {
        id: CategoryId::Video,
        folder: "Video",
        extensions: &[
            "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "3gp", "ts",
            "m2ts", "vob", "ogv",
        ],
    },
    Builtin {
        id: CategoryId::Audio,
        folder: "Audio",
        extensions: &[
            "mp3", "flac", "wav", "aac", "ogg", "oga", "m4a", "wma", "opus", "aiff", "ape", "mid",
            "midi",
        ],
    },
    Builtin {
        id: CategoryId::Images,
        folder: "Images",
        extensions: &[
            "jpg", "jpeg", "png", "gif", "bmp", "webp", "tif", "tiff", "svg", "heic", "heif",
            "ico", "psd", "raw",
        ],
    },
    Builtin {
        id: CategoryId::Documents,
        folder: "Documents",
        extensions: &[
            "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "txt",
            "csv", "epub", "djvu", "fb2", "md",
        ],
    },
    Builtin {
        id: CategoryId::Archives,
        folder: "Archives",
        extensions: &[
            "zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz", "zst", "lz", "lzma", "cab", "iso",
            "img",
        ],
    },
    Builtin {
        id: CategoryId::Programs,
        folder: "Programs",
        extensions: &[
            "exe",
            "msi",
            "msix",
            "msixbundle",
            "appx",
            "appxbundle",
            "bat",
            "cmd",
            "ps1",
            "apk",
            "jar",
            "dmg",
            "deb",
            "rpm",
        ],
    },
    Builtin {
        id: CategoryId::Other,
        folder: "Other",
        extensions: &[],
    },
];

/// The table row of `id` (the `CategoryId` variant order is the table order).
pub fn builtin(id: CategoryId) -> &'static Builtin {
    &BUILTIN[id as usize]
}
