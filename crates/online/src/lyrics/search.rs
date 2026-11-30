//! Searching LRCLIB and picking the best match for a song.

use mp_core::Track;
use serde_json::{Map, Value};

use crate::http::{HttpClient, HttpRequest, with_query};

const API: &str = "https://lrclib.net/api/search";
/// How far a match's length may be from the song's, in seconds.
const LENGTH_TOLERANCE: f64 = 3.0;
/// Punctuation outside ASCII that names are written with either way.
const TYPOGRAPHY: [&str; 7] = ["‘", "’", "“", "”", "–", "—", "…"];

/// LRCLIB couldn't be asked, or didn't answer.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Unreachable;

/// What a song without lyrics is remembered by.
pub(super) fn key(track: &Track) -> String {
    format!("{}\n{}\n{}", track.artist, track.album, track.title).to_ascii_lowercase()
}

/// The best lyrics LRCLIB has for `track`, or `None` if it has none. Plain lyrics count
/// only if `plain`.
pub(super) fn find(
    http: &dyn HttpClient,
    track: &Track,
    plain: bool,
) -> Result<Option<String>, Unreachable> {
    for search in searches(track) {
        let request = HttpRequest {
            url: with_query(API, &search.query),
            headers: Vec::new(),
        };
        let body = match http.get(&request) {
            Ok(response) if response.is_ok() => response.body,
            Ok(response) => {
                log::info!("LRCLIB search failed: status {}", response.status);
                return Err(Unreachable);
            }
            Err(err) => {
                log::info!("LRCLIB search failed: {err}");
                return Err(Unreachable);
            }
        };
        let results: Value = serde_json::from_slice(&body).unwrap_or_default();
        let lyrics = results
            .as_array()
            .and_then(|results| best(results, track, plain, search.by_album));
        if lyrics.is_some() {
            return Ok(lyrics);
        }
    }
    Ok(None)
}

struct Search {
    /// Names and values, in the order they're sent.
    query: Vec<(String, String)>,
    /// Found by the album rather than the artist.
    by_album: bool,
}

/// The searches to try, in order: by title and artist, then by title and album, so a
/// song whose artist or album LRCLIB names a little differently is still found.
fn searches(track: &Track) -> Vec<Search> {
    let mut list = Vec::new();
    let shorter = simplified(&track.title);
    let query = |pairs: [(&str, &str); 2]| {
        pairs
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .to_vec()
    };
    if !track.artist.is_empty() {
        list.push(Search {
            query: query([("artist_name", &track.artist), ("track_name", &track.title)]),
            by_album: false,
        });
        if let Some(shorter) = &shorter {
            list.push(Search {
                query: query([("artist_name", &track.artist), ("track_name", shorter)]),
                by_album: false,
            });
        }
    }
    if !track.album.is_empty() {
        // Without their additions, the title and album also find other editions.
        let album = simplified(&track.album);
        list.push(Search {
            query: query([
                ("album_name", album.as_deref().unwrap_or(&track.album)),
                ("track_name", shorter.as_deref().unwrap_or(&track.title)),
            ]),
            by_album: true,
        });
    }
    list
}

fn best(results: &[Value], track: &Track, plain: bool, by_album: bool) -> Option<String> {
    let mut best: Option<(f64, &str)> = None;
    for result in results {
        if let Some((points, lyrics)) = rate(result, track, plain, by_album)
            && best.is_none_or(|(best, _)| points > best)
        {
            best = Some((points, lyrics));
        }
    }
    best.map(|(_, lyrics)| lyrics.to_owned())
}

/// How well a search result suits the song, and its lyrics; `None` if it doesn't. A
/// result found by album must have the song's title and album, as only those two
/// vouch for it.
fn rate<'a>(
    result: &'a Value,
    track: &Track,
    plain: bool,
    by_album: bool,
) -> Option<(f64, &'a str)> {
    let result = result.as_object()?;
    if is_set(result, "instrumental") {
        return None;
    }
    let same_album = same(result.get("albumName"), &track.album);
    if by_album && !(same_album && same(result.get("trackName"), &track.title)) {
        return None;
    }
    let (mut points, lyrics) = match text(result.get("syncedLyrics")) {
        Some(lyrics) => (100.0, lyrics),
        None if plain => (0.0, text(result.get("plainLyrics"))?),
        None => return None,
    };
    let length = track.duration_ms as f64 / 1000.0;
    if length > 0.0
        && let Some(duration) = result.get("duration").and_then(Value::as_f64)
    {
        let off = (duration - length).abs();
        if off > LENGTH_TOLERANCE {
            return None;
        }
        points += (LENGTH_TOLERANCE - off) * 10.0;
    }
    if same_album {
        points += 20.0;
    }
    Some((points, lyrics))
}

/// Whether `field` is there and neither `null` nor `false`.
fn is_set(result: &Map<String, Value>, field: &str) -> bool {
    !matches!(
        result.get(field),
        None | Some(Value::Null | Value::Bool(false))
    )
}

/// `value` if it's text with something other than spaces in it.
fn text(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .filter(|text| text.bytes().any(|byte| !is_space(byte)))
}

fn same(value: Option<&Value>, name: &str) -> bool {
    text(value).is_some_and(|value| !name.is_empty() && comparable(value) == comparable(name))
}

