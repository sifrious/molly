//! Strict endpoint URL checks: a real parser, no userinfo, no odd encodings.

use url::Url;

/// An `https://` URL with no userinfo, or plain `http://` on loopback only.
#[must_use]
pub(crate) fn is_https_or_loopback_http(url: &str) -> bool {
    matches!(classify(url), Some(Kind::Https) | Some(Kind::LoopbackHttp))
}

/// Plain `http://` whose host is loopback. Used for the local model endpoint.
#[must_use]
pub(crate) fn is_loopback_http(url: &str) -> bool {
    matches!(classify(url), Some(Kind::LoopbackHttp))
}

#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Https,
    LoopbackHttp,
}

fn classify(url: &str) -> Option<Kind> {
    let parsed = Url::parse(url).ok()?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    // Percent-encoded hosts are an easy way to disguise a name as loopback.
    if host_as_written(url).is_some_and(|host| host.contains('%')) {
        return None;
    }
    match parsed.scheme() {
        "https" => Some(Kind::Https),
        "http" if is_loopback_host(&parsed) => Some(Kind::LoopbackHttp),
        _ => None,
    }
}

/// The host as it appears in the URL, before the parser decodes it.
fn host_as_written(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let hostport = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if let Some(rest) = hostport.strip_prefix('[') {
        return rest.split(']').next();
    }
    Some(hostport.split(':').next().unwrap_or(hostport))
}

fn is_loopback_host(parsed: &Url) -> bool {
    // `host_str()` includes brackets for IPv6 in this crate, so use the typed host.
    match parsed.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        Some(url::Host::Domain(name)) => {
            // A trailing dot is a DNS root suffix (`localhost.`), not the loopback name.
            !name.ends_with('.') && name.eq_ignore_ascii_case("localhost")
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_and_loopback_http_are_allowed_and_userinfo_is_not() {
        assert!(is_https_or_loopback_http("https://api.linear.app/graphql"));
        assert!(is_https_or_loopback_http("http://127.0.0.1:9/graphql"));
        assert!(is_https_or_loopback_http("http://localhost:9/graphql"));
        assert!(is_https_or_loopback_http("http://[::1]:9/graphql"));
        assert!(is_https_or_loopback_http("http://127.0.0.2/graphql"));
        assert!(!is_https_or_loopback_http("http://api.linear.app/graphql"));
        assert!(!is_https_or_loopback_http("file:///etc/passwd"));
        // userinfo makes a LAN host look like localhost
        assert!(!is_https_or_loopback_http(
            "http://localhost:1@10.0.0.45:9/graphql"
        ));
        assert!(!is_https_or_loopback_http(
            "http://127.0.0.1:1@10.0.0.45:9/graphql"
        ));
        assert!(!is_https_or_loopback_http(
            "https://user:pass@api.linear.app/graphql"
        ));
        // suffix / sibling names
        assert!(!is_https_or_loopback_http("http://localhost./graphql"));
        assert!(!is_https_or_loopback_http(
            "http://localhost.evil.com/graphql"
        ));
        assert!(!is_https_or_loopback_http(
            "http://127.0.0.1.evil.com/graphql"
        ));
        // percent-encoded hosts
        assert!(!is_https_or_loopback_http(
            "http://localhost%2eevil.com/graphql"
        ));
        assert!(!is_https_or_loopback_http(
            "http://127.0.0.1%2eevil.com/graphql"
        ));
        assert!(!is_https_or_loopback_http("http://%6cocalhost/graphql"));
        // IPv6 without brackets is not a valid host
        assert!(!is_https_or_loopback_http("http://::1/graphql"));
        assert!(!is_loopback_http("https://api.linear.app/graphql"));
        assert!(is_loopback_http("http://[::1]:11434"));
    }
}
