<div align="center">

<img src="packaging/icons/icon-256.png" width="112" alt="Rustream Player icon">

# Rustream Player

**A fast, native desktop media player written in Rust, compatible with Stremio addons.**

Native UI built with [Slint](https://slint.dev) · playback by [mpv](https://mpv.io) · built-in torrent streaming with [librqbit](https://github.com/ikatson/rqbit) · no account, no telemetry

[![Latest release](https://img.shields.io/github/v/release/drnagel/rustream-player?label=release&color=14b8a6)](https://github.com/drnagel/rustream-player/releases/latest)
[![CI](https://github.com/drnagel/rustream-player/actions/workflows/ci.yml/badge.svg)](https://github.com/drnagel/rustream-player/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-3b82f6)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux-64748b)

[**Download**](https://github.com/drnagel/rustream-player/releases/latest) ·
[Features](#features) ·
[Screenshots](#screenshots) ·
[Build from source](#build-from-source)

<img src="docs/screenshots/home.jpg" alt="Rustream Player home screen" width="900">

</div>

## Features

- **Native and lightweight.** A real desktop app for macOS, Windows and Linux, not a web page in a window. Video is drawn by mpv inside the window, so almost any format plays without transcoding.
- **Works with Stremio addons.** Catalogs, metadata, streams and subtitles come from the addons you install (Cinemeta, Torrentio, OpenSubtitles and many more). Paste a `manifest.json` URL, or let Rustream open `stremio://` install links if you turn that on in Settings. Reorder them, or switch one off without losing its URL.
- **Built-in torrent streaming.** An open-source streaming server written in Rust (librqbit) listens only on `127.0.0.1` (unless you cast or turn on watching from a browser) and plays torrents while they download. You choose the cache folder and size, can free the space with one click, can have it emptied when you quit, and can limit the download and upload speed. You can also paste a magnet link, an infoHash or a video URL, or open a video or `.torrent` file, to play it without an addon.
- **Download now, watch later.** The arrow next to a torrent's play button downloads it before you watch it: it's kept until you delete it, plays straight from disk and shows up in Continue watching.
- **Subtitles done right.** Embedded tracks and addon subtitles grouped by language; remembers your language, size, position, color and background; per-video delay with `z` / `x`.
- **Continue watching and next episode.** Progress is saved locally, resumes where you left off, and moves on to the next episode with the same release and audio language, with a countdown you can cancel. Each title remembers its audio track, subtitle language and speed. New episodes of the series in your library show up on Home.
- **Player extras.** Skip intro and chapter marks (when the file has chapters), a floating window (`p`), fill the screen (`w`), audio delay, a night mode for quiet watching, volume with the mouse wheel, media keys, and thumbnails on the seek bar for local files.
- **Watch on your tablet or phone.** Turn on "Watch from a browser" in Settings and open Rustream in the browser of another device on your home network, with nothing to install: scan the QR code or type the PIN. It has your library, addons, progress, subtitles and downloads, and it can send what you're watching to a Chromecast and act as the remote. It's off by default, and videos aren't transcoded, so each browser plays the formats it supports.
- **Cast to Chromecast.** Send the current video, with its subtitles, to a Chromecast on your network.
- **Updates from inside the app.** It tells you when a new version is out and installs it for you.
- **English and Spanish.** The interface follows your system language, or pick one in Settings.
- **Private by design.** No account and no telemetry: your library, addons and settings stay on your computer. Export them to a backup file whenever you want.

## Screenshots

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/movie.jpg" alt="Movie details with available streams"><br><sub><b>Details and streams.</b> Quality, size, seeders, source and language flags at a glance, with filters and sorting.</sub></td>
    <td width="50%"><img src="docs/screenshots/player.jpg" alt="Player"><br><sub><b>Player.</b> mpv inside the window, with menus for subtitles, audio, speed and Chromecast.</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/series.jpg" alt="Series details with episodes"><br><sub><b>Series.</b> Pick a season and see each episode's thumbnail, progress and watched mark.</sub></td>
    <td><img src="docs/screenshots/discover.jpg" alt="Discover"><br><sub><b>Discover.</b> Browse every addon catalog by type and genre.</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/addons.jpg" alt="Addons"><br><sub><b>Addons.</b> Install by URL, reorder and remove.</sub></td>
    <td></td>
  </tr>
</table>

## Download and install

Get the latest version from the [Releases page](https://github.com/drnagel/rustream-player/releases/latest):

| System | File |
|---|---|
| macOS 15 or later, Apple Silicon | `Rustream-Player-…-macos-arm64.dmg` |
| Windows 10/11 | `…-windows-x64-setup.exe` (installer) or `…-windows-x64-portable.zip` |
| Linux x86_64 | `…-linux-x86_64.AppImage` |
| Linux ARM64 | `…-linux-aarch64.AppImage` |
| Android TV / Google TV (Android 7 or later) | `RustreamTV-….apk` |

The builds are not signed by Apple or Microsoft yet, so the first launch needs one extra click:

- **macOS:** right-click (or Control-click) the app and choose **Open**. If macOS says it can't be opened, go to **System Settings > Privacy & Security** and click **Open Anyway**.
- **Windows:** if SmartScreen shows "Windows protected your PC", click **More info > Run anyway**.
- **Linux:** `chmod +x` the AppImage and run it. If it doesn't start, install FUSE 2 (on Ubuntu: `sudo apt install libfuse2t64`).
- **Android TV:** allow apps from unknown sources and open the `.apk` with a file manager, or use `adb install`. RustreamTV tells you when there's a new version and installs it from Settings; Android asks for confirmation.

## Build from source

You need stable Rust (1.87 or later) and libmpv:

- **macOS:** `brew install mpv`
- **Linux (Debian/Ubuntu):** `sudo apt install libmpv-dev libfontconfig1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev`
- **Windows:** the libmpv development package (for example `mpv-dev-lgpl-x86_64` from [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild)) with an `mpv.lib` generated for MSVC. Set `MPV_LIB_DIR` to that folder and add it to `PATH`. The [CI workflow](.github/workflows/ci.yml) shows the exact steps.

```bash
cargo run -p rustream-app
```

### Packages

- **macOS:** after `cargo build --release -p rustream-app`, run `python3 packaging/macos/bundle.py` to build `dist/Rustream Player.app` and a `.dmg` with libmpv included, for your version of macOS or later. The `.dmg` of each release, which works from macOS 15, is built on a Mac with `python3 packaging/macos/release.py`: it downloads the Homebrew packages of libmpv for macOS 15 into `target/` without installing them.
- **All platforms:** pushing a `v*` tag runs [`release.yml`](.github/workflows/release.yml), which builds a Windows installer (Inno Setup) and portable zip, and AppImages for x86_64 and ARM64, and leaves a draft release.

### Translations

The source texts are in English: `@tr("…")` in the Slint files (`crates/rustream-app/ui`) and `tr("…")` / `trf("…")` in Rust. Translations live in [`crates/rustream-app/lang`](crates/rustream-app/lang) as gettext `.po` files (one per language, shared by the UI and the Rust code), and a test checks that every text is translated. To add a language, copy `lang/es`, translate it and add the language to `i18n.rs` and the Settings page.

### Development variables

| Variable | What it does |
|---|---|
| `RUSTREAM_DATA_DIR=folder` | Use another data folder (profile, addons and torrent cache), handy for testing |
| `RUSTREAM_OPEN=type/id[/video]` | Open a details page directly, e.g. `series/tt0903747` or the episode `series/tt0903747/tt0903747:1:1` |
| `RUSTREAM_SEARCH=text` | Open a search directly |
| `RUSTREAM_INSTALL=url` | Install one or more addons (space-separated) and open the Addons page |
| `RUSTREAM_PAGE=n` | Open a page directly: `2` the player with a test video, `4` Addons, `5` Settings, `7` Discover |
| `RUSTREAM_VIDEO=url` | URL or file for `RUSTREAM_PAGE=2` (default: the Sintel trailer). `{server}/infoHash/file` plays a torrent through the local server |
| `RUSTREAM_AUTOPLAY=1` | With `RUSTREAM_OPEN`, play the first stream (trailers excluded) |
| `RUSTREAM_QUIT_AFTER=seconds` | Quit after that many seconds (for automated tests) |
| `RUSTREAM_NO_UPDATES=1` | Don't check for updates |
| `RUSTREAM_LOG_FETCH=1` | Log every HTTP request made by the core |
| `RUSTREAM_LOG_CORE=1` | Log stremio-core events |
| `RUSTREAM_MPV_LOG=v` | Print mpv's log to the terminal |

## Keyboard and mouse

| Key | Action |
|---|---|
| `Space` | Play / pause |
| `←` / `→` | Back / forward 10 seconds |
| `↑` / `↓` | Volume |
| `m` | Mute |
| `f` or double-click | Fullscreen |
| `j` / `v` | Next subtitle / subtitles on and off |
| `z` / `x` | Subtitle delay −0.1 s / +0.1 s |
| `n` | Next episode |
| `Esc` | Close the open menu, leave fullscreen, or go back |

The mouse's back and forward buttons move between pages. In lists, the middle button scrolls the page: hold it, or click once to keep scrolling until the next click.

## Project structure

| Path | What it is |
|---|---|
| [`crates/rustream-app`](crates/rustream-app) | The app: window and Slint UI (binary `rustream-player`) |
| [`crates/rustream-env`](crates/rustream-env) | Connects [`stremio-core`](https://github.com/Stremio/stremio-core) to the desktop: networking, storage and tasks |
| [`crates/rustream-player`](crates/rustream-player) | libmpv integration that draws the video inside the window (OpenGL) |
| [`crates/rustream-server`](crates/rustream-server) | Local torrent streaming server, compatible with Stremio's routes |
| [`crates/rustream-ffi`](crates/rustream-ffi) and [`android`](android) | RustreamTV: the bridge to Kotlin and the Android TV app |
| [`packaging`](packaging) | Icons, macOS bundle script, Windows installer, release notes |
| [`vendor`](vendor) | Patched dependencies (see [`vendor/README.md`](vendor/README.md)) |

## Contributing and roadmap

See [CONTRIBUTING.md](CONTRIBUTING.md) for how to set up, test and send changes.

**RustreamTV**, the version for Android TV and Google TV controlled with the remote, lives in [`android`](android) and reuses the core, addons and torrent server of the desktop app. What's done and what's left is in [docs/rustreamtv/PLAN.md](docs/rustreamtv/PLAN.md).

## Privacy

Rustream only connects to the addons you install, the torrent peers and stream URLs of what you play, and GitHub to check for updates (you can turn that off). There is no account, no analytics and no tracking.

## License and credits

Rustream Player is released under the [MIT License](LICENSE). See [THIRD-PARTY-NOTICES](packaging/THIRD-PARTY-NOTICES.md) for the components it includes.

- [`stremio-core`](https://github.com/Stremio/stremio-core) is used as a dependency under the MIT License.
- The UI is built with [Slint](https://slint.dev) under its Royalty-free license.
- Torrents are downloaded with [librqbit](https://github.com/ikatson/rqbit) (Apache-2.0).
- Playback uses [mpv](https://mpv.io) (libmpv, GPL/LGPL depending on the build).
- The player screenshot shows [Sintel](https://durian.blender.org) (© Blender Foundation, CC BY 3.0); the movie details show *Night of the Living Dead* (1968), which is in the public domain.

Rustream is not affiliated with or endorsed by Stremio. "Stremio" is a trademark of its respective owners. Rustream does not host or provide any content: what you can watch depends on the addons you install.

<p align="center">
  <a href="https://slint.dev"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png" alt="Made with Slint" height="60"></a>
</p>
