## How to install

| System | File |
|---|---|
| macOS with Apple Silicon (M1 or newer) | `Rustream-Player-{{VERSION}}-macos-arm64.dmg` |
| macOS with Intel | `Rustream-Player-{{VERSION}}-macos-x86_64.dmg` |
| Windows 10/11 (installer) | `Rustream-Player-{{VERSION}}-windows-x64-setup.exe` |
| Windows (portable, no install) | `Rustream-Player-{{VERSION}}-windows-x64-portable.zip` |
| Linux x86_64 | `Rustream-Player-{{VERSION}}-linux-x86_64.AppImage` |

### macOS (macOS 15 Sequoia or later)

1. Open the `.dmg` and drag **Rustream Player** to **Applications**.
2. The app is not signed by an Apple developer, so **the first time** macOS won't open it with a double-click:
   - **right-click (or Control-click) the app > Open** and confirm with **Open**; or
   - if macOS says it "can't be opened", go to **System Settings > Privacy & Security**, scroll down to the Rustream Player notice and click **Open Anyway**.
3. From then on it opens normally.

### Windows

- **Installer:** run the `-setup.exe`. If Windows SmartScreen shows "Windows protected your PC", click **More info > Run anyway**. It doesn't need administrator rights.
- **Portable:** unzip the `.zip` into a folder and open `rustream-player.exe`.
- [Code signing policy](https://github.com/drnagel/rustream-player#code-signing-policy): free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

### Linux

```bash
chmod +x Rustream-Player-{{VERSION}}-linux-x86_64.AppImage
./Rustream-Player-{{VERSION}}-linux-x86_64.AppImage
```

If it doesn't start, FUSE 2 may be missing (on Ubuntu: `sudo apt install libfuse2t64`).

---

