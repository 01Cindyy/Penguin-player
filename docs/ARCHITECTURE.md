# Architecture

Penguin Player is an offline, native music player written in Rust with a GTK4 +
libadwaita interface. Linux is the first target. Nothing here should assume Linux
outside clearly isolated, `cfg`-gated modules, so Windows builds, and any others later,
stay possible.

## Workspace

```
crates/
  core/      mp-core         Data model, settings, play queue, search, LRC lyrics. No GUI, no audio.
  audio/     mp-audio        Playback engine: Symphonia decoding → ring buffer → cpal output. Gapless.
                             Also the visualiser's audio tap (Scope) and analysis (Spectrum).
  library/   mp-library      Folder scanning (lofty tags), SQLite storage, playlists, favourites, folder watching.
                             Finding a song's lyrics (its tags or an .lrc file beside it).
  online/    mp-online       Online Lyrics (searching LRCLIB), Discord Status (Rich Presence
                             through the Discord app's local socket) and ListenBrainz (sending
                             listens), all off until switched on, and the HTTPS client plugins'
                             web requests go through too.
  plugins/   mp-plugins      Sandboxed Lua plugin host (one thread, one Lua state per plugin), and
                             the web access the user may allow plugins.
  theme/     mp-theme        theme.json (+ optional style.css) → GTK CSS. Built-in and pywal themes.
  app/       penguin-player  GTK4/libadwaita front end. Glues everything together.
docs/                        Architecture, theme and plugin authoring guides, screenshots.
examples/                    Example user plugins and theme.
install.sh                   Installs the program, its launcher, icon, AppStream info and licences
                             (POSIX sh): system-wide, with root only for copying, or with --user
                             and no root at all. Also the installer of the .tar.gz release bundle.
packaging/                   Release packages (.deb, .rpm, AppImage, .tar.gz) built in a Debian 13
                             container, the third-party licence notice, and the AUR PKGBUILD.
```

Dependency direction is strictly downwards: `app` → {`audio`, `library`, `plugins`, `online`, `theme`} → `core`.
The backend crates never depend on GTK, and only `plugins` depends on another (`online`, for
its web client), so each can be tested and reused on its own.

## Threads and data flow

| Thread | Owner | Talks to the UI via |
|---|---|---|
| GTK main thread | `app` | — |
| Decoder thread + cpal callback | `mp-audio` | `async_channel::Receiver<EngineEvent>` |
| Library worker (one, long-lived) | `app` (`services::library`) using `mp-library` | `async_channel` |
| Folder watcher | `mp-library::LibraryWatcher` | queues jobs on the library worker |
| Cover decoding | `app` (`services::covers`) on GIO's blocking pool | `gio::spawn_blocking` futures |
| Waveform analysis | `app` (`services::waveforms`) on GIO's blocking pool, with `mp_audio::analyse_waveform` | `gio::spawn_blocking` futures |
| Plugin host | `mp-plugins` | `async_channel::Receiver<HostEvent>` |
| Plugin web requests (one each) | `mp-plugins` (`http`), through `mp_online::WebClient` | the plugin host's inbox |
| Online Lyrics searches | `app` (`services::lyrics`) on GIO's blocking pool, with `mp_online::OnlineLyrics` | `gio::spawn_blocking` futures |
| Discord connection (once Discord Status shows something) | `mp-online` (`discord`) | — (fed by `services::discord`) |
| ListenBrainz sending (once switched on with an account) | `mp-online` (`listenbrainz`) | `async_channel::Receiver<listenbrainz::Status>` |
| Media controls (MPRIS) | `souvlaki` | callback → `async_channel` |

The UI consumes every channel with `glib::spawn_future_local`, so all UI state is only
ever touched on the main thread and there is no locking in UI code. The main thread
never does slow I/O: loading and scanning happen on the library worker, covers are
decoded on GIO's blocking pool, and only quick edits (playlists) use the main thread's
own database connection (`AppContext::edit_library`).

