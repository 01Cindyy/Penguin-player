//! What Discord Status shows for the playing song, with the details the user chose.

use std::time::Duration;

use mp_core::{DiscordStatusSettings, DiscordStatusText, PlaybackState, Track};

use super::{Activity, MAX_TEXT_CHARS, StatusDisplay};

/// The picture: the app's icon, uploaded to its Discord application by this name.
/// Discord can't show covers from this computer.
const PICTURE: &str = "penguin";

/// What Discord shows for `track`, `elapsed` into it, while the player is `state`, or
/// `None` to show nothing.
pub fn status_activity(
    track: Option<&Track>,
    state: PlaybackState,
    elapsed: Duration,
    settings: &DiscordStatusSettings,
) -> Option<Activity> {
    let track = track?;
    let paused = state == PlaybackState::Paused;
    if state == PlaybackState::Stopped || (paused && !settings.paused) {
        return None;
    }
    let details = settings.title.then(|| track.title.clone());
    let mut line = (settings.artist && !track.artist.is_empty()).then(|| track.artist.clone());
    let album = (settings.album && !track.album.is_empty()).then(|| track.album.clone());
    let mut activity = Activity {
        large_image: Some(PICTURE.to_owned()),
        ..Activity::default()
    };
    if paused {
        line = Some(match line {
            Some(artist) => format!("{artist} · Paused"),
            None => "Paused".to_owned(),
        });
    } else if settings.progress && track.duration_ms > 0 {
        activity.set_progress(elapsed.min(track.duration()), Some(track.duration()));
    }
    activity.status_display = match settings.status {
        DiscordStatusText::Artist if line.is_some() && !paused => StatusDisplay::State,
        DiscordStatusText::Title if details.is_some() => StatusDisplay::Details,
        _ => StatusDisplay::Name,
    };
    activity.details = details.and_then(shown);
    activity.state = line.and_then(shown);
    activity.large_text = album.and_then(shown);
    Some(activity)
}

/// `text` as Discord takes it: cut to [`MAX_TEXT_CHARS`], and none if it's blank.
fn shown(text: String) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    match text.char_indices().nth(MAX_TEXT_CHARS) {
        Some((end, _)) => Some(format!("{}…", &text[..end])),
        None => Some(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::track;

    fn shown_for(state: PlaybackState, settings: &DiscordStatusSettings) -> Option<Activity> {
        status_activity(Some(&track()), state, Duration::from_secs(10), settings)
    }

    #[test]
    fn a_playing_song_shows_what_the_user_chose() {
        let settings = DiscordStatusSettings::default();
        let playing = shown_for(PlaybackState::Playing, &settings).unwrap();
        assert_eq!(playing.details.as_deref(), Some("Song"));
        assert_eq!(playing.state.as_deref(), Some("Artist"));
        assert_eq!(playing.large_text.as_deref(), Some("Album"));
        assert_eq!(playing.large_image.as_deref(), Some("penguin"));
        assert_eq!(playing.status_display, StatusDisplay::Name);
        let (start, end) = (playing.started_ms.unwrap(), playing.ends_ms.unwrap());
        assert_eq!(end - start, 180_000);

        let private = DiscordStatusSettings {
            artist: false,
            album: false,
            progress: false,
            status: DiscordStatusText::Title,
            ..settings.clone()
        };
        let playing = shown_for(PlaybackState::Playing, &private).unwrap();
        assert_eq!(playing.state, None);
        assert_eq!(playing.large_text, None);
        assert_eq!(playing.started_ms, None);
        assert_eq!(playing.status_display, StatusDisplay::Details);

        let artist_status = DiscordStatusSettings {
            status: DiscordStatusText::Artist,
            ..settings
        };
        let playing = shown_for(PlaybackState::Playing, &artist_status).unwrap();
        assert_eq!(playing.status_display, StatusDisplay::State);
    }

    #[test]
    fn paused_songs_show_only_if_the_user_wants() {
        let settings = DiscordStatusSettings::default();
        assert_eq!(shown_for(PlaybackState::Paused, &settings), None);
        assert_eq!(shown_for(PlaybackState::Stopped, &settings), None);
        assert_eq!(
            status_activity(None, PlaybackState::Playing, Duration::ZERO, &settings),
            None
        );

        let paused = DiscordStatusSettings {
            paused: true,
            status: DiscordStatusText::Artist,
            ..settings
        };
        let shown = shown_for(PlaybackState::Paused, &paused).unwrap();
        assert_eq!(shown.state.as_deref(), Some("Artist · Paused"));
        assert_eq!(shown.started_ms, None);
        assert_eq!(shown.status_display, StatusDisplay::Name);
        let no_artist = DiscordStatusSettings {
            artist: false,
            ..paused
        };
        let shown = shown_for(PlaybackState::Paused, &no_artist).unwrap();
        assert_eq!(shown.state.as_deref(), Some("Paused"));
    }

    #[test]
    fn texts_are_cut_to_what_discord_takes() {
        assert_eq!(shown("  ".into()), None);
        assert_eq!(shown("Song".into()), Some("Song".into()));
        let long = "é".repeat(MAX_TEXT_CHARS + 5);
        let cut = shown(long).unwrap();
        assert_eq!(cut.chars().count(), MAX_TEXT_CHARS + 1);
        assert!(cut.ends_with('…'));
    }
}
