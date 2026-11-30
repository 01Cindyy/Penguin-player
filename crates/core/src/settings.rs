use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::files::write_atomically;
use crate::lyrics_search::LyricsSearch;
use crate::queue::RepeatMode;

pub const DEFAULT_THEME_ID: &str = "penguin";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorSchemePreference {
    #[default]
    System,
    Light,
    Dark,
}

/// How rounded the interface is. `Round` keeps the active theme's own corner radii,
/// pills and circles included; the other two override them for every theme. `Slight`,
/// the default, sizes each radius by what it rounds: controls, then cards, then the
/// window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CornerStyle {
    Square,
    #[default]
    Slight,
    Round,
}

/// How much of the sidebar Now Playing shows. Other pages always show all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NowPlayingSidebar {
    /// Only its icons.
    #[default]
    Icons,
    Hidden,
    /// All of it, resized by dragging like on other pages.
    Full,
}

impl NowPlayingSidebar {
    /// Icons → Hidden → Full → Icons, the order its button steps through.
    pub fn cycle(self) -> Self {
        match self {
            NowPlayingSidebar::Icons => NowPlayingSidebar::Hidden,
            NowPlayingSidebar::Hidden => NowPlayingSidebar::Full,
            NowPlayingSidebar::Full => NowPlayingSidebar::Icons,
        }
    }
}

/// Window translucency, which works with any theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Transparency {
    pub enabled: bool,
    /// Ask the compositor to blur what shows through (where it supports that).
    pub blur: bool,
}

impl Default for Transparency {
    fn default() -> Self {
        Self {
            enabled: false,
            blur: true,
        }
    }
}

/// The window's size, and the sizes its panes were dragged to, in pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowState {
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    pub sidebar_width: i32,
    /// The sidebar was dragged so narrow that it shows only icons.
    pub sidebar_icons_only: bool,
    pub queue_width: i32,
    /// The visualiser's height, set by dragging the player bar's top edge.
    pub visualizer_height: i32,
    /// Now Playing shows the lyrics.
    pub now_playing_lyrics: bool,
    pub now_playing_sidebar: NowPlayingSidebar,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            width: 1180,
            height: 760,
            maximized: false,
            sidebar_width: 250,
            sidebar_icons_only: false,
            queue_width: 320,
            visualizer_height: 22,
            now_playing_lyrics: false,
            now_playing_sidebar: NowPlayingSidebar::Icons,
        }
    }
}

/// What a plugin may do beyond its sandbox. Plugins ask for these in `plugin.json`, and
/// the user allows them when switching the plugin on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginPermissions {
    /// Websites (host names, such as `lrclib.net`) it may fetch from over HTTPS.
    pub network: Vec<String>,
}

impl PluginPermissions {
    pub fn is_empty(&self) -> bool {
        self.network.is_empty()
    }

    /// Whether these permissions include everything in `other`.
    pub fn covers(&self, other: &Self) -> bool {
        other
            .network
            .iter()
            .all(|host| self.network.iter().any(|allowed| allowed == host))
    }

    /// What both allow.
    pub fn intersection(&self, other: &Self) -> Self {
        Self {
            network: self
                .network
                .iter()
                .filter(|host| other.network.contains(host))
                .cloned()
                .collect(),
        }
    }
}

/// Online Lyrics: lyrics from LRCLIB for songs that have none of their own, or better
/// ones if the user prefers, when Now Playing shows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OnlineLyricsSettings {
    pub enabled: bool,
    pub prefer: PreferOnlineLyrics,
    /// Show lyrics without timing when LRCLIB has no timed ones.
    pub plain: bool,
}

impl Default for OnlineLyricsSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            prefer: PreferOnlineLyrics::Never,
            plain: true,
        }
    }
}