The visualiser is the one exception to channels: while one is shown and music plays, the
output callback copies a mono mix of what it plays into `mp_audio::Scope`, a ring of
atomics, and each visualiser reads the newest audio from it on each frame (corrected for
the device's latency) and analyses it with `mp_audio::Spectrum`. Visualisers hold a
`ScopeWatch` while they need audio; nothing is copied while none do.

### Playback and gapless handoff

`app::player::Player` (a GObject) owns the `AudioEngine` and a `mp_core::PlayQueue`.

1. `Player::play_tracks(ids, start)` fills the queue and calls `engine.load(current)`.
2. On `EngineEvent::TrackStarted { from_queue, .. }`: if `from_queue`, the queue moves to
   that track. The player then publishes it as the current track and calls `sync_next`,
   which hands the engine the next playable track with `engine.set_next` so it can
   decode it without a gap. `PlayQueue::following_positions` says what plays next; the
   player passes over tracks that failed or are no longer in the library.
3. Any queue change (shuffle, repeat, play next, reorder, remove) and every library
   refresh calls `sync_next` again.
4. `EngineEvent::EndOfQueue` means nothing was queued in time (gapless off, or a very
   short track): the player moves to the next playable track (`move_to_next_playable`)
   and `load`s it, or stops at the end of the queue.
5. Every `PlayerCommand` (UI buttons, keyboard shortcuts, MPRIS, plugins) goes through
   one `Player::execute` method, so behaviour is identical whichever source issues it.
6. The player broadcasts `mp_core::PlayerEvent`s to the plugin host, Discord Status and
   media controls.
7. On quitting, `AppContext::shutdown` saves the queue and the place in it as a
   `mp_core::Session` (`session.json`, songs named by their files). The next run brings
   it back once the library has loaded (`Player::restore_session`): the same song,
   paused where it was, without the songs that have left the library. If that song
   can't be opened, as with its drive not plugged in yet, the queue comes back all the
   same and nothing is skipped or reported (`PendingLoad::restored`). Songs the app
   was started to open take its place instead. It is only saved when the app quits, so
   after a crash the queue of the last normal quit comes back.

### Library

- The library worker owns its own `Library` connection and runs jobs in order (load,
  scan, changed paths, watch, clear), so scans never overlap.
- Startup: the worker sends `tracks()` from the database, then runs an incremental
  `scan()` (unchanged files are skipped by size + mtime) and sends the refreshed list
  if anything changed. The first scan of a new library runs while the UI is usable.
- The worker turns tracks into a `model::LibrarySnapshot`: the tracks in the order
  `Library::tracks()` gives them (`mp_core::collection::library_order`, which is also
  the Songs page's default order), the albums and the artists derived from them with
  `mp_core::collection`, format counts and the normalised search text of every album
  (tracks make theirs on the first search). The main thread only swaps it into the
  `LibraryStore` (`gio::ListStore`s of GObject wrappers), reusing the objects of
  unchanged items so views keep their state.
- Albums are told apart by album artist and title. `Library::tracks()` gives tracks
  whose tags name no album artist the one their album is filed under, where the other
  tracks with that album title in the same folder show it isn't simply the track's
  artist (`mp_core::collection::infer_album_artists`): the album artist the others are
  tagged with, the artist all of them start with ("Mira" for "Mira feat. Sol"), or
  "Various Artists". So a compilation stays one album. The database keeps the tags as
  they are; this is worked out on every load.
- Views put GTK's filter and sort models on top of the store's lists, and the store
  splices only what a refresh changed (`model::sync_list_store`).
- Choosing another music folder cancels a scan of the previous one
  (`Library::scan_cancellable`).
- The watcher reports changed paths in debounced batches → `scan_paths()` on the worker.
  With inotify it watches each visible folder itself, leaving hidden ones (`.git`,
  `.Trash-1000`) out, as scans do. Linux limits how many folders a user's apps may
  watch between them; past that limit the rest of the music folder goes unwatched
  (`LibraryWatcher::is_limited`), which a toast and the Watch for Changes row in
  Preferences say. The scan at the next start, or Rescan Library, finds what changed
  there.
- A scan that removed songs also deletes the lyrics and waveforms kept for them
  (`mp_core::files::remove_cache_files_of_other_songs`), as full scans delete covers
  that no track uses any more.
- A missing or emptied music folder (an unplugged drive) leaves the library untouched
  and shows a banner. While it is missing, every newly mounted drive triggers a scan;
  the first scan that finds the folder again clears the banner and restarts watching.
- Playlists are stored by file path, so they survive rescans and folder changes.
  Entries whose file is gone stay in the playlist and are listed as missing.
  `Library::reorder_playlist` saves a whole new order in one transaction.
- Favourites are stored by file path too, with when each was added in milliseconds,
  and listed newest first; songs added together are a millisecond apart, so they keep
  their order. The store keeps `TrackObject::favourite` current, and every star
  follows that flag.

### Search

`mp_core::search` normalises text (case and accents) and parses a query
into words. `app::ui::pages::search::results` matches it against each object's
prepared search text (a substring scan with no allocation per item), ranks matches
into a few relevance buckets, and only re-searches the previous matches while a word
is being typed further.

## App crate

### Window layout

```
ToolbarView ─ content: ToastOverlay ─ Stack ─ "onboarding": first-run folder picker
            │                              └ "library": OverlaySplitView (queue panel at the end)
            │                                    └ NavigationSplitView: sidebar | content pane
            └ bottom bar: PlayerBar                content pane: header (back, search),
                                                   folder banner, pages (NavigationView)
```

Below 1040 sp the queue panel floats over the content; below 720 sp the sidebar
collapses and the player bar turns compact. Pages switch to their narrow layout
(`mp-narrow`, stacked headers, slimmer gutters) below 560 sp (`pages::NARROW_PAGE_WIDTH`).

While the Now Playing page is the visible page the window hides the player bar (the
page has its own controls) and the search field, lets the page reach up behind the
header, and shows the sidebar as icons only; leaving restores the sidebar's own size.
An arrow at the page's top left steps it through icons only (^), hidden (<) and the
whole sidebar, resized like on other pages (>), and the settings keep the choice
(`WindowState::now_playing_sidebar`). While it is hidden, the page's header shows any
window buttons the decoration layout puts at the start, which the sidebar's header held.

With lyrics on, Now Playing shows them in the right half of pages at least 860 sp wide
(an `OverlaySplitView` whose sidebar is half the page). Narrower pages have no room for
them, so they only show the art, grey out the Lyrics switch and load no lyrics. The page
reads the lyrics once per song on a blocking thread, the song's own with
`mp_library::read_lyrics` and those found online before with `read_found_lyrics`, and
hands the `LyricsView` the result; the view follows the player's position by itself, and
keeps the line being sung in its middle. Online Lyrics and plugins (`mp.lyrics.provide`)
find lyrics for songs without any, or also for songs whose own lyrics they may replace;
`LyricsSearch` says which songs, all of them together (`LyricsService::search`), and
`OwnLyrics` what a song has. Lyrics found before replace the song's own while the song
would be looked up, and untimed lyrics never replace timed ones. If the song is looked
up and nothing was found before, the page waits a second (so skipping songs doesn't
search), asks through `LyricsService::find`, which asks Online Lyrics and the plugins at
once and answers with the first lyrics found, shows the song's own lyrics or a spinner
meanwhile, and saves what is found with `mp_library::save_found_lyrics`: in the cache,
or as an `.lrc` file beside the song with `save_found_lyrics` on.

Online Lyrics searches LRCLIB by title and artist, then by a shorter title ("Song" for
"Song (Live)"), then by title and album, and picks the result whose length is closest to
the song's, preferring timed lyrics and the same album. Songs it finds nothing for are
kept in `lyrics-not-found.json` and searched for again after a month.

Online Lyrics, Discord Status and ListenBrainz are switched on, and set, in the Online
group on the General page (`Settings::online_lyrics`, `discord_status` and
`listenbrainz`). Up to 1.3 the first two were plugins included with the app;
`Settings::load` carries their switches and settings over and frees their plugin ids.

ListenBrainz needs an account: the user pastes the token from their ListenBrainz
settings, which is checked with the server (`validate-token`) and kept in the settings
with the account's name. Another server that works like ListenBrainz (Maloja, Koito) can
be named by its API address, HTTPS only. `ListenBrainzService` follows plays on the main
thread: the player's `track-started` signal (which, unlike `TrackChanged`, also fires
when the same song plays again) starts one, and `StateChanged` pauses and resumes it.
`listenbrainz::Plays` decides when a play counts: songs of 30 seconds or more, once half
of the song or four minutes has played, counting only time spent playing; its listen is
dated when it began playing. Songs need an artist and a title, and songs opened from
outside the library count too. "Playing now" goes as each counted song starts playing.
The sending thread (`listenbrainz::ListenBrainz`) makes at most one request a second.
Listens wait in `listenbrainz-queue.json` until sent, in batches of up to 1000 when
several wait; it tries again after 30 s, doubling up to 15 minutes, or as long as a busy
server asks. A refused token stops sending until the user connects again; a refused
batch is sent one by one to find and drop the refused listen.

Plugins ask for `permissions` (sites for `mp.http`) in
`plugin.json`; the Plugins page asks the user before switching such a plugin on and
saves what was allowed in `Settings::plugin_permissions`. The host gives each plugin
what it asks for *and* was allowed. A plugin that asks for more than it was allowed,
such as after an update, is switched off at start. Settings that plugins declare are
saved in `Settings::plugin_settings`, without the defaults.

### Module map

```
crates/app/
  build.rs                  Compiles data/icons/*.svg into a GResource (pure Rust, gvdb).
  data/
    style.css               Base styles and the defaults of most --mp-* variables.
    css/browse.css          Cards, grids, album and artist pages.
    css/collections.css     Playlists, the queue panel, drag and drop.
    css/discover.css        Search, formats, preferences.
    icons/                  Bundled symbolic icons (see its README for licence).
  src/
    main.rs, lib.rs         Logging and start-up. What must be set before GTK starts: the
                            renderer (Low Memory Mode, Windows) and glibc's memory pools.
    application.rs          AdwApplication: stylesheet, actions, accelerators, startup.
    context.rs              AppContext: shared handles (paths, settings, store, player, ...).
                            Saves settings and, on quitting, the queue.
    memory.rs               Hands freed memory back to the system (glibc only).
    display.rs              DisplayOptions: settings several widgets follow (visualiser,
                            quality details), as properties to bind to.
    screenshot.rs           Debug builds: render the window to a PNG (see below).
    signals.rs              Quits cleanly on SIGTERM, SIGINT and SIGHUP (Unix only).
    util.rs                 Text helpers: counts, lengths, display names.
    player/                 Player GObject: engine + queue + command handling.
    model/                  GObject wrappers (TrackObject, AlbumObject, ArtistObject,
                            PlaylistObject) and LibraryStore / LibrarySnapshot.
    services/
      library.rs            The library worker: load, scan, watch, clear.
      covers.rs             Cover art at display size: LRU in memory, thumbnails on disk
                            (JPEG, or PNG for covers with transparency).
      theme.rs              ThemeManager: applies themes and the appearance options,
                            live reload (user themes, pywal's colors.json), colour scheme.
      blur.rs               Blur behind the translucent window (Wayland, cfg-gated).
      plugins.rs            PluginService: runs the Lua host, forwards player events,
                            keeps permissions and plugin settings, asks for lyrics.
      lyrics.rs             LyricsService: lyrics found online, by Online Lyrics and
                            plugins together.
      discord.rs            DiscordStatus: the playing song on Discord, from player events.
      listenbrainz.rs       ListenBrainzService: follows plays and hands listens to the
                            sending thread; checks tokens.
      media_controls.rs     MPRIS / Windows media overlay (cfg-gated, isolated).
      waveforms.rs          The playing song's waveform for the Waveform Seek Bar: from the
                            cache, or measured in the background the first time it plays.
      opened_files.rs       "Open With" and files on the command line: library songs play as
                            themselves, others are read like a scan and kept in the
                            LibraryStore for the session (negative ids, own covers folder).
    ui/
      window.rs             The main window (layout above) and its breakpoints.
      navigation.rs         Route (names a page) and Navigator (builds and shows it).
      sidebar.rs, player_bar.rs, queue_panel.rs, folder_banner.rs, onboarding.rs
      preferences/          The dialog: General, Appearance, Plugins pages (the Online group
                            and its settings pages in online.rs, ListenBrainz's in
                            listenbrainz.rs; plugin settings pages and permission prompts in
                            plugins.rs).
      dialogs.rs            Shared dialogs: clear library, choose folder, playlists, and
                            images for playlists and Favourites.
      context_menu.rs       Right-click, long press and Menu key, the same everywhere.
      track_actions.rs      Play next, add to queue or playlist, add to or remove from
                            Favourites, go to album or artist, show in folder.
      shortcuts.rs          Playback keys that don't steal keys from text fields, the
                            accelerators, and the Keyboard Shortcuts dialog, which lists
                            both from the tables that bind them.
      icons.rs              One constant per bundled icon.
      mod.rs                Small shared helpers (empty states, breakpoints, keep_alive).
      pages/                One module per page: songs, favourites, albums, album,
                            artists, artist, formats (+ cards, stats), format,
                            now_playing, playlist, search (+ overview, results,
                            full_lists).
      widgets/
        page_header.rs      Compact and hero page headers (title, eyebrow, actions).
        section_header.rs   Section titles with a "Show All" action.
        cover.rs            CoverImage and its sizes; the shared placeholder tile.
        format_badge.rs     FLAC / Hi-Res / lossless badges.
        song_heading.rs     The cover + title + artist start of every song row.
        visualizer.rs       The spectrum bars above the seek bar.
        waveform.rs         The song's waveform, which the seek slider sits on top of when the
                            Waveform Seek Bar is on. The slider still takes the pointer and keys.
        equaliser.rs        The bouncing bars that mark the playing song (CSS animation).
        favourite_button.rs A song's star, in song lists, search, the player bar and
                            (labelled) on Now Playing.
        match_width.rs      Keeps Now Playing's controls as wide as the art.
        resize_handle.rs    The draggable edges of the sidebar, queue and player bar.
        balanced_row.rs     The player bar's three columns, controls always centred.
        playback/           Transport buttons, seek bar and volume, shared by the player
                            bar and Now Playing; each follows the player by itself.
        cover_backdrop.rs   Blurred album art behind Now Playing, fading between songs.
        lyrics_view.rs      A song's lyrics; timed ones follow it and seek when clicked.
        track_list/         The virtualised, sortable track table used by most pages.
        browse/             Album and artist cards, CardGrid, CardShelf, DetailPage,
                            GradualStore, the browse.* actions.
        collections/        Playlist mosaic, missing entries, the queue's lists,
                            reorder logic for drag and drop.
        discover/           Search's top result and song list, the composition bar,
                            figures, format colours (codec.rs), theme previews.
```

### Adding a page

1. Add a module under `ui/pages/` with
   `pub fn build(ctx: &Rc<AppContext>, …) -> adw::NavigationPage`. Use
   `pages::page_with_header` for a page whose list scrolls under a fixed header, or
   `widgets::browse::DetailPage` for a page that scrolls as a whole.
2. Add a `Route` variant and build it in `Route::build_page`.
3. Keep the page's Rust state in a struct owned by the page (`ui::keep_alive`) and
   reach it from signal handlers through `Weak` references. Connect to long-lived
   objects (store, player) with `ui::disconnect_on_destroy`.

### Performance notes

The app stays responsive with libraries of 50,000 songs and more. What keeps it so:

- Large lists (`TrackList`, `CardGrid`) are virtualised: they are the direct child of
  a `ScrolledWindow`, so GTK only creates widgets near the visible rows. GTK keeps
  about 200 rows of a list view and about 30 rows of `max-columns` cards of a grid
  view, so `CardGrid` sets `max-columns` from its width rather than to a large fixed
  number.
- Lists inside a scrolling page create every row, so they are kept short
  (`CollapsibleItems`) and filled a chunk per frame (`GradualStore`).
- Walking a `gtk::FilterListModel` item by item is slow on large libraries. To count
  or total what a filter lets through, walk the store with the same predicate (see
  the Songs and Format pages).
- Covers are decoded off the main thread at the size they are shown, kept in a 32 MB
  LRU and cached on disk as thumbnails.

Measured with a synthetic library of 50,000 tagged files in 5,000 albums (release
build, files on tmpfs, 1024×768 window):

| | |
|---|---|
| First scan of a new library | about 1.0 s, in the background |
| Start to first frame | about 0.22 s |
| Start to the full library shown (warm start) | about 0.58 s |
| First search | about 60 ms, including building the search page |
| Later searches | 3–9 ms |
| Switching to Albums or Artists | about 70 ms |
| Switching to Songs | about 140 ms |
| Opening an album or artist | about 25 ms |

### Memory

Most of what a memory monitor shows for the app is not its own data: GTK's GPU
renderers load graphics driver and system libraries, about 310 MB of them with an
NVIDIA card. In the memory review of November 2026 (20,000 songs, after visiting every
page and playing a song) the app's own memory was about 200 MB of about 500 MB shown.
What keeps its own part down:

- The cover cache is 32 MB, and is emptied once the window has been in the background
  for five minutes (`CoverCache::release_in_background`). Covers on screen stay.
- glibc keeps freed memory for reuse, in a pool per busy thread. `main` limits the
  pools to two (`M_ARENA_MAX`), and `memory::release_soon` hands freed memory back a
  few seconds after a page closes, a library load or a scan (`malloc_trim`).
- Thumbnails are JPEG, the databases' page caches are 256 KB each, and tracks make
  their search text on the first search rather than on every load.
- **Low Memory Mode** (Preferences → General, off by default) draws with GTK's
  software renderer, which loads none of those libraries: about 230 MB shown in the
  same test, for more processor use and less smooth animation. GTK chooses its
  renderer once, so `main` reads the setting and sets `GSK_RENDERER=cairo` before GTK
  starts, and the switch takes effect at the next start.

## Theming contract

Stylesheets are layered (later wins):

1. libadwaita's own stylesheet.
2. The app's structural styles at `STYLE_PROVIDER_PRIORITY_APPLICATION`:
   `data/style.css` followed by `data/css/browse.css`, `collections.css` and
   `discover.css`, loaded as one stylesheet. They lay out the app's widgets and give
   every `--mp-*` variable a default (most in `style.css`, the card and codec ones next
   to their rules).
3. The active theme's CSS from `mp_theme::Theme::to_css_for_scheme(dark)` at
   `STYLE_PROVIDER_PRIORITY_APPLICATION + 1`, regenerated by `services::theme` whenever
   `adw::StyleManager:dark` changes. It sets libadwaita variables
   (`--accent-bg-color`, `--window-bg-color`, ...) and `--mp-*` variables, then appends
   the theme's own `style.css`. (`Theme::to_css()` holds both schemes under media
   queries instead, which needs GTK 4.20.)

