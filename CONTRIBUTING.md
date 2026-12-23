# Contributing to Rustream

Thanks for helping. This guide explains how the project is organized and how changes get in.

If you are working on the Android TV / Google TV version, read [`docs/rustreamtv/PLAN.md`](docs/rustreamtv/PLAN.md) next.

## How we work

Both apps live on `main` and share the core and the torrent server:

| App | Its own code |
|---|---|
| Rustream Player, the desktop app (macOS, Windows, Linux) | `crates/rustream-app`, `crates/rustream-player`, `packaging/` |
| RustreamTV, the Android TV / Google TV app ([plan](docs/rustreamtv/PLAN.md)) | `android/`, `crates/rustream-ffi` |
| Shared | `crates/rustream-env`, `crates/rustream-server`, `vendor/` |

- **One short branch per change**, taken from an up-to-date `main` and named after the app: `desktop/…` or `tv-…` (not `tv/…`: git doesn't allow it while the old `tv` branch exists, and it's kept as history). Open a pull request and merge it when CI is green, then delete the branch. Small changes, merged often, are what keeps the two apps from drifting apart.
- **Never rewrite `main`'s history** (no `git push --force`).
- **Shared crates** must keep both apps building and working. Say in the pull request what changes for the other app, and don't change the same shared crate from two branches at once.
- **Keep CI green.** [`ci.yml`](.github/workflows/ci.yml) runs formatting, clippy with warnings as errors, tests and a release build on Windows and Linux; [`android.yml`](.github/workflows/android.yml) builds the TV app when `android/` or the crates change. CI doesn't cover macOS, because GitHub's macOS runners can take hours to become available: the maintainer runs these checks on a Mac before each release. Run the same checks locally before pushing:

  ```bash
  cargo fmt --all
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  ```

- **Test in the real app** (desktop, emulator or device), not only with unit tests, and write in the commit message or in the plan what you tested when it matters.

## Releases

Both apps have the same version, `version` in the root `Cargo.toml`, and go in the same release. Only the maintainer makes them:

1. Run the checks above on a Mac, then change the version on `main`, with the commit `Version X.Y.Z`.
2. Push the tag `vX.Y.Z`. [`release.yml`](.github/workflows/release.yml) builds the Windows and Linux packages and `RustreamTV-X.Y.Z.apk`, and creates a draft release with all of them.
3. On a Mac with Apple Silicon, at the same commit as the tag, run `python3 packaging/macos/release.py --upload`. It builds the `.dmg` and adds it to the draft.
4. Check that the draft has the 6 files and publish it. The desktop app looks for updates in the latest release, so don't publish a release with only the TV app.

The APK is signed with a key kept in the repository secrets `RUSTREAMTV_KEYSTORE_BASE64` and `RUSTREAMTV_KEYSTORE_PASSWORD` (alias `rustreamtv`). Android only updates an app signed with the same key, so it must never be lost or changed. Without the secrets, the APK is built but not published.

## Language conventions

- Everything public is in **English**: README, docs, commit messages, issues, release notes and workflow step names.
- Code comments in the existing Rust crates are in **Spanish**. Keep that style when you edit those files. New Kotlin code can use English or Spanish comments, but be consistent within a file.
- Texts shown to users are written in English in the code and translated (see [Translations](#translations)).

## Repository layout

| Path | What it is |
|---|---|
| [`crates/rustream-app`](crates/rustream-app) | Desktop app: window, Slint UI (`ui/`), player, bridge to the core |
| [`crates/rustream-env`](crates/rustream-env) | stremio-core running with our environment: networking, storage, tasks, the app model and its actions |
| [`crates/rustream-player`](crates/rustream-player) | libmpv integration that draws the video in the window (desktop only) |
| [`crates/rustream-server`](crates/rustream-server) | Local torrent streaming server (librqbit) on `127.0.0.1:11570` |
| [`crates/rustream-ffi`](crates/rustream-ffi) | The core and the torrent server for Kotlin (UniFFI), used by RustreamTV |
| [`android`](android) | RustreamTV: the Android TV app (Kotlin, Compose for TV, Media3) |
| [`vendor`](vendor) | Patched dependencies (see [`vendor/README.md`](vendor/README.md)) |
| [`packaging`](packaging) | Icons, macOS bundle script, Windows installer, release notes, third-party notices |
| [`docs`](docs) | Screenshots and plans |

[`stremio-core`](https://github.com/Stremio/stremio-core) is a git dependency pinned to a commit in the root `Cargo.toml` (no fork). It is updated by hand when needed.

## Setting up

You need stable Rust (1.87 or later) and, for the desktop app, libmpv. The [README](README.md#build-from-source) has the steps for each system. Then:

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
