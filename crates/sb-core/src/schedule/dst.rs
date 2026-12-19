//! Local minute → epoch ms over any zone conversion (D19): a DST-gap minute maps to the next valid
//! minute, a repeated minute to its first occurrence. winnet plugs in the Win32 conversions.

use super::{LocalDateTime, MS_PER_MINUTE};

/// The longest DST jump in use is one hour; two give slack when walking out of a gap.
const MAX_GAP_MINUTES: i64 = 120;
/// Overlap check: the repeated hour after a DST end.
const DST_SHIFT_MS: i64 = 60 * MS_PER_MINUTE;

/// `utc_of` converts a local minute to epoch ms (either occurrence, any answer for a gap minute);
/// `local_of` converts back. `Ok(None)` when no valid minute lies within two hours.
pub fn resolve_local<E>(
    local: LocalDateTime,
    utc_of: impl Fn(LocalDateTime) -> Result<i64, E>,
    local_of: impl Fn(i64) -> Result<LocalDateTime, E>,
) -> Result<Option<i64>, E> {
    for step in 0..=MAX_GAP_MINUTES {
        let wanted = local.plus_minutes(step);
        let utc = utc_of(wanted)?;
        if local_of(utc)? != wanted {
            continue;
        }
        let earlier = utc - DST_SHIFT_MS;
        let first = if local_of(earlier)? == wanted {
            earlier
        } else {
            utc
        };
        return Ok(Some(first));
    }
    Ok(None)
}
