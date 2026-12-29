#!/usr/bin/env python3
"""
DraftShow Desktop Launcher & Read-Only LCU Live Lobby Bridge

Features:
- Opens DraftShow in a true native standalone window via pywebview (Edge WebView2
  on Windows 11) so it pins & groups cleanly on the taskbar and exits cleanly when
  closed. Automatically falls back to Edge/Chrome App Mode or the default browser
  if pywebview is not installed.
- Serves the bundled `draftshow_public.html` UI on 127.0.0.1 (works both from source
  and when packaged with PyInstaller --onefile).
- Strictly READ-ONLY League Client (LCU) reader (Vanguard-safe):
    * GET /lol-game-data/assets/v1/champion-summary.json
    * GET /lol-champ-select/v1/session
  Never sends POST/PUT/PATCH/DELETE to the client, never injects, never reads memory.
- Local disk persistence via GET /api/data and POST /api/data:
    * Windows: %APPDATA%\\DraftShow\\draftshow_data.json
    * macOS/Linux: ~/.draftshow/draftshow_data.json
  Writes atomically (temp file + os.replace) so settings/pools/matchups cannot corrupt.
- Version info & MANUAL-only update check against GitHub Releases:
    * GET /api/version       -> current APP_VERSION & configured repo
    * GET /api/check-update  -> checks latest GitHub Release only when user clicks
"""

import base64
import json
import os
import re
import shutil
import socket
import ssl
import subprocess
import sys
import threading
import urllib.error
import urllib.request
import webbrowser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

# ---------------------------------------------------------------------------
# Release Configuration (update these before building each public release)
# ---------------------------------------------------------------------------
APP_VERSION = "1.0.0"
# Set to "your-github-username/draftshow" once your public repo is created.
GITHUB_REPO = "TheDraftShow/draftshow"

HOST = "127.0.0.1"
DEFAULT_PORT = 8765
MAX_DATA_BYTES = 25 * 1024 * 1024  # 25 MB safety cap for profile JSON

if getattr(sys, "frozen", False) and hasattr(sys, "_MEIPASS"):
    BUNDLE_DIR = Path(sys._MEIPASS)
else:
    BUNDLE_DIR = Path(__file__).resolve().parent

HTML_FILE = BUNDLE_DIR / "draftshow_public.html"
ICON_FILE = BUNDLE_DIR / "draftshow.ico"


def get_data_file():
    if os.name == "nt":
        base = Path(os.environ.get("APPDATA") or (Path.home() / "AppData" / "Roaming"))
        return base / "DraftShow" / "draftshow_data.json"
    return Path.home() / ".draftshow" / "draftshow_data.json"


DATA_FILE = get_data_file()
_DATA_LOCK = threading.Lock()
_RUNTIME_MODE = "browser"

# Standard League Client lockfile paths on Windows / macOS
LOCKFILE_CANDIDATES = [
    Path(r"C:\Riot Games\League of Legends\lockfile"),
    Path(r"D:\Riot Games\League of Legends\lockfile"),
    Path(r"E:\Riot Games\League of Legends\lockfile"),
    Path("/Applications/League of Legends.app/Contents/LoL/lockfile"),
]

# Unverified SSL context ONLY for localhost League Client self-signed cert
_LOCAL_SSL_CTX = ssl._create_unverified_context()
_CHAMP_MAP_CACHE = {}


def _safe_print(msg):
    if sys.stdout is not None:
        try:
            print(msg, flush=True)
        except Exception:
            pass


def parse_semver(tag):
    """Parse 'v1.2.3' or '1.2.3' into a comparable integer tuple (1, 2, 3)."""
    if not tag:
        return (0, 0, 0)
    nums = re.findall(r"\d+", str(tag))
    if not nums:
        return (0, 0, 0)
    parts = [int(n) for n in nums[:3]]
    while len(parts) < 3:
        parts.append(0)
    return tuple(parts)