4. The user's appearance options from `mp_theme::Theme::appearance_css(Appearance)` at
   `STYLE_PROVIDER_PRIORITY_APPLICATION + 2`: the corner style (Square and Slight set
   every radius variable and libadwaita's own widget radii; Round adds nothing; Slight
   is the default) and transparency (translucent `--mp-window-bg-color`, `--mp-panel-bg-color` and
   `--mp-player-bar-surface`, with the content views made transparent), and defined
   edges (lines in `--mp-edge-color` on the sidebar, queue panel and player bar, and
   shadows on the bottom bar and the page's `mp-edge-shade` strips). The theme's
   `effects` opacities are only hints for this layer. Blur behind the window uses the
   standard `ext-background-effect-v1` protocol: with a GTK that understands CSS
   `backdrop-filter` (4.24), this layer sets it on the window and GTK talks to the
   compositor; otherwise `services::blur` uses the protocol (or KWin's older blur
   protocol) itself. A surface may only have one background-effect object, so the
   app must never create its own when GTK does.

A theme's `scheme` (`any`/`light`/`dark`) decides the `adw::StyleManager` colour scheme;
with `any` the user's preference from settings applies.

Colours in the app's stylesheets always come from variables (libadwaita's or the
`--mp-*` ones below), so every theme works in light and dark without changes there.

