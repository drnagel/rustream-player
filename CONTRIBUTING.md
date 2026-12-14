# Contributing to Rustream

Thanks for helping. This guide explains how the project is organized and how changes get in.

If you are working on the Android TV / Google TV version, read [`docs/rustreamtv/PLAN.md`](docs/rustreamtv/PLAN.md) next.

## How we work

- **Never push to `main` directly.** Create a branch from `main` (for example `tv/ffi-bridge` or `fix/subtitle-delay`), push it and open a pull request. The maintainer reviews and merges it.
- **Keep pull requests small and focused.** One step or one feature per pull request is easier to review and to revert.
- **CI must be green.** Every pull request runs [`ci.yml`](.github/workflows/ci.yml): formatting, clippy with warnings as errors, tests and a release build on macOS, Windows and Linux. Run the same checks locally before pushing:

  ```bash
  cargo fmt --all
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  ```

- **Releases are made by the maintainer.** Don't push tags: a `v*` tag starts the desktop release workflow. RustreamTV releases will use `tv-v*` tags (see the plan).
- **Don't break the desktop app.** Changes to the shared crates (`rustream-env`, `rustream-server`) must keep the desktop app building and working. If a change in a shared crate is needed, say so in the pull request.
- **Test in the real app**, not only with unit tests, before asking for a review. Say in the pull request what you tested and how.

## Language conventions

- Everything public is in **English**: README, docs, commit messages, pull requests, issues, release notes and workflow step names.
- Code comments in the existing Rust crates are in **Spanish**. Keep that style when you edit those files. New Kotlin code can use English or Spanish comments, but be consistent within a file.
- Texts shown to users are written in English in the code and translated (see [Translations](#translations)).

## Repository layout

| Path | What it is |
|---|---|
| [`crates/rustream-app`](crates/rustream-app) | Desktop app: window, Slint UI (`ui/`), player, bridge to the core |
| [`crates/rustream-env`](crates/rustream-env) | stremio-core running with our environment: networking, storage, tasks, the app model and its actions |
| [`crates/rustream-player`](crates/rustream-player) | libmpv integration that draws the video in the window (desktop only) |
| [`crates/rustream-server`](crates/rustream-server) | Local torrent streaming server (librqbit) on `127.0.0.1:11570` |
| [`vendor`](vendor) | Patched dependencies (see [`vendor/README.md`](vendor/README.md)) |
| [`packaging`](packaging) | Icons, macOS bundle script, Windows installer, release notes, third-party notices |
| [`docs`](docs) | Screenshots and plans |

[`stremio-core`](https://github.com/Stremio/stremio-core) is a git dependency pinned to a commit in the root `Cargo.toml` (no fork). It is updated by hand when needed.

## Setting up

You need stable Rust (1.85 or later) and, for the desktop app, libmpv. The [README](README.md#build-from-source) has the steps for each system. Then:

```bash
cargo run -p rustream-app
```

### Use a test profile

Don't test with your everyday data. Point the app to a separate folder:

```bash
RUSTREAM_DATA_DIR=/tmp/rustream-test RUSTREAM_NO_UPDATES=1 cargo run -p rustream-app
```

The README lists the other [development variables](README.md#development-variables): open a page or a title directly, install an addon, play a URL, log the core's requests, and so on.

### Test content

Use only free content in tests, screenshots and issues:

- *Night of the Living Dead* (1968), `movie/tt0063350`, with the "Public Domain Movies" addon. It has subtitles on OpenSubtitles.
- The Sintel torrent: info hash `08ada5a7a6183aae1e09d831df6748d566095a10`, file index 5. On desktop: `RUSTREAM_PAGE=2 RUSTREAM_VIDEO={server}/08ada5a7a6183aae1e09d831df6748d566095a10/5`.

## Code notes

- **The core is driven by actions and answers with new state.** UI code sends actions (see `model::actions` in `rustream-env`) and redraws from the model when the core emits a new state. On desktop this happens in `crates/rustream-app/src/bridge.rs`.
- **Playback progress goes through the core's `Player` model** (`crates/rustream-app/src/playback.rs`), which is what keeps Continue watching, resume and next episode working.
- **Addon texts** come from many sources and may contain emoji or unusual formatting; `streams.rs` parses stream descriptions and has unit tests for it. Add a test when you add a new case.
- **Torrent server:** each open read keeps a disk permit in librqbit, so the server closes old connections to the same file. Keep that in mind when changing how streams are read.
- **No telemetry and no account:** don't add analytics, crash reporters that send data, or calls to Stremio's servers.
- **Branding:** don't use Stremio's name or logo. Rustream is not affiliated with Stremio.

## Translations

The interface is in English and Spanish.

- Desktop: `@tr("…")` in Slint and `tr("…")` / `trf("…", &[…])` in Rust. The Spanish texts are in [`crates/rustream-app/lang/es/LC_MESSAGES/rustream-app.po`](crates/rustream-app/lang/es/LC_MESSAGES/rustream-app.po). The test `every_text_is_translated` fails if a text has no translation.
- Android (RustreamTV): `res/values/strings.xml` (English) and `res/values-es/strings.xml` (Spanish). You can reuse the Spanish wording from the `.po` file to keep both apps consistent.

## Licenses

The project is MIT. Only add dependencies with compatible licenses (MIT, Apache-2.0, BSD, ISC, zlib, MPL-2.0 for libraries used as is). Don't copy code from GPL projects or from projects without a license (for example `stremio-web` or `stremio-shell-ng`). When a new component is shipped in a package, add it to [`packaging/THIRD-PARTY-NOTICES.md`](packaging/THIRD-PARTY-NOTICES.md).

## Commit messages

Short summary line in English, in the imperative ("Add the TV banner", "Fix subtitle delay on resume"), with more detail in the body if needed.
