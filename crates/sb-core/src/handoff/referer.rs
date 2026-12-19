//! Header rules for requests made with a handed browser context (ARCHITECTURE §15.7): exact-origin
//! compare for `Cookie`, `strict-origin-when-cross-origin` for `Referer`.

use url::Url;

const HTTPS: &str = "https";

/// Scheme + host + port (default ports filled in), compared exactly: a subdomain, another port or
/// http vs https is another origin. Non-web URLs never match.
pub fn same_origin(a: &Url, b: &Url) -> bool {
    let (a, b) = (a.origin(), b.origin());
    a.is_tuple() && a == b
}

/// `Referer` for a request to `target`: the full referrer (no fragment, no userinfo) on its own
/// origin, only the origin elsewhere, nothing on an https -> http downgrade.
pub fn referer_for(referrer: &Url, target: &Url) -> Option<String> {
    let web = matches!(referrer.scheme(), "http" | "https");
    if !web || (referrer.scheme() == HTTPS && target.scheme() != HTTPS) {
        return None;
    }
    if !same_origin(referrer, target) {
        return Some(format!("{}/", referrer.origin().ascii_serialization()));
    }
    let mut full = referrer.clone();
    full.set_fragment(None);
    // Validated referrers carry no userinfo; cleared again so the header never can.
    let _ = full.set_username("");
    let _ = full.set_password(None);
    Some(full.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn origin_is_scheme_host_and_port_exactly() {
        let handed = url("https://files.example.org/a/b.zip");
        assert!(same_origin(
            &handed,
            &url("https://files.example.org:443/other?x")
        ));
        for other in [
            "http://files.example.org/a/b.zip",
            "https://files.example.org:8443/a/b.zip",
            "https://cdn.files.example.org/a/b.zip",
            "https://example.org/a/b.zip",
            "https://files.example.org.evil.test/a/b.zip",
        ] {
            assert!(!same_origin(&handed, &url(other)), "{other}");
        }
        let data = url("data:text/plain,x");
        assert!(!same_origin(&data, &data));
    }

    #[test]
    fn referer_full_on_same_origin_without_fragment_or_userinfo() {
        let referrer = url("https://site.example/page/list?q=1#top");
        let target = url("https://site.example/dl/file.zip");
        assert_eq!(
            referer_for(&referrer, &target).as_deref(),
            Some("https://site.example/page/list?q=1")
        );
        let with_user = url("https://u:p@site.example/page");
        assert_eq!(
            referer_for(&with_user, &target).as_deref(),
            Some("https://site.example/page")
        );
    }

    #[test]
    fn referer_is_origin_only_across_origins() {
        let referrer = url("https://site.example:8443/page/list?q=secret");
        for target in [
            "https://cdn.example/f.zip",
            "https://site.example/f.zip",
            "https://sub.site.example:8443/f.zip",
        ] {
            assert_eq!(
                referer_for(&referrer, &url(target)).as_deref(),
                Some("https://site.example:8443/"),
                "{target}"
            );
        }
        let plain = url("http://site.example/p?q=1");
        assert_eq!(
            referer_for(&plain, &url("https://cdn.example/f")).as_deref(),
            Some("http://site.example/")
        );
    }

    #[test]
    fn no_referer_on_https_to_http() {
        let referrer = url("https://site.example/page");
        assert_eq!(
            referer_for(&referrer, &url("http://site.example/page")),
            None
        );
        assert_eq!(referer_for(&referrer, &url("http://cdn.example/f")), None);
    }
}
