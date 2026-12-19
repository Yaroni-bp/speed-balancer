//! Which adapters count as channels (FR-001), which share a router (FR-005) and which get new work (FR-055).

mod eligible;

use std::collections::HashMap;
use std::net::IpAddr;

use crate::api::{ChannelId, ChannelType};

pub use eligible::{CapState, ChannelView, Eligibility, eligible};

/// IANA ifType values reported by `GetAdaptersAddresses`.
const IF_TYPE_ETHERNET: u32 = 6;
const IF_TYPE_PPP: u32 = 23;
const IF_TYPE_LOOPBACK: u32 = 24;
const IF_TYPE_IEEE80211: u32 = 71;
const IF_TYPE_TUNNEL: u32 = 131;

/// Lowercase description fragments of VPN adapters (also used for the System-wide warning).
const VPN_MARKERS: [&str; 11] = [
    "vpn",
    "tap-windows",
    "wireguard",
    "wintun",
    "openvpn",
    "tailscale",
    "zerotier",
    "anyconnect",
    "fortinet",
    "pangp",
    "juniper",
];
/// Lowercase description fragments of virtual adapters (hypervisors, Wi-Fi Direct, capture drivers).
const VIRTUAL_MARKERS: [&str; 6] = [
    "virtual",
    "hyper-v",
    "virtualbox",
    "vmware",
    "npcap",
    "loopback",
];
/// Lowercase description fragments of phone tethering over USB (RNDIS, NCM, Apple).
const USB_PHONE_MARKERS: [&str; 4] = ["remote ndis", "rndis", "usbncm", "apple mobile device"];
/// `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`.
const GUID_TEXT_LEN: usize = 38;

/// What winnet reports about one adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterInfo {
    /// IANA ifType.
    pub if_type: u32,
    /// Driver description, e.g. "Intel(R) Ethernet Connection I219-V".
    pub description: String,
    /// Windows friendly name, e.g. "Ethernet 2".
    pub friendly_name: String,
}

impl AdapterInfo {
    fn text_has(&self, markers: &[&str]) -> bool {
        let text = format!("{} {}", self.description, self.friendly_name).to_lowercase();
        markers.iter().any(|m| text.contains(m))
    }
}

/// VPN adapters: tunnel/PPP types or a known VPN driver.
pub fn is_vpn(info: &AdapterInfo) -> bool {
    matches!(info.if_type, IF_TYPE_TUNNEL | IF_TYPE_PPP) || info.text_has(&VPN_MARKERS)
}

/// Channel type of a physical adapter; `None` for loopback, VPN and virtual adapters.
pub fn classify(info: &AdapterInfo) -> Option<ChannelType> {
    if info.if_type == IF_TYPE_LOOPBACK || is_vpn(info) || info.text_has(&VIRTUAL_MARKERS) {
        return None;
    }
    let kind = match info.if_type {
        IF_TYPE_IEEE80211 => ChannelType::Wifi,
        _ if info.text_has(&USB_PHONE_MARKERS) => ChannelType::UsbPhone,
        IF_TYPE_ETHERNET => ChannelType::Ethernet,
        _ => ChannelType::Other,
    };
    Some(kind)
}

/// Store-file key check (channels.json, caps.json, usage.json): the braced adapter GUID's length.
pub fn is_channel_id(id: &str) -> bool {
    id.len() == GUID_TEXT_LEN
}

/// For each channel, the other channels that reported the same public IP (empty when unique).
pub fn same_router(public_ips: &[(ChannelId, IpAddr)]) -> HashMap<ChannelId, Vec<ChannelId>> {
    public_ips
        .iter()
        .map(|(id, ip)| {
            let others = public_ips
                .iter()
                .filter(|(other, other_ip)| other != id && other_ip == ip)
                .map(|(other, _)| other.clone())
                .collect();
            (id.clone(), others)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(if_type: u32, description: &str) -> AdapterInfo {
        AdapterInfo {
            if_type,
            description: description.to_owned(),
            friendly_name: "Ethernet 2".to_owned(),
        }
    }

    #[test]
    fn classify_keeps_physical_adapters() {
        let eth = adapter(IF_TYPE_ETHERNET, "Realtek PCIe GbE Family Controller");
        assert_eq!(classify(&eth), Some(ChannelType::Ethernet));
        let wifi = adapter(IF_TYPE_IEEE80211, "Intel(R) Wi-Fi 6 AX201 160MHz");
        assert_eq!(classify(&wifi), Some(ChannelType::Wifi));
        let phone = adapter(
            IF_TYPE_ETHERNET,
            "Remote NDIS based Internet Sharing Device",
        );
        assert_eq!(classify(&phone), Some(ChannelType::UsbPhone));
        let wwan = adapter(243, "Generic Mobile Broadband Adapter");
        assert_eq!(classify(&wwan), Some(ChannelType::Other));
    }

    #[test]
    fn classify_drops_loopback_virtual_and_vpn() {
        let dropped = [
            adapter(IF_TYPE_LOOPBACK, "Software Loopback Interface 1"),
            adapter(IF_TYPE_ETHERNET, "Hyper-V Virtual Ethernet Adapter"),
            adapter(IF_TYPE_ETHERNET, "VirtualBox Host-Only Ethernet Adapter"),
            adapter(IF_TYPE_ETHERNET, "TAP-Windows Adapter V9"),
            adapter(53, "WireGuard Tunnel"),
            adapter(53, "Wintun Userspace Tunnel"),
            adapter(IF_TYPE_TUNNEL, "Some tunnel"),
            adapter(IF_TYPE_IEEE80211, "Microsoft Wi-Fi Direct Virtual Adapter"),
        ];
        for info in dropped {
            assert_eq!(classify(&info), None, "{info:?}");
        }
        assert!(is_vpn(&adapter(53, "WireGuard Tunnel")));
        assert!(!is_vpn(&adapter(
            IF_TYPE_ETHERNET,
            "Intel(R) Ethernet I219-V"
        )));
    }

    #[test]
    fn same_router_groups_equal_public_ips() {
        let ip_a: IpAddr = "203.0.113.7".parse().unwrap();
        let ip_b: IpAddr = "198.51.100.9".parse().unwrap();
        let input = [
            ("a".to_owned(), ip_a),
            ("b".to_owned(), ip_a),
            ("c".to_owned(), ip_b),
        ];
        let groups = same_router(&input);
        assert_eq!(groups["a"], vec!["b".to_owned()]);
        assert_eq!(groups["b"], vec!["a".to_owned()]);
        assert!(groups["c"].is_empty());
    }
}