impl OnlineLyricsSettings {
    /// The songs Online Lyrics looks up.
    pub fn search(&self) -> LyricsSearch {
        if !self.enabled {
            return LyricsSearch::Off;
        }
        match self.prefer {
            PreferOnlineLyrics::Never => LyricsSearch::Missing,
            PreferOnlineLyrics::Untimed => LyricsSearch::Untimed,
            PreferOnlineLyrics::Always => LyricsSearch::All,
        }
    }
}

/// Which of songs' own lyrics those found online replace. Timed lyrics always win over
/// untimed ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreferOnlineLyrics {
    /// None: only songs without lyrics get them.
    #[default]
    Never,
    /// Untimed lyrics.
    Untimed,
    /// All, where LRCLIB has lyrics.
    Always,
}

/// Discord Status: the playing song on the user's Discord profile, with the details
/// they choose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscordStatusSettings {
    pub enabled: bool,
    pub title: bool,
    pub artist: bool,
    /// Shown when pointing at the picture.
    pub album: bool,
    /// How far into the song it is.
    pub progress: bool,
    /// Keep showing a song while it's paused.
    pub paused: bool,
    pub status: DiscordStatusText,
}

impl Default for DiscordStatusSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            title: true,
            artist: true,
            album: true,
            progress: true,
            paused: false,
            status: DiscordStatusText::Name,
        }
    }
}

/// What member lists show after "Listening to".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiscordStatusText {
    /// The app's name.
    #[default]
    Name,
    Artist,
    Title,
}

/// ListenBrainz: the songs the user listens to, added to their ListenBrainz profile or
/// to a server that works like ListenBrainz.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListenBrainzSettings {
    pub enabled: bool,
    /// The user's token, from their ListenBrainz settings. Empty until they connect.
    pub token: String,
    /// The account's name, as the server gave it when connecting.
    pub user_name: String,
    /// The API address of a server that works like ListenBrainz, such as a self-hosted
    /// one; empty for ListenBrainz itself.
    pub server: String,
}

impl ListenBrainzSettings {
    /// ListenBrainz' own API.
    pub const DEFAULT_SERVER: &str = "https://api.listenbrainz.org";

    /// The API address listens go to.
    pub fn server_url(&self) -> &str {
        Self::url_of(&self.server)
    }

    /// The API address `server`, as the user typed it, names: ListenBrainz' own for
    /// none.
    pub fn url_of(server: &str) -> &str {
        match server.trim().trim_end_matches('/') {
            "" => Self::DEFAULT_SERVER,
            server => server,
        }
    }

    /// Whether listens are sent: switched on, with an account connected.
    pub fn is_active(&self) -> bool {
        self.enabled && !self.token.is_empty()
    }
}

/// Up to 1.3, Online Lyrics and Discord Status were plugins included with the app, by
/// these ids.
const ONLINE_LYRICS_PLUGIN: &str = "online-lyrics";
const DISCORD_STATUS_PLUGIN: &str = "discord-status";

