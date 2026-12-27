//! Torrent peer channel picker (FR-014/FR-015, contracts/socks5-internal.md §Channel choice).

mod handshake;

use std::collections::HashMap;

pub use handshake::{HANDSHAKE_LEN, InfoHash, parse_handshake};

use crate::api::{Channel, ChannelHealth, ChannelId};

/// Speed floor (bytes/s) so a channel without a measurement still gets tunnels.
pub const SPEED_FLOOR: u64 = 128 * 1024;

/// Which librqbit session asks (SOCKS username `sb` or `seed`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Purpose {
    #[default]
    Download,
    /// Never on a metered channel (FR-038).
    Seed,
}

/// Torrent-engine state the choice depends on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PickCtx {
    pub purpose: Purpose,
}

/// Selected + healthy, and for seeding also not metered. Bind failures are the caller's filter.
pub fn eligible(channel: &Channel, purpose: Purpose) -> bool {
    let usable = channel.selected && channel.health == ChannelHealth::Ok;
    usable && !(purpose == Purpose::Seed && channel.metered)
}

/// Eligible channel with the fewest open tunnels per unit of speed
/// (`open / max(speed, floor)`); ties -> lowest id. `None` -> SOCKS reply `0x01`.
pub fn pick_channel(
    channels: &[Channel],
    open_counts: &HashMap<ChannelId, u32>,
    speeds: &HashMap<ChannelId, u64>,
    ctx: PickCtx,
) -> Option<ChannelId> {
    let load = |id: &ChannelId| {
        let open = u128::from(open_counts.get(id).copied().unwrap_or(0));
        let speed = u128::from(speeds.get(id).copied().unwrap_or(0).max(SPEED_FLOOR));
        (open, speed)
    };
    channels
        .iter()
        .filter(|c| eligible(c, ctx.purpose))
        .map(|c| (&c.id, load(&c.id)))
        .min_by(|(id_a, (open_a, speed_a)), (id_b, (open_b, speed_b))| {
            // a/sa vs b/sb compared exactly as a*sb vs b*sa.
            (open_a * speed_b)
                .cmp(&(open_b * speed_a))
                .then_with(|| id_a.cmp(id_b))
        })
        .map(|(id, _)| id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ChannelRole, ChannelType};

    fn channel(id: &str, metered: bool) -> Channel {
        Channel {
            id: id.into(),
            name: id.into(),
            kind: ChannelType::Ethernet,
            ipv4: None,
            ipv6: None,
            health: ChannelHealth::Ok,
            metered,
            selected: true,
            bind_failed: false,
            same_router_as: Vec::new(),
            color_index: 0,
            limit_bps: None,
            role: ChannelRole::Main,
            cap: None,
            cap_invalid: false,
        }
    }

    fn map<V: Copy>(pairs: &[(&str, V)]) -> HashMap<ChannelId, V> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
    }

    #[test]
    fn picks_fewest_tunnels_per_speed() {
        let chans = [channel("{a}", false), channel("{b}", false)];
        let open = map(&[("{a}", 4), ("{b}", 1)]);
        let speeds = map(&[("{a}", 10_000_000), ("{b}", 1_000_000)]);
        // a: 4/10M < b: 1/1M
        let got = pick_channel(&chans, &open, &speeds, PickCtx::default());
        assert_eq!(got.as_deref(), Some("{a}"));
    }

    #[test]
    fn ties_break_by_lowest_id_and_unmeasured_uses_floor() {
        let chans = [channel("{b}", false), channel("{a}", false)];
        let got = pick_channel(&chans, &HashMap::new(), &HashMap::new(), PickCtx::default());
        assert_eq!(got.as_deref(), Some("{a}"));
    }

    #[test]
    fn skips_unselected_unhealthy_and_metered_for_the_seed_purpose() {
        let mut off = channel("{a}", false);
        off.selected = false;
        let mut down = channel("{b}", false);
        down.health = ChannelHealth::NoInternet;
        let chans = [off, down, channel("{c}", true), channel("{d}", false)];
        let open = map(&[("{d}", 50)]);
        let none = HashMap::new();
        let seed = PickCtx {
            purpose: Purpose::Seed,
        };
        let leeching = pick_channel(&chans, &open, &none, PickCtx::default());
        assert_eq!(leeching.as_deref(), Some("{c}"));
        let seeding = pick_channel(&chans, &open, &none, seed);
        assert_eq!(seeding.as_deref(), Some("{d}"));
        let only_metered = [channel("{c}", true)];
        assert_eq!(pick_channel(&only_metered, &open, &none, seed), None);
        assert!(!eligible(&only_metered[0], Purpose::Seed));
        assert!(eligible(&only_metered[0], Purpose::Download));
    }
}
