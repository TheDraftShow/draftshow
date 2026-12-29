# DraftShow (Rust / Tauri v2)

Lightweight League of Legends drafting companion featuring Fearless Draft tracking, custom team champion pools, matchup/synergy/blind ratings, comp-style scouting, replay (`.rofl`) stat parsing, and strictly read-only live Champ Select syncing.

Built with **Rust + Tauri v2** (WebView2) for a tiny binary, low RAM usage, native taskbar pinning, and clean Windows `.msi` / `.exe` installers.

## Features
- **Single-window native desktop app**: Clean taskbar pinning/grouping, custom DraftShow icon, and instant clean exit when closed.
- **Read-only live lobby sync (Vanguard-safe)**: Only reads the local League Client `lockfile` and sends strictly `GET` requests to `/lol-game-data/assets/v1/champion-summary.json` and `/lol-champ-select/v1/session`. Never writes, injects, or reads game memory.
- **Automatic local persistence**: All pools, matchups, synergies, blind ratings, champion notes, match history, and scouting teams auto-save atomically to:
  - Windows: `%APPDATA%\DraftShow\draftshow_data.json`
  - macOS/Linux: `~/.draftshow/draftshow_data.json`
- **Portable team sync**: Export/import full `.json` profiles inside **Settings, Backups & Cloud Sync**, or optionally link your own Google Sheet.
- **Manual update check**: Check `TheDraftShow/draftshow` GitHub Releases on demand from **Settings** (never auto-updates).

## Building locally on Windows
1. Install Rust from [rustup.rs](https://rustup.rs/).
2. Install Visual Studio C++ Build Tools (required by Rust on Windows) if not already installed.
3. Double-click `build_rust.bat`.

Outputs:
- `src-tauri\target\release\draftshow.exe` (standalone binary)
- `src-tauri\target\release\bundle\msi\DraftShow_1.0.0_x64_en-US.msi`
- `src-tauri\target\release\bundle\nsis\DraftShow_1.0.0_x64-setup.exe`

## Automated Releases (GitHub Actions)
Push this folder to `https://github.com/TheDraftShow/draftshow` and push a tag like `v1.0.0`.
`.github/workflows/build-windows.yml` will automatically compile the Windows `.exe`, `.msi`, and NSIS setup wizard and attach them to the GitHub Release.

> **Note on Windows Smart App Control / SmartScreen:**
> Moving to Rust/Tauri dramatically shrinks the binary and reduces antivirus false positives compared to PyInstaller, but unsigned executables can still trigger Smart App Control until code-signed. Because this repo uses public GitHub Actions builds, it is ready to apply for free open-source code signing through [SignPath Foundation](https://signpath.org/).

## Disclaimer
DraftShow is not endorsed by Riot Games and does not reflect the views or opinions of Riot Games or anyone officially involved in producing or managing League of Legends.
