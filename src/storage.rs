//! Data files, compatible with the Python version:
//!   data/profiles_data.json  {"Profiles": [{"Riot_id", "Username", "Password"}]}
//!   data/cache.json          {riot_id: {"image_url", "last_request_time", "opgg_data": {...}}}
//!   assets/summoner_icon/    downloaded OP.GG icons
//! So the .exe can be dropped into the Python app's folder and reuse its accounts.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Folder holding `data/`, `assets/summoner_icon/` and `logs/`.
/// The current directory if it already has a `data/` folder (handy when
/// launched from a terminal), otherwise the folder of the .exe.
pub fn base_dir() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        if cwd.join("data").is_dir() {
            return cwd;
        }
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn data_dir() -> PathBuf {
    base_dir().join("data")
}

pub fn icons_dir() -> PathBuf {
    base_dir().join("assets").join("summoner_icon")
}

pub fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Append a line to logs/riot-account-manager.log (best effort).
pub fn log(msg: &str) {
    let dir = base_dir().join("logs");
    let _ = fs::create_dir_all(&dir);
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("riot-account-manager.log"))
    {
        let _ = writeln!(f, "[{:.0}] {}", now_secs(), msg);
    }
}

// ---------- profiles ----------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    #[serde(rename = "Riot_id")]
    pub riot_id: String,
    #[serde(rename = "Username")]
    pub username: String,
    #[serde(rename = "Password")]
    pub password: String,
}

#[derive(Default, Serialize, Deserialize)]
struct ProfilesFile {
    #[serde(rename = "Profiles", default)]
    profiles: Vec<Profile>,
}

fn profiles_path() -> PathBuf {
    data_dir().join("profiles_data.json")
}

pub fn load_profiles() -> Vec<Profile> {
    let path = profiles_path();
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    if text.trim().is_empty() {
        return Vec::new();
    }
    match serde_json::from_str::<ProfilesFile>(&text) {
        Ok(f) => f.profiles,
        Err(e) => {
            // keep the unreadable file instead of overwriting it later
            let _ = fs::copy(&path, path.with_extension("json.bak"));
            log(&format!("profiles_data.json unreadable ({e}), backed up to .bak"));
            Vec::new()
        }
    }
}

pub fn save_profiles(profiles: &[Profile]) -> std::io::Result<()> {
    fs::create_dir_all(data_dir())?;
    let file = ProfilesFile { profiles: profiles.to_vec() };
    let json = serde_json::to_string_pretty(&file).map_err(std::io::Error::other)?;
    fs::write(profiles_path(), json)
}

// ---------- OP.GG cache ----------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RankData {
    #[serde(default)]
    pub tier: Option<String>,
    // numbers normally, but the Python version could write "unknown"
    #[serde(default)]
    pub division: Option<Value>,
    #[serde(default)]
    pub lp: Option<Value>,
}

impl RankData {
    pub fn display(&self) -> String {
        let tier = match self.tier.as_deref() {
            Some(t) if !t.is_empty() && t != "unknown" => t,
            _ => return "Unranked".to_string(),
        };
        let mut tier_cap = tier.to_lowercase();
        if let Some(first) = tier_cap.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        let mut out = tier_cap;
        match &self.division {
            Some(Value::Number(n)) => out.push_str(&format!(" {n}")),
            Some(Value::String(s)) if s != "unknown" => out.push_str(&format!(" {s}")),
            _ => {}
        }
        match &self.lp {
            Some(Value::Number(n)) => out.push_str(&format!(" · {n} LP")),
            Some(Value::String(s)) if s != "unknown" => out.push_str(&format!(" · {s} LP")),
            _ => {}
        }
        out
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CacheEntry {
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub last_request_time: Option<f64>,
    #[serde(default)]
    pub opgg_data: Option<RankData>,
}

pub const CACHE_TTL_SECS: f64 = 3.0 * 3600.0;

impl CacheEntry {
    pub fn is_fresh(&self) -> bool {
        matches!(self.last_request_time, Some(t) if t + CACHE_TTL_SECS > now_secs())
    }

    pub fn icon_path(&self) -> Option<PathBuf> {
        let url = self.image_url.as_deref()?;
        let name = url.rsplit('/').next()?.split('?').next()?;
        if name.is_empty() {
            return None;
        }
        Some(icons_dir().join(name))
    }
}

fn cache_path() -> PathBuf {
    data_dir().join("cache.json")
}

pub fn load_cache() -> HashMap<String, CacheEntry> {
    fs::read_to_string(cache_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Read-modify-write so concurrent fetch threads don't drop each other's entries.
pub fn update_cache(riot_id: &str, entry: CacheEntry) {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut cache = load_cache();
    cache.insert(riot_id.to_string(), entry);
    let _ = fs::create_dir_all(data_dir());
    if let Ok(json) = serde_json::to_string_pretty(&cache) {
        let _ = fs::write(cache_path(), json);
    }
}
