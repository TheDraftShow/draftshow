#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use tauri::window::Color;
use tauri::{WebviewUrl, WebviewWindowBuilder};
use tiny_http::{Header, Method, Response, Server};

const APP_VERSION: &str = "1.1.0";
const GITHUB_REPO: &str = "TheDraftShow/draftshow";
const HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8765;
const MAX_DATA_BYTES: usize = 25 * 1024 * 1024; // 25 MB safety cap

const HTML_CONTENT: &str = include_str!("../../ui/draftshow_public.html");

static DATA_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static CHAMP_MAP_CACHE: OnceLock<Mutex<HashMap<i64, String>>> = OnceLock::new();

fn data_lock() -> &'static Mutex<()> {
    DATA_LOCK.get_or_init(|| Mutex::new(()))
}

fn champ_cache() -> &'static Mutex<HashMap<i64, String>> {
    CHAMP_MAP_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn get_data_file() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = env::var("APPDATA") {
            return PathBuf::from(appdata).join("DraftShow").join("draftshow_data.json");
        }
        if let Ok(profile) = env::var("USERPROFILE") {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Roaming")
                .join("DraftShow")
                .join("draftshow_data.json");
        }
    }
    if let Ok(home) = env::var("HOME") {
        return PathBuf::from(home).join(".draftshow").join("draftshow_data.json");
    }
    PathBuf::from("draftshow_data.json")
}

fn load_saved_data(data_file: &Path) -> Value {
    let _guard = data_lock().lock().unwrap_or_else(|e| e.into_inner());
    if !data_file.exists() {
        return json!({});
    }
    match fs::read_to_string(data_file) {
        Ok(raw) => serde_json::from_str::<Value>(&raw)
            .ok()
            .filter(|v| v.is_object())
            .unwrap_or_else(|| json!({})),
        Err(_) => json!({}),
    }
}

fn save_data_atomic(data_file: &Path, value: &Value) -> Result<(), String> {
    let _guard = data_lock().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(parent) = data_file.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp_path = data_file.with_extension("json.tmp");
    let serialized = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    {
        let mut f = File::create(&tmp_path).map_err(|e| e.to_string())?;
        f.write_all(serialized.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp_path, data_file).map_err(|e| e.to_string())?;
    Ok(())
}

fn parse_semver(tag: &str) -> (u64, u64, u64) {
    let mut nums = Vec::new();
    let mut cur = String::new();
    for ch in tag.chars() {
        if ch.is_ascii_digit() {
            cur.push(ch);
        } else if !cur.is_empty() {
            if let Ok(n) = cur.parse::<u64>() {
                nums.push(n);
            }
            cur.clear();
            if nums.len() == 3 {
                break;
            }
        }
    }
    if !cur.is_empty() && nums.len() < 3 {
        if let Ok(n) = cur.parse::<u64>() {
            nums.push(n);
        }
    }
    (
        nums.first().copied().unwrap_or(0),
        nums.get(1).copied().unwrap_or(0),
        nums.get(2).copied().unwrap_or(0),
    )
}

fn check_github_update() -> Value {
    let repo = GITHUB_REPO.trim().trim_matches('/');
    if repo.is_empty() || !repo.contains('/') {
        return json!({
            "ok": false,
            "configured": false,
            "current": APP_VERSION,
            "message": "Update check isn't linked to a GitHub repo yet."
        });
    }

    let api_url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let client = match Client::builder().timeout(Duration::from_secs(5)).build() {
        Ok(c) => c,
        Err(_) => {
            return json!({
                "ok": false,
                "configured": true,
                "current": APP_VERSION,
                "message": "Could not initialize HTTP client."
            });
        }
    };

    let resp = match client
        .get(&api_url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", format!("DraftShow/{APP_VERSION}"))
        .send()
    {
        Ok(r) => r,
        Err(_) => {
            return json!({
                "ok": false,
                "configured": true,
                "current": APP_VERSION,
                "message": "Couldn't reach GitHub. Check your internet connection."
            });
        }
    };

    if resp.status().as_u16() == 404 {
        return json!({
            "ok": false,
            "configured": true,
            "current": APP_VERSION,
            "message": "No published GitHub releases found yet."
        });
    }
    if !resp.status().is_success() {
        return json!({
            "ok": false,
            "configured": true,
            "current": APP_VERSION,
            "message": format!("GitHub returned HTTP {}. Try again later.", resp.status().as_u16())
        });
    }

    let data: Value = match resp.json() {
        Ok(v) => v,
        Err(_) => {
            return json!({
                "ok": false,
                "configured": true,
                "current": APP_VERSION,
                "message": "Invalid response from GitHub."
            });
        }
    };

    let latest_tag = data
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let html_url = data
        .get("html_url")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://github.com/{repo}/releases"));
    let release_name = data
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(&latest_tag)
        .trim()
        .to_string();

    let update_available = parse_semver(&latest_tag) > parse_semver(APP_VERSION);
    let latest_clean = latest_tag.trim_start_matches(['v', 'V']);
    let message = if update_available {
        format!("Update available: {latest_tag} (you have v{APP_VERSION}).")
    } else {
        format!("You're up to date (v{APP_VERSION}).")
    };

    json!({
        "ok": true,
        "configured": true,
        "current": APP_VERSION,
        "latest": if latest_clean.is_empty() { latest_tag.clone() } else { latest_clean.to_string() },
        "latestTag": latest_tag,
        "releaseName": release_name,
        "updateAvailable": update_available,
        "url": html_url,
        "message": message
    })
}


fn open_external_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("Only http/https URLs are allowed".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .spawn()
            .map_err(|e| format!("Failed to open browser: {e}"))?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {e}"))?;
        return Ok(());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| format!("Failed to open browser: {e}"))?;
        return Ok(());
    }
}

