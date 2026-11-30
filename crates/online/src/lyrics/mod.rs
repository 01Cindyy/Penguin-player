//! Online Lyrics: lyrics from LRCLIB (https://lrclib.net), a free and open lyrics
//! database, for songs that have none of their own, or for songs whose own lyrics the
//! user would rather replace. Only a song's title, artist and album are sent; its
//! length stays here and helps pick the right match.

mod not_found;
mod search;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mp_core::util::unix_now;
use mp_core::{OnlineLyricsSettings, OwnLyrics, PreferOnlineLyrics, Track};

use crate::http::HttpClient;
use not_found::NotFound;

/// Most bytes of lyrics taken, as from a plugin.
const MAX_LYRICS_BYTES: usize = 1024 * 1024;

pub struct OnlineLyrics {
    http: Arc<dyn HttpClient>,
    not_found: Mutex<NotFound>,
}

impl OnlineLyrics {
    /// Searches through `http`, remembering songs it found no lyrics for in
    /// `not_found_file`.
    pub fn new(http: Arc<dyn HttpClient>, not_found_file: PathBuf) -> Self {
        Self {
            http,
            not_found: Mutex::new(NotFound::new(not_found_file)),
        }
    }

    /// The lyrics LRCLIB has for `track`, whose own are `own`, as LRC or plain text, or
    /// `None` if it has none it may show with `settings`. Waits for LRCLIB, so call it
    /// away from the main thread.
    pub fn find(
        &self,
        track: &Track,
        own: OwnLyrics,
        settings: &OnlineLyricsSettings,
    ) -> Option<String> {
        // A title alone matches too many songs.
        if !settings.search().covers(own) || (track.artist.is_empty() && track.album.is_empty()) {
            return None;
        }
        // Untimed lyrics never replace timed ones, and replace untimed ones only when
        // online lyrics are always preferred.
        let plain = settings.plain
            && (own == OwnLyrics::Missing
                || (own == OwnLyrics::Untimed && settings.prefer == PreferOnlineLyrics::Always));
        // A song without timed lyrics may still have untimed ones.
        let key = search::key(track);
        let timed_key = format!("{key}\ntimed");
        {
            let mut not_found = self.not_found();
            let now = now();
            if not_found.contains(&key, now) || (!plain && not_found.contains(&timed_key, now)) {
                return None;
            }
        }
        match search::find(&*self.http, track, plain) {
            Ok(Some(lyrics)) => Some(lyrics)
                .filter(|lyrics| lyrics.len() <= MAX_LYRICS_BYTES && own.accepts(lyrics)),
            Ok(None) => {
                let missing = if plain { key } else { timed_key };
                self.not_found().remember(missing, now());
                None
            }
            Err(search::Unreachable) => None,
        }
    }

