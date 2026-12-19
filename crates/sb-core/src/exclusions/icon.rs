//! `ExcludedApp.icon`: a PNG of at most 32 × 32 as a `data:` URL of at most 16 KiB (R47).

const PREFIX: &str = "data:image/png;base64,";
/// Largest data URL handed to the UI.
pub const MAX_ICON_URL_BYTES: usize = 16 * 1024;
/// Largest icon side in pixels.
pub const MAX_ICON_SIDE: u32 = 32;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
/// Signature (8) + IHDR length (4) + type (4) + width (4) + height (4).
const IHDR_END: usize = 24;
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `None` unless `png` starts with a PNG IHDR of 1..=32 px per side and the URL fits 16 KiB.
pub fn icon_data_url(png: &[u8]) -> Option<String> {
    let (width, height) = png_size(png)?;
    let fits = (1..=MAX_ICON_SIDE).contains(&width) && (1..=MAX_ICON_SIDE).contains(&height);
    let url_len = PREFIX.len() + png.len().div_ceil(3) * 4;
    if !fits || url_len > MAX_ICON_URL_BYTES {
        return None;
    }
    let mut url = String::with_capacity(url_len);
    url.push_str(PREFIX);
    base64_into(png, &mut url);
    Some(url)
}

fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let head = png.get(..IHDR_END)?;
    if &head[..8] != PNG_SIGNATURE || &head[12..16] != b"IHDR" {
        return None;
    }
    let side = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    Some((side(16), side(20)))
}

/// Standard base64 with `=` padding (no crate for it in STACK).
fn base64_into(bytes: &[u8], out: &mut String) {
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            let pad = i > chunk.len();
            let sextet = (n >> (18 - 6 * i)) & 0x3f;
            out.push(if pad {
                '='
            } else {
                char::from(B64[sextet as usize])
            });
        }
    }
}