### App CSS variables

| Variable | Meaning | Default |
|---|---|---|
| `--mp-panel-radius` | Cards, panels, list containers | `12px` |
| `--mp-cover-radius` | Album art (page headers use 1.5×) | `8px` |
| `--mp-button-radius` | Transport, play and page menu buttons | `999px` |
| `--mp-spacing` | Base spacing unit; page gutters are 2.5× (1.5× when narrow) | `12px` |
| `--mp-window-bg-color` | Main window background (may be translucent) | `var(--window-bg-color)` |
| `--mp-panel-bg-color` | Sidebar / queue panel background | `var(--sidebar-bg-color)` |
| `--mp-player-bar-bg-color` | Now-playing bar background | `var(--headerbar-bg-color)` |
| `--mp-player-bar-fg-color` | Now-playing bar text | `var(--window-fg-color)` |
| `--mp-cover-shadow` | `box-shadow` under covers and artist images | soft drop shadow |
| `--mp-ease` | The curve every transition moves on | `cubic-bezier(0.22, 1, 0.36, 1)` |
| `--mp-hires-badge-color` | Hi-Res badge | `var(--warning-color)` |
| `--mp-playing-color` | What is playing: its title, equaliser, the visualiser and the seek bar's progress | unset; the accent is used |
| `--mp-lossless-badge-color` | Lossless badge | `var(--accent-color)` |
| `--mp-codec-color` | A format's identity colour, set by each `.mp-codec-<id>` class | libadwaita palette colours |

