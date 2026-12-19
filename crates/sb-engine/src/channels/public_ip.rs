//! Public IP from the health endpoint's trace body (`ip=<addr>` line, FR-005).

use std::net::IpAddr;

use sb_core::settings::endpoints::PUBLIC_IP_PREFIX;

/// The `ip=` line parsed as an address; `None` when absent or malformed.
pub fn parse_trace(body: &[u8]) -> Option<IpAddr> {
    let text = std::str::from_utf8(body).ok()?;
    text.lines()
        .find_map(|line| line.trim().strip_prefix(PUBLIC_IP_PREFIX))
        .and_then(|ip| ip.trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ip_line_strictly() {
        let body = b"fl=1\nh=1.1.1.1\nip=203.0.113.7\nts=1\n";
        assert_eq!(parse_trace(body), Some("203.0.113.7".parse().unwrap()));
        assert_eq!(
            parse_trace(b"ip=2001:db8::1\n"),
            Some("2001:db8::1".parse().unwrap())
        );
        assert_eq!(parse_trace(b"ip=not-an-ip\n"), None);
        assert_eq!(parse_trace(b"h=x\n"), None);
        assert_eq!(parse_trace(&[0xff, 0xfe]), None);
    }
}
