//! Data files, compatible with the Python version:
//!   data/profiles_data.json  {"Profiles": [{"Riot_id", "Username", "Password"}]}
//!   data/cache.json          {riot_id: {"image_url", "last_request_time", "opgg_data": {...}}}
//!   assets/summoner_icon/    downloaded OP.GG icons
//! stored in %APPDATA%\RiotAccountManager; on first start the accounts of a
//! folder that has `data/` next to the exe (older version, Python version)
//! are copied there.
//! Portable mode (exe on a USB stick, or `portable.txt` next to it): everything
//! stays next to the exe instead.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Where accounts, cache, icons and logs live: %APPDATA%\RiotAccountManager,
/// or the exe's folder in portable mode.
/// Not next to the exe, so downloading a new version anywhere keeps the accounts.
pub fn base_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        if is_portable() {
            return exe_dir();
        }
        let Some(dir) = pc_dir() else {
            return legacy_dir().unwrap_or_else(exe_dir);
        };
        migrate_legacy(&dir);
        dir
    })
    .clone()
}

fn pc_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("RiotAccountManager"))
}

/// USB hard disks / SSDs look like internal drives to Windows, hence the
/// `portable.txt` marker for those.
pub fn is_portable() -> bool {
    static PORTABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PORTABLE.get_or_init(|| {
        let dir = exe_dir();
        dir.join("portable.txt").is_file() || crate::win::on_removable_drive(&dir)
    })
}

/// Portable mode started for the first time on a PC that has accounts:
/// how many could be copied to the stick (0 = nothing to offer).
pub fn copyable_accounts() -> usize {
    if !is_portable() || profiles_path().exists() {
        return 0;
    }
    pc_dir().map_or(0, |d| read_profiles(&d.join("data").join("profiles_data.json")).len())
}

/// Copy this PC's accounts, cache and icons next to the portable exe.
pub fn copy_accounts_from_pc() -> std::io::Result<()> {
    let pc = pc_dir().ok_or_else(|| std::io::Error::other("APPDATA introuvable"))?;
    copy_accounts(&pc, &base_dir())
}

fn copy_accounts(from: &Path, to: &Path) -> std::io::Result<()> {
    // cosmetic files first, best effort: they can be downloaded again
    let icons = Path::new("assets").join("summoner_icon");
    let _ = copy_dir(&from.join(&icons), &to.join(&icons));
    fs::create_dir_all(to.join("data"))?;
    let _ = fs::copy(from.join("data").join("cache.json"), to.join("data").join("cache.json"));
    // accounts under a temporary name, so a stick pulled out half-way never
    // leaves a truncated file behind
    let target = to.join("data").join("profiles_data.json");
    let tmp = target.with_extension("json.tmp");
    fs::copy(from.join("data").join("profiles_data.json"), &tmp)?;
    fs::rename(tmp, target)
}

/// Accounts of any profiles file, empty if missing or unreadable.
fn read_profiles(path: &Path) -> Vec<Profile> {
    fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<ProfilesFile>(&t).ok())
        .map(|f| f.profiles)
        .unwrap_or_default()
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Folder of an older version that kept its data next to the exe
/// (also the Python version's folder).
fn legacy_dir() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok();
    [cwd, Some(exe_dir())]
        .into_iter()
        .flatten()
        .find(|d| d.join("data").join("profiles_data.json").is_file())
}

/// First start with the AppData location: copy the accounts, OP.GG cache and
/// icons from the old folder (left untouched, as a backup).
fn migrate_legacy(dir: &Path) {
    if dir.join("data").join("profiles_data.json").exists() {
        return;
    }
    let Some(old) = legacy_dir() else { return };
    let _ = copy_dir(&old.join("data"), &dir.join("data"));
    let _ = copy_dir(&old.join("assets").join("summoner_icon"), &dir.join("assets").join("summoner_icon"));
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else if !target.exists() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_accounts_to_a_stick() {
        let root = std::env::temp_dir().join(format!("ram-test-{}", std::process::id()));
        let (pc, stick) = (root.join("pc"), root.join("stick"));
        fs::create_dir_all(pc.join("data")).unwrap();
        fs::create_dir_all(pc.join("assets").join("summoner_icon")).unwrap();
        fs::write(pc.join("assets").join("summoner_icon").join("1.jpg"), "x").unwrap();
        // nothing to copy: error, and no accounts file left on the stick
        assert!(copy_accounts(&pc, &stick).is_err());
        assert!(!stick.join("data").join("profiles_data.json").exists());

        let json = r#"{"Profiles":[{"Riot_id":"A#1","Username":"u","Password":"p"}]}"#;
        fs::write(pc.join("data").join("profiles_data.json"), json).unwrap();
        copy_accounts(&pc, &stick).unwrap();
        assert_eq!(read_profiles(&stick.join("data").join("profiles_data.json")).len(), 1);
        assert_eq!(read_profiles(&pc.join("data").join("profiles_data.json")).len(), 1);
        assert!(stick.join("assets").join("summoner_icon").join("1.jpg").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn system_drive_is_not_removable() {
        assert!(!crate::win::on_removable_drive(Path::new(r"C:\Windows")));
    }
}
