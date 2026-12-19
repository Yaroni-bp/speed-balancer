//! Display fields of an offer (native-messaging.md §Derived display fields, CR-3): which browser and
//! which site, derived from the already-validated `userAgent` and `referrer`. Only these leave the engine.

use url::Url;

use crate::api::SourceBrowser;

/// Longest DNS name; a longer host is not shown.
const MAX_HOST_BYTES: usize = 253;
/// Desktop Edge's documented token (kept in reduced UAs).
const EDGE_TOKEN: &str = " Edg/";
/// Chromium forks that also send ` Chrome/` but are not Chrome.
const OTHER_FORK_TOKENS: [&str; 3] = [" OPR/", " YaBrowser/", " Vivaldi/"];
/// Firefox UAs carry no ` Chrome/` token (ARCHITECTURE §16.7).
const FIREFOX_TOKEN: &str = " Firefox/";
const CHROME_TOKEN: &str = " Chrome/";

/// Edge, then known forks (unknown), then Firefox, then Chrome; Brave sends Chrome's UA and shows as Chrome.
pub fn source_browser(user_agent: Option<&str>) -> Option<SourceBrowser> {
    let ua = user_agent?;
    if ua.contains(EDGE_TOKEN) {
        return Some(SourceBrowser::Edge);
    }
    if OTHER_FORK_TOKENS.iter().any(|t| ua.contains(t)) {
        return None;
    }
    if ua.contains(FIREFOX_TOKEN) {
        return Some(SourceBrowser::Firefox);
    }
    ua.contains(CHROME_TOKEN).then_some(SourceBrowser::Chrome)
}

/// The referrer's host only: lowercase, IDN as punycode, IPv6 in brackets, no port, ≤ 253 bytes.
pub fn site_host(referrer: Option<&str>) -> Option<String> {
    let url = Url::parse(referrer?).ok()?;
    url.host_str()
        .filter(|h| !h.is_empty() && h.len() <= MAX_HOST_BYTES)
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROME: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";

    #[test]
    fn user_agent_maps_to_chrome_edge_firefox_or_unknown() {
        assert_eq!(source_browser(Some(CHROME)), Some(SourceBrowser::Chrome));
        let edge = format!("{CHROME} Edg/143.0.0.0");
        assert_eq!(source_browser(Some(&edge)), Some(SourceBrowser::Edge));
        for fork in ["OPR/120.0.0.0", "YaBrowser/25.1.0.0", "Vivaldi/7.0"] {
            let ua = format!("{CHROME} {fork}");
            assert_eq!(source_browser(Some(&ua)), None, "{fork}");
        }
        let firefox =
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";
        assert_eq!(source_browser(Some(firefox)), Some(SourceBrowser::Firefox));
        let firefox_esr = "Mozilla/5.0 (Windows NT 10.0; rv:128.0) Gecko/20100101 Firefox/128.0";
        assert_eq!(
            source_browser(Some(firefox_esr)),
            Some(SourceBrowser::Firefox)
        );
        assert_eq!(source_browser(Some("")), None);
        assert_eq!(source_browser(None), None);
    }

    #[test]
    fn site_host_is_the_bare_host() {
        let cases = [
            (
                "https://Downloads.Example.org:8443/a/b?q=1#frag",
                "downloads.example.org",
            ),
            ("http://example.org/path/file?x=secret", "example.org"),
            ("https://bücher.example/x", "xn--bcher-kva.example"),
            ("http://[2001:DB8::1]:8080/p", "[2001:db8::1]"),
            ("http://192.0.2.7:81/", "192.0.2.7"),
        ];
        for (referrer, host) in cases {
            let got = site_host(Some(referrer));
            assert_eq!(got.as_deref(), Some(host), "{referrer}");
        }
        assert_eq!(site_host(None), None);
        assert_eq!(site_host(Some("not a url")), None);
    }

    #[test]
    fn site_host_over_253_bytes_is_hidden() {
        let label = "a".repeat(63);
        let long = format!("https://{label}.{label}.{label}.{label}.example/");
        assert_eq!(site_host(Some(&long)), None);
        let ok = format!("https://{label}.{label}.{label}.example/");
        assert!(site_host(Some(&ok)).is_some());
    }
}
