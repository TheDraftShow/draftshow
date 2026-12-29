----------------------------------------------------------------
### DRAFTSHOW - A LoL Scrim & Tournament Drafting Companion
----------------------------------------------------------------

DraftShow is a desktop drafting companion for League of Legends
featuring Fearless Draft tracking, custom team champion pools,
matchup/synergy/blind ratings, comp-style scouting, replay (.rofl)
stat parsing, and optional read-only live Champ Select syncing.

----------------------------------------------------------------
QUICK START (Windows)
----------------------------------------------------------------
1. Double-click DraftShow.exe.
   - If Windows SmartScreen appears ("Windows protected your PC"):
     Click "More info" -> "Run anyway".
     (This happens on unsigned open/indie Windows apps.)
2. DraftShow opens automatically in its own Edge/Chrome app window
   (or your default browser if neither is installed).
3. Click "Live" in the top bar once League of Legends is open to
   sync bans, picks, and side automatically during Champ Select.

Note: Keep DraftShow running in the background while drafting.
Close the DraftShow window (or end DraftShow.exe in Task Manager)
when you are finished.

----------------------------------------------------------------
BUILDING FROM SOURCE (Optional)
----------------------------------------------------------------
Put these files in the same folder on Windows:
  - draftshow_public.html
  - draftshow_app.py
  - draftshow.ico (optional custom icon)
  - build_exe.bat (rename from build_exe_bat.txt if needed)

Then double-click build_exe.bat.
It will install PyInstaller if missing and output:
  dist\DraftShow.exe

Requirements: Python 3 installed and added to PATH.

----------------------------------------------------------------
WHERE YOUR DATA IS SAVED
----------------------------------------------------------------
All changes (team pools, matchups, synergies, blind ratings,
champion notes, match history, scouting teams, and settings) are
auto-saved locally to disk:

  Windows:      %APPDATA%\DraftShow\draftshow_data.json
  macOS/Linux:  ~/.draftshow/draftshow_data.json

Your data survives app restarts, browser cache clears, and future
DraftShow.exe updates.

----------------------------------------------------------------
SHARING / SYNCING WITH TEAMMATES
----------------------------------------------------------------
Inside DraftShow, open the Sync / Settings modal:
  - Export Full Profile (.json)
    Saves your entire setup (pools, matchups, synergies, blind
    ratings, champ notes, match history, scouting teams, and
    preferences) to a single portable JSON file.
  - Import Full Profile (.json)
    Loads a teammate's exported JSON profile right into DraftShow.

Optional Google Sheets Cloud Sync:
  If your team wants live shared syncing across multiple PCs,
  open Sync / Settings and follow the built-in 4-step Apps Script
  setup guide to link your own Google Sheet.

----------------------------------------------------------------
RIOT VANGUARD & SAFETY
----------------------------------------------------------------
DraftShow is read-only:
  - Only reads the local League Client lockfile.
  - Sends strictly read-only HTTP GET requests to two official
    local LCU endpoints:
      GET /lol-game-data/assets/v1/champion-summary.json
      GET /lol-champ-select/v1/session
  - Never sends POST/PUT/PATCH/DELETE to the client.
  - Never injects into the game process or reads game memory.
  - Never automates picks, bans, or clicks.

----------------------------------------------------------------
TROUBLESHOOTING
----------------------------------------------------------------
* "League Client not detected"
  Make sure the League Client is open. If League is installed in a
  custom folder, set the LCU_LOCKFILE environment variable to the
  full path of your lockfile.

* App does not open automatically
  Open your browser manually and go to http://127.0.0.1:8765/
  (DraftShow automatically tries ports 8765-8774 if 8765 is busy.)

* SmartScreen / Antivirus warning
  Unsigned PyInstaller executables occasionally trigger heuristic
  warnings on Windows. If you prefer, you can inspect and run
  draftshow_app.py directly with Python 3 instead of the .exe.

----------------------------------------------------------------
DISCLAIMER
----------------------------------------------------------------
DraftShow is not endorsed by Riot Games and does not reflect the
views or opinions of Riot Games or anyone officially involved in
producing or managing League of Legends. League of Legends and
Riot Games are trademarks or registered trademarks of Riot Games,
Inc.