def check_github_update():
    """Manually check GitHub Releases for a newer version. Never runs automatically."""
    repo = (GITHUB_REPO or "").strip().strip("/")
    if not repo or "/" not in repo:
        return {
            "ok": False,
            "configured": False,
            "current": APP_VERSION,
            "message": "Update check isn't linked to a GitHub repo yet (set GITHUB_REPO in draftshow_app.py).",
        }

    api_url = f"https://api.github.com/repos/{repo}/releases/latest"
    req = urllib.request.Request(
        api_url,
        method="GET",
        headers={
            "Accept": "application/vnd.github+json",
            "User-Agent": f"DraftShow/{APP_VERSION}",
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            data = json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return {
                "ok": False,
                "configured": True,
                "current": APP_VERSION,
                "message": "No published GitHub releases found yet.",
            }
        return {
            "ok": False,
            "configured": True,
            "current": APP_VERSION,
            "message": f"GitHub returned HTTP {e.code}. Try again later.",
        }
    except Exception:
        return {
            "ok": False,
            "configured": True,
            "current": APP_VERSION,
            "message": "Couldn't reach GitHub. Check your internet connection.",
        }

    latest_tag = str(data.get("tag_name") or "").strip()
    html_url = str(data.get("html_url") or f"https://github.com/{repo}/releases").strip()
    release_name = str(data.get("name") or latest_tag).strip()
    update_available = parse_semver(latest_tag) > parse_semver(APP_VERSION)

    return {
        "ok": True,
        "configured": True,
        "current": APP_VERSION,
        "latest": latest_tag.lstrip("vV") or latest_tag,
        "latestTag": latest_tag,
        "releaseName": release_name,
        "updateAvailable": update_available,
        "url": html_url,
        "message": (
            f"Update available: {latest_tag} (you have v{APP_VERSION})."
            if update_available
            else f"You're up to date (v{APP_VERSION})."
        ),
    }


def find_lockfile():
    """Find the League Client lockfile without modifying any system files."""
    env_path = os.environ.get("LCU_LOCKFILE")
    if env_path:
        p = Path(env_path)
        if p.exists():
            return p
    for p in LOCKFILE_CANDIDATES:
        if p.exists():
            return p
    return None


def read_lcu_credentials():
    """Parse port and auth token from the local League Client lockfile."""
    lf = find_lockfile()
    if not lf:
        return None
    try:
        raw = lf.read_text(encoding="utf-8").strip()
        parts = raw.split(":")
        if len(parts) < 5:
            return None
        port, password, protocol = parts[2], parts[3], parts[4]
        token = base64.b64encode(f"riot:{password}".encode("ascii")).decode("ascii")
        return {"port": port, "protocol": protocol, "auth": f"Basic {token}"}
    except OSError:
        return None


def lcu_get(creds, endpoint):
    """Strictly read-only GET request to the local League Client API."""
    url = f"{creds['protocol']}://127.0.0.1:{creds['port']}{endpoint}"
    req = urllib.request.Request(
        url,
        method="GET",
        headers={"Authorization": creds["auth"], "Accept": "application/json"},
    )
    with urllib.request.urlopen(req, context=_LOCAL_SSL_CTX, timeout=1.5) as resp:
        return json.loads(resp.read().decode("utf-8"))


def get_champion_map(creds):
    """Fetch numeric champion ID -> champion display name map from the local client."""
    global _CHAMP_MAP_CACHE
    if _CHAMP_MAP_CACHE:
        return _CHAMP_MAP_CACHE
    try:
        data = lcu_get(creds, "/lol-game-data/assets/v1/champion-summary.json")
        cmap = {}
        for item in data:
            cid = item.get("id")
            name = item.get("name")
            if isinstance(cid, int) and cid > 0 and name:
                cmap[cid] = name
        if cmap:
            _CHAMP_MAP_CACHE = cmap
    except Exception:
        pass
    return _CHAMP_MAP_CACHE


def fetch_lobby_state():
    """Return normalized champ-select bans/picks/side for DraftShow."""
    creds = read_lcu_credentials()
    if not creds:
        return {
            "connected": False,
            "inChampSelect": False,
            "reason": "League Client not detected (open League first).",
        }

    try:
        session = lcu_get(creds, "/lol-champ-select/v1/session")
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return {"connected": True, "inChampSelect": False, "reason": "Waiting for Champ Select..."}
        return {"connected": False, "inChampSelect": False, "reason": f"LCU HTTP {e.code}"}
    except Exception:
        return {"connected": False, "inChampSelect": False, "reason": "Waiting for League Client..."}

    cmap = get_champion_map(creds)
    name_of = lambda cid: cmap.get(cid) if isinstance(cid, int) and cid > 0 else None

    local_cell = session.get("localPlayerCellId")
    my_team = session.get("myTeam") or []
    their_team = session.get("theirTeam") or []

    my_cells = {p.get("cellId") for p in my_team if "cellId" in p}
    their_cells = {p.get("cellId") for p in their_team if "cellId" in p}
    actions = session.get("actions") or []

    # Reliably determine side (LCU uses team=1/2 in some queues, 100/200 in others,
    # and Blue side ALWAYS has the first pick action in standard/tournament draft).
    our_side = None

    # 1. Check myTeam's team field (supports both 1/2 and 100/200 conventions)
    for p in my_team:
        if p.get("cellId") == local_cell or p.get("team") in (1, 2, 100, 200):
            tval = p.get("team")
            if tval in (2, 200):
                our_side = "red"
                break
            elif tval in (1, 100):
                our_side = "blue"
                break

    # 2. Cross-check with the first pick action (Blue always picks first = B1)
    first_pick = None
    for group in actions:
        for act in group:
            if act.get("type") == "pick":
                first_pick = act
                break
        if first_pick is not None:
            break
    if first_pick is not None:
        fp_cell = first_pick.get("actorCellId")
        if fp_cell in my_cells or first_pick.get("isAllyAction") is True:
            our_side = "blue"
        elif fp_cell in their_cells or first_pick.get("isAllyAction") is False:
            our_side = "red"

    # 3. Final fallback: cellId 0-4 is Blue, 5-9 is Red in 5v5 draft
    if our_side is None:
        our_side = "red" if isinstance(local_cell, int) and local_cell >= 5 else "blue"

    enemy_side = "blue" if our_side == "red" else "red"

    # Extract locked/completed bans & picks from actions in chronological order
    bans = {"blue": [], "red": []}
    picks = {"blue": [], "red": []}

    for group in actions:
        for act in group:
            if not act.get("completed"):
                continue
            atype = act.get("type")
            champ_name = name_of(act.get("championId"))
            if not champ_name:
                continue
            cell = act.get("actorCellId")
            if cell in my_cells:
                side = our_side
            elif cell in their_cells:
                side = enemy_side
            else:
                side = (
                    "blue" if act.get("isAllyAction") and our_side == "blue"
                    else ("red" if act.get("isAllyAction") and our_side == "red" else enemy_side)
                )
            if atype == "ban":
                if len(bans[side]) < 5:
                    bans[side].append(champ_name)
            elif atype == "pick":
                if len(picks[side]) < 5:
                    picks[side].append(champ_name)

    # Also catch team-level bans if any action slots weren't marked
    raw_bans = session.get("bans") or {}
    if not bans["blue"] and raw_bans.get("myTeamBans"):
        target = bans[our_side]
        for cid in raw_bans.get("myTeamBans", []):
            nm = name_of(cid)
            if nm and nm not in target and len(target) < 5:
                target.append(nm)
    if not bans["red"] and raw_bans.get("theirTeamBans"):
        target = bans[enemy_side]
        for cid in raw_bans.get("theirTeamBans", []):
            nm = name_of(cid)
            if nm and nm not in target and len(target) < 5:
                target.append(nm)

    for s in ("blue", "red"):
        bans[s] = (bans[s] + [None] * 5)[:5]
        picks[s] = (picks[s] + [None] * 5)[:5]

    return {
        "connected": True,
        "inChampSelect": True,
        "ourSide": our_side,
        "bans": bans,
        "picks": picks,
    }


def load_saved_data():
    with _DATA_LOCK:
        if not DATA_FILE.exists():
            return {}
        try:
            raw = DATA_FILE.read_text(encoding="utf-8")
            parsed = json.loads(raw)
            return parsed if isinstance(parsed, dict) else {}
        except Exception:
            return {}


def save_data_atomic(parsed_dict):
    with _DATA_LOCK:
        DATA_FILE.parent.mkdir(parents=True, exist_ok=True)
        tmp_path = DATA_FILE.with_suffix(".json.tmp")
        serialized = json.dumps(parsed_dict, ensure_ascii=False, indent=2)
        with open(tmp_path, "w", encoding="utf-8") as f:
            f.write(serialized)
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp_path, DATA_FILE)


class DraftShowAppHandler(BaseHTTPRequestHandler):
    def log_message(self, format, *args):
        return

    def _send_json(self, code, obj):
        body = json.dumps(obj, ensure_ascii=False).encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        route = self.path.split("?", 1)[0]
        if route == "/api/lobby":
            self._send_json(200, fetch_lobby_state())
            return

        if route == "/api/version":
            self._send_json(200, {
                "ok": True,
                "version": APP_VERSION,
                "repo": GITHUB_REPO,
                "runtime": _RUNTIME_MODE,
            })
            return

        if route == "/api/check-update":
            self._send_json(200, check_github_update())
            return

        if route == "/api/data":
            self._send_json(200, {
                "ok": True,
                "path": str(DATA_FILE),
                "data": load_saved_data(),
            })
            return

        if route in ("/", "/index.html", "/draftshow_public.html"):
            if not HTML_FILE.exists():
                self.send_response(404)
                self.end_headers()
                self.wfile.write(b"draftshow_public.html not found in bundle.")
                return
            body = HTML_FILE.read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)
            return

        self.send_response(404)
        self.end_headers()

    def do_POST(self):
        route = self.path.split("?", 1)[0]
        if route != "/api/data":
            self.send_response(404)
            self.end_headers()
            return

        try:
            length = int(self.headers.get("Content-Length", "0"))
        except ValueError:
            self._send_json(400, {"ok": False, "error": "Invalid Content-Length"})
            return

        if length <= 0 or length > MAX_DATA_BYTES:
            self._send_json(413, {"ok": False, "error": "Payload size out of bounds"})
            return

        raw = self.rfile.read(length)
        try:
            parsed = json.loads(raw.decode("utf-8"))
            if not isinstance(parsed, dict):
                raise ValueError("Root JSON must be an object")
        except Exception as e:
            self._send_json(400, {"ok": False, "error": f"Invalid JSON: {e}"})
            return

        try:
            save_data_atomic(parsed)
        except OSError as e:
            self._send_json(500, {"ok": False, "error": f"Write failed: {e}"})
            return

        self._send_json(200, {"ok": True, "path": str(DATA_FILE)})


