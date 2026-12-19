//! `YYYY-MM-DD` text of a `LocalDate`, the one form every store file uses (caps.json, usage.json).

use super::LocalDate;

/// `YYYY-MM-DD`.
const DATE_TEXT_LEN: usize = 10;
/// Byte offsets of the two `-` in `YYYY-MM-DD`; every other byte is an ASCII digit.
const SEPARATORS: [usize; 2] = [4, 7];

pub fn format_date(d: LocalDate) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// Strict `YYYY-MM-DD` (widths 4-2-2, ASCII digits only, no sign) that names a real calendar day.
pub fn parse_date(text: &str) -> Option<LocalDate> {
    if !has_date_shape(text.as_bytes()) {
        return None;
    }
    let date = LocalDate {
        year: text[..4].parse().ok()?,
        month: text[5..7].parse().ok()?,
        day: text[8..].parse().ok()?,
    };
    let real = (1..=12).contains(&date.month) && LocalDate::from_days(date.to_days()) == date;
    real.then_some(date)
}

fn has_date_shape(bytes: &[u8]) -> bool {
    bytes.len() == DATE_TEXT_LEN
        && bytes.iter().enumerate().all(|(at, byte)| {
            if SEPARATORS.contains(&at) {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}
