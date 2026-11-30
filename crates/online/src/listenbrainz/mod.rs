//! ListenBrainz (https://listenbrainz.org): the songs the user listens to, added to their
//! public listening history with the token from their account. Servers that work like
//! ListenBrainz, such as a self-hosted Maloja, take them too.
//!
//! - `plays`: which plays count as listens, and when.
//! - `queue`: listens waiting to be sent, kept in a file.
//! - `sender`: the thread that sends them.

mod plays;
mod queue;
mod sender;

use mp_core::{APP_NAME, Track, VERSION};
use serde_json::{Value, json};

pub use plays::Plays;
pub use sender::{Account, ListenBrainz, Status};

use crate::http::{HttpClient, HttpRequest};

/// Why a token can't be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenProblem {
    /// The server says it isn't a valid token.
    Refused,
    /// The server couldn't be asked, or didn't say: why, for the log.
    Unreachable(String),
}

/// Checks `token` with the server at the API address `server`, returning the account's
/// name. Waits for the server, so call it away from the main thread.
pub fn validate_token(
    http: &dyn HttpClient,
    server: &str,
    token: &str,
) -> Result<String, TokenProblem> {
    let response = http
        .get(&authorized(server, token, "validate-token"))
        .map_err(TokenProblem::Unreachable)?;
    if response.status == 401 {
        return Err(TokenProblem::Refused);
    }
    if !response.is_ok() {
        return Err(TokenProblem::Unreachable(format!(
            "status {}",
            response.status
        )));
    }
    let answer: Value = serde_json::from_slice(&response.body)
        .map_err(|err| TokenProblem::Unreachable(format!("an invalid answer: {err}")))?;
    match answer["valid"].as_bool() {
        Some(true) => Ok(answer["user_name"].as_str().unwrap_or_default().to_owned()),
        Some(false) => Err(TokenProblem::Refused),
        None => Err(TokenProblem::Unreachable(
            "an answer that doesn't say whether the token is valid".to_owned(),
        )),
    }
}

/// A request to the API `endpoint` of `server`, with `token`.
fn authorized(server: &str, token: &str, endpoint: &str) -> HttpRequest {
    HttpRequest {
        url: format!("{server}/1/{endpoint}"),
        headers: vec![("Authorization".to_owned(), format!("Token {token}"))],
    }
}

/// `track` as ListenBrainz takes it: listened to at `listened_at` (seconds since 1970),
/// or playing now for `None`.
fn listen(track: &Track, listened_at: Option<i64>) -> Value {
    let mut info = json!({
        "media_player": APP_NAME,
        "media_player_version": VERSION,
        "submission_client": APP_NAME,
        "submission_client_version": VERSION,
    });
    if track.duration_ms > 0 {
        info["duration_ms"] = json!(track.duration_ms);
    }
    if let Some(number) = track.track_number {
        info["tracknumber"] = json!(number);
    }
    let mut metadata = json!({
        "artist_name": track.artist,
        "track_name": track.title,
        "additional_info": info,
    });
    if !track.album.is_empty() {
        metadata["release_name"] = json!(track.album);
    }
    let mut listen = json!({ "track_metadata": metadata });
    if let Some(listened_at) = listened_at {
        listen["listened_at"] = json!(listened_at);
    }
    listen
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::http::HttpResponse;
    use crate::tests::track;

    #[test]
    fn listens_name_the_song_and_the_app() {
        let listen = listen(&track(), Some(1_700_000_000));
        assert_eq!(
            listen,
            json!({
                "listened_at": 1_700_000_000,
                "track_metadata": {
                    "artist_name": "Artist",
                    "track_name": "Song",
                    "release_name": "Album",
                    "additional_info": {
                        "media_player": "Penguin Player",
                        "media_player_version": VERSION,
                        "submission_client": "Penguin Player",
                        "submission_client_version": VERSION,
                        "duration_ms": 180_000,
                        "tracknumber": 1,
                    },
                },
            })
        );
        let bare = Track {
            album: String::new(),
            track_number: None,
            duration_ms: 0,
            ..track()
        };
        let playing = super::listen(&bare, None);
        assert_eq!(playing.get("listened_at"), None);
        let metadata = &playing["track_metadata"];
        assert_eq!(metadata.get("release_name"), None);
        assert_eq!(metadata["additional_info"].get("duration_ms"), None);
        assert_eq!(metadata["additional_info"].get("tracknumber"), None);
    }

    /// Answers every token check with `answer`, keeping the requests.
    struct FakeServer(Result<HttpResponse, String>, Mutex<Vec<HttpRequest>>);

    impl HttpClient for FakeServer {
        fn get(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
            self.1.lock().unwrap().push(request.clone());
            self.0.clone()
        }
    }

    fn answer(status: u16, body: &str) -> FakeServer {
        FakeServer(
            Ok(HttpResponse {
                status,
                body: body.as_bytes().to_vec(),
                retry_after: None,
            }),
            Mutex::default(),
        )
    }

    #[test]
    fn tokens_are_checked_with_the_server() {
        let server = answer(
            200,
            r#"{ "code": 200, "message": "Token valid.", "valid": true, "user_name": "someone" }"#,
        );
        let checked = validate_token(&server, "https://music.example.com/apis/listenbrainz", "t");
        assert_eq!(checked, Ok("someone".to_owned()));
        let request = server.1.lock().unwrap()[0].clone();
        assert_eq!(
            request.url,
            "https://music.example.com/apis/listenbrainz/1/validate-token"
        );
        assert_eq!(
            request.headers,
            [("Authorization".to_owned(), "Token t".to_owned())]
        );

        let refused = [
            answer(
                200,
                r#"{ "code": 200, "message": "Token invalid.", "valid": false }"#,
            ),
            answer(401, ""),
        ];
        for server in &refused {
            assert_eq!(
                validate_token(server, "https://a.org", "t"),
                Err(TokenProblem::Refused)
            );
        }
        for server in [
            answer(500, ""),
            answer(200, "not json"),
            answer(200, "{}"),
            FakeServer(Err("offline".into()), Mutex::default()),
        ] {
            assert!(matches!(
                validate_token(&server, "https://a.org", "t"),
                Err(TokenProblem::Unreachable(_))
            ));
        }
    }
}
