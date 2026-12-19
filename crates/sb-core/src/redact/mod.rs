//! The only way to put a URL in a log line: scheme, host, port and path, nothing else.

use std::fmt;

use url::Url;

/// Shows `scheme://host[:port]/path`; never userinfo, query or fragment.
pub struct Redacted<T>(pub T);

impl fmt::Display for Redacted<&Url> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let url = self.0;
        let Some(host) = url.host_str() else {
            return write!(f, "{}:", url.scheme());
        };
        write!(f, "{}://{host}", url.scheme())?;
        if let Some(port) = url.port() {
            write!(f, ":{port}")?;
        }
        f.write_str(url.path())
    }
}

impl fmt::Debug for Redacted<&Url> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacted_url_has_no_userinfo_query_or_fragment() {
        let url = Url::parse("https://user:pa55@cdn.example.test:8443/f/a.iso?token=s3cr3t#frag")
            .unwrap();
        let shown = format!("{} {:?}", Redacted(&url), Redacted(&url));
        assert_eq!(
            shown,
            "https://cdn.example.test:8443/f/a.iso https://cdn.example.test:8443/f/a.iso"
        );
        for secret in ["user", "pa55", "token", "s3cr3t", "frag"] {
            assert!(!shown.contains(secret), "{secret} leaked");
        }
        let magnet = Url::parse("magnet:?xt=urn:btih:abc&tr=x").unwrap();
        assert_eq!(Redacted(&magnet).to_string(), "magnet:");
    }
}
