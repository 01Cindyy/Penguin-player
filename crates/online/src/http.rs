//! Web requests: Online Lyrics' searches on LRCLIB, listens sent to ListenBrainz, and
//! plugins' `mp.http`. Only HTTPS, without following redirects.

use std::time::Duration;

use mp_core::{APP_WEBSITE, USER_AGENT_NAME, VERSION};

/// Largest response body accepted; larger responses fail.
pub const MAX_BODY_BYTES: u64 = 4 * 1024 * 1024;
/// Longest a request may take, from connecting to the last byte.
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    /// How long a server that is too busy (status 429) asks clients to wait.
    pub retry_after: Option<Duration>,
}

impl HttpResponse {
    /// Whether the status says the request succeeded (200 to 299).
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Makes web requests: [`WebClient`] in the app, canned answers in tests.
pub trait HttpClient: Send + Sync {
    /// `GET`s `request.url`. Error statuses such as 404 are responses; errors are short
    /// messages.
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, String>;

    /// `POST`s the JSON `body` to `request.url`, like [`Self::get`]. Only the app sends
    /// anything; plugins can't.
    fn post_json(&self, request: &HttpRequest, body: &[u8]) -> Result<HttpResponse, String> {
        let _ = (request, body);
        Err("sending isn't supported".to_owned())
    }
}

/// The real internet, over HTTPS with built-in root certificates.
pub struct WebClient {
    agent: ureq::Agent,
}

impl Default for WebClient {
    fn default() -> Self {
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            // A redirect could lead to a site other than the one asked, which a plugin
            // may not be allowed to use.
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(TIMEOUT))
            .user_agent(format!("{USER_AGENT_NAME}/{VERSION} ( {APP_WEBSITE} )"))
            .build()
            .into();
        Self { agent }
    }
}

impl HttpClient for WebClient {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        let mut call = self.agent.get(&request.url);
        for (name, value) in &request.headers {
            call = call.header(name, value);
        }
        read(call.call())
    }

    fn post_json(&self, request: &HttpRequest, body: &[u8]) -> Result<HttpResponse, String> {
        let mut call = self
            .agent
            .post(&request.url)
            .header("Content-Type", "application/json");
        for (name, value) in &request.headers {
            call = call.header(name, value);
        }
        read(call.send(body))
    }
}

/// The response to a request, or why there is none.
fn read(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<HttpResponse, String> {
    let mut response = response.map_err(|err| err.to_string())?;
    let status = response.status().as_u16();
    let retry_after = (status == 429)
        .then(|| {
            // ListenBrainz says when its limit resets; others may use `Retry-After`.
            ["X-RateLimit-Reset-In", "Retry-After"]
                .iter()
                .find_map(|name| {
                    response
                        .headers()
                        .get(*name)?
                        .to_str()
                        .ok()?
                        .trim()
                        .parse()
                        .ok()
                })
                .map(Duration::from_secs)
        })
        .flatten();
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY_BYTES)
        .read_to_vec()
        .map_err(|err| match err {
            ureq::Error::BodyExceedsLimit(_) => format!(
                "the response is larger than {} MiB",
                MAX_BODY_BYTES / 1024 / 1024
            ),
            err => err.to_string(),
        })?;
    Ok(HttpResponse {
        status,
        body,
        retry_after,
    })
}

/// Answers every request with an error, for where nothing may go online, such as in
/// tests.
pub struct Offline;

impl HttpClient for Offline {
    fn get(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
        Err("offline".to_owned())
    }
}

/// `url` with `query` added, its names and values percent-encoded.
pub fn with_query(url: &str, query: &[(String, String)]) -> String {
    if query.is_empty() {
        return url.to_owned();
    }
    let pairs: Vec<String> = query
        .iter()
        .map(|(name, value)| format!("{}={}", encode(name), encode(value)))
        .collect();
    let separator = if url.contains('?') { '&' } else { '?' };
    format!("{url}{separator}{}", pairs.join("&"))
}

fn encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_are_encoded() {
        let query = [
            ("track_name".to_owned(), "Rain & Tin/2 (Live)".to_owned()),
            ("artist_name".to_owned(), "Kōji".to_owned()),
        ];
        assert_eq!(
            with_query("https://lrclib.net/api/search", &query),
            "https://lrclib.net/api/search?track_name=Rain%20%26%20Tin%2F2%20%28Live%29\
             &artist_name=K%C5%8Dji"
        );
        assert_eq!(
            with_query("https://a.org/?x=1", &query[..1]),
            "https://a.org/?x=1&track_name=Rain%20%26%20Tin%2F2%20%28Live%29"
        );
        assert_eq!(with_query("https://a.org/", &[]), "https://a.org/");
    }
}