/// User preferences, stored as `settings.json` in the config directory.
///
/// Unknown or missing fields fall back to their defaults, so adding a field never
/// breaks an existing settings file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Root folder of the music library. `None` until the user picks one.
    #[serde(with = "crate::stored_path")]
    pub music_folder: Option<PathBuf>,
    /// Watch the music folder and update the library automatically.
    pub watch_music_folder: bool,
    /// Id of the active theme (a built-in id or a user theme folder name).
    pub theme: String,
    pub color_scheme: ColorSchemePreference,
    pub corners: CornerStyle,
    pub transparency: Transparency,
    /// Crisper lines and a soft shadow between the bars and the page.
    pub defined_edges: bool,
    /// Show the playing song's bit depth, sample rate and bit rate, not just its format.
    pub quality_details: bool,
    /// Show the spectrum visualiser above the seek bar.
    pub visualizer: bool,
    /// Use the song's waveform as the seek bar instead of a plain line.
    pub waveform_seek_bar: bool,
    /// The volume slider's level in `0.0..=1.0`. The output plays it at the level
    /// cubed, as desktop volume controls do.
    #[serde(rename = "volume_level")]
    pub volume: f32,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub gapless: bool,
    /// Ids of plugins the user has switched on.
    pub enabled_plugins: Vec<String>,
    /// What the user allowed each plugin to do when switching it on, by plugin id.
    pub plugin_permissions: BTreeMap<String, PluginPermissions>,
    /// The user's choices in each plugin's settings, by plugin id and setting key.
    /// Settings left at their defaults are missing.
    pub plugin_settings: BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
    pub online_lyrics: OnlineLyricsSettings,
    pub discord_status: DiscordStatusSettings,
    pub listenbrainz: ListenBrainzSettings,
    /// Save lyrics found online as `.lrc` files beside the songs, rather than only in
    /// the cache.
    pub save_found_lyrics: bool,
    /// Draw with the processor rather than the graphics card, which takes much less
    /// memory. Read when the app starts.
    pub low_memory: bool,
    pub window: WindowState,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            music_folder: None,
            watch_music_folder: true,
            theme: DEFAULT_THEME_ID.to_owned(),
            color_scheme: ColorSchemePreference::System,
            corners: CornerStyle::default(),
            transparency: Transparency::default(),
            defined_edges: false,
            quality_details: false,
            visualizer: true,
            waveform_seek_bar: false,
            volume: 0.8,
            muted: false,
            shuffle: false,
            repeat: RepeatMode::Off,
            gapless: true,
            enabled_plugins: Vec::new(),
            plugin_permissions: BTreeMap::new(),
            plugin_settings: BTreeMap::new(),
            online_lyrics: OnlineLyricsSettings::default(),
            discord_status: DiscordStatusSettings::default(),
            listenbrainz: ListenBrainzSettings::default(),
            save_found_lyrics: false,
            low_memory: false,
            window: WindowState::default(),
        }
    }
}

