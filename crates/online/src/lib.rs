//! What the app does online, each only once the user switches it on in Preferences:
//! Online Lyrics, which finds lyrics on LRCLIB; Discord Status, which shows the playing
//! song on the user's Discord profile; and ListenBrainz, which adds the songs the user
//! listens to to their ListenBrainz profile. Also the web client plugins' `mp.http`
//! uses.
//!
//! Module overview:
//! - `http`: web requests over HTTPS.
//! - `lyrics`: Online Lyrics' searches, and the songs it found nothing for.
//! - `discord`: the connection to the Discord app on this computer, and what Discord
//!   Status shows there.
//! - `listenbrainz`: which plays count as listens, and sending them.

mod discord;
mod http;
pub mod listenbrainz;
mod lyrics;

pub use discord::{Activity, DiscordConfig, DiscordPresence, StatusDisplay, status_activity};
pub use http::{
    HttpClient, HttpRequest, HttpResponse, MAX_BODY_BYTES, Offline, WebClient, with_query,
};
pub use lyrics::OnlineLyrics;

#[cfg(test)]
mod tests {
    use mp_core::{AudioFormat, Track, TrackId};

    /// A song with a title, artist and album, three minutes long.
    pub(crate) fn track() -> Track {
        Track {
            id: TrackId(7),
            path: "/music/Artist/Album/01 Song.flac".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            album_artist: String::new(),
            genre: String::new(),
            year: None,
            track_number: Some(1),
            disc_number: None,
            duration_ms: 180_000,
            format: AudioFormat::Flac,
            sample_rate: None,
            bit_depth: None,
            channels: None,
            bitrate_kbps: None,
            file_size: 0,
            modified: 0,
            added: 0,
            cover: None,
        }
    }
}
