//! Which songs have their lyrics looked up online, by Online Lyrics or by plugins, and
//! which lyrics found there may stand in for a song's own.

use crate::lyrics::Lyrics;

/// The lyrics a song has of its own, in its tags or an `.lrc` file beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnLyrics {
    Missing,
    Untimed,
    Timed,
}

impl OwnLyrics {
    pub fn of(lyrics: Option<&Lyrics>) -> Self {
        match lyrics {
            None => Self::Missing,
            Some(lyrics) if lyrics.is_synced() => Self::Timed,
            Some(_) => Self::Untimed,
        }
    }

    /// Whether `found` may replace them: untimed lyrics never replace timed ones.
    pub fn yield_to(self, found: &Lyrics) -> bool {
        self != Self::Timed || found.is_synced()
    }

    /// Whether lyrics found as `text` count as found: blank lyrics don't, nor do
    /// untimed ones for a song with timed lyrics.
    pub fn accepts(self, text: &str) -> bool {
        !text.trim().is_empty()
            && (self != Self::Timed
                || Lyrics::parse(text).is_some_and(|found| self.yield_to(&found)))
    }
}

/// The songs whose lyrics are looked up, by the lyrics the songs have of their own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum LyricsSearch {
    /// None.
    #[default]
    Off,
    /// Songs without lyrics.
    Missing,
    /// Songs without timed lyrics.
    Untimed,
    /// Every song.
    All,
}

impl LyricsSearch {
    /// Whether songs with `own` lyrics are looked up.
    pub fn covers(self, own: OwnLyrics) -> bool {
        match own {
            OwnLyrics::Missing => self >= Self::Missing,
            OwnLyrics::Untimed => self >= Self::Untimed,
            OwnLyrics::Timed => self == Self::All,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_cover_songs_by_their_own_lyrics() {
        use LyricsSearch::*;
        let own = [OwnLyrics::Missing, OwnLyrics::Untimed, OwnLyrics::Timed];
        let covered = |search: LyricsSearch| own.map(|own| search.covers(own));
        assert_eq!(covered(Off), [false, false, false]);
        assert_eq!(covered(Missing), [true, false, false]);
        assert_eq!(covered(Untimed), [true, true, false]);
        assert_eq!(covered(All), [true, true, true]);

        let timed = Lyrics::parse("[00:01.00] timed").unwrap();
        let plain = Lyrics::parse("plain").unwrap();
        assert_eq!(OwnLyrics::of(Some(&timed)), OwnLyrics::Timed);
        assert_eq!(OwnLyrics::of(Some(&plain)), OwnLyrics::Untimed);
        assert!(OwnLyrics::Timed.yield_to(&timed));
        assert!(!OwnLyrics::Timed.yield_to(&plain));
        assert!(OwnLyrics::Untimed.yield_to(&plain));
    }

    #[test]
    fn found_lyrics_must_have_words_and_timing_where_the_song_has_it() {
        assert!(OwnLyrics::Missing.accepts("words"));
        assert!(!OwnLyrics::Missing.accepts("  \n"));
        assert!(OwnLyrics::Untimed.accepts("words"));
        assert!(!OwnLyrics::Timed.accepts("words"));
        assert!(OwnLyrics::Timed.accepts("[00:01.00] words"));
    }
}
