//! Strict endpoint URL checks: a real parser, no userinfo, no odd encodings.

use url::Url;

/// Why a tracker URL was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrackerUrlError {
    Invalid,
    Userinfo,
    NotHttpsOrLoopback,
}

impl std::fmt::Display for TrackerUrlError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TrackerUrlError::Invalid => formatter.write_str("tracker url is not a valid URL"),
            TrackerUrlError::Userinfo => formatter.write_str("userinfo not allowed"),
            TrackerUrlError::NotHttpsOrLoopback => {
                formatter.write_str("tracker url must be https (or http on loopback)")
            }
        }
    }
}

/// An `https://` URL with no userinfo, or plain `http://` on loopback only.
pub(crate) fn check_https_or_loopback_http(url: &str) -> Result<(), TrackerUrlError> {
    classify(url).map(|_| ())
}

/// Plain `http://` whose host is loopback. Used for the local model endpoint.
#[must_use]
pub(crate) fn is_loopback_http(url: &str) -> bool {
    matches!(classify(url), Ok(Kind::LoopbackHttp))
}

#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Https,
    LoopbackHttp,
}

fn has_userinfo(url: &str) -> bool {
    url.split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(rest))
        .is_some_and(|authority| authority.contains('@'))
}

fn classify(url: &str) -> Result<Kind, TrackerUrlError> {
    let parsed = match Url::parse(url) {
        Ok(parsed) => parsed,
        Err(_) if has_userinfo(url) => return Err(TrackerUrlError::Userinfo),
        Err(_) => return Err(TrackerUrlError::Invalid),
    };
    if !parsed.username().is_empty() || parsed.password().is_some() || has_userinfo(url) {
        return Err(TrackerUrlError::Userinfo);
    }
    // Percent-encoded hosts are an easy way to disguise a name as loopback.
    if host_as_written(url).is_some_and(|host| host.contains('%')) {
        return Err(TrackerUrlError::NotHttpsOrLoopback);
    }
    match parsed.scheme() {
        "https" => Ok(Kind::Https),
        "http" if is_loopback_host(&parsed) => Ok(Kind::LoopbackHttp),
        _ => Err(TrackerUrlError::NotHttpsOrLoopback),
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
        assert!(check_https_or_loopback_http("https://api.linear.app/graphql").is_ok());
        assert!(check_https_or_loopback_http("http://127.0.0.1:9/graphql").is_ok());
        assert!(check_https_or_loopback_http("http://localhost:9/graphql").is_ok());
        assert!(check_https_or_loopback_http("http://[::1]:9/graphql").is_ok());
        assert!(check_https_or_loopback_http("http://127.0.0.2/graphql").is_ok());
        assert_eq!(
            check_https_or_loopback_http("http://api.linear.app/graphql"),
            Err(TrackerUrlError::NotHttpsOrLoopback)
        );
        assert_eq!(
            check_https_or_loopback_http("file:///etc/passwd"),
            Err(TrackerUrlError::NotHttpsOrLoopback)
        );
        assert_eq!(
            check_https_or_loopback_http("http://localhost:1@10.0.0.45:9/graphql"),
            Err(TrackerUrlError::Userinfo)
        );
        assert_eq!(
            check_https_or_loopback_http("http://127.0.0.1:1@10.0.0.45:9/graphql"),
            Err(TrackerUrlError::Userinfo)
        );
        assert_eq!(
            check_https_or_loopback_http("https://user:pass@api.linear.app/graphql"),
            Err(TrackerUrlError::Userinfo)
        );
        assert_eq!(
            format!("{}", TrackerUrlError::Userinfo),
            "userinfo not allowed"
        );
        assert!(check_https_or_loopback_http("http://localhost./graphql").is_err());
        assert!(check_https_or_loopback_http("http://localhost.evil.com/graphql").is_err());
        assert!(check_https_or_loopback_http("http://127.0.0.1.evil.com/graphql").is_err());
        assert!(check_https_or_loopback_http("http://localhost%2eevil.com/graphql").is_err());
        assert!(check_https_or_loopback_http("http://127.0.0.1%2eevil.com/graphql").is_err());
        assert!(check_https_or_loopback_http("http://%6cocalhost/graphql").is_err());
        assert!(check_https_or_loopback_http("http://::1/graphql").is_err());
        assert!(!is_loopback_http("https://api.linear.app/graphql"));
        assert!(is_loopback_http("http://[::1]:11434"));
    }
}
