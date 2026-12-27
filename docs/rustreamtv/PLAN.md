# RustreamTV: plan for Android TV / Google TV

RustreamTV is the TV version of Rustream Player: the same addons, library, progress and torrent streaming, with an interface made to be used from the couch with a remote control.

This document is the starting point for that work. Read [`CONTRIBUTING.md`](../../CONTRIBUTING.md) first for how the project works in general.

**Status:** it plays, from addons and torrents, on the emulator and on a 32-bit Android TV box. Since 23 Dec 2026 it lives on `main` with the desktop app and goes in the same releases (see [`CONTRIBUTING.md`](../../CONTRIBUTING.md#releases)).

## Goals

- An Android app for Android TV and Google TV, controlled with the D-pad remote (no mouse, no touch).
- Same features as the desktop app where they make sense on a TV: Home with catalog rows, Discover, Search, title details with seasons, episodes and streams, Library, Continue watching, Addons, Settings, the player with subtitles and audio tracks, next episode, and torrent streaming.
- Light enough for low-end streaming sticks (see [Reference device](#reference-device)).
- English and Spanish, like the desktop app.
- No account and no telemetry. Everything stays on the device.
- Distributed as an APK attached to the GitHub release. The Play Store can come later; apps that stream torrents get extra scrutiny in review.

Out of scope for the first version: Chromecast sending (the TV is already the screen), debrid-specific features, transcoding, and the in-app updater.

## Reference device

The first target is a common Google TV device with little memory and storage, so that anything that works there works everywhere:

- **Chromecast with Google TV (4K).** (It replaces the Onn Full HD stick of the first version of this plan.)
- Amlogic S905D3G, **2 GB RAM**, **8 GB storage**, 4K HDR output, hardware HEVC, VP9 and AV1, voice remote. It probably runs a **32-bit userland** (`armeabi-v7a`) even though the CPU is 64-bit: release builds already include that ABI, and a debug build for it needs `-PrustreamAbis=armeabi-v7a`.

To confirm on the real device in the first steps:

- Android version and API level. Aim for **minSdk 24** (Android 7) or higher if there's a reason.
- **Which ABIs it runs:** `adb shell getprop ro.product.cpu.abilist`. Low-RAM Android TV builds often run a **32-bit userland** even on a 64-bit CPU. In that case the Rust libraries must also be built for `armeabi-v7a`.
- Hardware decoding: H.264, HEVC (8 and 10 bit), VP9, AV1. Check with an app such as "Codec Info" or with ExoPlayer's logs.
- How much RAM is really free for the app, and how much storage is free after the system and other apps.

## Architecture

### What is reused from the desktop app (Rust)

| Crate | What it gives the TV app | Notes for Android |
|---|---|---|
| [`rustream-env`](../../crates/rustream-env) | stremio-core running: addons, catalogs, library, progress, Continue watching, addon subtitles, next episode. `DesktopEnv` (networking with reqwest + rustls, storage as one JSON file per key, tokio tasks) and `DesktopModel` with its actions. | Portable as is: `DesktopEnv::init(storage_dir)` only needs a folder, for example `context.filesDir`. The name says "desktop" but nothing in it is desktop-only. |
| [`rustream-server`](../../crates/rustream-server) | Torrent streaming over HTTP on `127.0.0.1:11570` (librqbit), with HTTP range support. | `start(Config::new(cache_dir))` with a folder in the app's storage. The cache needs a size limit on the TV (see [Torrent cache](#torrent-cache)). |
| `crates/rustream-app/src/streams.rs` | Parses the free text addons put in their streams: quality, file name, size, seeders, source, languages, HDR/HEVC, debrid cache flags. Has unit tests. | Lives inside the desktop app today. Move it, and other pure logic you need (the subtitle language table `LANGUAGES` in `playback.rs`, `format_size`, settings types), to a new shared crate such as `crates/rustream-common`, and make `rustream-app` use it from there. |

stremio-core already runs on Android in other apps, so compiling it for Android targets is expected to work.

### What is new

- **UI in Kotlin with Jetpack Compose for TV** (`androidx.tv:tv-material`). It solves D-pad focus and navigation, focus rings and TV layouts.
- **Player: AndroidX Media3 / ExoPlayer.** It uses the device's hardware decoders, which matters a lot on a slow stick. Subtitles: SRT, WebVTT, SSA/ASS (basic styling) and embedded tracks.
  - Alternative: libmpv for Android plays more formats and renders ASS fully, but it is heavier and harder to integrate, and its build is usually GPL. Start with Media3; revisit only if real content fails.
- **Rust ↔ Kotlin bridge:** a new crate `crates/rustream-ffi` (`cdylib`) built with [UniFFI](https://mozilla.github.io/uniffi-rs/) (or plain JNI). It does the same job as `crates/rustream-app/src/bridge.rs` on desktop:
  - Kotlin sends actions (load a catalog, open a title, play a stream, add to library, report playback time…).
  - Rust sends back ready-to-draw state when the core changes (a `NewState` event), as plain data classes, so that Kotlin doesn't need to know stremio-core's types.
  - Images (posters, backgrounds) are loaded by Kotlin (Coil) from the URLs in that state, not by Rust.
- **Android project** in a new `android/` folder at the root of this repository (Gradle, Kotlin DSL), so the Rust crates and the app stay in one place and change together.

```text
rustream-player/
├── crates/
│   ├── rustream-env        (shared, unchanged)
│   ├── rustream-server     (shared, add cache limits)
│   ├── rustream-common     (new: pure logic moved out of rustream-app)
│   ├── rustream-ffi        (new: UniFFI bindings for Android)
│   └── rustream-app        (desktop only)
└── android/                (new: Gradle project, Compose for TV + Media3)
```

The desktop app must keep building and passing CI at every step: shared crates only get changes that are good for both apps.

### How the desktop app talks to the core (to copy the pattern)

Read these files in this order to understand the flow before writing the bridge:

1. `crates/rustream-env/src/model.rs`: `DesktopModel` (the fields `ctx`, `continue_watching_preview`, `board`, `search`, `discover`, `meta_details`, `player`), `start_runtime()` and the helper actions in `model::actions`.
2. `crates/rustream-app/src/main.rs`: startup (data folder, `DesktopEnv::init`, `start_runtime`, torrent server).
3. `crates/rustream-app/src/bridge.rs`: each core event schedules a `refresh` that rebuilds what the screen shows from the model. Home rows, the details page, streams and episodes are built there.
4. `crates/rustream-app/src/playback.rs`: a playback `Session`. When the stream came from an addon, it loads the core's `Player` model and sends it `TimeChanged`, `PausedChanged`, `Ended`… so progress, Continue watching and next episode work. It also builds the torrent URL (`/{infoHash}/{fileIdx}` on the local server) the same way stremio-core does.

### Android-specific details

- **Building Rust for Android:** install the NDK and [`cargo-ndk`](https://github.com/bbqsrc/cargo-ndk), add the targets (`rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android`; the last one is for the emulator), and build the `.so` files into `android/app/src/main/jniLibs/`. A Gradle task can run `cargo ndk` so that one `./gradlew assembleDebug` does everything. The TLS crates (rustls with ring or aws-lc) need the NDK's clang, and aws-lc may also need CMake.
- **Cleartext to localhost:** the torrent server speaks plain HTTP on `127.0.0.1`. Android blocks cleartext by default, so add a `network_security_config.xml` that allows cleartext only for `127.0.0.1` and `localhost`.
- **Manifest:** `INTERNET` permission, `android.software.leanback` feature (`required="false"`), `android.hardware.touchscreen` (`required="false"`), a `LEANBACK_LAUNCHER` intent filter, and a TV **banner** (320×180) besides the icon. The icons are in [`packaging/icons`](../../packaging/icons) (source `icon.svg`).
- **Lifecycle:** Android can kill the app at any time when it is in the background. Save progress often (the core already does it on every time update) and don't rely on "on exit" code.
- **Memory:** 1.5 GB is the whole device. Keep few decoded images (Coil with a small memory cache and downsampling to the size actually drawn), small posters, and no heavy animations. On desktop, each decoded poster took about 0.5 MB and loading every item of every catalog went over 1 GB; Home rows are now limited to 20 items. Do the same here. Keep Media3's buffer moderate too.
- **Data locations:** core storage in `filesDir`, torrent cache in `filesDir` or `getExternalFilesDir(null)` (not `cacheDir`, which the system can clear in the middle of a download).

## Torrent cache

The stick has 8 GB in total, so the desktop behavior (unlimited cache, optionally emptied on exit) is not enough:

- **Size:** automatic by default, or a size chosen in Settings (applied at once). Never more than 80% of the storage available to the torrents (free space plus what they already take), and always leaving 1 GiB for the system. Worked out in `rustream-ffi/src/torrents.rs` (`limit_for`) every time it's needed, not only when the app starts.
- **Hard stop** (`Config::min_free`, `rustream-server/src/space.rs`): the free space is measured every 2 seconds, and with less than 800 MB left the download is paused, after deleting what isn't in use. It goes on by itself once there's 256 MB more. A TV with a full disk may not even start again. The desktop app leaves `min_free` at 0, which turns all of this off.
- **Before playing**, torrents nobody is watching are closed, and deleted if the space is needed: older torrents first, then the other episodes of the same torrent. If the file still doesn't fit, it isn't started: the server answers 507 and the player says the TV ran out of space.
- **Empty the cache when the app starts and when it has been in the background for a while**, because Android doesn't give a reliable "on exit". What was [downloaded by hand](#downloads) is kept.
- **Sources that don't fit** go last in their addon's group, dimmed, and can't be played; OK says how much they need. Those with an unknown size are checked when opened. The next episode never picks one of them.
- **Other disks:** Settings offers the USB drives and cards where Android lets the app write without permissions (`getExternalFilesDirs`), applied on the next start. If the drive is missing, the TV's storage is used. The app can also be moved to a USB drive formatted as internal storage (`installLocation="auto"`).

librqbit doesn't evict pieces of a file that is still being streamed. This needs to be designed in `rustream-server` (the eviction strategy, and how it interacts with librqbit's piece tracking). Direct links and debrid streams don't use the cache and work without these limits.

### Downloads

Holding OK on a source offers to download the whole file before watching it (23 Dec). Only torrents: a direct link says it can't be downloaded.

- **Kept until deleted.** Emptying the cache, trimming it or reopening the app doesn't touch a download, and one that was cut short goes on by itself. The same menu stops it, continues it or deletes it. It also deletes what was left from playing a source by mistake, which stops that torrent at once instead of after three idle minutes. Settings shows how much the downloads take and can delete them all.
- **Room:** a download reserves its size within the cache limit. One that doesn't fit isn't started and says so, and the "too big" warning of the other sources counts what is reserved.
- **Speed:** two at a time, at 6 MB/s, or 1 MB/s while the remote is being used (on the H616 box, scrolling the sources at full download speed took 57 ms per frame against 27 ms without it; at 1 MB/s it's 30 ms). They wait while something else plays.
- **A finished download plays from the disk**, without the torrent server, which would check the whole file first (12 s for 640 MB on the box). It's no longer shared with peers once it's complete.
- **Season packs:** each episode is a file of the same torrent; deleting one leaves the others.
- **Continue watching** shows a downloaded title that hasn't been started, without making up any progress, and a series opens at the downloaded episode. From the first play on, the core's own entry takes over. It can be removed from the row like any other, and the download stays.
- **In the code:** `preload.rs` in `rustream-ffi` (list, turns and state, in `rustream-preloads.json`), and in `rustream-server`: `download`, `stop_download`, `remove`, `keep`, `clear_cache_dir_except`, `Config::keep` and `TorrentStatus::error`.
- **Limits:** it downloads while the app's process is alive. Android may stop it some time after leaving to the Home screen; it goes on when the app is opened again. There is no foreground service.
- **Tested on the emulator** with Sintel, *Big Buck Bunny* and *Night of the Living Dead*: download, stop, continue, delete one file of a torrent, delete after playing by mistake, a file that doesn't fit, a direct link, waiting while another video plays, finishing one by watching it, closing the app halfway, emptying the cache and deleting everything. **On the 32-bit box:** *Night of the Living Dead* (1.5 GB): download, stop, reopen the app, continue, play it halfway, finish, play it from the disk (about 3 s to the picture) and delete it.
- **Not tested:** a full disk in the middle of a download, a real season pack, and how long Android lets it go on after leaving the app.

## Roadmap

Each step ends with something that runs, merged with CI green (see [`CONTRIBUTING.md`](../../CONTRIBUTING.md#how-we-work)). The first steps were done on a separate `tv` branch.

1. **Proof of concept (emulator).**
   - `android/` project with Compose for TV, opening on the Android TV emulator.
   - `rustream-ffi` with UniFFI: start the core with a data folder, load the Home catalogs and show one row of posters.
   - Open a title and play a direct stream with Media3, controlled with the remote (D-pad, OK, Back).
   - **Status (Dec 2026):** `crates/rustream-ffi` and `android/` are in place. Decisions and findings:
     - Bridge: UniFFI 0.29 in proc-macro mode (no UDL), Kotlin bindings generated in library mode from the built `.so` (`uniffi-bindgen` binary behind the `bindgen` feature). Kotlin gets plain records (`HomeState`, `DetailsState`, `StreamItem`…) through a `CoreListener` callback; no stremio-core type crosses the bridge. Row titles are built in Kotlin from the catalog id, type and addon name, so they use Android's string resources.
     - Step 1 changes no existing crate. `cargo tree -p rustream-ffi -i aws-lc-sys` finds nothing: TLS comes from rustls with `ring`, so no CMake is needed until `rustream-server` comes in (step 5).
     - Gradle runs `cargo ndk` and `uniffi-bindgen` before `preBuild`, so `./gradlew assembleDebug` does everything. Debug builds one ABI with LTO off (much faster): the one the local emulator runs, `arm64-v8a` on Apple Silicon and other ARM hosts, `x86_64` elsewhere. Release builds `arm64-v8a`, `armeabi-v7a` and `x86_64`. `-PrustreamAbis=…` overrides the list (e.g. `arm64-v8a` to try a debug build on the stick). The APK only keeps those ABIs (`abiFilters`), so it can't be installed where `librustream_ffi.so` is missing, and Gradle strips the `.so` with the NDK's `llvm-strip` after generating the bindings (AGP can't without its own NDK, and `uniffi-bindgen` needs the symbols).
     - Building `android/` needs **JDK 17 or 21** in `JAVA_HOME`, not Android Studio's bundled JBR: current Android Studio ships JDK 25, which Gradle 8.14.3 doesn't support (the build fails in seconds with just `25.0.4.1`). On macOS: `brew install openjdk@17` and `JAVA_HOME=/opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home`. Moving to Gradle 9.1+ would allow JDK 25 but needs newer AGP too; left for later.
     - The Rust core logs to logcat with the tag `RustreamCore` (`adb logcat -s RustreamCore`), through `android_logger`.
     - Debug builds install the Public Domain Movies addon on start (`-PrustreamDevAddon=<url>` to change it), until the Addons screen exists. **Finding (emulator test, 14 Dec):** for *Night of the Living Dead* that addon only returns a torrent, so step 1 can't reach the player with it alone. Debug builds can open a screen straight from the intent instead:
       - `adb shell am start -n io.github.drnagel.rustreamtv/.MainActivity --es video <url>` plays a URL in Media3 (e.g. the public-domain `https://archive.org/download/night_of_the_living_dead_dvd/Night.mp4`).
       - `adb shell am start -n io.github.drnagel.rustreamtv/.MainActivity --es page movie/tt0063350` opens a details page.
     - Emulator test on 14 Dec (Apple Silicon, Google TV image, API 36, `arm64-v8a`): it builds, starts in under a second, loads Home from Cinemeta, D-pad focus works, the details page opens and Media3 plays a direct source with hardware H.264 decoding; Back works. Fixed after it: initial focus waits for every catalog (it sometimes landed on the last row), Back returns focus to the card or stream it came from, details focus the first playable stream, and catalogs without a name show the addon's name. The Google TV image can't show the launcher without a Google account; use an Android TV image (or the stick) to see the banner.
     - A small CI workflow (`.github/workflows/android.yml`) ran `assembleDebug` on pushes to `tv` that touched `android/` or `crates/`, and uploads the APK as an artifact. The CI debug APK includes `x86_64` and `arm64-v8a`, so it also runs on the emulator on ARM Macs.
2. **Real device check.** Install the APK on the reference stick (`adb install`, or the Downloader app). Measure memory, startup time and scrolling, and check hardware decoding. Write the findings down in this document.
3. **Screens.** Home with rows (and "See all" opening Discover), details with seasons, episodes and streams, Search (on-screen keyboard and voice input), Library, Addons (install by pasting a manifest URL), Settings. Continue watching on Home.
   - **Status (Dec 2026), first part:** a menu on the left (Home, Search, Library, Addons); Back from a section goes Home. Home shows a "Continue watching" row above the catalogs. Details show seasons and episodes for series (streams load for the chosen episode) and an Add to / Remove from library button. Search uses a text field (the TV's on-screen keyboard) and shows the results per catalog. Library is a grid of the saved titles, newest first. Addons lists the installed addons, installs one from a pasted manifest URL and uninstalls the non-protected ones (press twice to confirm). The bridge gained `open_episode`, `set_in_library`, `search` and `uninstall_addon`, and `CoreListener` gained `search_changed`, `library_changed` and `addons_changed`.
   - **Status (Dec 2026), second part:** the menu gained Discover and Settings. Each Home catalog ends with a "See all" card that opens it in Discover, which lets you change the type (movies or series), the catalog and the genre and loads more titles as you scroll down. Settings chooses the audio and subtitle languages (or Automatic) and binge watching, and shows the version. Search has a voice button when the TV has a speech recognizer (`RecognizerIntent`; the button is hidden otherwise). The bridge gained `open_discover`, `see_all`, `select_discover`, `discover_more` and `update_settings`, and `CoreListener` gained `discover_changed` and `settings_changed`.
   - **Fixed after the emulator test of 15 Dec** (on `5a4f707`):
     - Text fields: they no longer trap the focus or open the keyboard just by being focused. A field shows as a box; OK starts editing and opens the keyboard; the D-pad leaves the field (Left/Right only at the ends of the text); Back or the keyboard's action closes the keyboard. Searching focuses the first result.
     - Search keeps the query when coming back from a title, and both Search and Library focus the card they opened. Search rows are titled "Results · Movies/Series" (plus the addon name when two rows share a type). Library has a title and top padding.
     - The season chips are one composable (`FilterChip`) with `focusRestorer`, so choosing a season keeps the focus there. Uninstalling an addon moves the focus to the next one (or the previous one, or the URL field). Entering the menu focuses the open section.
     - The activity is `singleTask`: a second `am start` goes to `onNewIntent` and rebuilds the screens, instead of opening a second instance. Each screen on the back stack keeps its own saved state (scroll position, text).
     - Logs: `RustreamCore` now logs an info line per bridge action and one warning per failed addon request (each failure once).
     - `keepDebugSymbols` for `librustream_ffi.so` silences AGP's strip warning (the build already strips it with the NDK's `llvm-strip`).
   - **Decisions:**
     - OpenSubtitles stays an addon you can uninstall, as on desktop (only Cinemeta is built in). If no subtitle addon is installed, the subtitle menu in step 4 will say so.
     - The language list in Settings is a short fixed list in Kotlin (ISO 639-2 codes, as the core and subtitle addons use them, shown with the TV's language names). The desktop has its own list in `rustream-app`; sharing one list through `rustream-common` is left for later.
   - **Not tested yet on the emulator:** everything in the second part and the fixes above (no Android SDK where they were written; Android CI builds them).
   - **Tip:** `adb shell am start -S -n …` stops the app first, to start from a clean state.
   - **Still to do:** debug builds still install the dev addon on start ("Continue watching" can now be tried, see step 4).
4. **Full player.** Subtitles (embedded and from addons, choice of language, size and position), audio tracks, progress saved to the library, resume, next episode, marking as watched.
   - **Status (Dec 2026), first part** (written without an emulator; Android CI builds it, nothing is tested on a TV yet):
     - Playing a stream loads the core's `Player` model (`play_stream`), like the desktop does with mpv: Media3 reports the time every second, pauses, seeks and the end (`player_time`, `player_paused`, `player_seek`, `player_ended`), and closing the player unloads it (`stop_playback`). So the core saves the progress to the library, marks the movie or episode as watched past its threshold and moves "Continue watching" to the next episode by itself. Pressing the TV's Home button pauses.
     - Resume: a title started more than 30 s in and not near its end (95 %) starts where it was left, as on desktop. The rule is duplicated from `rustream-app/src/playback.rs` (`resume_position`); it can move to `rustream-common` later.
     - Subtitles from addons: once Media3 knows the duration, the bridge sends the file name (`player_loaded`, `VideoParamsChanged`), because without it the core asks no subtitle addon. When every addon has answered, the subtitles are added to the media item, which restarts loading once from the same position. Only the language chosen in Settings, the TV's language and English are kept, three of each, because each one is a file Media3 downloads. The format is guessed from the URL (SubRip when it doesn't say). Embedded subtitles and audio tracks come from Media3 and show in its own track menu.
     - Settings: audio and subtitle languages are Media3's preferred languages; subtitle size and height (from the bottom) are new settings, stored in the core's profile (`subtitles_size`, `subtitles_offset`).
     - With no subtitle addon installed, the player says so at the top for a few seconds (Media3's menu can't show a message; a menu of our own would).
     - Next episode: at the end, a button offers the next episode. If the core already has a stream for it (same addon and binge group) it plays straight away; otherwise the details page opens with the next episode's streams. With binge watching on, it starts by itself after 5 s.
     - Debug: `--es page series/<id> --es video <url>` (and `--es episode <video id>` for an episode) plays the URL as a stream of that title through the core (`play_url`), so Continue watching and resume can be tried without an addon with direct streams.
   - **Status (Dec 2026), second part** (also untested on a TV; Android CI builds it):
     - The player has controls of its own in Compose instead of Media3's: OK shows them, Left/Right seek 10/30 s when they're hidden, the media keys work, and they hide after 5 s. Buttons: play/pause, back 10 s, forward 30 s, Subtitles, Audio (only with more than one track) and Next episode.
     - Subtitles menu: off, every text track (embedded and from addons, with the addon's name), and the notice when no subtitle addon is installed (asked for in the 15 Dec mail; it replaces the banner) or "Searching for subtitles…" while the addons answer.
     - Delay (±0.25 s per press): only for addon subtitles. The file is downloaded once and a copy with the times moved is written to `cacheDir/subtitles` (SRT and VTT times; `SubtitleShift.kt`), then the media item is rebuilt at the same position and the track selected again. Embedded subtitles have no delay (Media3 has no offset for them).
     - Audio menu: the audio tracks with language and channels.
     - Next episode: offered 40 s before the end (the credits); Back hides it. At the end it stays, with the 5 s countdown if binge watching is on.
   - **Still to do:** checking the whole flow on the emulator and the stick.
5. **Torrents.** Start `rustream-server` on the device, play torrents from addons, and add the [cache limits](#torrent-cache).
   - **Status (Dec 2026), first part** (Android CI builds it, including `aws-lc-sys` for Android with the NDK and no CMake; nothing is tested on a TV yet):
     - `rustream-ffi` starts the same `rustream-server` as the desktop when the app starts (`start_torrent_server`), with the cache in `getExternalFilesDir(null)/torrents`. The server code is unchanged.
     - Cache: limited to 4 GB and never more than 60 % of the free space; emptied when the app starts and when it comes back after more than 10 minutes in the background without playing (`clear_torrent_cache`). Older torrents are deleted first by the server's existing limit.
     - Torrent streams are now playable in the details page (when the server is running). The URL has the desktop's form (`/{infoHash}/{fileIdx}?tr=…&f=…`). The file name sent to the subtitle addons comes from the addon's hints, else from the torrent.
     - While a torrent loads, the player shows "Looking for the torrent…" or peers, speed and progress (`torrent_status`). Media3's HTTP timeouts are longer (30 s connect, 120 s read). Playback errors are shown on screen.
   - **Emulator test (17 Dec, Android TV image, API 36):** the *Night of the Living Dead* torrent starts about 4.5 s after OK, Continue watching resumes, the cache empties after 10 minutes in the background and on restart, OpenSubtitles subtitles show, and the next episode works with an addon's streams. Memory: about 180 MB PSS while playing a torrent, 150 MB after.
   - **Fixed after it** (not yet tested on a TV): the delay buttons never showed (Media3 prefixes side-loaded track ids with their source index, `1:<id>`, so the addon subtitle wasn't recognized); the subtitle and audio menus keep the focus when the tracks are rebuilt and close with one Back; `--es page … --es video …` also offers the next episode (`play_url` gives the core a stream request); entering the side menu lands on the open section, and Up/Down don't leave the menu or the screen; Search keeps the focus on the first result while slower addons add rows above; repeated subtitle names are numbered; seeking with the controls hidden shows "+30 s · time"; subtitles move up while the controls show; Discover shows the addon's name for catalogs without one; `librqbit_dht` only logs warnings.
   - **Second emulator test (17 Dec):** all eight fixes work (the delay moves the subtitle by exactly the chosen time; OK on Play answered every time in ten rounds). Found and fixed after it (not yet tested on a TV): with the controls showing, the first Back only cleared the focus (now it hides them, caught like in the menus); Home started on the first catalog with "Continue watching" half off screen (now it starts on "Continue watching"); in pause, a subtitle moved by the delay didn't show until seeking; after moving on to a next episode without streams, the focus was on episode 1; with the controls showing, the subtitle lift was added to the chosen height (now the higher of the two).
   - **Third emulator test (17 Dec, `262cf4c`):** Back with the controls showing, Home on "Continue watching", focus on the chosen episode and the subtitle height all work. A subtitle moved by the delay still didn't show in pause: the seek used to redraw it went to the same millisecond, which ExoPlayer ignores, and it could run before the new file had loaded. Now it moves back 1 ms, half a second after the player is ready; tested on the emulator with ten delay changes in pause, all drawn without seeking.
   - **After it (17 Dec):** posters show the title underneath, up to two lines, as in the desktop app (the focused card also brings its title on screen). Settings has a torrent cache size (4, 4.5 or 5 GB), applied on the next app start and still capped at 60% of the free space; it shows the limit in use. Tested on the emulator: titles on Home, Search, Discover and Library, and the choice is saved. With 5 GB free there the cap (2.9 GB) wins over any choice, and the reference device (8 GB of storage) will likely be in the same case: to check on it.
   - **Stream size warning (17 Dec):** torrent streams bigger than the cache limit in use show "Too big for the cache (size)" in the details page and can still be chosen. The size is the addon's `videoSize`, else the first "N GB" in its text (`oversize` in `rustream-ffi`, with a test). Tested on the emulator with a local test addon.
   - **32-bit build (17 Dec):** `./gradlew assembleDebug -PrustreamAbis=armeabi-v7a` builds (target `armv7-linux-androideabi`) and the APK carries only that ABI. Not run: the emulator images are arm64 only.
   - **Evicting played parts, analysis (17 Dec, not started):** librqbit's stream reader already waits for, and requests, a piece it doesn't have, so forgetting played pieces would make a rewind download them again. librqbit has no public way to forget a piece: it needs a patched copy in `vendor/` (clear the have bit, queue the piece again, fix the counters) plus punching holes in the file from `rustream-server` (shared with the desktop). Open risks: peers were already told we have those pieces (BitTorrent has no way to take it back), and hole punching may not work on Android's external storage (FUSE).
   - **Cache cap (17 Dec):** raised from 60% to 80% of the free space. On the emulator (about 4.9 GB free) the limit in use goes from 2.9 to 3.9 GB.
   - **Evicting played parts, direction (17 Dec):** do it depending on the free space, that is, only when the file is bigger than the limit in use. Forgetting played pieces is not enough on its own: librqbit downloads the whole selected file, much faster than it plays, so the download ahead must be limited to a window too. Hole punching works on the emulator (arm64, API 36): in the app's internal storage with the app's permissions, and on external storage from the adb shell (the app's own external folder is still to be checked from inside the app).
   - **Evicting played parts is on hold (17 Dec):** until the free space is measured on the real Chromecast with Google TV 4K. Until then `librqbit` isn't copied to `vendor/` and `rustream-server` isn't touched. When the device arrives: build for its ABI (likely `armeabi-v7a`), install, repeat the emulator tests, and measure speed, memory, free space and how much the cache takes with *Night of the Living Dead*. That data decides whether eviction is needed.
   - **Video invisible on the Allwinner H616 box (19 Dec):** on a generic 32-bit box (H616, 1.5 GB, SDK 29) the audio played but the picture stayed black: the hardware decoder delivers frames, but the `SurfaceView` hole under the Compose window isn't shown there. `PlayerView` is now inflated from `res/layout/player_view.xml` with `surface_type="texture_view"`; checked on that box with *Night of the Living Dead* (picture and subtitles visible; the 32-bit `armeabi-v7a` APK installs and runs). Not checked on the emulator or the Chromecast yet. Open: while the torrent downloads at full speed (~14 MB/s) the box stutters (`Davey` up to 4.7 s, skipped frames, `AudioFlinger: write blocked` ~400 ms); after the download finished, 85 s without any stutter. Throttling the download would touch `rustream-server`, so it waits for an OK.
   - **Desktop look and a clearer source list (19 Dec):** the app now uses the desktop's current violet theme (`theme.slint` on `main`: backgrounds `#0d0b13`/`#120f1b`/`#1a1625`, violet accent `#a58bff`, a faint violet glow at the top, the sidebar gradient, Plus Jakarta Sans, vector icons), with plain colours and gradients only, so no extra memory or CPU. The source list ports the desktop's parser to `rustream-ffi` (`stream_info.rs`): quality badge (4K gold, 1080p teal, 720p light blue), file name, tags (HDR, REMUX, HEVC, Dolby Vision, Atmos…), country flags plus language names, size, seeders (coloured), origin and an "Instant" mark. The header shows the number of sources, with a count per addon. Series: season pills and episode rows with thumbnails; picking an episode opens the sources full width and Back returns to the episodes. Checked on the emulator and on the Allwinner H616 box (flags show as emoji when the system font has them, otherwise as the country code). The list also has the desktop's quality filter (Any, 1080p, Other) and sort chips (Recommended, Most seeders, Smallest, Largest).
   - **Menus slow on the box (19 Dec):** on the Allwinner H616 (Cortex-A53) the first minutes after an install the menus run at a median of ~80-100 ms per frame (97 % janky frames) because Compose is still interpreted; once ART compiles the hot code it is ~25 ms (measured: `cmd package compile -m speed-profile` after the profile is written). The fix is a baseline profile (`android/app/src/main/baseline-prof.txt`, about 20,000 methods), made from the profile ART collected on that box while using the app (`app/tools/baseline-from-device.py`; wildcard rules are not expanded by this AGP, and the box can't be rooted). `ProfileInstaller` writes it on the first run and Android compiles it in its idle/charging window, so a side-loaded install gets there after the first night, or at once with `adb shell cmd package compile -m speed-profile -f io.github.drnagel.rustreamtv`. Not measured: after that first night on its own; a release build with R8 (`isMinifyEnabled` is still off).
   - **Cache cap and `ENOSPC` (19 Dec):** on the 4 GiB box the download failed with `ENOSPC` while the cache was at 2.2 GB (the system had only 1.3 GB left). The limit is now the smallest of the chosen size, 80 % of the free space and the free space minus 1 GiB reserved for the system (never under 256 MB). On the emulator (about 4.9 GB free) it stays at 3.9 GB. **Fixed on 23 Dec:** a half-downloaded file has its final size but holes inside, and that size was counted as space to recover, so the limit could be bigger than the whole free space (3.6 GB with 3.3 GB free, which may be what caused the `ENOSPC`). It now counts the blocks really in use: 2.2 GB with 3.1 GB free.
   - **Last used source, progress and seasons (19 Dec):** like the desktop's 0.6.1: the source used last time for the episode or movie goes first in its addon's group with a "Last used" tag and a thin bar with how much was watched; torrents show "Downloaded" (or the percentage) while their folder is still in the cache (`rustream-ffi/src/downloads.rs`, a port of the desktop's; the progress is saved beside the cache because the cache is emptied when the app starts). Seasons are a drop-down ("Season 3 ▾", 12 episodes) instead of a row of buttons, so a series with many seasons doesn't make a long row. Checked on the emulator and the box (the "Last used" tag and the bar with real data; the drop-down on the emulator). Not checked: "Downloaded" on the box after a download, because the cache had been emptied.
   - **Stutter in the first minutes of a torrent (19 Dec, fixed 23 Dec):** 1-2 minutes of stutter on the box, with the player's menus moving with a delay, then smooth. Lowering the priority of the `rustream-server` threads (nice 10, 19 Dec) didn't fix it; it stays because it's harmless. The note from that day blamed the UI for 80 % of the CPU: that was a misreading of `top` (it used about 10 %).
     - **Cause:** downloading at full speed. Measured second by second with *Night of the Living Dead* (1080p, 1.5 GB), same APK with and without a limit: at 15-25 MB/s the video drew 15.6 frames per second on average (46 of 72 seconds under 20) with UI pauses of up to 2.3 s, although 30-40 s were already buffered; the moment the download ended it went to a steady 24. In another run without a limit the audio decoder timed out and playback stopped with an error.
     - **Fix:** `DownloadLimiter` (Kotlin) with `set_download_limit` (`rustream-ffi`), on top of `Server::set_limits`, which came with 0.8.0: 6 MB/s while it loads (12 MB/s didn't start any faster: 19.0 s against 17.7 s to have 25 s buffered, six cold starts each; it depends on the peers), 2 MB/s (or 3 times the video's bitrate, if higher) with 25 s buffered, and back up under 15 s. With it: 24 frames per second, no second under 20 and no UI pause over 100 ms in the four 50 s runs of the final version.
     - **Also:** the subtitles are asked for as soon as the torrent's file name is known, not when the video is ready (adding them used to stop the video for 6-8 s right after it started); the start buffer goes from 10 to 5 s, since a bigger one didn't help; a decoder failure is retried twice before showing the error (not reproduced again, so the retry itself is untested).
     - **"Downloaded" fix:** the torrent's progress was only read while the video was loading, so the percentage saved for the source list stopped there. It's now read during the whole playback, and forgotten when the cache is emptied (it could show an old percentage).
   - **Theme on the standard components (23 Dec):** since the violet theme the focused button was white with white text (Play in the player, Search, Install). Fixed, and Search, Discover, Library, Addons, Settings and the subtitles menu were looked at on the box for the first time with the theme.
   - **Merge of `main` 0.8.0 (23 Dec):** the core now keeps a copy of the catalogs, so Home opens with it at once and reloads the ones that changed without emptying the screen (`replace_home`; the reload itself and opening without a connection aren't checked yet). The release profile now strips symbols, which `uniffi-bindgen` needs, so Gradle turns that off for its own build and strips after the bindings, as before.
   - **Still to do:** test on the real device, a Chromecast with Google TV (speed, memory, cache size); evicting already-played parts of the file being streamed (librqbit doesn't). OK on Play not resuming was probably the first Back clearing the focus; check with a real remote.
6. **Packaging and CI.**
   - Icon and TV banner, app name "RustreamTV", application id `io.github.drnagel.rustreamtv`.
   - A CI job that builds the APK on pull requests and on `main`. **Done.**
   - **Release (23 Dec):** the `v*` tag that releases the desktop app also builds `RustreamTV-X.Y.Z.apk`, one APK for 32 and 64-bit ARM, with the version in the root `Cargo.toml`. Not a separate `tv-v*` release, as planned at first, because the desktop app looks for updates in the latest one. The signing key is kept as a repository secret, set up by the maintainer.
   - **Updates from the app (23 Dec):** as on desktop, the app looks at the latest GitHub release 15 s after opening, and again when it comes back after 12 hours; it can be turned off. With a new version, Settings gets a dot in the menu and its first row installs it: the APK is written straight to an Android install session (no second copy on disk), its SHA-256 is checked, and Android asks for confirmation (`Updates.kt`). A release without the APK counts as no update. Android closes the app to update it and doesn't open it again.
     - **Tested on the emulator (API 36)** with a local server that imitates GitHub's API: notice, permission for unknown apps, cancel and retry, the update from 0.8.0 to 0.8.1 with the data kept, a wrong SHA-256, an APK signed with another key, and no connection. Also "Check now" against the real GitHub. **On the 32-bit box (Android 10)**, from a made-up 0.7.9 to 0.8.0 with the data kept: it goes straight to the confirmation, where no button has the focus until you press Right (Cancel, then Install). Android needs about 17 s to finish after closing the app, and closes it again if it's opened before that, so the message asks to wait. **Not tested:** a real release with an APK.
     - **To test:** `./gradlew assembleDebug -PrustreamUpdateUrl=http://127.0.0.1:8099/latest.json` and `adb reverse tcp:8099 tcp:8099`, with a JSON in the format of GitHub's API.
   - **Still to do:** R8 (`isMinifyEnabled`) to make the APK smaller.
   - Translations: English and Spanish in `res/values/strings.xml` and `res/values-es/strings.xml`.

7. **Towards 1.0 (started 23 Dec).** What the desktop already had is ported to `rustream-ffi`; `rustream-env` and the desktop app aren't touched. `rustream-server` only gets new functions, for [Downloads](#downloads), that the desktop doesn't call.
   - **Audio, subtitles and speed per title:** what's picked in the player is remembered for the film or the whole series (`title_prefs.rs`, `rustream-titles.json`, up to 500 titles) and wins over Settings. Audio is matched by language and track name, so "Latino" isn't confused with "Castellano". The player has a new Speed menu with the desktop's values (0.5x to 2x). An audio track picked before the addons' subtitles arrive is no longer lost when they're added.
   - **Next episode with the same release and language:** a port of the desktop's `next_source.rs`: the same torrent first, then the same release, then a source in the language that's playing. If there's none, the episode's sources are shown instead of changing the language without saying so.
   - **Skip intro and recap:** from the chapters in the file, as on desktop. Media3 doesn't give them, so `chapters.rs` reads the Matroska list over HTTP (64 KB at the start of the file and, if the index points elsewhere, that part), once the video has started. No online service is asked, so a file without named chapters, or an MP4, has nothing to skip. With the controls hidden, OK skips for the first 10 s and Left/Right still seek; with the controls showing it's one more button.
   - **Discover:** type, catalog and genre are drop-downs in one line, like the desktop's (`Dropdown.kt`, also used for the seasons and in Settings).
   - **Addons:** each one can be turned off without losing its URL or its place, moved up or down, and uninstalled with its own button. stremio-core can do neither, so a disabled addon is taken out of the profile and kept whole in `rustream-addons.json`, and the order is applied when showing. (The desktop reinstalls the addons to move them, which makes the core forget the last used sources.) Installing now says how it went, and accepts `stremio://` links and URLs without `manifest.json`. The desktop doesn't have the on/off switch yet; the file format is ready to share.
   - **Settings:** sections and one line per setting, with drop-downs and switches. New: subtitle color and background (the desktop's options; the default is now white with an outline) and emptying the torrent cache.
   - **Remove from Continue watching:** holding OK on a card offers to take it out, with a hint next to the row's title. It does what the desktop does: the saved position goes back to the start, and the title stays in the library with its watched episodes. Tested on the emulator: remove, cancel, remove the last one, reopen the app, and a 2.5 s hold (releasing the key doesn't pick anything).
   - **Watched marks:** like on desktop, a film and a whole season have a button to mark them as watched or not, and holding OK on an episode does the same for it. Episodes now show the mark, and how much was seen of the one in progress. A series opens at the episode to go on with instead of the first one. Going up from the episodes lands on the season picker, not on the button, so a stray OK doesn't mark a season. Tested on the emulator: marking and unmarking an episode, a season and a film, a series never started, and that it's kept after closing the app.
   - **Interface language:** Automatic (the system's), English or Spanish, in Settings, like on desktop. It applies at once and is kept; it also changes the names of the languages and the number format. The titles' descriptions come from the addons in their own language. Tested on the emulator between the three options and after closing the app.
   - **Downloads:** holding OK on a source downloads it before watching it, or deletes what was downloaded. See [Downloads](#downloads).
   - **Fixed on the way:** opening the same episode twice in a row left its sources without playing on OK; the focus could end up on another source when an addon answered late (it follows the source now, and starts on the last used one); Discover kept the titles of an addon that was gone.
   - **Tested on the emulator** with a made-up series (generated video with chapters, three audio tracks and subtitles, from a local test addon) for all of the above, including the end of an episode going on by itself. **On the 32-bit box:** Discover, Addons and Settings, and *Night of the Living Dead* from a torrent, also at 1.5x (10 s, no stutter warnings). Moving through a drop-down there takes 21 ms per frame (median) against 17 ms for the poster grid; opening it has one frame of about 150 ms.
   - **Not tested:** a real torrent whose file has chapters; changing speed with audio passed through to a receiver; the first run after installing, before Android compiles the new screens (their rules were added to the baseline profile).

## Testing

- **Content:** use only free content for tests: the *Night of the Living Dead* (1968) title (`movie/tt0063350`) with the "Public Domain Movies" addon, which has subtitles on OpenSubtitles, and the Sintel torrent (info hash `08ada5a7a6183aae1e09d831df6748d566095a10`, file index 5). Don't use copyrighted content in tests, screenshots or issues.
- **Emulator:** the Android TV (1080p) system image in Android Studio's Device Manager. The emulator's keyboard arrows and Enter work as the D-pad.
- **Torrent server alone:** `cargo run -p rustream-server --example serve -- <folder>` runs it on desktop, useful to try changes to the cache before trying them on Android.
- **Rust tests:** `cargo test --workspace` must keep passing; add tests for any logic moved to `rustream-common` or added to the server.

## Rules that also apply here

- Don't use Stremio's name or logo anywhere (app name, icons, store listing). Rustream is not affiliated with Stremio.
- No telemetry, no account, no calls to Stremio's servers.
- Licenses: Media3 and Compose are Apache-2.0 (fine with MIT). If libmpv is ever used on Android, check the license of the build (usually GPL) before shipping it. Add new third-party components to [`packaging/THIRD-PARTY-NOTICES.md`](../../packaging/THIRD-PARTY-NOTICES.md).

## Open questions

Decide these during steps 1 and 2 and write the answer here:

- ~~UniFFI or hand-written JNI for the bridge.~~ **UniFFI** (decided in step 1): typed Kotlin data classes and callbacks, no hand-written `unsafe`. It needs JNA at runtime (used under Apache-2.0); UniFFI itself is MPL-2.0, used unmodified. Both are listed in the third-party notices.
- minSdk and ABIs, after checking the real device. **For now `minSdk 24`** (provisional) and ABIs `arm64-v8a`, `armeabi-v7a`, `x86_64`; step 2 confirms them.
- ~~The debug addon URL goes through `caching.stremio.net`, a Stremio server.~~ **Keep it**: the rule against Stremio's servers is about account, sync and telemetry, not addons (Cinemeta and OpenSubtitles are there too).
- ~~The TV banner has no app name.~~ **Icon on the left and "RustreamTV" next to it**, in Plus Jakarta Sans Bold (done).
- Whether ExoPlayer's ASS rendering is good enough, or if anime-style subtitles need something else.
- Exact torrent cache eviction strategy in librqbit.
