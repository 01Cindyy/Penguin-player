//! Which plays count as listens: those of songs at least 30 seconds long, once half the
//! song or four minutes of it has played, whichever is sooner. Only time spent playing
//! counts, so pausing or skipping ahead doesn't bring a listen closer.

use std::time::{Duration, Instant};

use mp_core::Track;
use serde_json::Value;

/// Shorter songs aren't sent at all.
const MIN_LENGTH: Duration = Duration::from_secs(30);
/// A play counts after at most this long, even of a long song.
const MAX_WAIT: Duration = Duration::from_secs(4 * 60);

/// The play under way, from when its song starts until the next one does.
#[derive(Debug, Default)]
pub struct Plays {
    current: Option<Play>,
}

#[derive(Debug)]
struct Play {
    track: Track,
    /// When it began playing, in seconds since 1970; `None` until it does.
    listened_at: Option<i64>,
    /// Time played before `playing_since`.
    played: Duration,
    /// When it last started or resumed playing, while it plays.
    playing_since: Option<Instant>,
    /// Whether it was sent as a listen.
    counted: bool,
}

impl Plays {
    /// A play of `track` begins, which counts afresh even if the song is the same one
    /// again. Returns what to send as playing now, if it's playing.
    pub fn start(
        &mut self,
        track: Track,
        playing: bool,
        now: Instant,
        unix_now: i64,
    ) -> Option<Value> {
        self.current = can_count(&track).then_some(Play {
            track,
            listened_at: None,
            played: Duration::ZERO,
            playing_since: None,
            counted: false,
        });
        self.set_playing(playing, now, unix_now)
    }

    /// The player started, paused or stopped. Returns what to send as playing now when
    /// the play first starts playing.
    pub fn set_playing(&mut self, playing: bool, now: Instant, unix_now: i64) -> Option<Value> {
        let play = self.current.as_mut()?;
        match (playing, play.playing_since) {
            (true, None) => {
                play.playing_since = Some(now);
                if play.listened_at.is_none() {
                    play.listened_at = Some(unix_now);
                    return Some(super::listen(&play.track, None));
                }
            }
            (false, Some(since)) => {
                play.played += now.saturating_duration_since(since);
                play.playing_since = None;
            }
            _ => {}
        }
        None
    }

    /// How long until the play counts as a listen, while it plays and hasn't yet.
    pub fn due_in(&self, now: Instant) -> Option<Duration> {
        let play = self.current.as_ref().filter(|play| !play.counted)?;
        let played = play.played + now.saturating_duration_since(play.playing_since?);
        Some(needed(&play.track).saturating_sub(played))
    }

    /// The listen to send once the play counts, only once per play.
    pub fn take_listen(&mut self, now: Instant) -> Option<Value> {
        if !self.due_in(now)?.is_zero() {
            return None;
        }
        let play = self.current.as_mut()?;
        play.counted = true;
        Some(super::listen(&play.track, play.listened_at))
    }

    /// Forgets the play under way, such as when listens are no longer sent.
    pub fn clear(&mut self) {
        self.current = None;
    }
}

/// Whether plays of `track` can count: it has the title and artist ListenBrainz needs,
/// and isn't too short.
fn can_count(track: &Track) -> bool {
    !track.title.trim().is_empty()
        && !track.artist.trim().is_empty()
        && (track.duration_ms == 0 || track.duration() >= MIN_LENGTH)
}

/// How long `track` must play to count. Songs of unknown length need four minutes.
fn needed(track: &Track) -> Duration {
    if track.duration_ms == 0 {
        MAX_WAIT
    } else {
        (track.duration() / 2).min(MAX_WAIT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::track;

    const SECOND: Duration = Duration::from_secs(1);

    fn with_length(seconds: u64) -> Track {
        Track {
            duration_ms: seconds * 1000,
            ..track()
        }
    }

    #[test]
    fn a_play_counts_after_half_the_song_or_four_minutes() {
        let start = Instant::now();
        let mut plays = Plays::default();
        let playing = plays.start(with_length(180), true, start, 1000).unwrap();
        assert_eq!(playing.get("listened_at"), None, "playing now has no time");
        assert_eq!(plays.due_in(start), Some(90 * SECOND));
        assert_eq!(plays.take_listen(start + 89 * SECOND), None);
        let listen = plays.take_listen(start + 90 * SECOND).unwrap();
        assert_eq!(listen["listened_at"], 1000);
        assert_eq!(plays.take_listen(start + 170 * SECOND), None, "only once");
        assert_eq!(plays.due_in(start + 170 * SECOND), None);

        plays.start(with_length(20 * 60), true, start, 1000);
        assert_eq!(plays.due_in(start), Some(240 * SECOND));
        plays.start(with_length(0), true, start, 1000);
        assert_eq!(plays.due_in(start), Some(240 * SECOND), "unknown length");
    }

    #[test]
    fn only_time_spent_playing_counts() {
        let start = Instant::now();
        let mut plays = Plays::default();
        assert!(plays.start(with_length(100), false, start, 1000).is_none());
        assert_eq!(plays.due_in(start), None, "not playing yet");

        let playing = plays.set_playing(true, start + 60 * SECOND, 1060);
        assert!(playing.is_some(), "playing now once it plays");
        assert_eq!(plays.set_playing(false, start + 80 * SECOND, 1080), None);
        assert_eq!(plays.due_in(start + 500 * SECOND), None, "paused");
        assert_eq!(plays.set_playing(true, start + 500 * SECOND, 1500), None);
        assert_eq!(plays.due_in(start + 500 * SECOND), Some(30 * SECOND));
        let listen = plays.take_listen(start + 530 * SECOND).unwrap();
        assert_eq!(listen["listened_at"], 1060, "when it began playing");

        // The same song again is a new play.
        assert!(plays.start(with_length(100), true, start, 2000).is_some());
        assert_eq!(plays.due_in(start), Some(50 * SECOND));
    }

    #[test]
    fn short_songs_and_songs_without_artist_or_title_dont_count() {
        let start = Instant::now();
        let mut plays = Plays::default();
        assert_eq!(plays.start(with_length(29), true, start, 0), None);
        assert_eq!(plays.due_in(start), None);
        assert!(plays.start(with_length(30), true, start, 0).is_some());
        for unnamed in [
            Track {
                artist: " ".into(),
                ..track()
            },
            Track {
                title: String::new(),
                ..track()
            },
        ] {
            assert_eq!(plays.start(unnamed, true, start, 0), None);
            assert_eq!(plays.take_listen(start + 300 * SECOND), None);
        }
    }
}
