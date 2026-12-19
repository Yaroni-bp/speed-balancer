//! Id text shapes shared by the app, the helper and winnet: session/download UUIDs and adapter GUIDs.

#[cfg(test)]
mod tests;

/// Hyphen positions of the 8-4-4-4-12 text form (UUID and bare GUID alike).
const HYPHENS: [usize; 4] = [8, 13, 18, 23];
/// 8-4-4-4-12 text without braces.
const HYPHENATED_LEN: usize = 36;
const HEX_DIGITS: usize = 32;

/// Lowercase hyphenated UUID text; ids from outside are checked with this before they become file names.
pub fn is_uuid(text: &str) -> bool {
    text.len() == HYPHENATED_LEN
        && text.char_indices().all(|(i, c)| {
            if HYPHENS.contains(&i) {
                c == '-'
            } else {
                c.is_ascii_digit() || ('a'..='f').contains(&c)
            }
        })
}

/// A GUID with or without braces, any case, as one number in textual field order (what Windows
/// APIs and tun-rs expect).
pub fn parse_guid(text: &str) -> Option<u128> {
    let bare = text
        .strip_prefix('{')
        .and_then(|t| t.strip_suffix('}'))
        .unwrap_or(text);
    let hex: String = bare.split('-').collect();
    let well_formed = bare.len() == HYPHENATED_LEN
        && hex.len() == HEX_DIGITS
        && hex.bytes().all(|b| b.is_ascii_hexdigit());
    well_formed
        .then(|| u128::from_str_radix(&hex, 16).ok())
        .flatten()
}