struct LcuCreds {
    port: String,
    protocol: String,
    auth: String,
}

fn find_lockfile() -> Option<PathBuf> {
    if let Ok(env_path) = env::var("LCU_LOCKFILE") {
        let p = PathBuf::from(env_path);
        if p.exists() {
            return Some(p);
        }
    }
    let candidates = [
        r"C:\Riot Games\League of Legends\lockfile",
        r"D:\Riot Games\League of Legends\lockfile",
        r"E:\Riot Games\League of Legends\lockfile",
        "/Applications/League of Legends.app/Contents/LoL/lockfile",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn read_lcu_credentials() -> Option<LcuCreds> {
    let lf = find_lockfile()?;
    let raw = fs::read_to_string(lf).ok()?;
    let parts: Vec<&str> = raw.trim().split(':').collect();
    if parts.len() < 5 {
        return None;
    }
    let port = parts[2].to_string();
    let password = parts[3];
    let protocol = parts[4].to_string();
    let token = BASE64.encode(format!("riot:{password}"));
    Some(LcuCreds {
        port,
        protocol,
        auth: format!("Basic {token}"),
    })
}

fn lcu_client() -> Option<Client> {
    // Strictly for localhost 127.0.0.1 League Client self-signed cert
    Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_millis(1500))
        .build()
        .ok()
}

fn lcu_get(client: &Client, creds: &LcuCreds, endpoint: &str) -> Result<Value, u16> {
    let url = format!("{}://127.0.0.1:{}{}", creds.protocol, creds.port, endpoint);
    let resp = client
        .get(&url)
        .header("Authorization", &creds.auth)
        .header("Accept", "application/json")
        .send()
        .map_err(|_| 0u16)?;
    let status = resp.status();
    if !status.is_success() {
        return Err(status.as_u16());
    }
    resp.json::<Value>().map_err(|_| 0u16)
}

fn ensure_champion_map(client: &Client, creds: &LcuCreds) -> HashMap<i64, String> {
    {
        let cache = champ_cache().lock().unwrap_or_else(|e| e.into_inner());
        if !cache.is_empty() {
            return cache.clone();
        }
    }
    if let Ok(Value::Array(items)) =
        lcu_get(client, creds, "/lol-game-data/assets/v1/champion-summary.json")
    {
        let mut map = HashMap::new();
        for item in items {
            if let (Some(cid), Some(name)) = (
                item.get("id").and_then(Value::as_i64),
                item.get("name").and_then(Value::as_str),
            ) {
                if cid > 0 && !name.is_empty() {
                    map.insert(cid, name.to_string());
                }
            }
        }
        if !map.is_empty() {
            let mut cache = champ_cache().lock().unwrap_or_else(|e| e.into_inner());
            *cache = map.clone();
            return map;
        }
    }
    HashMap::new()
}

fn pad5(mut list: Vec<Value>) -> Vec<Value> {
    list.truncate(5);
    while list.len() < 5 {
        list.push(Value::Null);
    }
    list
}

fn fetch_lobby_state() -> Value {
    let creds = match read_lcu_credentials() {
        Some(c) => c,
        None => {
            return json!({
                "connected": false,
                "inChampSelect": false,
                "reason": "League Client not detected (open League first)."
            });
        }
    };
    let client = match lcu_client() {
        Some(c) => c,
        None => {
            return json!({
                "connected": false,
                "inChampSelect": false,
                "reason": "Could not initialize LCU client."
            });
        }
    };

    let session = match lcu_get(&client, &creds, "/lol-champ-select/v1/session") {
        Ok(s) => s,
        Err(404) => {
            return json!({
                "connected": true,
                "inChampSelect": false,
                "reason": "Waiting for Champ Select..."
            });
        }
        Err(0) => {
            return json!({
                "connected": false,
                "inChampSelect": false,
                "reason": "Waiting for League Client..."
            });
        }
        Err(code) => {
            return json!({
                "connected": false,
                "inChampSelect": false,
                "reason": format!("LCU HTTP {code}")
            });
        }
    };

    let cmap = ensure_champion_map(&client, &creds);
    let name_of = |cid: Option<i64>| -> Option<String> {
        let id = cid?;
        if id > 0 {
            cmap.get(&id).cloned()
        } else {
            None
        }
    };

    let local_cell = session.get("localPlayerCellId").and_then(Value::as_i64);
    let my_team = session
        .get("myTeam")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let their_team = session
        .get("theirTeam")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let actions = session
        .get("actions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let my_cells: HashSet<i64> = my_team
        .iter()
        .filter_map(|p| p.get("cellId").and_then(Value::as_i64))
        .collect();
    let their_cells: HashSet<i64> = their_team
        .iter()
        .filter_map(|p| p.get("cellId").and_then(Value::as_i64))
        .collect();

    // 1. Check myTeam's team field (supports 1/2 and 100/200 conventions)
    let mut our_side: Option<&str> = None;
    for p in &my_team {
        let cid = p.get("cellId").and_then(Value::as_i64);
        let tval = p.get("team").and_then(Value::as_i64);
        if cid == local_cell || matches!(tval, Some(1 | 2 | 100 | 200)) {
            match tval {
                Some(2 | 200) => {
                    our_side = Some("red");
                    break;
                }
                Some(1 | 100) => {
                    our_side = Some("blue");
                    break;
                }
                _ => {}
            }
        }
    }

    // 2. Cross-check with first pick action (Blue always picks first = B1)
    let mut first_pick: Option<&Value> = None;
    'outer: for group in &actions {
        if let Some(arr) = group.as_array() {
            for act in arr {
                if act.get("type").and_then(Value::as_str) == Some("pick") {
                    first_pick = Some(act);
                    break 'outer;
                }
            }
        }
    }
    if let Some(fp) = first_pick {
        let fp_cell = fp.get("actorCellId").and_then(Value::as_i64);
        let is_ally = fp.get("isAllyAction").and_then(Value::as_bool);
        if fp_cell.is_some_and(|c| my_cells.contains(&c)) || is_ally == Some(true) {
            our_side = Some("blue");
        } else if fp_cell.is_some_and(|c| their_cells.contains(&c)) || is_ally == Some(false) {
            our_side = Some("red");
        }
    }

    // 3. Final fallback: cellId 0-4 is Blue, 5-9 is Red
    let our_side = our_side.unwrap_or_else(|| {
        if local_cell.is_some_and(|c| c >= 5) {
            "red"
        } else {
            "blue"
        }
    });
    let enemy_side = if our_side == "red" { "blue" } else { "red" };

    let mut bans_blue: Vec<Value> = Vec::new();
    let mut bans_red: Vec<Value> = Vec::new();
    let mut picks_blue: Vec<Value> = Vec::new();
    let mut picks_red: Vec<Value> = Vec::new();

    for group in &actions {
        if let Some(arr) = group.as_array() {
            for act in arr {
                if !act.get("completed").and_then(Value::as_bool).unwrap_or(false) {
                    continue;
                }
                let atype = act.get("type").and_then(Value::as_str).unwrap_or("");
                let Some(champ_name) = name_of(act.get("championId").and_then(Value::as_i64))
                else {
                    continue;
                };
                let cell = act.get("actorCellId").and_then(Value::as_i64);
                let is_ally = act.get("isAllyAction").and_then(Value::as_bool).unwrap_or(false);
                let side = if cell.is_some_and(|c| my_cells.contains(&c)) {
                    our_side
                } else if cell.is_some_and(|c| their_cells.contains(&c)) {
                    enemy_side
                } else if is_ally {
                    our_side
                } else {
                    enemy_side
                };

                let target = match (atype, side) {
                    ("ban", "blue") => Some(&mut bans_blue),
                    ("ban", "red") => Some(&mut bans_red),
                    ("pick", "blue") => Some(&mut picks_blue),
                    ("pick", "red") => Some(&mut picks_red),
                    _ => None,
                };
                if let Some(list) = target {
                    if list.len() < 5 {
                        list.push(Value::String(champ_name));
                    }
                }
            }
        }
    }

    // Fallback for team-level ban arrays if action slots weren't marked completed
    if let Some(raw_bans) = session.get("bans").and_then(Value::as_object) {
        if bans_blue.is_empty() {
            if let Some(arr) = raw_bans.get("myTeamBans").and_then(Value::as_array) {
                let target = if our_side == "blue" {
                    &mut bans_blue
                } else {
                    &mut bans_red
                };
                for v in arr {
                    if let Some(nm) = name_of(v.as_i64()) {
                        let val = Value::String(nm);
                        if !target.contains(&val) && target.len() < 5 {
                            target.push(val);
                        }
                    }
                }
            }
        }
        if bans_red.is_empty() {
            if let Some(arr) = raw_bans.get("theirTeamBans").and_then(Value::as_array) {
                let target = if enemy_side == "blue" {
                    &mut bans_blue
                } else {
                    &mut bans_red
                };
                for v in arr {
                    if let Some(nm) = name_of(v.as_i64()) {
                        let val = Value::String(nm);
                        if !target.contains(&val) && target.len() < 5 {
                            target.push(val);
                        }
                    }
                }
            }
        }
    }

    json!({
        "connected": true,
        "inChampSelect": true,
        "ourSide": our_side,
        "bans": {
            "blue": pad5(bans_blue),
            "red": pad5(bans_red),
        },
        "picks": {
            "blue": pad5(picks_blue),
            "red": pad5(picks_red),
        }
    })
}

fn pick_port(preferred: u16) -> u16 {
    for p in preferred..(preferred + 10) {
        if TcpListener::bind((HOST, p)).is_ok() {
            return p;
        }
    }
    TcpListener::bind((HOST, 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(preferred)
}

fn json_response(status: u16, value: &Value) -> Response<std::io::Cursor<Vec<u8>>> {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    Response::from_data(body)
        .with_status_code(status)
        .with_header(Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap())
        .with_header(Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap())
}

fn start_local_server(port: u16, data_file: PathBuf) {
    let addr = format!("{HOST}:{port}");
    let server = match Server::http(&addr) {
        Ok(s) => s,
        Err(_) => return,
    };

    for mut req in server.incoming_requests() {
        let route = req.url().split('?').next().unwrap_or("/");
        let resp = match (req.method(), route) {
            (Method::Get, "/api/lobby") => json_response(200, &fetch_lobby_state()),
            (Method::Get, "/api/version") => json_response(
                200,
                &json!({
                    "ok": true,
                    "version": APP_VERSION,
                    "repo": GITHUB_REPO,
                    "runtime": "tauri"
                }),
            ),
            (Method::Get, "/api/check-update") => json_response(200, &check_github_update()),
            (Method::Post, "/api/open-url") => {
                let mut body = Vec::new();
                if req.as_reader().take(4096).read_to_end(&mut body).is_err() {
                    json_response(400, &json!({ "ok": false, "error": "Failed to read body" }))
                } else {
                    match serde_json::from_slice::<Value>(&body)
                        .ok()
                        .and_then(|v| v.get("url").and_then(Value::as_str).map(str::to_string))
                    {
                        Some(u) => match open_external_url(&u) {
                            Ok(()) => json_response(200, &json!({ "ok": true })),
                            Err(e) => json_response(400, &json!({ "ok": false, "error": e })),
                        },
                        None => json_response(400, &json!({ "ok": false, "error": "Missing url field" })),
                    }
                }
            }
            (Method::Get, "/api/data") => json_response(
                200,
                &json!({
                    "ok": true,
                    "path": data_file.to_string_lossy(),
                    "data": load_saved_data(&data_file)
                }),
            ),
            (Method::Post, "/api/data") => {
                let mut body = Vec::new();
                let limit = (MAX_DATA_BYTES + 1) as u64;
                if req.as_reader().take(limit).read_to_end(&mut body).is_err() {
                    json_response(400, &json!({ "ok": false, "error": "Failed to read body" }))
                } else if body.len() > MAX_DATA_BYTES {
                    json_response(413, &json!({ "ok": false, "error": "Payload too large" }))
                } else {
                    match serde_json::from_slice::<Value>(&body) {
                        Ok(val) if val.is_object() => match save_data_atomic(&data_file, &val) {
                            Ok(()) => json_response(
                                200,
                                &json!({
                                    "ok": true,
                                    "path": data_file.to_string_lossy()
                                }),
                            ),
                            Err(e) => {
                                json_response(500, &json!({ "ok": false, "error": e }))
                            }
                        },
                        _ => json_response(
                            400,
                            &json!({ "ok": false, "error": "Root JSON must be an object" }),
                        ),
                    }
                }
            }
            (Method::Get, "/" | "/index.html" | "/draftshow_public.html") => {
                Response::from_data(HTML_CONTENT.as_bytes().to_vec())
                    .with_status_code(200)
                    .with_header(
                        Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..])
                            .unwrap(),
                    )
                    .with_header(
                        Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap(),
                    )
            }
            _ => Response::from_string("Not found").with_status_code(404),
        };
        let _ = req.respond(resp);
    }
}

fn main() {
    let port = pick_port(DEFAULT_PORT);
    let data_file = get_data_file();
    let url = format!("http://{HOST}:{port}/");

    thread::spawn(move || {
        start_local_server(port, data_file);
    });

    tauri::Builder::default()
        .setup(move |app| {
            let parsed_url = url.parse().expect("valid localhost URL");
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(parsed_url))
                .title(format!("DraftShow v{APP_VERSION}"))
                .inner_size(1440.0, 900.0)
                .min_inner_size(1024.0, 680.0)
                .background_color(Color(23, 21, 25, 255))
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running DraftShow");
}
