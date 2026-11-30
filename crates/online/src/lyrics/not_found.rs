//! Songs LRCLIB had no lyrics for, so they aren't searched for every time they're
//! opened. They're searched for again after a month, as lyrics keep being added.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use mp_core::files::{read_text_limited, write_atomically};

const SEARCH_AGAIN_AFTER_SECS: u64 = 30 * 24 * 60 * 60;
/// Past this many, the songs are forgotten and remembered afresh.
const MAX_REMEMBERED: usize = 2000;
/// The file is far smaller; anything larger isn't it.
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

pub(super) struct NotFound {
    file: PathBuf,
    /// When each song was searched for, in seconds since 1970, by its key. Read from
    /// the file when first needed.
    songs: Option<HashMap<String, u64>>,
}

impl NotFound {
    pub fn new(file: PathBuf) -> Self {
        Self { file, songs: None }
    }

    /// Whether song `key` was searched for in vain in the last month, as of `now`.
    pub fn contains(&mut self, key: &str, now: u64) -> bool {
        self.songs(now).contains_key(key)
    }

    /// Remembers that song `key` was searched for in vain `now`, and saves that.
    pub fn remember(&mut self, key: String, now: u64) {
        let songs = self.songs(now);
        if songs.len() >= MAX_REMEMBERED {
            songs.clear();
        }
        songs.insert(key, now);
        let saved = serde_json::to_vec(songs)
            .map_err(io::Error::other)
            .and_then(|json| write_atomically(&self.file, &json));
        if let Err(err) = saved {
            log::warn!("Could not save {}: {err}", self.file.display());
        }
    }

    /// The songs remembered, without those due another search.
    fn songs(&mut self, now: u64) -> &mut HashMap<String, u64> {
        let songs = self.songs.get_or_insert_with(|| load(&self.file));
        songs.retain(|_, searched| now.saturating_sub(*searched) <= SEARCH_AGAIN_AFTER_SECS);
        songs
    }
}

fn load(file: &Path) -> HashMap<String, u64> {
    let text = match read_text_limited(file, MAX_FILE_BYTES) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return HashMap::new(),
        Err(err) => {
            log::warn!("Could not read {}: {err}", file.display());
            return HashMap::new();
        }
    };
    serde_json::from_str(&text).unwrap_or_else(|err| {
        log::warn!("Forgetting {}, which is invalid: {err}", file.display());
        HashMap::new()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 60 * 60;

    #[test]
    fn songs_are_remembered_for_a_month() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("not-found.json");
        let mut not_found = NotFound::new(file.clone());
        assert!(!not_found.contains("a", 0));
        not_found.remember("a".into(), 1000);

        let mut reloaded = NotFound::new(file);
        assert!(reloaded.contains("a", 1000 + 30 * DAY));
        assert!(!reloaded.contains("a", 1000 + 30 * DAY + 1));
    }

    #[test]
    fn too_many_songs_are_forgotten_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut not_found = NotFound::new(dir.path().join("not-found.json"));
        not_found.songs = Some(
            (0..MAX_REMEMBERED)
                .map(|song| (song.to_string(), 0))
                .collect(),
        );
        assert!(not_found.contains("0", 0));
        not_found.remember("new".into(), 0);
        assert!(!not_found.contains("0", 0));
        assert!(not_found.contains("new", 0));
    }

    #[test]
    fn a_broken_file_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("not-found.json");
        std::fs::write(&file, "{ not json").unwrap();
        let mut not_found = NotFound::new(file);
        assert!(!not_found.contains("a", 0));
        not_found.remember("a".into(), 0);
        assert!(not_found.contains("a", 0));
    }
}
