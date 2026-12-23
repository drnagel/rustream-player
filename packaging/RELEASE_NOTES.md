## How to install

| System | File |
|---|---|
| macOS with Apple Silicon (M1 or newer) | `Rustream-Player-{{VERSION}}-macos-arm64.dmg` |
| Windows 10/11 (installer) | `Rustream-Player-{{VERSION}}-windows-x64-setup.exe` |
| Windows (portable, no install) | `Rustream-Player-{{VERSION}}-windows-x64-portable.zip` |
| Linux x86_64 | `Rustream-Player-{{VERSION}}-linux-x86_64.AppImage` |
| Linux ARM64 (aarch64) | `Rustream-Player-{{VERSION}}-linux-aarch64.AppImage` |
| Android TV / Google TV (**RustreamTV**) | `RustreamTV-{{VERSION}}.apk` |

### macOS (macOS 15 Sequoia or later)

1. Open the `.dmg` and drag **Rustream Player** to **Applications**.
2. The app is not signed by an Apple developer, so **the first time** macOS won't open it with a double-click:
   - **right-click (or Control-click) the app > Open** and confirm with **Open**; or
   - if macOS says it "can't be opened", go to **System Settings > Privacy & Security**, scroll down to the Rustream Player notice and click **Open Anyway**.
3. From then on it opens normally.

### Windows

- **Installer:** run the `-setup.exe`. If Windows SmartScreen shows "Windows protected your PC", click **More info > Run anyway**. It doesn't need administrator rights.
- **Portable:** unzip the `.zip` into a folder and open `rustream-player.exe`.

### Linux

```bash
chmod +x Rustream-Player-{{VERSION}}-linux-*.AppImage
./Rustream-Player-{{VERSION}}-linux-*.AppImage
```

If it doesn't start, FUSE 2 may be missing (on Ubuntu: `sudo apt install libfuse2t64`).

### Android TV / Google TV

**RustreamTV** is the version for the TV, controlled with the remote (Android 7 or later).

1. On the TV, allow installing apps from unknown sources for the app you'll use to open the file.
2. Open the `.apk` with a file manager or a downloader app, or install it from a computer with `adb install RustreamTV-{{VERSION}}.apk`.
3. After that, RustreamTV tells you when there's a new version and installs it from **Settings > Updates**. The first time, Android asks for permission to install apps from RustreamTV. Your addons and progress are kept.

---