def pick_port(preferred=DEFAULT_PORT):
    for port in range(preferred, preferred + 10):
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
            try:
                s.bind((HOST, port))
                return port
            except OSError:
                continue
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind((HOST, 0))
        return s.getsockname()[1]


def find_app_mode_browser():
    """Return path to Edge or Chrome executable if installed, else None."""
    candidates = []
    if os.name == "nt":
        for env_var in ("PROGRAMFILES(X86)", "PROGRAMFILES", "LOCALAPPDATA"):
            root = os.environ.get(env_var)
            if not root:
                continue
            candidates.append(Path(root) / "Microsoft" / "Edge" / "Application" / "msedge.exe")
            candidates.append(Path(root) / "Google" / "Chrome" / "Application" / "chrome.exe")
    elif sys.platform == "darwin":
        candidates.extend([
            Path("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
            Path("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"),
        ])
    else:
        for cmd in ("google-chrome", "chromium", "chromium-browser", "microsoft-edge"):
            found = shutil.which(cmd)
            if found:
                return found

    for p in candidates:
        if p.exists():
            return str(p)
    return None


def launch_browser_fallback(url):
    browser_exe = find_app_mode_browser()
    if browser_exe:
        try:
            subprocess.Popen(
                [browser_exe, f"--app={url}"],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            return
        except Exception:
            pass
    try:
        webbrowser.open(url)
    except Exception:
        pass


def main():
    global _RUNTIME_MODE
    port = pick_port(DEFAULT_PORT)
    url = f"http://{HOST}:{port}/"
    server = ThreadingHTTPServer((HOST, port), DraftShowAppHandler)

    # Prefer native standalone window via pywebview (clean taskbar pinning + auto-exit on close)
    webview = None
    try:
        import webview as _webview
        webview = _webview
    except Exception:
        webview = None

    if webview is not None:
        _RUNTIME_MODE = "pywebview"
        srv_thread = threading.Thread(target=server.serve_forever, daemon=True)
        srv_thread.start()
        _safe_print(f"DraftShow v{APP_VERSION} running in native window at {url}")
        _safe_print(f"Local data file: {DATA_FILE}")
        try:
            webview.create_window(
                title=f"DraftShow v{APP_VERSION}",
                url=url,
                width=1440,
                height=900,
                min_size=(1024, 680),
                background_color="#171519",
                text_select=True,
            )
            kwargs = {}
            if ICON_FILE.exists():
                kwargs["icon"] = str(ICON_FILE)
            try:
                webview.start(**kwargs)
            except TypeError:
                webview.start()
        except Exception as e:
            _safe_print(f"Native window failed ({e}); falling back to browser mode.")
            _RUNTIME_MODE = "browser"
            launch_browser_fallback(url)
            try:
                srv_thread.join()
            except KeyboardInterrupt:
                pass
        finally:
            server.shutdown()
            server.server_close()
        return 0

    # Fallback: Edge/Chrome App Mode or default browser
    _RUNTIME_MODE = "browser"
    _safe_print(f"DraftShow v{APP_VERSION} running at {url}")
    _safe_print(f"Local data file: {DATA_FILE}")
    _safe_print("Read-only LCU mode active (GET requests only).")
    threading.Timer(0.25, launch_browser_fallback, args=(url,)).start()
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
