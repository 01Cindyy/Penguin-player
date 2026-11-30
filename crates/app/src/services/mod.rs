//! Long-lived background services owned by [`crate::context::AppContext`].

pub mod blur;
pub mod covers;
pub mod discord;
pub mod library;
pub mod listenbrainz;
pub mod lyrics;
pub mod media_controls;
pub mod opened_files;
pub mod plugins;
pub mod theme;
pub mod waveforms;
