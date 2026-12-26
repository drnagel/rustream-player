# Third-party notices

Rustream Player is distributed under the MIT License (see `LICENSE`). It includes or uses these components, each under its own license:

- **stremio-core** (https://github.com/Stremio/stremio-core): MIT License. Copyright (c) Smart Code OOD.
- **Slint** (https://slint.dev): Slint Royalty-free License. Made with Slint.
- **librqbit** (https://github.com/ikatson/rqbit): Apache-2.0 License. Rustream includes a modified copy of `librqbit-dht` (see `vendor/README.md` in the repository). License text: https://www.apache.org/licenses/LICENSE-2.0
- **qrcodegen** (https://www.nayuki.io/page/qr-code-generator-library): MIT License, Copyright © Project Nayuki. License text: https://opensource.org/license/mit
- **mpv / libmpv** (https://mpv.io) and its dependencies (FFmpeg, libass, libplacebo and others): GPL-2.0-or-later or LGPL-2.1-or-later, depending on how they were built. The Linux and macOS builds use libmpv from the distribution or Homebrew (GPL); the Windows build uses the LGPL build from https://github.com/zhongfly/mpv-winbuild. The mpv source code is at https://github.com/mpv-player/mpv and Rustream's at https://github.com/drnagel/rustream-player.
- **Vulkan Loader** (https://github.com/KhronosGroup/Vulkan-Loader): Apache-2.0 License. The Windows build includes `vulkan-1.dll`, built from the official source. License text: https://www.apache.org/licenses/LICENSE-2.0
- **mdns-sd** (https://github.com/keepsimple1/mdns-sd): MIT or Apache-2.0 License. Finds Chromecast devices on the local network.
- **rustls** (https://github.com/rustls/rustls): MIT, Apache-2.0 or ISC License. TLS connection to Chromecast devices.
- **rfd** (https://github.com/PolyMeilex/rfd): MIT License. Native folder and save dialogs.
- **arboard** (https://github.com/1Password/arboard): MIT or Apache-2.0 License. Copies stream links to the clipboard.
- **Plus Jakarta Sans** (https://github.com/tokotype/PlusJakartaSans): SIL Open Font License 1.1. Copyright 2020 The Plus Jakarta Sans Project Authors. The interface font, embedded in the app; license text in `crates/rustream-app/ui/fonts/OFL.txt` and at https://openfontlicense.org
- **RustreamTV (Android TV app)** also uses:
  - **UniFFI** (https://github.com/mozilla/uniffi-rs): Mozilla Public License 2.0, unmodified. Generates the Rust↔Kotlin bridge. License text: https://www.mozilla.org/MPL/2.0/
  - **JNA** (https://github.com/java-native-access/jna): used under the Apache-2.0 License (JNA is dual-licensed Apache-2.0 / LGPL-2.1). Loads the Rust library from Kotlin. License text: https://www.apache.org/licenses/LICENSE-2.0
  - **AndroidX** (Jetpack Compose, Compose for TV, Media3 / ExoPlayer and other AndroidX libraries, https://developer.android.com/jetpack/androidx): Apache-2.0 License.
  - **Coil** (https://github.com/coil-kt/coil): Apache-2.0 License. Loads posters and backgrounds.
  - **Kotlin** standard library and **kotlinx.coroutines** (https://kotlinlang.org): Apache-2.0 License.
- The other Rust libraries Rustream uses are under MIT, Apache-2.0 or similar licenses; the full list is in the repository's `Cargo.lock`.

Rustream is not affiliated with or endorsed by Stremio. "Stremio" is a trademark of its respective owners. Rustream does not host or provide any content.
