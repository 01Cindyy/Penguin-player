//! Web requests for plugins the user allowed to make them (`mp.http`): only HTTPS to
//! the sites a plugin names in `plugin.json`. The requests themselves go through
//! `mp_online`'s client, each on its own thread, and the host thread hands the result
//! to the plugin's callback.

pub(crate) use mp_online::{HttpClient, HttpRequest, HttpResponse, MAX_BODY_BYTES, with_query};
use ureq::http::Uri;

/// Headers the app sets itself: the user agent names the app, and the host is the URL's.
const RESERVED_HEADERS: [&str; 2] = ["host", "user-agent"];

/// Checks that `url` is an HTTPS address on one of the `allowed` hosts, with no port
/// or user name that could lead elsewhere.
pub(crate) fn check_url(url: &str, allowed: &[String]) -> Result<(), String> {
    let uri: Uri = url
        .parse()
        .map_err(|_| format!("'{url}' is not a valid web address"))?;
    if uri.scheme_str() != Some("https") {
        return Err(format!("'{url}' must start with https://"));
    }
    let authority = uri.authority().map(|authority| authority.as_str());
    let host = uri.host().unwrap_or_default();
    if authority != Some(host) {
        return Err(format!(
            "'{url}' may not name a port or user, only the site"
        ));
    }
    if !allowed
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(host))
    {
        return Err(format!(
            "the plugin may not connect to {host}; plugin.json allows: {}",
            if allowed.is_empty() {
                "no sites".to_owned()
            } else {
                allowed.join(", ")
            }
        ));
    }
    Ok(())
}

/// Whether plugins may set header `name` on their requests.
pub(crate) fn is_reserved_header(name: &str) -> bool {
    RESERVED_HEADERS
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_to_allowed_sites() {
        let allowed = ["lrclib.net".to_owned()];
        assert!(check_url("https://lrclib.net/api/search?q=a", &allowed).is_ok());
        assert!(check_url("https://LRCLIB.net/", &allowed).is_ok());
        for url in [
            "http://lrclib.net/api",
            "https://lrclib.net:8443/api",
            "https://user@lrclib.net/api",
            "https://lrclib.net.evil.com/api",
            "https://evil.com/?lrclib.net",
            "https://sub.lrclib.net/",
            "ftp://lrclib.net/",
            "lrclib.net/api",
            "not a url",
        ] {
            assert!(check_url(url, &allowed).is_err(), "{url}");
        }
        let refused = check_url("https://lrclib.net/", &[]).unwrap_err();
        assert!(refused.contains("no sites"), "{refused}");
    }

    #[test]
    fn the_app_sets_some_headers_itself() {
        assert!(is_reserved_header("User-Agent"));
        assert!(is_reserved_header("host"));
        assert!(!is_reserved_header("Accept"));
    }
}
