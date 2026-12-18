//! Minimal OP.GG client: one search request gives the profile icon and the
//! solo-queue rank. (Unofficial API, same endpoint the Python lib used.)

use crate::storage::{self, CacheEntry, RankData};
use serde::Deserialize;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

const SEARCH_URL: &str = "https://lol-api-summoner.op.gg/api/v3/EUW/summoners";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
(KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36";

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    data: Vec<SearchSummoner>,
}

#[derive(Deserialize)]
struct SearchSummoner {
    profile_image_url: Option<String>,
    solo_tier_info: Option<RankData>,
}

/// Remove invisible characters that sneak in when a Riot ID is copied from
/// the Riot client (bidi isolates, zero-width spaces, BOM...).
pub fn clean_riot_id(raw: &str) -> String {
    raw.chars()
        .filter(|c| {
            !matches!(c,
                '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' |
                '\u{2066}'..='\u{2069}' | '\u{FEFF}')
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())
}

/// Query OP.GG, download the icon if needed, update the cache.
/// Returns the cache entry and the local icon path.
pub fn fetch(riot_id: &str) -> Result<(CacheEntry, PathBuf), String> {
    let id = clean_riot_id(riot_id);
    if !id.contains('#') {
        return Err("Riot ID sans #tag".into());
    }
    let http = client()?;
    let resp: SearchResponse = http
        .get(SEARCH_URL)
        .query(&[("riot_id", id.as_str()), ("hl", "en_US")])
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("OP.GG: {e}"))?
        .json()
        .map_err(|e| format!("OP.GG: réponse illisible ({e})"))?;

    let summoner = resp.data.into_iter().next().ok_or("introuvable sur OP.GG")?;
    let image_url = summoner.profile_image_url.ok_or("pas d'icône sur OP.GG")?;

    let entry = CacheEntry {
        image_url: Some(image_url.clone()),
        last_request_time: Some(storage::now_secs()),
        opgg_data: Some(summoner.solo_tier_info.unwrap_or_default()),
    };
    let path = entry.icon_path().ok_or("URL d'icône invalide")?;
    if !path.exists() {
        let bytes = http
            .get(&image_url)
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.bytes())
            .map_err(|e| format!("téléchargement de l'icône: {e}"))?;
        fs::create_dir_all(storage::icons_dir()).map_err(|e| e.to_string())?;
        fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    }
    storage::update_cache(riot_id, entry.clone());
    Ok((entry, path))
}