    fn not_found(&self) -> MutexGuard<'_, NotFound> {
        self.not_found
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Seconds since 1970.
fn now() -> u64 {
    u64::try_from(unix_now()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use mp_core::OnlineLyricsSettings;

    use super::*;
    use crate::http::{HttpRequest, HttpResponse};
    use crate::tests::track;

    type Answer = dyn Fn(&HttpRequest) -> Result<HttpResponse, String> + Send + Sync;

    /// A stand-in for LRCLIB: answers with `answer` and remembers every request.
    struct FakeWeb {
        answer: Box<Answer>,
        urls: Mutex<Vec<String>>,
    }

    impl HttpClient for FakeWeb {
        fn get(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
            self.urls.lock().unwrap().push(request.url.clone());
            (self.answer)(request)
        }
    }

    struct Test {
        web: Arc<FakeWeb>,
        lyrics: OnlineLyrics,
        _dir: tempfile::TempDir,
    }

    impl Test {
        fn new(
            answer: impl Fn(&HttpRequest) -> Result<HttpResponse, String> + Send + Sync + 'static,
        ) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let web = Arc::new(FakeWeb {
                answer: Box::new(answer),
                urls: Mutex::default(),
            });
            let lyrics = OnlineLyrics::new(web.clone(), dir.path().join("not-found.json"));
            Self {
                web,
                lyrics,
                _dir: dir,
            }
        }

        fn urls(&self) -> Vec<String> {
            self.web.urls.lock().unwrap().clone()
        }
    }

    fn ok(body: &str) -> Result<HttpResponse, String> {
        Ok(HttpResponse {
            status: 200,
            body: body.as_bytes().to_vec(),
            retry_after: None,
        })
    }

    fn on() -> OnlineLyricsSettings {
        OnlineLyricsSettings {
            enabled: true,
            ..OnlineLyricsSettings::default()
        }
    }

    #[test]
    fn picks_the_best_match_by_title_and_artist() {
        let test = Test::new(|_| {
            ok(r#"[
                { "trackName": "Song", "artistName": "Artist", "albumName": "Other Album",
                  "duration": 180.5, "instrumental": false,
                  "plainLyrics": "wrong album", "syncedLyrics": "[00:01.00] wrong album" },
                { "trackName": "Song", "artistName": "Artist", "albumName": "Album",
                  "duration": 179.0, "instrumental": false,
                  "plainLyrics": "right", "syncedLyrics": "[00:01.00] right" },
                { "trackName": "Song (Live)", "artistName": "Artist", "albumName": "Album",
                  "duration": 260.0, "instrumental": false,
                  "plainLyrics": "too long", "syncedLyrics": "[00:01.00] too long" }
            ]"#)
        });
        assert_eq!(
            test.lyrics
                .find(&track(), OwnLyrics::Missing, &on())
                .as_deref(),
            Some("[00:01.00] right")
        );
        assert_eq!(
            test.urls(),
            ["https://lrclib.net/api/search?artist_name=Artist&track_name=Song"]
        );
    }

    #[test]
    fn tries_a_simpler_title_and_remembers_songs_without_lyrics() {
        let test = Test::new(|_| ok("[]"));
        let mut remaster = track();
        remaster.title = "Song (2011 Remaster)".into();

        assert_eq!(test.lyrics.find(&remaster, OwnLyrics::Missing, &on()), None);
        assert_eq!(
            test.urls(),
            [
                "https://lrclib.net/api/search?artist_name=Artist&track_name=Song%20%282011%20Remaster%29",
                "https://lrclib.net/api/search?artist_name=Artist&track_name=Song",
                "https://lrclib.net/api/search?album_name=Album&track_name=Song",
            ]
        );
        assert_eq!(test.lyrics.find(&remaster, OwnLyrics::Missing, &on()), None);
        assert_eq!(
            test.urls().len(),
            3,
            "asked again for a song without lyrics"
        );
    }

    #[test]
    fn replaces_songs_own_lyrics_only_with_better_ones() {
        // LRCLIB has untimed lyrics for "Song" and timed ones for "Other".
        let test = Test::new(|request: &HttpRequest| {
            let (title, lyrics) = if request.url.contains("track_name=Song") {
                (
                    "Song",
                    r#""plainLyrics": "plain only", "syncedLyrics": null"#,
                )
            } else {
                (
                    "Other",
                    r#""plainLyrics": "other", "syncedLyrics": "[00:01.00] other""#,
                )
            };
            ok(&format!(
                r#"[{{ "trackName": "{title}", "artistName": "Artist", "albumName": "Album",
                      "duration": 180.0, "instrumental": false, {lyrics} }}]"#
            ))
        });
        let mut other = track();
        other.title = "Other".into();
        let find = |track: &Track, own, prefer| {
            let settings = OnlineLyricsSettings { prefer, ..on() };
            test.lyrics.find(track, own, &settings)
        };

        let untimed = PreferOnlineLyrics::Untimed;
        assert_eq!(
            find(&track(), OwnLyrics::Untimed, untimed),
            None,
            "only untimed online"
        );
        assert_eq!(test.urls().len(), 2, "by artist, then by album");
        assert_eq!(find(&track(), OwnLyrics::Untimed, untimed), None);
        assert_eq!(
            test.urls().len(),
            2,
            "asked again for timed lyrics LRCLIB lacks"
        );
        assert_eq!(
            find(&track(), OwnLyrics::Missing, untimed).as_deref(),
            Some("plain only")
        );
        assert_eq!(test.urls().len(), 3);
        assert_eq!(find(&other, OwnLyrics::Timed, untimed), None);
        assert_eq!(test.urls().len(), 3, "asked about a song with timed lyrics");

        let always = PreferOnlineLyrics::Always;
        assert_eq!(
            find(&other, OwnLyrics::Timed, always).as_deref(),
            Some("[00:01.00] other")
        );
        assert_eq!(
            find(&track(), OwnLyrics::Untimed, always).as_deref(),
            Some("plain only")
        );
        assert_eq!(test.urls().len(), 5);
    }

    /// A song whose artist LRCLIB names differently, or that has no artist, is found by
    /// its title and album, as long as both match.
    #[test]
    fn finds_songs_by_title_and_album() {
        let test = Test::new(|request: &HttpRequest| {
            if request.url.contains("artist_name=") {
                return ok("[]");
            }
            ok(r#"[
                { "trackName": "Song", "artistName": "Someone Else", "albumName": "Other Album",
                  "duration": 180.0, "instrumental": false,
                  "plainLyrics": "wrong album", "syncedLyrics": "[00:01.00] wrong album" },
                { "trackName": "Song, Part Two", "artistName": "The Artist", "albumName": "Album",
                  "duration": 180.0, "instrumental": false,
                  "plainLyrics": "wrong title", "syncedLyrics": "[00:01.00] wrong title" },
                { "trackName": "Song ", "artistName": "The Artist", "albumName": "album (Remastered)",
                  "duration": 179.0, "instrumental": false,
                  "plainLyrics": "right", "syncedLyrics": "[00:01.00] right" }
            ]"#)
        });
        let mut deluxe = track();
        deluxe.album = "Album (Deluxe Edition)".into();
        let mut no_artist = track();
        no_artist.artist = String::new();

        for song in [deluxe, no_artist] {
            assert_eq!(
                test.lyrics
                    .find(&song, OwnLyrics::Missing, &on())
                    .as_deref(),
                Some("[00:01.00] right")
            );
        }
        assert_eq!(
            test.urls(),
            [
                "https://lrclib.net/api/search?artist_name=Artist&track_name=Song",
                "https://lrclib.net/api/search?album_name=Album&track_name=Song",
                "https://lrclib.net/api/search?album_name=Album&track_name=Song",
            ]
        );
    }

    #[test]
    fn tries_again_when_lrclib_cant_be_reached() {
        for answer in [
            Err("offline".to_owned()),
            Ok(HttpResponse {
                status: 503,
                body: Vec::new(),
                retry_after: None,
            }),
        ] {
            let test = Test::new(move |_| answer.clone());
            for _ in 0..2 {
                assert_eq!(test.lyrics.find(&track(), OwnLyrics::Missing, &on()), None);
            }
            assert_eq!(test.urls().len(), 2);
        }
    }

    #[test]
    fn asks_only_when_switched_on_and_about_songs_it_may_replace() {
        let test = Test::new(|_| ok("[]"));
        let off = OnlineLyricsSettings::default();
        assert_eq!(test.lyrics.find(&track(), OwnLyrics::Missing, &off), None);
        assert_eq!(test.lyrics.find(&track(), OwnLyrics::Untimed, &on()), None);
        let mut title_only = track();
        title_only.artist = String::new();
        title_only.album = String::new();
        assert_eq!(
            test.lyrics.find(&title_only, OwnLyrics::Missing, &on()),
            None
        );
        assert!(test.urls().is_empty());
    }
}
