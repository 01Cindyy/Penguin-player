<div align="center">

<img src="crates/app/data/icons/io.github._01cindyy.Penguin_player.svg" width="128" alt="">

# Penguin Player

**A clean, fast and beautiful offline music player, built for Linux and Windows.**

A native music player written in Rust, for playing music files offline. It's for anyone who wants an aesthetically pleasing but functional music player.

[![Latest release](https://img.shields.io/github/v/release/01Cindyy/Penguin-player)](https://github.com/01Cindyy/Penguin-player/releases/latest)
[![AUR](https://img.shields.io/aur/version/penguin-player)](https://aur.archlinux.org/packages/penguin-player)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

</div>

![Now Playing with timed lyrics, in the Penguin theme](docs/screenshots/nowplaying.png)

## Features

- **Library and supported formats**: FLAC, ALAC, WAV, AIFF, MP3, AAC, Opus and Ogg Vorbis.
- **Browse and search**: songs, albums, artists and formats, with search as you type.
- **Playback**: gapless, full quality playback, shuffle, repeat and a reorderable queue.
- **Open With**: open songs from your file manager, regardless if they're in
  your library or not.
- **Now Playing**: the song fills the window over a blur of its art.
- **Lyrics**: timed lyrics from your files' tags or `.lrc` files follow the song.
- **Playlists** that keep track of songs whose files went missing, shown with their songs'
  covers or an image of your own.
- **Visualiser**: in your theme's colour. Or use the song's waveform as the seek bar.
- **Themes**: twenty-one built in, plus your own and a Pywal theme that follows your
  wallpaper (see [pywal16](https://github.com/eylles/pywal16) for details); with extra
  options for corners, the visualiser and a translucent window.
- **Online Lyrics, Discord Status and ListenBrainz**: lyrics from
  [LRCLIB](https://lrclib.net) for songs without their own, what you're playing on your
  Discord profile, and the songs you listen to on your [ListenBrainz](https://listenbrainz.org)
  profile (or your own Maloja or Koito server). All stay off until you switch them on.
- **Plugins** in Lua, sandboxed.
- **Desktop integration**: media keys and the desktop's media controls (MPRIS on Linux,
  the media overlay on Windows).
- **Adaptive layout**, from wide windows down to phone-sized ones.

## Screenshots

| | |
|---|---|
| ![Songs in the Penguin theme, light](docs/screenshots/songs-light.png)<br>Songs · Penguin, light | ![Songs in the Evergreen theme](docs/screenshots/songs.png)<br>Songs · Evergreen |
| ![Albums in the Catppuccin theme](docs/screenshots/albums.png)<br>Albums · Catppuccin | ![Artists and the queue in the Terafox theme](docs/screenshots/artists.png)<br>Artists and the queue · Terafox |
| ![A playlist in the Pywal theme](docs/screenshots/playlist.png)<br>A playlist · Pywal | ![Favourites in the Pywal theme](docs/screenshots/favourites.png)<br>Favourites · Pywal |
| ![Formats in the Noctis Obscuro theme](docs/screenshots/formats.png)<br>Formats · Noctis Obscuro | ![Settings in the Bamboo theme, light](docs/screenshots/settings.png)<br>Settings · Bamboo, light |
| ![Choosing a theme, in Adwaita dark](docs/screenshots/settings-themes.png)<br>Themes · Adwaita, dark | ![Online features in the Soft Rice theme](docs/screenshots/settings-online.png)<br>Online features · Soft Rice |

## Installing

On Linux, Penguin Player needs **GTK 4.18** and **libadwaita 1.7** or newer, which come with
Debian 13, Ubuntu 25.04, Fedora 42, Arch Linux and anything newer. Downloads are on
the [releases page](https://github.com/01Cindyy/Penguin-player/releases/latest).

### Arch Linux (AUR)

Coming soon as AUR signups are currently closed. Please install manually for now.

```sh
yay -S penguin-player      # or paru, or any AUR helper
```

Or by hand:

```sh
git clone https://aur.archlinux.org/penguin-player.git
cd penguin-player
makepkg -si
```

### Debian and Ubuntu

Download the `.deb`, then:

```sh
sudo apt install ./penguin-player_1.4.0-1_amd64.deb
```

### Fedora

Download the `.rpm`, then:

```sh
sudo dnf install ./penguin-player-1.4.0-1.x86_64.rpm
```

### AppImage (any distribution)

Download the `.AppImage`, make it executable and run it:

```sh
chmod +x penguin-player-1.4.0-x86_64.AppImage
./penguin-player-1.4.0-x86_64.AppImage
```

The AppImage uses your system's GTK and libadwaita, so it needs the versions above.

### Other distributions

The `.tar.gz` holds the program and an installer. Extract it, then run, as yourself:

```sh
./install.sh          # for everyone, in /usr/local; asks for your password to copy
./install.sh --user   # just for you, in your home folder; no password needed
```

`./install.sh --uninstall` (with `--user` if you used it) removes it again.

### Windows

Download `penguin-player-1.4.0-windows-x86_64-setup.exe` and run it. It needs 64-bit
Windows 10 or 11. You can install it for your user or for everyone on the pc in program files, 
and afterwards it's listed under **Open with** for your music files.

The installer isn't signed, so Windows may say "Windows protected your PC". To carry on,
choose **More info**, then **Run anyway**.

### Checking your download

Each release has a `SHA256SUMS` file. With it in the same folder as your download:

```sh
sha256sum -c SHA256SUMS --ignore-missing
```

On Windows, run this in PowerShell and compare the result with the file's line in
`SHA256SUMS`:

```powershell
Get-FileHash penguin-player-1.4.0-windows-x86_64-setup.exe
```

## Getting started

On first start, Penguin Player asks for your music folder. The first scan runs in the
background, so you can start listening straight away.

Your settings are in `~/.config/penguin-player/`, your library in
`~/.local/share/penguin-player/`, and cached covers and lyrics in
`~/.cache/penguin-player/`. On Windows, settings and library are in
`%APPDATA%\_01cindyy\penguin-player\`, and the cache in
`%LOCALAPPDATA%\_01cindyy\penguin-player\cache\`. Uninstalling the app leaves these in
place, so for now delete them yourself if you want them gone.

### Keyboard shortcuts

| Keys | Action |
|---|---|
| Space | Play or pause |
| Ctrl+→ / Ctrl+← | Next / previous song |
| Ctrl+↑ / Ctrl+↓ | Volume up / down |
| Ctrl+S | Shuffle on or off |
| Ctrl+R | Repeat: off, all, one |
| Ctrl+F, or just start typing | Search |
| Ctrl+L | Show or hide the queue |
| Esc or Alt+← | Back |
| Ctrl+, | Preferences |
| Ctrl+Q | Quit |

## Themes and plugins

- [docs/themes.md](docs/themes.md): make a theme, from one accent colour to a full
  restyle with CSS. [examples/themes](examples/themes) has a complete example.
- [docs/plugins.md](docs/plugins.md): write a Lua plugin, with the full API reference.
  [examples/plugins](examples/plugins) has a few to start from.

## Privacy

Penguin Player doesn't go online by default. The only exceptions are what you switch on
yourself. With Online Lyrics, the title, artist and album of a song are sent to LRCLIB
when you open its lyrics; with Discord Status, what you're playing goes to the Discord
app on your computer; with ListenBrainz, the title, artist, album, length and track
number of each song you listen to, and when, go to ListenBrainz, which shows them
publicly (or to the server you choose); and plugins go only to the sites they ask for
and you allow.

## Building from source

You need Rust 1.92 or newer, GTK 4.18 and libadwaita 1.7 with their development
files, ALSA and D-Bus development files, a C compiler, CMake and pkg-config. On Windows,
[packaging/README.md](packaging/README.md#windows-msys2) has the steps instead.

```sh
# Arch Linux
sudo pacman -S --needed base-devel cmake rust gtk4 libadwaita alsa-lib dbus
# Debian 13, Ubuntu 25.04 or newer (and Rust from rustup.rs)
sudo apt install build-essential cmake pkg-config libgtk-4-dev libadwaita-1-dev libasound2-dev libdbus-1-dev
# Fedora 42 or newer
sudo dnf install gcc cmake pkgconf-pkg-config gtk4-devel libadwaita-devel alsa-lib-devel dbus-devel rust cargo
```

Then:

```sh
cargo run --release   # build and run
./install.sh          # build and install as a desktop app (see ./install.sh --help)
```

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains how it fits together, and
[packaging/README.md](packaging/README.md) how the release packages are made.

## Feedback

Found a bug or have an idea? [Open an issue](https://github.com/01Cindyy/Penguin-player/issues).
Contributions are welcome too.

## Licence

Penguin Player is licensed under the [MIT licence](LICENSE). The open source software
it's built with, and their licences, are listed in
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt). Its icons, apart from the
penguin, come from the [Adwaita icon theme](https://gitlab.gnome.org/GNOME/adwaita-icon-theme)
by the GNOME Project.

Made with [GTK](https://gtk.org), [libadwaita](https://gnome.pages.gitlab.gnome.org/libadwaita/),
[Symphonia](https://github.com/pdeljanov/Symphonia) and [gtk-rs](https://gtk-rs.org).