/// "Song (Remastered 2011)" or "Song - Live", without the addition; `None` if there is
/// none.
fn simplified(title: &str) -> Option<String> {
    let without_brackets = without_bracketed(title);
    let plain = without_dash_addition(&without_brackets).trim_matches(is_space_char);
    (!plain.is_empty() && plain != title).then(|| plain.to_owned())
}

/// `text` without anything in brackets, and the spaces before it.
fn without_bracketed(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut kept = String::with_capacity(text.len());
    let mut copied = 0;
    let mut start = 0;
    while start < bytes.len() {
        let opening = start
            + bytes[start..]
                .iter()
                .take_while(|byte| is_space(**byte))
                .count();
        let closing = matches!(bytes.get(opening), Some(b'(' | b'['))
            .then(|| {
                bytes[opening + 1..]
                    .iter()
                    .position(|byte| matches!(byte, b')' | b']'))
            })
            .flatten();
        match closing {
            Some(closing) => {
                kept.push_str(&text[copied..start]);
                start = opening + 1 + closing + 1;
                copied = start;
            }
            None => start += 1,
        }
    }
    kept.push_str(&text[copied..]);
    kept
}

/// `text` up to " - ", the start of an addition such as " - Live".
fn without_dash_addition(text: &str) -> &str {
    let bytes = text.as_bytes();
    for start in 0..bytes.len() {
        let spaces = bytes[start..]
            .iter()
            .take_while(|byte| is_space(**byte))
            .count();
        let dash = start + spaces;
        if spaces > 0
            && bytes.get(dash) == Some(&b'-')
            && bytes.get(dash + 1).is_some_and(|byte| is_space(*byte))
        {
            return &text[..start];
        }
    }
    text
}

/// A title or album as it's compared: without additions, case, punctuation or spaces,
/// so "Nevermind (Remastered)" and "nevermind" are the same album.
fn comparable(name: &str) -> String {
    let mut plain = simplified(name)
        .unwrap_or_else(|| name.to_owned())
        .to_ascii_lowercase();
    for mark in TYPOGRAPHY {
        plain = plain.replace(mark, "");
    }
    plain.retain(|c| !(c.is_ascii_punctuation() || is_space_char(c)));
    if plain.is_empty() {
        name.to_ascii_lowercase()
    } else {
        plain
    }
}

/// Spaces as C's `isspace` has them, with the vertical tab.
fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t'..=b'\r')
}

fn is_space_char(c: char) -> bool {
    u8::try_from(c).is_ok_and(is_space)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn additions_come_off_titles() {
        assert_eq!(simplified("Song (Live)").as_deref(), Some("Song"));
        assert_eq!(
            simplified("Song [2011] (Remaster)").as_deref(),
            Some("Song")
        );
        assert_eq!(simplified("Song - Live at Home").as_deref(), Some("Song"));
        assert_eq!(
            simplified("Song (Live) - 2011 Mix").as_deref(),
            Some("Song")
        );
        assert_eq!(simplified("Café (Demo]").as_deref(), Some("Café"));
        assert_eq!(simplified("Song (a (b))").as_deref(), Some("Song)"));
        assert_eq!(simplified("Song"), None);
        assert_eq!(simplified("Self-Titled"), None);
        assert_eq!(simplified("(Intro)"), None);
        assert_eq!(simplified("Song (unclosed"), None);
    }

    #[test]
    fn names_compare_without_case_punctuation_or_additions() {
        assert_eq!(comparable("Nevermind (Remastered)"), "nevermind");
        assert_eq!(comparable("Don’t Stop — Now"), comparable("Dont Stop Now"));
        assert_eq!(comparable("!!!"), "!!!");
    }

    #[test]
    fn results_are_rated_by_lyrics_length_and_album() {
        use serde_json::json;
        let track = crate::tests::track();
        let result = |changes: Value| {
            let mut result = json!({
                "trackName": "Song", "albumName": "Album", "duration": 180.0,
                "instrumental": false, "plainLyrics": "plain",
                "syncedLyrics": "[00:01.00] timed",
            });
            if let (Some(result), Some(changes)) = (result.as_object_mut(), changes.as_object()) {
                result.extend(changes.clone());
            }
            result
        };
        let rated = |result: &Value, plain| {
            rate(result, &track, plain, false).map(|(points, lyrics)| (points, lyrics.to_owned()))
        };
        assert_eq!(
            rated(&result(json!({})), false),
            Some((150.0, "[00:01.00] timed".to_owned()))
        );
        let untimed = result(json!({ "syncedLyrics": null }));
        assert_eq!(rated(&untimed, true), Some((50.0, "plain".to_owned())));
        assert_eq!(rated(&untimed, false), None);
        assert_eq!(rated(&result(json!({ "instrumental": true })), true), None);
        assert_eq!(rated(&result(json!({ "duration": 183.5 })), true), None);
        let other_album = result(json!({ "albumName": "Other", "duration": 181.0 }));
        assert_eq!(
            rated(&other_album, true),
            Some((120.0, "[00:01.00] timed".to_owned()))
        );
        assert_eq!(rate(&other_album, &track, true, true), None);
    }
}