### Stable CSS classes

Themes may target these; renaming one is a breaking change for user themes.
docs/themes.md lists them for theme authors.

| Area | Classes |
|---|---|
| Window | `mp-main-window`, `mp-sidebar` (+ `mp-icons-only`), `mp-resize-handle` (+ `mp-resize-width`, `mp-resize-height`, `mp-dragging`), `mp-edge-shade` (+ `mp-start`, `mp-end`), `mp-folder-banner`, `mp-onboarding`, `mp-search-entry` |
| Pages | `mp-songs-page`, `mp-albums-page`, `mp-album-page`, `mp-artists-page`, `mp-artist-page`, `mp-formats-page`, `mp-format-page`, `mp-playlist-page`, `mp-favourites-page`, `mp-search-page` (on each page); `mp-narrow` on page parts in their narrow layout |
| Page headers | `mp-page-header`, `mp-page-eyebrow`, `mp-page-title`, `mp-page-subtitle`, `mp-page-action` (Play, Shuffle), `mp-page-menu-button` |
| Sections and controls | `mp-section-header`, `mp-section-title`, `mp-show-all`, `mp-chip` (filter chips), `mp-link` (text that opens a page) |
| Now Playing | `mp-now-playing-page`, `cover-backdrop` (CSS node), `mp-now-playing-scrim`, `mp-now-playing-column`, `mp-cover-hero`, `mp-now-byline`, `mp-now-album`, `mp-seek-row`, `mp-now-playing-split`, `mp-now-playing-lyrics` |
| Lyrics | `mp-lyrics`, `mp-lyrics-synced` (on the list of timed lyrics), `mp-lyrics-line`, `mp-lyrics-current`, `mp-lyrics-pause`, `mp-lyrics-break` |
| Player bar | `mp-player-bar` (+ `mp-compact`), `mp-now-title`, `mp-now-artist`, `mp-now-quality`, `mp-now-quality-row`, `mp-now-quality-details`, `mp-play-button`, `mp-transport-button`, `mp-toggle-button`, `mp-seek-bar`, `mp-time-label`, `mp-volume` |
| Covers | `mp-cover` with `mp-cover-row` (song rows), `mp-cover-small` (player bar, queue) or `mp-cover-large` (page headers); `mp-cover-placeholder` while there is no art; `mp-cover-mosaic` (playlist and Favourites artwork); `mp-artist-avatar` (round artist images) |
| Cards | `mp-card-grid` (the grid), `mp-album-card`, `mp-artist-card`, `mp-card-art`, `mp-card-play`, `mp-album-title`, `mp-album-artist`, `mp-artist-name`, `mp-artist-stats` |
| Track lists | `mp-track-list`, `mp-track-table`, `mp-track-title`, `mp-track-artist`, `mp-track-album`, `mp-track-number`, `mp-track-duration`, `mp-track-quality`, `mp-disc-header`, `mp-playing` (the current track's row) |
| Badges | `mp-format-badge` (+ `mp-lossless`, `mp-hires`), `mp-quality-badge` (album page) |
| Search | `mp-search-overview`, `mp-top-result`, `mp-top-result-title`, `mp-top-result-play`, `mp-kind-pill`, `mp-song-rows`, `mp-song-row` |
| Formats | `mp-format-overview`, `mp-composition-bar`, `mp-composition-segment`, `mp-quality-tier`, `mp-format-card`, `mp-codec-tile`, `mp-codec-dot`, `mp-codec-<id>` (`flac`, `alac`, `wav`, `aiff`, `mp3`, `aac`, `opus`, `vorbis`, `unknown`) |
| Queue | `mp-queue-panel`, `mp-now-playing-card`, `mp-queue-list`, `mp-queue-row`, `mp-queue-remove`, `mp-queue-clear` |
| Playlists | `mp-missing-entries`, `mp-missing-row`, `mp-drop-before`, `mp-drop-after` (drop markers), `mp-drag-icon` |
| Favourites | `mp-favourite-button` (a song's star; + `mp-favourite` while the song is one, `mp-reveal-on-hover` in lists) |

Other `mp-*` classes are layout details and may change.

### Icons

Every icon the app names is bundled in `crates/app/data/icons/` as
`mp-<name>-symbolic.svg`, compiled into a GResource by `build.rs` and registered at
startup (`ui::icons::register`). The `mp-` names keep a system icon theme from
replacing them; GTK's own icons (window controls, the search entry) follow the
platform theme. To add one, copy a symbolic SVG there, add a constant to
`ui/icons.rs` and a row to the folder's README; a unit test checks that every
`-symbolic` name in the source is bundled.

## Files on disk

Resolved by `mp_core::AppPaths` (XDG on Linux, `%APPDATA%` on Windows; everything
under `<dir>` with `PENGUIN_PLAYER_HOME=<dir>`):

| Path | Linux default | Contents |
|---|---|---|
| `<config>/settings.json` | `~/.config/penguin-player/` | `mp_core::Settings` |
| `<config>/themes/<id>/theme.json` | | User themes |
| `<pywal cache>/colors.json` | `~/.cache/wal/` | Read only: the Pywal theme's palette (`mp_theme::pywal_dir`) |
| `<config>/plugins/<id>/plugin.json` | | User plugins |
| `<data>/library.db` | `~/.local/share/penguin-player/` | SQLite library |
| `<data>/session.json` | | The queue and the place in it when the app quit (`mp_core::Session`) |
| `<data>/playlist-images/` | | Images the user chose for playlists and Favourites |
| `<data>/plugin-data/` | | Plugin storage |
| `<data>/listenbrainz-queue.json` | | Listens waiting to be sent to ListenBrainz |
| `<cache>/covers/`, `<cache>/thumbnails/` | `~/.cache/penguin-player/` | Extracted and downscaled cover art |
| `<cache>/opened-covers/` | | Covers of songs opened from outside the library, emptied when the app quits |
| `<cache>/lyrics/` | | Lyrics found online, named after the song's path (`mp_core::files::song_cache_key`) |
| `<cache>/lyrics-not-found.json` | | Songs Online Lyrics found none for, searched for again after a month |
| `<cache>/waveforms/` | | What the Waveform Seek Bar shows, named the same way |

## Conventions

- `cargo fmt` and `cargo clippy --workspace --all-targets` must be clean.
- A module with submodules lives in `<name>/mod.rs` (clippy's `self_named_module_files`
  checks it).
- Files from folders users fill (themes, plugins) are read with `mp_core::files`: regular
  files only, size-limited, never outside their folder.
- Files the app can't make again (settings, plugin storage, the session) are written
  with `mp_core::files::write_atomically`, so a crash or power cut leaves the old file
  or the new one.
- `rust-version` in `Cargo.toml`, which the README repeats, is the oldest Rust the app
  builds with: the one gtk4-rs needs. Cargo keeps `cargo update` to crate versions that
  build with it, and clippy (`incompatible_msrv`) flags standard library items newer
  than it. Raise it, and the README, when a dependency has to.
- A new file format goes into `mp_core::format::SUPPORTED_EXTENSIONS`, the launcher's
  `MimeType` and the Windows installer's file types; a test in
  `services/opened_files.rs` checks that the three agree.
- Library crates return `thiserror` error enums; the app logs with `log` and tells the
  user through toasts. Never panic on user data; `expect` only for real invariants,
  with a message explaining why it can't fail.
- Comments explain *why* or describe a non-obvious block; doc comments on public items
  whose purpose isn't obvious from the name. No comment noise.
- Keep platform specifics behind one module with `cfg` (e.g. media controls); use
  `AppPaths`, GIO and GTK APIs for paths, opening folders and URIs.
- UI text uses title case for titles and buttons and sentence case for descriptions,
  as in the GNOME Human Interface Guidelines.
- A builder's `css_classes([...])` replaces the classes a widget gives itself, such as
  `adw::ButtonRow`'s `button`. Add classes to those widgets with `add_css_class`.
- Empty states say what is missing and where it will come from ("No Albums" /
  "Albums in your music folder will appear here."), and follow the scan state through
  `LibraryStatus`.

## Development environment variables

| Variable | Effect |
|---|---|
| `RUST_LOG=debug` | Verbose logging (`env_logger`). |
| `GSK_RENDERER=vulkan\|gl\|cairo` | GTK's renderer. Unless this is set, the app picks `cairo` with Low Memory Mode on, and otherwise `vulkan` on Windows, as GTK's default there (OpenGL) lagged on some PCs; GTK falls back to its usual choice where Vulkan doesn't start. |
| `PENGUIN_PLAYER_HOME=<dir>` | Keep config/data/cache under `<dir>` (portable mode; safe testing). |
| `PENGUIN_PLAYER_NULL_AUDIO=1` | Decode in real time but discard audio (no sound device). |
| `PENGUIN_PLAYER_SCREENSHOT=<file.png>` | Debug builds: render the window to a PNG once loaded, then quit. |
| `PENGUIN_PLAYER_SCREENSHOT_PAGE=<page>` | Page to open first: `songs`, `favourites`, `albums`, `artists`, `formats`, `now-playing`, `queue`, `settings[:appearance\|plugins]`, `search:<query>`, `album:<title>`, `artist:<name>`, `playlist:<name>`, `format:<id>`. |
| `PENGUIN_PLAYER_SCREENSHOT_SCHEME=light\|dark` | Force the colour scheme. |
| `PENGUIN_PLAYER_SCREENSHOT_PLAY=<n>` | Play the library from track `n` first (only with `PENGUIN_PLAYER_NULL_AUDIO=1`). |
| `PENGUIN_PLAYER_SCREENSHOT_DELAY=<seconds>` | Wait this long after opening the page (default 1). |
| `PENGUIN_PLAYER_SCREENSHOT_SCROLL=<0…1>` | Scroll the page this far down first. |

The screenshot tool works headless with GTK's Broadway backend
(`gtk4-broadwayd :N &`, then `GDK_BACKEND=broadway BROADWAY_DISPLAY=:N`), which caps
windows at 1024×768. The window size comes from `settings.json`.
