<div align="center">

<img src="packaging/icons/icon-256.png" width="112" alt="Rustream Player icon">

# Rustream Player

**A fast, native desktop media player written in Rust, compatible with Stremio addons.**

Native UI built with [Slint](https://slint.dev) · playback by [mpv](https://mpv.io) · built-in torrent streaming with [librqbit](https://github.com/ikatson/rqbit) · no account, no telemetry

[![Latest release](https://img.shields.io/github/v/release/drnagel/rustream-player?label=release&color=14b8a6)](https://github.com/drnagel/rustream-player/releases/latest)
[![CI](https://github.com/drnagel/rustream-player/actions/workflows/ci.yml/badge.svg)](https://github.com/drnagel/rustream-player/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-3b82f6)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux%20%7C%20Android%20TV-64748b)

[**Website**](https://rustream.pages.dev) ·
[**Download**](https://github.com/drnagel/rustream-player/releases/latest) ·
[Features](#features) ·
[Tablet and phone](#watch-on-your-tablet-or-phone) ·
[Screenshots](#screenshots) ·
[Build from source](#build-from-source)

<img src="docs/screenshots/home.jpg" alt="Rustream Player home screen" width="900">

</div>

## Features

### Your addons, your library

- **Works with Stremio addons.** Catalogs, metadata, streams and subtitles come from the addons you install (Cinemeta, Torrentio, OpenSubtitles and many more). Paste a `manifest.json` URL, or let Rustream open `stremio://` install links if you turn that on in Settings. Reorder them, or switch one off without losing its URL.
- **Continue watching.** Progress is saved on your computer and picks up where you left off. Each title remembers its audio track, subtitle language and speed.
- **Next episode, by itself.** It moves on with the same release and audio language, after a countdown you can cancel. New episodes of the series in your library show up on Home and in the calendar.
- **Private by design.** No account and no telemetry. Export your library, addons and settings to a backup file whenever you want.

### Playback

- **Native and lightweight.** A real desktop app, not a web page in a window. mpv draws the video inside the window, so almost any format plays without transcoding.
- **Subtitles done right.** Embedded tracks and addon subtitles grouped by language; remembers your language, size, position, color and background; per-video delay.
- **Player extras.** Skip intro and chapter marks (when the file has chapters), a floating window, fill the screen, audio delay, a night mode for quiet watching, media keys, and thumbnails on the seek bar for local files.
- **Cast to Chromecast.** Send the current video, with its subtitles, to a Chromecast on your network.

### Torrents and files

- **Built-in torrent streaming.** An open-source server written in Rust (librqbit) plays torrents while they download. It listens only on your computer (`127.0.0.1`) unless you cast or turn on watching from a browser.
- **You control the disk and the network.** Choose the cache folder and size, free the space with one click, empty it when you quit, and limit the download and upload speed.
- **Download now, watch later.** Download a torrent before you watch it: it's kept until you delete it and plays straight from disk.
- **Open anything.** Paste a magnet link, an infoHash or a video URL, or open a video or `.torrent` file, without an addon.

### On every screen

- **Tablet and phone,** from the browser, with nothing to install: [see below](#watch-on-your-tablet-or-phone).
- **Android TV and Google TV,** with **RustreamTV**, a version made for the remote ([download](#download-and-install)).
- **Always up to date.** It tells you when a new version is out and can install it for you.
- **English and Spanish.** The interface follows your system language, or pick one in Settings.

## Watch on your tablet or phone

<p align="center">
  <img src="docs/screenshots/watch-anywhere.jpg" alt="Rustream in the browser: the player on a tablet, and a phone as the remote of a TV" width="900">
</p>

Rustream on your computer can open its own web page to the other devices on your home network. No app to install on them.

1. On the computer, turn on **Settings > Watch from a browser**.
2. On the tablet or phone, scan the QR code, or open the address shown and type the PIN.
3. Pick something and watch. Your library, addons, progress, subtitles and downloads are all there.

- **Finds the right source.** It recommends one that suits the device, and you can filter by quality and sort by seeders or size.
- **Turns into a remote.** Send the video to a Chromecast and control it from the phone: pause, seek, volume, subtitles and next episode. It keeps playing if the phone locks.
- **Off by default, and only with your PIN.** Changing the PIN signs out every device.

The computer has to stay on with Rustream open. Videos aren't transcoded, so each browser plays the formats it supports; Rustream sets aside the sources it expects won't work.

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
    <td><img src="docs/screenshots/addons.jpg" alt="Addons"><br><sub><b>Addons.</b> Install by URL, reorder, switch off and remove.</sub></td>
    <td><img src="docs/screenshots/web-sources.jpg" alt="Streams in the browser of a tablet"><br><sub><b>In the browser.</b> The same streams on a tablet, with a recommended one, filters and sorting.</sub></td>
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
- **Windows, Linux and Android TV:** pushing a `v*` tag runs [`release.yml`](.github/workflows/release.yml), which builds a Windows installer (Inno Setup) and portable zip, AppImages for x86_64 and ARM64, and the RustreamTV `.apk`, and leaves a draft release.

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
| `i` | Skip the intro (when the file has chapters) |
| `p` | Floating window, always on top |
| `w` | Fill the screen |
| `Esc` | Close the open menu, leave fullscreen, or go back |

In the player, the mouse wheel changes the volume. The mouse's back and forward buttons move between pages. In lists, the middle button scrolls the page: hold it, or click once to keep scrolling until the next click.

## Project structure

| Path | What it is |
|---|---|
| [`crates/rustream-app`](crates/rustream-app) | The app: window and Slint UI (binary `rustream-player`) |
| [`crates/rustream-env`](crates/rustream-env) | Connects [`stremio-core`](https://github.com/Stremio/stremio-core) to the desktop: networking, storage and tasks |
| [`crates/rustream-player`](crates/rustream-player) | libmpv integration that draws the video inside the window (OpenGL) |
| [`crates/rustream-server`](crates/rustream-server) | Local torrent streaming server, compatible with Stremio's routes |
| [`crates/rustream-remux`](crates/rustream-remux) | Repackages MKV files so browsers can play them, without re-encoding |
| [`crates/rustream-ffi`](crates/rustream-ffi) and [`android`](android) | RustreamTV: the bridge to Kotlin and the Android TV app |
| [`site`](site) and [`site-wasm`](site-wasm) | The [website](https://rustream.pages.dev) and its particles, in Rust compiled to WebAssembly (`build.sh`, `deploy.sh`) |
| [`packaging`](packaging) | Icons, macOS bundle script, Windows installer, release notes |
| [`vendor`](vendor) | Patched dependencies (see [`vendor/README.md`](vendor/README.md)) |

## Contributing and roadmap

See [CONTRIBUTING.md](CONTRIBUTING.md) for how to set up, test and send changes.

**RustreamTV**, the version for Android TV and Google TV controlled with the remote, lives in [`android`](android) and reuses the core, addons and torrent server of the desktop app. What's done and what's left is in [docs/rustreamtv/PLAN.md](docs/rustreamtv/PLAN.md).

## Privacy

Rustream only connects to the addons you install, the images and links they provide, the torrent peers and stream URLs of what you play, and GitHub to check for updates (you can turn that off). There is no account, no analytics and no tracking.

## License and credits

Rustream Player is released under the [MIT License](LICENSE). See [THIRD-PARTY-NOTICES](packaging/THIRD-PARTY-NOTICES.md) for the components it includes.

- [`stremio-core`](https://github.com/Stremio/stremio-core) is used as a dependency under the MIT License.
- The UI is built with [Slint](https://slint.dev) under its Royalty-free license.
- Torrents are downloaded with [librqbit](https://github.com/ikatson/rqbit) (Apache-2.0).
- Playback uses [mpv](https://mpv.io) (libmpv, GPL/LGPL depending on the build).
- The player and browser screenshots show [Sintel](https://durian.blender.org) (© Blender Foundation, CC BY 3.0); the movie details show *Night of the Living Dead* (1968), which is in the public domain.

Rustream is not affiliated with or endorsed by Stremio. "Stremio" is a trademark of its respective owners. Rustream does not host or provide any content: what you can watch depends on the addons you install.

<p align="center">
  <a href="https://slint.dev"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png" alt="Made with Slint" height="60"></a>
</p>
