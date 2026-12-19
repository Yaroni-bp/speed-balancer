//! Safe Windows file names from untrusted sources (servers, torrents) and collision-free suggestions.

mod decode;
mod path;
#[cfg(test)]
mod tests;

pub use decode::{decode_ext_value, from_content_disposition, from_url_path};
pub use path::{check_relative_path, join_name, unique_name};

/// Longest name we produce, in UTF-16 code units (Windows counts names that way).
pub const MAX_NAME_UTF16: usize = 200;
/// Used when nothing usable is left after sanitizing.
pub const FALLBACK_NAME: &str = "download";
/// An extension longer than this is not worth keeping when a name is shortened.
const MAX_KEPT_EXT_UTF16: usize = 20;

const RESERVED_NAMES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
/// Bidi controls can make `exe.txt` render as `txt.exe`.
const BIDI_CONTROLS: [char; 11] = [
    '\u{200E}', '\u{200F}', '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}',
    '\u{2067}', '\u{2068}', '\u{2069}',
];

/// Turns any string into one safe path component. Input must already be decoded once
/// (see `decode_ext_value`); this function never percent-decodes.
pub fn sanitize(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let replaced: String = base.chars().map(safe_char).collect();
    let trimmed = trim_name(&replaced);
    let named = if is_reserved(trimmed) {
        format!("_{trimmed}")
    } else {
        trimmed.to_owned()
    };
    let short = truncate_keep_ext(&named, MAX_NAME_UTF16);
    match trim_name(&short) {
        "" => FALLBACK_NAME.to_owned(),
        done => done.to_owned(),
    }
}

fn safe_char(c: char) -> char {
    let forbidden = matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*');
    if forbidden || c.is_control() || BIDI_CONTROLS.contains(&c) {
        '_'
    } else {
        c
    }
}

/// Windows drops trailing dots and spaces; leading spaces only confuse users.
fn trim_name(name: &str) -> &str {
    name.trim_end_matches(['.', ' ']).trim_start_matches(' ')
}

/// DOS device names, with any extension (`con.txt`, `COM¹.log`, `nul .x`).
pub(crate) fn is_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let upper = stem.trim_end_matches(' ').to_ascii_uppercase();
    if RESERVED_NAMES.contains(&upper.as_str()) {
        return true;
    }
    let mut chars = upper.chars();
    let prefix: String = chars.by_ref().take(3).collect();
    let numbered = matches!(
        (chars.next(), chars.next()),
        (Some('0'..='9' | '¹' | '²' | '³'), None)
    );
    (prefix == "COM" || prefix == "LPT") && numbered
}

pub(crate) fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// Longest prefix of `s` that fits in `max` UTF-16 units, cut at a char boundary.
pub(crate) fn take_utf16(s: &str, max: usize) -> &str {
    let mut used = 0;
    for (i, c) in s.char_indices() {
        used += c.len_utf16();
        if used > max {
            return &s[..i];
        }
    }
    s
}

/// Splits `name.ext` into (`name`, `.ext`); a leading dot is part of the stem.
pub fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    }
}

fn truncate_keep_ext(name: &str, max: usize) -> String {
    if utf16_len(name) <= max {
        return name.to_owned();
    }
    let (stem, ext) = split_ext(name);
    let ext_len = utf16_len(ext);
    if ext.is_empty() || ext_len > MAX_KEPT_EXT_UTF16 {
        return take_utf16(name, max).to_owned();
    }
    format!("{}{ext}", take_utf16(stem, max - ext_len))
}
