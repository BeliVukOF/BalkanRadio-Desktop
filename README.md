# Balkan Radio for Windows

The desktop version of the [Balkan Radio](https://github.com/BeliVukOF/BalkanRadio) Android app, written in Rust. 72 stations from 8 regions, no ads, no accounts, no tracking.

- Favorites, search, regions and a sleep timer
- Song names on 42 stations, for the others the station does not publish them
- Four designs (Classic, Modern, Cyberpunk, Abstract), each light and dark
- The same 9 languages as the Android app
- Tells you about new versions and installs them when you say so
- Full keyboard control, including the media keys and the Windows media overlay

## Install

Download `BalkanRadio-Setup-<version>.exe` from the [latest release](https://github.com/BeliVukOF/BalkanRadio-Desktop/releases/latest) and run it. It installs to `C:\Program Files\Balkan Radio` (you can pick another folder), so Windows asks for administrator permission. It needs Windows 10 version 1809 or later (64-bit). Everything the app needs is in the installer or already part of Windows.

**"Windows protected your PC"**: the installer is not code-signed, so SmartScreen warns about it. Check that the SHA256 matches the one published with the download (`Get-FileHash <file>`), then choose **More info > Run anyway**.

**Windows N editions** ship without media components, so there is no sound until you add Microsoft's free Media Feature Pack: in Windows Settings search for **Optional features**, add **Media Feature Pack**, and restart. The installer tells you if this applies to your PC.

Favorites and settings are in `%APPDATA%\BalkanRadio`. The uninstaller asks before deleting them and keeps them by default.

## Stations

| Region | Stations |
|---|---|
| Albania | 4 |
| Bosnia | 4 |
| Bulgaria | 2 |
| Croatia | 10 |
| Greece | 16 |
| Macedonia | 11 |
| Montenegro | 6 |
| Serbia | 19 |
| **Total** | **72** |

The app reads its stations and the sources of the song names from the [Android project](https://github.com/BeliVukOF/BalkanRadio) each time it starts. A changed station or a wrong song name is fixed there, in `stations/` and `now_playing.json`, and reaches the app without a new version. Copies of both are built in, for a start without internet.

## Keyboard

| Key | Action |
|---|---|
| `Space` | Play / pause |
| `S` | Stop |
| `N` / `P`, `Ctrl+Right` / `Ctrl+Left` | Next / previous station |
| `+` / `-` | Volume, 1% at a time (hold to keep going); the mouse wheel over the slider does the same |
| `M` | Mute |
| Arrows, `Home`, `End` | Move in the list |
| `Enter` | Play the selected station |
| `F` | Add to or remove from favorites |
| `/` or `Ctrl+F` | Search |
| `Ctrl+1` / `Ctrl+2` / `Ctrl+3` / `Ctrl+,` | Stations / Regions / Favorites / Settings |
| `T` | Sleep timer |
| `D` / `Ctrl+D` | Next design / light or dark |
| `F11` | Full screen |
| `Esc` | Back |
| `F1` or `?` | Show the shortcuts |

## Build

You need a folder whose path has only English letters, and:

- [Rust](https://rustup.rs) with the `x86_64-pc-windows-gnu` toolchain
- GCC: `winget install BrechtSanders.WinLibs.POSIX.UCRT`
- [Inno Setup 6.6 or later](https://jrsoftware.org/isdl.php)

```
powershell -ExecutionPolicy Bypass -File build.ps1
```

This runs the tests, builds the app and writes the installer to `dist\`. The version number comes from `Cargo.toml`.

`stations/` and `now_playing.json` here are the built-in copies; keep them the same as in the Android project.

## License

[MIT](LICENSE)