impl Settings {
    /// Loads settings, falling back to defaults if the file is missing. A file that
    /// cannot be parsed is kept as `settings.json.bak` so the user's edits aren't lost.
    pub fn load(path: &Path) -> Self {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(err) => {
                log::warn!("Could not read {}: {err}", path.display());
                return Self::default();
            }
        };
        match serde_json::from_str::<Settings>(&text) {
            Ok(mut settings) => {
                settings.carry_over_volume(&text);
                settings.carry_over_included_plugins(&text);
                settings.sanitized()
            }
            Err(err) => {
                log::warn!(
                    "Invalid settings in {}: {err}; using defaults",
                    path.display()
                );
                let backup = path.with_extension("json.bak");
                if let Err(err) = std::fs::rename(path, &backup) {
                    log::warn!("Could not back up {}: {err}", path.display());
                }
                Self::default()
            }
        }
    }

    /// Writes atomically, so a crash can't leave a half-written file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        write_atomically(path, json.as_bytes())
    }

    /// Penguin Player 1.0 stored the volume as the output's gain, under `volume`. Its
    /// level is the cube root, so the music plays exactly as loud as before.
    fn carry_over_volume(&mut self, text: &str) {
        #[derive(Deserialize)]
        struct Stored {
            volume: Option<f32>,
            volume_level: Option<f32>,
        }
        if let Ok(Stored {
            volume: Some(gain),
            volume_level: None,
        }) = serde_json::from_str(text)
        {
            self.volume = gain.cbrt();
        }
    }

    /// Settings from 1.3 or earlier, where Online Lyrics and Discord Status were plugins,
    /// keep them on or off and set as they were. Their ids are then free for the user's
    /// own plugins, so nothing of the old plugins is kept under them.
    fn carry_over_included_plugins(&mut self, text: &str) {
        #[derive(Deserialize)]
        struct Stored {
            online_lyrics: Option<serde::de::IgnoredAny>,
            discord_status: Option<serde::de::IgnoredAny>,
        }
        let Ok(stored) = serde_json::from_str::<Stored>(text) else {
            return;
        };
        if stored.online_lyrics.is_none() {
            self.online_lyrics = self.take_plugin(ONLINE_LYRICS_PLUGIN, |enabled, settings| {
                OnlineLyricsSettings {
                    enabled,
                    ..settings.unwrap_or_default()
                }
            });
        }
        if stored.discord_status.is_none() {
            self.discord_status = self.take_plugin(DISCORD_STATUS_PLUGIN, |enabled, settings| {
                DiscordStatusSettings {
                    enabled,
                    ..settings.unwrap_or_default()
                }
            });
        }
    }

    /// Removes plugin `id` and makes its replacement from whether it was switched on and
    /// its settings, which the replacement reads by the same names (`None` if they
    /// don't fit it).
    fn take_plugin<T: serde::de::DeserializeOwned>(
        &mut self,
        id: &str,
        replacement: impl FnOnce(bool, Option<T>) -> T,
    ) -> T {
        let enabled = self.enabled_plugins.iter().any(|enabled| enabled == id);
        self.enabled_plugins.retain(|enabled| enabled != id);
        self.plugin_permissions.remove(id);
        let settings = self.plugin_settings.remove(id).unwrap_or_default();
        replacement(
            enabled,
            serde_json::from_value(serde_json::Value::Object(settings)).ok(),
        )
    }

    fn sanitized(mut self) -> Self {
        self.volume = if self.volume.is_finite() {
            self.volume.clamp(0.0, 1.0)
        } else {
            Settings::default().volume
        };
        if self.theme.trim().is_empty() {
            self.theme = DEFAULT_THEME_ID.to_owned();
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let settings = Settings {
            music_folder: Some("/music".into()),
            volume: 0.5,
            repeat: RepeatMode::All,
            enabled_plugins: vec!["now-playing".into()],
            visualizer: false,
            defined_edges: true,
            quality_details: true,
            window: WindowState {
                sidebar_width: 300,
                sidebar_icons_only: true,
                now_playing_sidebar: NowPlayingSidebar::Full,
                ..WindowState::default()
            },
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
    }

    #[test]
    fn music_folders_are_stored_as_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let settings = Settings {
            music_folder: Some("/music/Café".into()),
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(json.contains(r#""music_folder": "/music/Café""#), "{json}");
        std::fs::write(&path, r#"{ "music_folder": null }"#).unwrap();
        assert_eq!(Settings::load(&path).music_folder, None);
    }

    #[cfg(unix)]
    #[test]
    fn music_folders_that_are_not_unicode_round_trip() {
        use std::os::unix::ffi::OsStrExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let settings = Settings {
            music_folder: Some(std::ffi::OsStr::from_bytes(b"/music/caf\xe9").into()),
            volume: 0.25,
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{ "volume_level": 4.0, "repeat": "one" }"#).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.volume, 1.0);
        assert_eq!(settings.repeat, RepeatMode::One);
        assert!(settings.gapless);
        assert!(
            settings.visualizer,
            "settings from before the visualiser show it"
        );
        assert!(!settings.defined_edges && !settings.quality_details);
        assert!(!settings.low_memory);
        assert!(!settings.online_lyrics.enabled && !settings.discord_status.enabled);
        assert!(settings.online_lyrics.plain && settings.discord_status.title);
        assert_eq!(settings.theme, DEFAULT_THEME_ID);
        assert_eq!(
            settings.window.now_playing_sidebar,
            NowPlayingSidebar::Icons
        );
    }

    #[test]
    fn now_playing_sidebar_cycles() {
        assert_eq!(NowPlayingSidebar::Icons.cycle(), NowPlayingSidebar::Hidden);
        assert_eq!(NowPlayingSidebar::Hidden.cycle(), NowPlayingSidebar::Full);
        assert_eq!(NowPlayingSidebar::Full.cycle(), NowPlayingSidebar::Icons);
    }

    #[test]
    fn volumes_from_before_the_slider_curve_sound_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{ "volume": 0.125, "muted": true }"#).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.volume, 0.5);
        assert!(settings.muted);
        settings.save(&path).unwrap();
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(!json.contains(r#""volume""#), "{json}");
        assert_eq!(Settings::load(&path).volume, 0.5);
    }

    #[test]
    fn plugin_permissions_cover_and_intersect() {
        let permissions = |hosts: &[&str]| PluginPermissions {
            network: hosts.iter().map(|host| host.to_string()).collect(),
        };
        let granted = permissions(&["lrclib.net", "example.com"]);
        assert!(granted.covers(&permissions(&["lrclib.net"])));
        assert!(granted.covers(&PluginPermissions::default()));
        assert!(!granted.covers(&permissions(&["other.org"])));
        assert_eq!(
            granted.intersection(&permissions(&["example.com", "other.org"])),
            permissions(&["example.com"])
        );
        assert!(PluginPermissions::default().is_empty());
        assert!(!permissions(&["example.com"]).is_empty());
    }

    #[test]
    fn the_included_plugins_carry_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(
            &path,
            r#"{
                "enabled_plugins": ["sleep-timer", "discord-status"],
                "plugin_permissions": {
                    "online-lyrics": { "network": ["lrclib.net"] },
                    "discord-status": { "network": [], "discord": true },
                    "web": { "network": ["example.com"], "discord": true }
                },
                "plugin_settings": {
                    "online-lyrics": { "prefer": "always", "plain": false },
                    "discord-status": { "artist": false, "status": "title" },
                    "sleep-timer": { "minutes": 45 }
                }
            }"#,
        )
        .unwrap();
        let settings = Settings::load(&path);
        assert_eq!(
            settings.online_lyrics,
            OnlineLyricsSettings {
                enabled: false,
                prefer: PreferOnlineLyrics::Always,
                plain: false,
            }
        );
        assert_eq!(
            settings.discord_status,
            DiscordStatusSettings {
                enabled: true,
                artist: false,
                status: DiscordStatusText::Title,
                ..DiscordStatusSettings::default()
            }
        );
        assert_eq!(settings.enabled_plugins, ["sleep-timer"]);
        assert_eq!(
            settings.plugin_permissions.keys().collect::<Vec<_>>(),
            ["web"]
        );
        assert_eq!(
            settings.plugin_settings.keys().collect::<Vec<_>>(),
            ["sleep-timer"]
        );

        // Once carried over, plugins of the user's own may take the ids.
        let mut mine = settings.clone();
        mine.enabled_plugins.push("online-lyrics".into());
        mine.save(&path).unwrap();
        let loaded = Settings::load(&path);
        assert_eq!(loaded, mine);
        assert!(!loaded.online_lyrics.enabled);
    }

    #[test]
    fn listens_go_to_listenbrainz_unless_another_server_is_named() {
        let mut settings = ListenBrainzSettings {
            enabled: true,
            ..ListenBrainzSettings::default()
        };
        assert!(!settings.is_active(), "no account");
        settings.token = "token".into();
        assert!(settings.is_active());
        assert_eq!(settings.server_url(), "https://api.listenbrainz.org");
        settings.server = " https://music.example.com/apis/listenbrainz/ ".into();
        assert_eq!(
            settings.server_url(),
            "https://music.example.com/apis/listenbrainz"
        );
    }

    #[test]
    fn online_lyrics_looks_up_songs_by_what_it_prefers() {
        let lyrics = |enabled, prefer| OnlineLyricsSettings {
            enabled,
            prefer,
            plain: true,
        };
        assert_eq!(
            lyrics(false, PreferOnlineLyrics::Always).search(),
            LyricsSearch::Off
        );
        assert_eq!(
            lyrics(true, PreferOnlineLyrics::Never).search(),
            LyricsSearch::Missing
        );
        assert_eq!(
            lyrics(true, PreferOnlineLyrics::Untimed).search(),
            LyricsSearch::Untimed
        );
        assert_eq!(
            lyrics(true, PreferOnlineLyrics::Always).search(),
            LyricsSearch::All
        );
    }

    #[test]
    fn corrupt_file_is_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        assert!(dir.path().join("settings.json.bak").exists());
    }
}
