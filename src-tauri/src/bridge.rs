//! Phone bridge: the PC side of the MiColl phone app, built in (it used to be the
//! separate "MiColl Bridge" program).
//!
//! While it's on, the managed collection (<collection_root>\MiColl) is served over
//! the local network, read-only: the gallery as JSON, thumbnails and the files. The
//! phone's paths are relative to that folder, so a download lands at the same place
//! in the phone's own library.
//!
//! Every request needs the pairing key: the urls look like /k/<key>/api/... and the
//! QR code in Settings carries the key, so somebody else on the same Wi-Fi gets
//! nothing. A new key unpairs every phone. Encrypted files are decrypted on the fly,
//! and the app turns the bridge off while MiColl is locked.
//!
//! A device that tries many different wrong keys is shut out for a while, and the
//! bridge doesn't answer devices on a network Windows calls public (café, hotel …),
//! unless the user allowed that network in Settings.
//!
//! The phone can also send pictures back (PUT /api/upload) and edited versions of a
//! picture (PUT /api/version). An upload never replaces a file: same content is
//! skipped, a different file with the same name gets "name (2).jpg". A version is only
//! added, the original stays the active one. POST /api/check asks first (path + SHA-256),
//! so files that are already here don't get sent at all.
//!
//! The other way the phone gets the versions made here: /api/gallery counts them per
//! picture, /api/versions lists one picture's, /api/version-file sends one.
//! The gallery also carries each reward's tier and each creator's tier list.
//!
//! The user's own notes (notes.rs) come with GET /api/notes: the normal ones readable,
//! the ones behind the notes password still sealed, with what the phone needs to open
//! them with that password. The password itself never comes here.
//!
//! A download can have its corner watermark taken off here (/api/wm/..., wm_phone.rs):
//! always from the original, in memory, nothing of it is saved.
//!
//! Holo cards (cards.rs) go to the phone too, under /api/cards/...: everything is drawn
//! and stored here, the phone takes up to 3 closed packs along and says later which ones it
//! opened.
//!
//! What came from the phone goes into the history (action "phone"), one row for the
//! files and one for the versions of each batch, and can be undone from there.
//!
//! Rewards MiSD moved to its disk are served at their old place while the disk is
//! connected (SdView), the phone never sees the disk. Nothing from the phone goes into
//! such a reward, neither onto the disk nor at its old place.

use crate::{ai, app_cache, crypto, db, db::DbLock, expand_phone, history, indexer, map_err, media_mime, parse_range, read_window, sd, session_key, wm_phone, Db, DekState, WmImage, RANGE_CHUNK};
use std::cell::OnceCell;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

/// The phone app uses this port when none is typed.
const PORT: u16 = 8787;
/// Setting with the pairing key.
const KEY_SETTING: &str = "phone_bridge_key";
/// Server threads (a playing video keeps one busy).
const WORKERS: usize = 6;
/// Biggest file the phone may send.
const MAX_UPLOAD: usize = 4 * 1024 * 1024 * 1024;
/// A device that tries this many different wrong keys within MISS_WINDOW is shut
/// out for BLOCK_FOR. A phone with an old key repeats the same one, that counts once.
const MISS_LIMIT: usize = 10;
const MISS_WINDOW: Duration = Duration::from_secs(60);
const BLOCK_FOR: Duration = Duration::from_secs(5 * 60);
/// Setting with the public networks the bridge answers on anyway (network ids,
/// comma separated).
const TRUSTED_SETTING: &str = "phone_bridge_trusted_networks";
/// MiColl re-reads a creator once the phone stopped sending for this long (the
/// phone sends one file after the other, a big one takes a moment).
const SETTLE: std::time::Duration = std::time::Duration::from_millis(3000);

/* ---- gallery (camelCase, the phone's types.ts) ------------------------- */

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ImageDto {
    id: String,
    src: String,
    /// relative to the collection folder, forward slashes
    path: String,
    name: String,
    kind: String,
    /// how many edited versions MiColl has of it (left out when none)
    #[serde(skip_serializing_if = "Option::is_none")]
    versions: Option<usize>,
    /// id of its newest version with the watermark removed, the phone asks which to
    /// download then (left out when there's none)
    #[serde(skip_serializing_if = "Option::is_none")]
    clean_version: Option<i64>,
}
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct RewardDto {
    id: String,
    title: String,
    category: Option<String>,
    folder_path: String,
    cover: String,
    images: Vec<ImageDto>,
    status: String,
    /// the creator's tier it came with ("2", "Gold"; left out when none is set)
    #[serde(skip_serializing_if = "Option::is_none")]
    tier: Option<String>,
    /// the user's notes on the reward (left out when none)
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
    /// the cover picked by hand in MiColl (relative, left out when there's none)
    #[serde(skip_serializing_if = "Option::is_none")]
    chosen_cover: Option<String>,
    /// size in bytes of a picked cover outside the collection (a crop in covers/), the
    /// phone gets it from /api/own-cover (left out otherwise)
    #[serde(skip_serializing_if = "Option::is_none")]
    own_cover: Option<u64>,
    /// marked as an extra in MiColl: every reward MiColl has in this folder or below is
    /// one (left out when it isn't)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    extra: bool,
    /// the subfolder order picked for this reward in the viewer ("first" / "last"), raw
    /// as saved: the phone compares the names like db::folder_name_key (left out when
    /// the reward has none of its own)
    #[serde(skip_serializing_if = "Option::is_none")]
    folder_order: Option<Vec<String>>,
}
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct MonthDto {
    id: String,
    month: Option<u32>,
    year: Option<i32>,
    label: String,
    span: u32,
    skipped: bool,
    verified: bool,
    preview_path: String,
    cover_image: Option<String>,
    official_total: Option<usize>,
    rewards: Vec<RewardDto>,
    platform: Option<String>,
    needs_review: bool,
    /// month folder, the phone names its folders after it
    folder_path: String,
    /// the cover picked by hand in MiColl (relative, left out when there's none)
    #[serde(skip_serializing_if = "Option::is_none")]
    chosen_cover: Option<String>,
    /// size in bytes of a picked cover outside the collection (a crop in covers/), the
    /// phone gets it from /api/own-cover (left out otherwise)
    #[serde(skip_serializing_if = "Option::is_none")]
    own_cover: Option<u64>,
    /// the release number set in MiColl (periods.number, left out when there's none)
    #[serde(skip_serializing_if = "Option::is_none")]
    number: Option<i64>,
    /// custom release style: the year's name, year is null then (left out otherwise).
    /// A named card has a month above 12 that only sorts, its name is the label.
    #[serde(skip_serializing_if = "Option::is_none")]
    year_name: Option<String>,
    /// where a custom platform sorts it (the year, then the card)
    #[serde(skip)]
    place: (i64, i64),
}
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct PlatformDto {
    id: String,
    name: String,
    months: Vec<MonthDto>,
}
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ArtistDto {
    id: String,
    name: String,
    preview_path: String,
    platforms: Vec<PlatformDto>,
    kind: Option<String>,
    // creator details from the database
    tag: Option<String>,
    tags: Vec<String>,
    links: Vec<LinkDto>,
    notes: Option<String>,
    aliases: Vec<String>,
    verified: bool,
    no_dates: bool,
    /// the creator's tiers (Details → Tiers), names only
    tiers: Vec<String>,
    /// the same in the creator's order, each on its platform (null = any platform)
    #[serde(default)]
    tier_list: Vec<db::TierEntry>,
    /// the cover picked by hand in MiColl (relative, left out when there's none)
    #[serde(skip_serializing_if = "Option::is_none")]
    chosen_cover: Option<String>,
    /// pinned to the top of the desktop's dashboard (left out when it isn't)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pinned: bool,
    /// in the graveyard folder, its paths start with it (left out when it isn't)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    graveyard: bool,
    /// the card is hidden on the desktop's dashboard (left out when it isn't)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    hidden: bool,
    /// the subfolder order picked for all of the creator's rewards (a reward's own one
    /// comes first), raw as saved (left out when there's none)
    #[serde(skip_serializing_if = "Option::is_none")]
    folder_order: Option<Vec<String>>,
}
#[derive(Serialize, serde::Deserialize, Clone)]
struct LinkDto {
    label: String,
    url: String,
}

#[derive(Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    kind: Option<String>,
    tag: Option<String>,
    tags: Vec<String>,
    links: Vec<LinkDto>,
    notes: Option<String>,
    aliases: Vec<String>,
    verified: bool,
    no_dates: bool,
    /// the creator's tiers (Details → Tiers), names only
    tiers: Vec<String>,
    /// the same in the creator's order, each on its platform (null = any platform)
    #[serde(default)]
    tier_list: Vec<db::TierEntry>,
}

/// Creator details by lowercased name (= the creator's folder name).
fn load_meta(conn: &rusqlite::Connection) -> Result<HashMap<String, Meta>, String> {
    let mut stmt = conn
        .prepare("SELECT name, kind, tag, tags, links, notes, aliases, template_verified, no_dates, tier_list FROM artists")
        .map_err(map_err)?;
    let list = |s: Option<String>| -> Vec<String> {
        s.and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok()).unwrap_or_default()
    };
    let text = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<i64>>(7)?,
                r.get::<_, Option<i64>>(8)?,
                r.get::<_, Option<String>>(9)?,
            ))
        })
        .map_err(map_err)?;
    let mut out = HashMap::new();
    for (name, kind, tag, tags, links, notes, aliases, verified, no_dates, tiers) in rows.flatten() {
        let tier_list = db::parse_tier_list(tiers.as_deref());
        out.insert(
            name.to_lowercase(),
            Meta {
                kind: text(kind),
                tag: text(tag),
                tags: list(tags),
                links: links.and_then(|s| serde_json::from_str::<Vec<LinkDto>>(&s).ok()).unwrap_or_default(),
                notes: text(notes),
                aliases: list(aliases),
                verified: verified.unwrap_or(0) != 0,
                no_dates: no_dates.unwrap_or(0) != 0,
                // the names in the creator's order, each once
                tiers: tier_list.iter().fold(Vec::new(), |mut out: Vec<String>, t| {
                    if !out.iter().any(|o| o.eq_ignore_ascii_case(&t.name)) {
                        out.push(t.name.clone());
                    }
                    out
                }),
                tier_list,
            },
        );
    }
    Ok(out)
}

/// The pinned creators' names, lowercased. The pins are the desktop's UI prefs
/// (settings.ui_prefs, key "micoll.pins": a JSON list of artist ids, stored as text).
fn pinned_names(conn: &rusqlite::Connection) -> HashSet<String> {
    let prefs: Option<serde_json::Value> = crate::db::get_setting(conn, "ui_prefs")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok());
    let ids: Vec<String> = match prefs.as_ref().and_then(|p| p.get("micoll.pins")) {
        Some(serde_json::Value::String(s)) => serde_json::from_str(s).unwrap_or_default(),
        Some(v @ serde_json::Value::Array(_)) => serde_json::from_value(v.clone()).unwrap_or_default(),
        _ => Vec::new(),
    };
    if ids.is_empty() {
        return HashSet::new();
    }
    let Ok(mut stmt) = conn.prepare("SELECT id, name FROM artists") else { return HashSet::new() };
    stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map(|rows| {
            rows.flatten()
                .filter(|(id, _)| ids.iter().any(|p| p.trim() == id.to_string()))
                .map(|(_, name)| name.to_lowercase())
                .collect()
        })
        .unwrap_or_default()
}

/// The names of the creators hidden on the desktop's dashboard, lowercased.
fn hidden_names(conn: &rusqlite::Connection) -> HashSet<String> {
    let Ok(mut stmt) = conn.prepare("SELECT name FROM artists WHERE hidden = 1") else { return HashSet::new() };
    stmt.query_map([], |r| r.get::<_, String>(0))
        .map(|rows| rows.flatten().map(|n| n.to_lowercase()).collect())
        .unwrap_or_default()
}

/* ---- scanning the folder ----------------------------------------------- */

// the ids are a hash of the relative path, the phone makes the same ones for its copies
fn id_for(s: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", hash)
}
fn ext_lower(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase()
}
fn kind_for(ext: &str) -> Option<&'static str> {
    match ext {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "avif" | "jfif" => Some("image"),
        "mp4" | "webm" | "mov" | "mkv" | "m4v" => Some("video"),
        "zip" | "rar" | "7z" => Some("archive"),
        _ => None,
    }
}
fn name_of(p: &Path) -> String {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string()
}
fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir() && !indexer::is_alts_dir(p)).collect())
        .unwrap_or_default();
    out.sort();
    out
}
fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/")
}
fn is_year(name: &str) -> bool {
    name.len() == 4
        && name.chars().all(|c| c.is_ascii_digit())
        && (1900..=2200).contains(&name.parse::<i32>().unwrap_or(0))
}
fn parse_month(name: &str) -> Option<u32> {
    let digits: String = name.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok().filter(|m| (1..=12).contains(m))
}
/// "2025-05" / "05.25"-style period folders without a year level
fn parse_period(name: &str) -> (Option<i32>, Option<u32>, String) {
    let digits: Vec<&str> = name.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).collect();
    if digits.len() >= 2 {
        if let (Ok(y), Ok(m)) = (digits[0].parse::<i32>(), digits[1].parse::<u32>()) {
            if (1900..=2200).contains(&y) && (1..=12).contains(&m) {
                return (Some(y), Some(m), format!("{:02}.{:02}", m, y % 100));
            }
        }
    }
    (None, None, name.to_string())
}

/// Media files of a reward, with its subfolders (step-by-step folders), by path.
fn media_under(dir: &Path, recursive: bool) -> Vec<PathBuf> {
    media_in(dir, recursive, 4)
}

/// media_under, `depth` folders deep at most.
fn media_in(dir: &Path, recursive: bool, depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if recursive {
        // a reward's alts (zips of another version) aren't its files
        let walk = walkdir::WalkDir::new(dir)
            .max_depth(depth)
            .into_iter()
            .filter_entry(|e| e.depth() == 0 || !(e.file_type().is_dir() && indexer::is_alts_dir(e.path())));
        for e in walk.flatten() {
            let p = e.path();
            if p.is_file() && kind_for(&ext_lower(p)).is_some() {
                out.push(p.to_path_buf());
            }
        }
    } else if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && kind_for(&ext_lower(&p)).is_some() {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn make_reward(root: &Path, moved: &SdView, dir: &Path, title: &str, recursive: bool) -> Option<RewardDto> {
    let media = moved.media_under(dir, recursive);
    if media.is_empty() {
        return None;
    }
    let images = media
        .iter()
        .map(|p| ImageDto {
            id: id_for(&rel(root, p)),
            src: String::new(),
            path: rel(root, p),
            name: name_of(p),
            kind: kind_for(&ext_lower(p)).unwrap_or("image").to_string(),
            versions: None,
            clean_version: None,
        })
        .collect();
    Some(RewardDto {
        id: id_for(&rel(root, dir)),
        title: title.to_string(),
        category: None,
        folder_path: rel(root, dir),
        cover: rel(root, &media[0]),
        images,
        status: "owned".to_string(),
        tier: None,
        notes: None,
        chosen_cover: None,
        own_cover: None,
        extra: false,
        folder_order: None,
    })
}

fn rewards_in(root: &Path, moved: &SdView, month_dir: &Path) -> Vec<RewardDto> {
    let mut out: Vec<RewardDto> = moved
        .subdirs(month_dir)
        .iter()
        .filter_map(|r| make_reward(root, moved, r, &name_of(r), true))
        .collect();
    // pictures right in the month folder are one more reward
    out.extend(make_reward(root, moved, month_dir, &name_of(month_dir), false));
    out
}

/// A month folder marked as a pause in MiColl.
fn has_skip_marker(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(db::SKIP_MARKER)))
        .unwrap_or(false)
}

fn month_dto(root: &Path, moved: &SdView, dir: &Path, year: Option<i32>, month: Option<u32>, label: String, platform: &str) -> Option<MonthDto> {
    let rewards = rewards_in(root, moved, dir);
    // a pause goes along as a month without rewards, any other empty folder doesn't
    let skipped = rewards.is_empty() && moved.backing(dir).iter().any(|d| has_skip_marker(d));
    if rewards.is_empty() && !skipped {
        return None;
    }
    Some(MonthDto {
        id: id_for(&rel(root, dir)),
        month,
        year,
        label,
        span: 1,
        skipped,
        verified: false,
        preview_path: String::new(),
        cover_image: None,
        // the phone has no templates, it shows plain counts
        official_total: None,
        rewards,
        platform: Some(platform.to_string()),
        needs_review: false,
        folder_path: rel(root, dir),
        chosen_cover: None,
        own_cover: None,
        number: None,
        year_name: None,
        // Misc is last
        place: (i64::MAX, 0),
    })
}

/// Above any dragged position.
const NOT_DRAGGED: i64 = 1 << 32;

/// The custom style as the folders need it, loaded once per scan. Everything by lowercase
/// name: on disk "Ä" and "ä" are one folder.
#[derive(Default)]
struct CustomView {
    styles: HashMap<(String, Option<String>), String>,
    years: HashMap<(String, String, String), i64>,
    months: HashMap<(String, String, i64, String), i64>,
    /// dragged positions by creator, platform, year, month (0 = the year)
    order: HashMap<(String, String, i64, i64), i64>,
}

impl CustomView {
    fn load(conn: &rusqlite::Connection) -> Self {
        let mut view = CustomView::default();
        for (artist, platform, style) in db::release_styles(conn).unwrap_or_default() {
            view.styles.insert((artist.to_lowercase(), platform.map(|p| p.to_lowercase())), style);
        }
        for (artist, platform, year, month, name) in db::all_custom_names(conn).unwrap_or_default() {
            let (a, p, n) = (artist.to_lowercase(), platform.to_lowercase(), name.to_lowercase());
            if month == 0 {
                view.years.insert((a, p, n), year);
            } else {
                view.months.insert((a, p, year, n), month);
            }
        }
        for (artist, platform, year, month, position) in db::all_custom_order(conn).unwrap_or_default() {
            view.order.insert((artist.to_lowercase(), platform.to_lowercase(), year, month), position);
        }
        view
    }
    /// A dragged position, else after those in the order it was made.
    fn place(&self, artist: &str, platform: &str, year: i64, month: i64) -> i64 {
        let key = (artist.to_lowercase(), platform.to_lowercase(), year, month);
        self.order.get(&key).copied().unwrap_or(NOT_DRAGGED + if month == 0 { year } else { month })
    }
    fn covers(&self, artist: &str, platform: &str) -> bool {
        let a = artist.to_lowercase();
        let own = self.styles.get(&(a.clone(), Some(platform.to_lowercase())));
        own.or_else(|| self.styles.get(&(a, None))).is_some_and(|s| s == "custom")
    }
    fn year(&self, artist: &str, platform: &str, name: &str) -> Option<i64> {
        self.years.get(&(artist.to_lowercase(), platform.to_lowercase(), name.to_lowercase())).copied()
    }
    fn month(&self, artist: &str, platform: &str, year: i64, name: &str) -> Option<i64> {
        self.months.get(&(artist.to_lowercase(), platform.to_lowercase(), year, name.to_lowercase())).copied()
    }
}

/// One year folder of a custom platform, read like indexer::apply_custom does: a known
/// month or a folder that only holds folders is a card, the rest are rewards in the year.
fn custom_months(root: &Path, moved: &SdView, view: &CustomView, artist: &str, platform: &str, ydir: &Path) -> Vec<MonthDto> {
    let yname = name_of(ydir);
    let real = is_year(&yname);
    let number = if real { yname.parse().ok() } else { view.year(artist, platform, &yname) };
    let year = number.filter(|_| real).map(|y| y as i32);
    let year_name = (!real).then(|| yname.clone());
    // a year no scan has seen yet goes behind the known ones
    let year_place = number.map_or(NOT_DRAGGED * 2, |y| view.place(artist, platform, y, 0));
    let mut months = Vec::new();
    let mut cards = HashSet::new();
    // a card the scan hasn't seen yet, it still needs a month that only sorts
    let mut spare = 1000;
    for mdir in moved.subdirs(ydir) {
        let name = name_of(&mdir);
        let date = db::real_month(&name);
        let known = date.or_else(|| number.and_then(|y| view.month(artist, platform, y, &name)));
        if known.is_none() && (moved.subdirs(&mdir).is_empty() || make_reward(root, moved, &mdir, &name, false).is_some()) {
            continue;
        }
        cards.insert(rel(root, &mdir));
        let month = known.unwrap_or_else(|| {
            spare += 1;
            spare
        }) as u32;
        let label = match (date, year) {
            (Some(m), Some(y)) => format!("{:02}.{:02}", m, y % 100),
            _ => name,
        };
        if let Some(mut m) = month_dto(root, moved, &mdir, year, Some(month), label, platform) {
            m.year_name = year_name.clone();
            let card = number.map_or(month as i64, |y| view.place(artist, platform, y, month as i64));
            m.place = (year_place, card);
            months.push(m);
        }
    }
    // what's left of the year folder are the rewards right in it
    if let Some(mut m) = month_dto(root, moved, ydir, year, None, yname.clone(), platform) {
        m.rewards.retain(|r| !cards.contains(&r.folder_path));
        if !m.rewards.is_empty() {
            m.year_name = year_name;
            m.place = (year_place, -1);
            months.push(m);
        }
    }
    months
}

/// Top-level folders that aren't creators: the graveyard, hidden and `_` folders.
fn is_artist_dir(p: &Path) -> bool {
    let n = name_of(p);
    !n.eq_ignore_ascii_case(indexer::GRAVEYARD_DIR) && !n.starts_with('.') && !n.starts_with('_')
}

/// The creators on top, then the graveyard's (a name that's on top too is left out there).
fn scan(root: &Path, moved: &SdView, custom: &CustomView) -> Vec<ArtistDto> {
    let mut artists = scan_dir(root, moved, custom, root, false);
    let grave = moved.subdirs(root).into_iter().find(|d| name_of(d).eq_ignore_ascii_case(indexer::GRAVEYARD_DIR));
    if let Some(grave) = grave {
        let top: HashSet<String> = artists.iter().map(|a| a.name.to_lowercase()).collect();
        artists.extend(scan_dir(root, moved, custom, &grave, true).into_iter().filter(|a| !top.contains(&a.name.to_lowercase())));
    }
    artists.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    artists
}

fn scan_dir(root: &Path, moved: &SdView, custom: &CustomView, dir: &Path, graveyard: bool) -> Vec<ArtistDto> {
    let mut artists = Vec::new();
    for adir in moved.subdirs(dir).into_iter().filter(|d| is_artist_dir(d)) {
        let mut platforms = Vec::new();
        for pdir in moved.subdirs(&adir) {
            let pname = name_of(&pdir);
            let aname = name_of(&adir);
            let named = custom.covers(&aname, &pname);
            let mut months = Vec::new();
            for ydir in moved.subdirs(&pdir) {
                let yname = name_of(&ydir);
                let misc = yname.eq_ignore_ascii_case("misc");
                if named && !misc {
                    months.extend(custom_months(root, moved, custom, &aname, &pname, &ydir));
                // "Misc" is the year level of undated rewards (Misc/Misc/Reward)
                } else if is_year(&yname) || misc {
                    let year: Option<i32> = yname.parse().ok().filter(|_| is_year(&yname));
                    for mdir in moved.subdirs(&ydir) {
                        let name = name_of(&mdir);
                        let date = parse_month(&name);
                        // a card made in MiColl ("Videos"): its number (13 and up) and its
                        // name, like a custom platform's card in a real year
                        let card = match (date, year) {
                            (None, Some(y)) => custom.month(&aname, &pname, y as i64, &name).map(|c| c as u32),
                            // a card in Misc: its name is under db::MISC_CARD_YEAR
                            (None, None) if misc => custom
                                .month(&aname, &pname, db::MISC_CARD_YEAR, &name)
                                .filter(|c| *c >= 13)
                                .map(|c| c as u32),
                            _ => None,
                        };
                        let label = match (date, year) {
                            (Some(mm), Some(y)) => format!("{:02}.{:02}", mm, y % 100),
                            _ => name,
                        };
                        months.extend(month_dto(root, moved, &mdir, year, date.or(card), label, &pname));
                    }
                } else {
                    let (y, m, label) = parse_period(&yname);
                    months.extend(month_dto(root, moved, &ydir, y, m, label, &pname));
                }
            }
            if months.is_empty() {
                continue;
            }
            if named {
                months.sort_by_key(|m| m.place);
            } else {
                // in a year: the months newest first, then the named cards in the order
                // they were made, then the rewards right in the year (like the desktop)
                let rank = |m: &MonthDto| match m.month {
                    Some(n) if n > 12 => (1, n as i64),
                    Some(n) => (0, -(n as i64)),
                    None => (2, 0),
                };
                months.sort_by(|a, b| b.year.cmp(&a.year).then(rank(a).cmp(&rank(b))));
            }
            platforms.push(PlatformDto { id: id_for(&rel(root, &pdir)), name: pname, months });
        }
        if platforms.is_empty() {
            continue;
        }
        let preview = platforms
            .iter()
            .flat_map(|p| &p.months)
            .flat_map(|m| &m.rewards)
            .map(|r| r.cover.clone())
            .next()
            .unwrap_or_default();
        artists.push(ArtistDto {
            id: id_for(&rel(root, &adir)),
            name: name_of(&adir),
            preview_path: preview,
            platforms,
            kind: None,
            tag: None,
            tags: Vec::new(),
            links: Vec::new(),
            notes: None,
            aliases: Vec::new(),
            verified: false,
            no_dates: false,
            tiers: Vec::new(),
            tier_list: Vec::new(),
            chosen_cover: None,
            pinned: false,
            graveyard,
            hidden: false,
            folder_order: None,
        });
    }
    artists
}

/* ---- MiSD: moved rewards at their old place ----------------------------- */

/// Rewards MiSD moved to its disk, shown at their old place while the disk is
/// connected: the phone keeps the paths it knows and never sees the disk. Empty when
/// the disk is unplugged, those rewards are left out then.
#[derive(Default)]
struct SdView {
    /// the deepest old folder first
    links: Vec<SdLink>,
    /// the disk's folder, its _backup is never shown
    disk_root: PathBuf,
}

/// One moved reward, with the path_keys worked out once (the gallery asks for every
/// folder).
struct SdLink {
    old: PathBuf,
    old_key: String,
    disk: PathBuf,
    disk_key: String,
}

/// What's left of `p` below `base` (empty when it's `base`), any case.
fn below(p: &Path, base: &Path) -> Option<PathBuf> {
    below_key(p, &path_key(p), base, &path_key(base))
}

/// below with both path_keys at hand.
fn below_key(p: &Path, p_key: &str, base: &Path, base_key: &str) -> Option<PathBuf> {
    let rest = p_key.strip_prefix(base_key.trim_end_matches('\\'))?;
    if !rest.is_empty() && !rest.starts_with('\\') {
        return None;
    }
    Some(p.components().skip(base.components().count()).collect())
}

/// base + rest, without a trailing separator for an empty rest.
fn join_rest(base: &Path, rest: &Path) -> PathBuf {
    if rest.as_os_str().is_empty() { base.to_path_buf() } else { base.join(rest) }
}

/// The moved rewards whose old place is in the served folder, deepest first. sd_origin
/// is the old place; without one the disk's layout (the collection's, 1:1) tells it.
fn sd_links(conn: &rusqlite::Connection, root: &Path, disk_root: &Path) -> Vec<SdLink> {
    let rows: Vec<(String, Option<String>)> = conn
        .prepare("SELECT folder_path, sd_origin FROM rewards WHERE sd_volume IS NOT NULL")
        .and_then(|mut stmt| stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
        .unwrap_or_default();
    let mut links: Vec<SdLink> = rows
        .into_iter()
        .filter_map(|(folder, origin)| {
            let disk = PathBuf::from(folder);
            let old = match origin.filter(|o| !o.trim().is_empty()) {
                Some(o) => PathBuf::from(o),
                None => join_rest(root, &below(&disk, disk_root)?),
            };
            // somewhere in the served folder, never the folder itself
            below(&old, root).filter(|r| r.components().next().is_some())?;
            Some(SdLink { old_key: path_key(&old), disk_key: path_key(&disk), old, disk })
        })
        .collect();
    links.sort_by_key(|l| std::cmp::Reverse(l.old.components().count()));
    links
}

/// The old places of every moved reward, disk plugged in or not: nothing from the phone
/// goes there (MiColl would make it a second reward next to the one on the disk).
fn moved_away(conn: &rusqlite::Connection, root: &Path) -> Vec<SdLink> {
    let disk_root = db::get_setting(conn, "sd_root").ok().flatten().map(PathBuf::from).unwrap_or_default();
    sd_links(conn, root, &disk_root)
}

/// The path is in one of these rewards (or is one).
fn in_moved(links: &[SdLink], p: &Path) -> bool {
    let key = path_key(p);
    links.iter().any(|l| below_key(p, &key, &l.old, &l.old_key).is_some())
}

impl SdView {
    /// The moved rewards, when the disk is connected.
    fn load(conn: &rusqlite::Connection, root: &Path) -> SdView {
        let Some(disk_root) = sd::connected_root(conn).map(PathBuf::from) else {
            return SdView::default();
        };
        SdView { links: sd_links(conn, root, &disk_root), disk_root }
    }

    /// Where a path at the old place is on the disk.
    fn on_disk(&self, p: &Path) -> Option<PathBuf> {
        let key = path_key(p);
        self.links.iter().find_map(|l| below_key(p, &key, &l.old, &l.old_key).map(|rest| join_rest(&l.disk, &rest)))
    }

    /// Where a path from the database (on the disk) was, other paths as they are.
    fn old_place(&self, p: &Path) -> PathBuf {
        if self.links.is_empty() {
            return p.to_path_buf();
        }
        let key = path_key(p);
        self.links
            .iter()
            .filter_map(|l| below_key(p, &key, &l.disk, &l.disk_key).map(|rest| (l.disk_key.len(), join_rest(&l.old, &rest))))
            .max_by_key(|(n, _)| *n)
            .map_or_else(|| p.to_path_buf(), |(_, at)| at)
    }

    /// path_key of a database path at its old place.
    fn key(&self, db_path: &str) -> String {
        path_key(&self.old_place(Path::new(db_path)))
    }

    /// The real file behind a path at the old place: there, else on the disk.
    fn real(&self, p: PathBuf) -> PathBuf {
        if self.links.is_empty() || p.exists() {
            return p;
        }
        self.on_disk(&p).filter(|d| d.exists()).unwrap_or(p)
    }

    /// The real folders behind a folder: itself and its part on the disk.
    fn backing(&self, dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if dir.is_dir() {
            out.push(dir.to_path_buf());
        }
        out.extend(self.on_disk(dir).filter(|d| d.is_dir()));
        out
    }

    /// subdirs of both, plus the folders that are only there because something below
    /// them was moved (a whole month or creator), each name once.
    fn subdirs(&self, dir: &Path) -> Vec<PathBuf> {
        if self.links.is_empty() {
            return subdirs(dir);
        }
        let mut names: BTreeMap<String, String> = BTreeMap::new();
        for real in self.backing(dir) {
            let top = path_key(&real) == path_key(&self.disk_root);
            for d in subdirs(&real) {
                let n = name_of(&d);
                if !(top && n.eq_ignore_ascii_case(sd::BACKUP_DIR)) {
                    names.entry(n.to_lowercase()).or_insert(n);
                }
            }
        }
        let dir_key = path_key(dir);
        for l in &self.links {
            let rest = below_key(&l.old, &l.old_key, dir, &dir_key);
            let first = rest.and_then(|r| r.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()));
            if let Some(n) = first {
                names.entry(n.to_lowercase()).or_insert(n);
            }
        }
        let mut out: Vec<PathBuf> = names.into_values().map(|n| dir.join(n)).collect();
        out.sort();
        out
    }

    /// media_under of both, plus rewards below that were moved on their own, at their
    /// old place. A file that's in both counts once (the local one).
    fn media_under(&self, dir: &Path, recursive: bool) -> Vec<PathBuf> {
        if self.links.is_empty() {
            return media_under(dir, recursive);
        }
        // (real folder, where it's shown, how deep)
        let mut sources: Vec<(PathBuf, PathBuf, usize)> =
            self.backing(dir).into_iter().map(|real| (real, dir.to_path_buf(), 4)).collect();
        if recursive {
            let dir_key = path_key(dir);
            for l in &self.links {
                let depth = below_key(&l.old, &l.old_key, dir, &dir_key).map_or(0, |r| r.components().count());
                if (1..4).contains(&depth) {
                    sources.push((l.disk.clone(), l.old.clone(), 4 - depth));
                }
            }
        }
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (real, shown, depth) in sources {
            for f in media_in(&real, recursive, depth) {
                let Ok(rest) = f.strip_prefix(&real) else { continue };
                let p = shown.join(rest);
                if seen.insert(path_key(&p)) {
                    out.push(p);
                }
            }
        }
        out.sort();
        out
    }
}

/// SdView read on first use: most requests find their file at its place and never
/// need it.
struct LazySd<'a> {
    view: OnceCell<SdView>,
    load: Box<dyn Fn() -> SdView + 'a>,
}

impl<'a> LazySd<'a> {
    fn new(load: impl Fn() -> SdView + 'a) -> Self {
        LazySd { view: OnceCell::new(), load: Box::new(load) }
    }
    fn get(&self) -> &SdView {
        self.view.get_or_init(|| (self.load)())
    }
}

/// The served folder's SdView, the drive letter fixed first (without holding the lock
/// while it looks).
fn load_moved(sh: &Shared, root: &Path) -> SdView {
    let _ = sd::preheal(sh.src.db());
    SdView::load(&sh.src.db().conn(), root)
}

/* ---- server ------------------------------------------------------------- */

/// Where the server gets the library, data key and folders from (MiColl itself, or a
/// test folder).
trait Source: Send + Sync {
    fn db(&self) -> &Db;
    /// the data key, None while locked or without encryption
    fn data_key(&self) -> Option<[u8; 32]>;
    fn cache(&self) -> Result<PathBuf, String>;
    /// where MiColl keeps the edited versions
    fn versions_dir(&self) -> Result<PathBuf, String>;
    /// Files arrived (new files, and originals that got a version): re-read these
    /// creators, note it in the history and tell the window.
    fn arrived(&self, creators: &[String], files: &[FileArrival], versions: &[VersionArrival]);
    /// A device was just shut out for too many wrong keys: tell the window.
    fn shut_out(&self, _ip: IpAddr) {}
    /// Is the model that takes watermarks off there?
    fn wm_ready(&self) -> bool {
        false
    }
    /// A picture without its watermark, as a file's bytes ("jpg" or "png").
    fn wm_clean(&self, _im: &WmImage, _key: Option<[u8; 32]>, _stop: &dyn Fn() -> bool) -> Result<(Vec<u8>, &'static str), String> {
        Err("not here".into())
    }
    /// The user's notes for the phone (notes.rs).
    fn notes(&self) -> Result<crate::notes::PhoneNotes, String> {
        Err("not here".into())
    }
    /// The models Expand needs: (LaMa for "ai", Stable Diffusion for "hq").
    fn expand_models(&self) -> (bool, bool) {
        (false, false)
    }
    /// What's said when the model of this mode is missing, None when it's there.
    fn expand_missing(&self, _mode: &str) -> Option<String> {
        Some("not here".into())
    }
    /// nsfw creators are hidden here right now (SFW mode).
    fn sfw(&self) -> bool {
        false
    }
    /// The folder with the cropped covers.
    fn covers_dir(&self) -> Result<PathBuf, String> {
        Err("not here".into())
    }
    /// The phone changed something about the holo cards: tell the window.
    fn cards_changed(&self) {}
    /// The models for the holos: (subject, depth).
    fn mask_models(&self) -> (bool, bool) {
        (false, false)
    }
    /// A mask of a picture for its holo, as a PNG.
    fn mask(&self, _kind: crate::thumbs::MaskKind, _path: &str, _key: Option<[u8; 32]>) -> Result<Vec<u8>, String> {
        Err("not here".into())
    }
    /// The picture on its canvas with the border filled (crate::expand_picture).
    fn expand(&self, _img: &image::RgbaImage, _ask: &expand_phone::Ask, _report: &dyn Fn(&str, u32, u32)) -> Result<image::RgbaImage, String> {
        Err("not here".into())
    }
}

struct AppSource(AppHandle);

/// A new file, and the top folder its upload made (None = the folder was there).
type FileArrival = (PathBuf, Option<PathBuf>);
/// The original that got a version, and the version's id.
type VersionArrival = (PathBuf, i64);

/// One reward that got something from the phone (for the toast and its button).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ArrivedPlace {
    artist_id: i64,
    period_id: i64,
    reward_id: i64,
    creator: String,
    /// the month as MiColl shows it ("03.26")
    period: String,
    reward: String,
    files: usize,
    versions: usize,
}

#[derive(Serialize, Clone)]
struct PhoneUpload {
    files: usize,
    versions: usize,
    /// in the order they arrived
    places: Vec<ArrivedPlace>,
}

/// The reward a file is in (as MiColl indexed it).
fn file_place(conn: &rusqlite::Connection, file: &Path) -> Option<ArrivedPlace> {
    conn.query_row(
        "SELECT a.id, p.id, r.id, a.name, p.label, r.title FROM images i
         JOIN rewards r ON r.id = i.reward_id
         JOIN periods p ON p.id = r.period_id
         JOIN artists a ON a.id = p.artist_id
         WHERE i.file_path = ?1 COLLATE NOCASE LIMIT 1",
        [file.to_string_lossy()],
        |r| {
            Ok(ArrivedPlace {
                artist_id: r.get(0)?,
                period_id: r.get(1)?,
                reward_id: r.get(2)?,
                creator: r.get(3)?,
                period: r.get(4)?,
                reward: r.get(5)?,
                files: 0,
                versions: 0,
            })
        },
    )
    .ok()
}

/// One history row for a batch's files and one for its versions. Each item keeps what
/// undoing needs: the file (`to`), the folder the upload made (`from`), its reward
/// (`back`), and a creator the upload made (`into`); a version item its id.
fn log_arrivals(conn: &rusqlite::Connection, root: &Path, files: &[FileArrival], versions: &[VersionArrival]) {
    let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // the creator and the reward when the whole batch is one
    let common = |places: &[Option<ArrivedPlace>]| {
        let first = places.first().cloned().flatten();
        let one_creator = first.as_ref().filter(|f| places.iter().all(|p| p.as_ref().is_some_and(|p| p.artist_id == f.artist_id)));
        let one_reward = first.as_ref().filter(|f| places.iter().all(|p| p.as_ref().is_some_and(|p| p.reward_id == f.reward_id)));
        (one_creator.map(|f| f.creator.clone()), one_reward.map(|f| format!("{} › {}", f.period, f.reward)))
    };
    if !files.is_empty() {
        let places: Vec<Option<ArrivedPlace>> = files.iter().map(|(f, _)| file_place(conn, f)).collect();
        let items = files
            .iter()
            .zip(&places)
            .map(|((f, made), place)| {
                // the upload made the creator's own folder: a new creator
                let new_creator = made.as_ref().is_some_and(|m| m.parent() == Some(root));
                history::Item {
                    name: name_of(f),
                    to: Some(f.to_string_lossy().into_owned()),
                    from: made.as_ref().map(|m| m.to_string_lossy().into_owned()),
                    back: place.as_ref().map(|p| p.reward_id),
                    into: place.as_ref().filter(|_| new_creator).map(|p| p.artist_id),
                    ..Default::default()
                }
            })
            .collect();
        let (artist, place) = common(&places);
        history::log(conn, history::Entry { action: "phone", kind: "image", artist, place, files: history::Files::None, items });
    }
    if !versions.is_empty() {
        let places: Vec<Option<ArrivedPlace>> = versions.iter().map(|(o, _)| file_place(conn, o)).collect();
        let items = versions
            .iter()
            .zip(&places)
            .map(|((orig, id), place)| history::Item {
                name: name_of(orig),
                to: Some(orig.to_string_lossy().into_owned()),
                id: Some(*id),
                back: place.as_ref().map(|p| p.reward_id),
                ..Default::default()
            })
            .collect();
        let (artist, place) = common(&places);
        history::log(conn, history::Entry { action: "phone", kind: "version", artist, place, files: history::Files::None, items });
    }
}

/// Take back what the phone sent (from the history). Files go to the Recycle Bin, the
/// folders the upload made go when they're empty, the rewards are read again (a reward
/// that was there before stays, only emptied) and creators the upload made are removed
/// again. Versions are removed, their file goes to the Recycle Bin.
pub(crate) fn undo_phone(
    conn: &rusqlite::Connection,
    row: &history::Row,
    recycle: &dyn Fn(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let changed = |n: &str| format!("undo:changed:{n}");
    if row.kind == "version" {
        let mut files = Vec::new();
        for it in &row.items {
            let id = it.id.unwrap_or_default();
            let fp: Option<String> = conn
                .query_row("SELECT file_path FROM image_versions WHERE id = ?1", [id], |r| r.get(0))
                .ok();
            files.push((id, fp.ok_or_else(|| changed(&it.name))?));
        }
        for (id, fp) in files {
            if Path::new(&fp).exists() {
                recycle(Path::new(&fp)).map_err(|e| format!("undo:trash:{e}"))?;
            }
            db::delete_image_version(conn, id).map_err(map_err)?;
        }
        return Ok(());
    }

    // all still there, before anything moves
    for it in &row.items {
        if !it.to.as_deref().is_some_and(|t| Path::new(t).is_file()) {
            return Err(changed(&it.name));
        }
    }
    for it in &row.items {
        recycle(Path::new(it.to.as_deref().unwrap_or_default())).map_err(|e| format!("undo:trash:{e}"))?;
    }
    for made in row.items.iter().filter_map(|i| i.from.as_deref()) {
        remove_empty_dirs(Path::new(made));
    }
    let mut rewards: Vec<i64> = row.items.iter().filter_map(|i| i.back).collect();
    rewards.sort_unstable();
    rewards.dedup();
    for id in rewards {
        let folder: Option<String> = conn.query_row("SELECT folder_path FROM rewards WHERE id = ?1", [id], |r| r.get(0)).ok();
        match folder {
            // its folder went with the upload's folders: the reward goes too
            Some(f) if !Path::new(&f).exists() => db::delete_rewards(conn, &[id]).map_err(map_err)?,
            Some(_) => crate::reindex_rewards(conn, &[id])?,
            None => {}
        }
    }
    let mut made: Vec<i64> = row.items.iter().filter_map(|i| i.into).collect();
    made.sort_unstable();
    made.dedup();
    for artist_id in made {
        let left: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rewards r JOIN periods p ON r.period_id = p.id WHERE p.artist_id = ?1",
                [artist_id],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        if left == 0 {
            db::delete_artist(conn, artist_id).map_err(map_err)?;
        }
    }
    Ok(())
}

/// Remove a folder and the folders in it, but only when no file is left anywhere inside.
fn remove_empty_dirs(dir: &Path) {
    if !dir.is_dir() || walkdir::WalkDir::new(dir).into_iter().flatten().any(|e| !e.file_type().is_dir()) {
        return;
    }
    let mut dirs: Vec<PathBuf> = walkdir::WalkDir::new(dir).into_iter().flatten().map(|e| e.into_path()).collect();
    // deepest first
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for d in dirs {
        let _ = std::fs::remove_dir(&d);
    }
}

/// Which rewards the files are in now (after the re-read). Files MiColl didn't pick
/// up are only counted.
fn arrived_places(conn: &rusqlite::Connection, files: &[PathBuf], versions: &[PathBuf]) -> Vec<ArrivedPlace> {
    let mut out: Vec<ArrivedPlace> = Vec::new();
    let all = files.iter().map(|f| (f, true)).chain(versions.iter().map(|f| (f, false)));
    for (file, is_file) in all {
        let Some(found) = file_place(conn, file) else { continue };
        let i = match out.iter().position(|p| p.reward_id == found.reward_id) {
            Some(i) => i,
            None => {
                out.push(found);
                out.len() - 1
            }
        };
        if is_file {
            out[i].files += 1;
        } else {
            out[i].versions += 1;
        }
    }
    out
}

impl Source for AppSource {
    fn db(&self) -> &Db {
        self.0.state::<Db>().inner()
    }
    fn data_key(&self) -> Option<[u8; 32]> {
        session_key(&self.0.state::<DekState>())
    }
    fn cache(&self) -> Result<PathBuf, String> {
        app_cache(&self.0)
    }
    fn versions_dir(&self) -> Result<PathBuf, String> {
        Ok(crate::app_data(&self.0)?.join("versions"))
    }
    fn arrived(&self, creators: &[String], files: &[FileArrival], versions: &[VersionArrival]) {
        // the lock only for the DB work, not for the emit
        let places = {
            let conn = self.db().conn();
            if let Ok(root) = served_root(&conn) {
                crate::allow_asset_dir(&self.0, &root.to_string_lossy());
                for c in creators {
                    let _ = reindex_creator(&conn, &root, c);
                }
                let _ = db::repair_missing_previews(&conn);
                log_arrivals(&conn, &root, files, versions);
            }
            let paths: Vec<PathBuf> = files.iter().map(|(f, _)| f.clone()).collect();
            let origs: Vec<PathBuf> = versions.iter().map(|(o, _)| o.clone()).collect();
            arrived_places(&conn, &paths, &origs)
        };
        let _ = self.0.emit(
            "phone-upload",
            PhoneUpload { files: files.len(), versions: versions.len(), places },
        );
    }
    fn shut_out(&self, ip: IpAddr) {
        let _ = self.0.emit("phone-bridge-blocked", serde_json::json!({ "ip": ip.to_string(), "minutes": BLOCK_FOR.as_secs() / 60 }));
    }
    fn wm_ready(&self) -> bool {
        crate::app_data(&self.0).is_ok_and(|d| ai::model_ready(&d, ai::Model::Lama))
    }
    fn wm_clean(&self, im: &WmImage, key: Option<[u8; 32]>, stop: &dyn Fn() -> bool) -> Result<(Vec<u8>, &'static str), String> {
        crate::wm_clean_file(&crate::app_data(&self.0)?, im, key, stop)
    }
    fn notes(&self) -> Result<crate::notes::PhoneNotes, String> {
        let state = self.0.state::<crate::notes::NotesState>();
        crate::notes::phone_notes(self.db(), &state, self.data_key(), &crate::notes::WINDOWS)
    }
    fn sfw(&self) -> bool {
        crate::cards_sfw(false)
    }
    fn covers_dir(&self) -> Result<PathBuf, String> {
        crate::covers_dir(&self.0)
    }
    fn cards_changed(&self) {
        crate::cards_changed(&self.0);
    }
    fn mask_models(&self) -> (bool, bool) {
        crate::app_data(&self.0).map_or((false, false), |d| (ai::model_ready(&d, ai::Model::Isnet), ai::model_ready(&d, ai::Model::Depth)))
    }
    fn mask(&self, kind: crate::thumbs::MaskKind, path: &str, key: Option<[u8; 32]>) -> Result<Vec<u8>, String> {
        crate::phone_mask(&crate::app_data(&self.0)?, &self.cache()?, kind, path, key)
    }
    fn expand_models(&self) -> (bool, bool) {
        crate::app_data(&self.0).map_or((false, false), |d| (ai::model_ready(&d, ai::Model::Lama), ai::model_ready(&d, ai::Model::Sd15)))
    }
    fn expand_missing(&self, mode: &str) -> Option<String> {
        match crate::app_data(&self.0) {
            Ok(d) => crate::expand_model_missing(&d, mode).map(str::to_string),
            Err(e) => Some(e),
        }
    }
    fn expand(&self, img: &image::RgbaImage, ask: &expand_phone::Ask, report: &dyn Fn(&str, u32, u32)) -> Result<image::RgbaImage, String> {
        let data = crate::app_data(&self.0)?;
        crate::expand_picture(&data, img, ask.width, ask.height, ask.x, ask.y, &ask.mode, ask.seed, ask.people, report)
    }
}

/// Re-read one creator's folder, like F5 on the creator page. Their name in the
/// database is kept (the folder name can differ by characters Windows doesn't allow).
fn reindex_creator(conn: &rusqlite::Connection, root: &Path, folder: &str) -> Result<(), String> {
    let mut stmt = conn.prepare("SELECT name FROM artists").map_err(map_err)?;
    let names: Vec<String> = stmt.query_map([], |r| r.get(0)).map_err(map_err)?.flatten().collect();
    let name = names
        .into_iter()
        .find(|n| crate::sanitize_name(n).eq_ignore_ascii_case(folder))
        .unwrap_or_else(|| folder.to_string());
    let dir = root.join(folder);
    let plan = indexer::plan_artist_dir(conn, &dir.to_string_lossy(), None, &name).map_err(map_err)?;
    indexer::commit_with_progress(conn, &plan, None, &|_, _, _| {}).map_err(map_err)?;
    Ok(())
}

/// What arrived since MiColl last re-read (see SETTLE).
#[derive(Default)]
struct Pending {
    creators: HashSet<String>,
    files: Vec<FileArrival>,
    versions: Vec<VersionArrival>,
    last: Option<std::time::Instant>,
    /// a thread waits to hand it over
    waiting: bool,
}

/// The different wrong keys one device tried (see MISS_LIMIT).
#[derive(Default)]
struct Misses {
    keys: HashSet<String>,
    since: Option<Instant>,
    /// shut out until then
    until: Option<Instant>,
}

/// What the server threads share.
struct Shared {
    src: Box<dyn Source>,
    key: RwLock<String>,
    pending: Mutex<Pending>,
    misses: Mutex<HashMap<IpAddr, Misses>>,
    /// public networks the user allowed (TRUSTED_SETTING)
    trusted: RwLock<HashSet<String>>,
    /// the watermark jobs
    wm: Arc<wm_phone::Jobs>,
    /// the expand jobs
    expand: Arc<expand_phone::Jobs>,
}

impl Shared {
    fn new(src: Box<dyn Source>, key: String, trusted: HashSet<String>) -> Self {
        Shared {
            src,
            key: RwLock::new(key),
            pending: Mutex::new(Pending::default()),
            misses: Mutex::new(HashMap::new()),
            trusted: RwLock::new(trusted),
            wm: Arc::default(),
            expand: Arc::default(),
        }
    }

    /// Is this device shut out right now?
    fn shut_out(&self, ip: IpAddr) -> bool {
        let Ok(mut m) = self.misses.lock() else { return false };
        match m.get(&ip).and_then(|x| x.until) {
            Some(t) if t > Instant::now() => true,
            Some(_) => {
                m.remove(&ip);
                false
            }
            None => false,
        }
    }

    /// A wrong key from this device. true = that was one too many, it's shut out now.
    fn wrong_key(&self, ip: IpAddr, key: &str) -> bool {
        let Ok(mut m) = self.misses.lock() else { return false };
        let now = Instant::now();
        let fresh = |s: Option<Instant>| s.is_some_and(|s| now.duration_since(s) < MISS_WINDOW);
        if m.len() > 1000 {
            m.retain(|_, x| x.until.is_some_and(|t| t > now) || fresh(x.since));
        }
        let e = m.entry(ip).or_default();
        if !fresh(e.since) {
            e.keys.clear();
            e.since = Some(now);
        }
        e.keys.insert(key.chars().take(32).collect());
        if e.keys.len() < MISS_LIMIT {
            return false;
        }
        *e = Misses { until: Some(now + BLOCK_FOR), ..Misses::default() };
        true
    }

    /// Is this device on a public network the user didn't allow?
    fn on_closed_network(&self, ip: IpAddr) -> bool {
        let IpAddr::V4(ip) = ip else { return false };
        if ip.is_loopback() {
            return false;
        }
        let Ok(trusted) = self.trusted.read() else { return false };
        let addrs = net_addrs(false);
        let shut = closed(&addrs, &trusted).any(|a| same_subnet(a.ip, ip, a.prefix));
        shut
    }
}

/// Note an arrival (a new file, or the original that got a version). Once the phone
/// is quiet for SETTLE, MiColl re-reads the creators once (not once per file).
fn note_arrival(sh: &Arc<Shared>, creator: Option<&str>, file: Option<FileArrival>, version: Option<VersionArrival>) {
    let Ok(mut p) = sh.pending.lock() else { return };
    p.creators.extend(creator.map(str::to_string));
    p.files.extend(file);
    p.versions.extend(version);
    p.last = Some(std::time::Instant::now());
    if p.waiting {
        return;
    }
    p.waiting = true;
    let sh = sh.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(SETTLE / 3);
        let done = {
            let Ok(mut p) = sh.pending.lock() else { return };
            if p.last.is_some_and(|t| t.elapsed() < SETTLE) {
                continue;
            }
            p.waiting = false;
            let creators: Vec<String> = p.creators.drain().collect();
            (creators, std::mem::take(&mut p.files), std::mem::take(&mut p.versions))
        };
        sh.src.arrived(&done.0, &done.1, &done.2);
        return;
    });
}

#[derive(Default)]
pub struct BridgeInner {
    server: Option<Arc<tiny_http::Server>>,
    shared: Option<Arc<Shared>>,
}
pub type BridgeState = Mutex<BridgeInner>;

/// The served folder: <collection_root>\MiColl.
fn served_root(conn: &rusqlite::Connection) -> Result<PathBuf, String> {
    let col = db::get_setting(conn, "collection_root")
        .map_err(map_err)?
        .filter(|s| !s.trim().is_empty())
        .ok_or("Choose a collection folder first (Library → Managed collection).")?;
    let dir = Path::new(&col).join("MiColl");
    if !dir.is_dir() {
        return Err("The collection folder has no creators yet.".into());
    }
    Ok(dir)
}

/// A path from the phone, relative to the root: only plain parts (no .., drive
/// letters, absolute paths, streams or device names, see organize::is_plain_name), and only inside creator folders (not the graveyard,
/// "." or "_" folders, the same ones the gallery leaves out).
fn safe_path(root: &Path, token: &str) -> Option<PathBuf> {
    let token = token.replace('\\', "/");
    let rel = Path::new(&token);
    let mut out = root.to_path_buf();
    for (i, c) in rel.components().enumerate() {
        let Component::Normal(part) = c else { return None };
        let part_s = part.to_str()?;
        // also no "a.jpg:x" (a hidden stream), "name." or a device name (CON, nul.txt)
        if part_s.starts_with('.') || !crate::organize::is_plain_name(part_s) || (i == 0 && !is_artist_dir(Path::new(part_s))) {
            return None;
        }
        out.push(part);
    }
    (out != root).then_some(out)
}

/// readable_place, on the MiSD disk when it was moved there.
fn readable_path(root: &Path, token: &str, moved: &LazySd) -> Option<PathBuf> {
    let p = readable_place(root, token)?;
    Some(if p.exists() { p } else { moved.get().real(p) })
}

/// safe_path, or the same one level down in the graveyard. For reading only, nothing
/// is uploaded into the graveyard.
fn readable_place(root: &Path, token: &str) -> Option<PathBuf> {
    safe_path(root, token).or_else(|| {
        let token = token.replace('\\', "/");
        let (first, rest) = token.split_once('/')?;
        if !first.eq_ignore_ascii_case(indexer::GRAVEYARD_DIR) {
            return None;
        }
        safe_path(&root.join(indexer::GRAVEYARD_DIR), rest)
    })
}

fn query_param(url: &str, key: &str) -> Option<String> {
    let q = url.split_once('?')?.1;
    q.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| urlencoding::decode(v).map(|s| s.into_owned()).unwrap_or_else(|_| v.to_string()))
    })
}

/// Headers only take plain ascii, anything else is dropped (a non-ascii value would
/// panic in tiny_http).
fn header(name: &str, value: &str) -> tiny_http::Header {
    let clean: String = value.chars().filter(|c| c.is_ascii() && !c.is_ascii_control()).collect();
    tiny_http::Header::from_bytes(name.as_bytes(), clean.as_bytes())
        .unwrap_or_else(|_| tiny_http::Header::from_bytes(name.as_bytes(), &b""[..]).expect("ascii header name"))
}

/// Same length and same bytes, without stopping at the first difference.
fn same_key(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

fn cors() -> tiny_http::Header {
    header("Access-Control-Allow-Origin", "*")
}

fn fail(req: tiny_http::Request, code: u16, msg: &str) {
    let _ = req.respond(tiny_http::Response::from_string(msg).with_status_code(code).with_header(cors()));
}

fn json(req: tiny_http::Request, code: u16, body: &serde_json::Value) {
    let _ = req.respond(
        tiny_http::Response::from_string(body.to_string())
            .with_status_code(code)
            .with_header(header("Content-Type", "application/json; charset=utf-8"))
            .with_header(cors()),
    );
}

/// Requests that carry a file (or read whole ones to compare them). Not what the phone
/// asks by itself while it's only connected (ping, gallery, thumbnails): that would never
/// let the PC sleep.
fn moves_files(route: &str) -> bool {
    matches!(
        route,
        "/api/file" | "/api/version-file" | "/api/versions" | "/api/upload" | "/api/version" | "/api/check" | "/api/wm/file" | "/api/expand/job" | "/api/expand/file"
    )
}

fn handle(req: tiny_http::Request, sh: &Arc<Shared>) {
    let url = req.url().to_string();
    let path = url.split('?').next().unwrap_or("/");

    let ip = req.remote_addr().map(|a| a.ip());
    if let Some(ip) = ip {
        if sh.shut_out(ip) {
            return fail(req, 429, "too many wrong pairing keys, try again in a few minutes");
        }
        if sh.on_closed_network(ip) {
            return fail(req, 403, "MiColl doesn't answer on public networks, see Settings > Phone app on the PC");
        }
    }

    // /k/<key>/api/... , anything else gets nothing
    let given = path.strip_prefix("/k/").map(|rest| rest.split_once('/').unwrap_or((rest, "")));
    let route = given.and_then(|(key, route)| {
        let ok = sh.key.read().map(|k| same_key(key, &k)).unwrap_or(false);
        ok.then(|| format!("/{route}"))
    });
    let Some(route) = route else {
        if let Some(ip) = ip.filter(|ip| sh.wrong_key(*ip, given.map_or("", |g| g.0))) {
            sh.src.shut_out(ip);
        }
        return fail(req, 401, "pairing key missing or wrong, scan the QR code in MiColl again");
    };
    // until the file is through, and the idle time starts over then: a download is one
    // request after the other
    let _awake = moves_files(&route).then(|| crate::awake::hold("phone transfer"));

    let served = served_root(&sh.src.db().conn());
    let root = match served {
        Ok(r) => r,
        Err(e) => return fail(req, 503, &e),
    };
    let key = sh.src.data_key();
    let meta = || { let c = sh.src.db().conn(); load_meta(&c) }.unwrap_or_default();
    // rewards on the MiSD disk, read only when a request needs them
    let moved = LazySd::new(|| load_moved(sh, &root));

    match route.as_str() {
        // expand: the phone may have pictures expanded here (/api/expand), cards: holo cards
        // are there (/api/cards)
        "/api/ping" => json(req, 200, &serde_json::json!({ "app": "micoll-bridge", "ok": true, "host": "micoll", "expand": 1, "cards": 1 })),
        // scanned fresh each time, so moves and renames in MiColl show up right away
        "/api/gallery" => {
            let view = moved.get();
            let custom = { let c = sh.src.db().conn(); CustomView::load(&c) };
            let mut artists = scan(&root, view, &custom);
            let counts = { let c = sh.src.db().conn(); version_counts(&c, view) }.unwrap_or_default();
            if !counts.is_empty() {
                let images = artists
                    .iter_mut()
                    .flat_map(|a| &mut a.platforms)
                    .flat_map(|p| &mut p.months)
                    .flat_map(|m| &mut m.rewards)
                    .flat_map(|r| &mut r.images);
                for im in images {
                    let full = im.path.split('/').fold(root.clone(), |p, part| p.join(part));
                    if let Some(v) = counts.get(&path_key(&full)) {
                        im.versions = Some(v.count);
                        im.clean_version = v.clean;
                    }
                }
            }
            let meta = meta();
            let pins = { let c = sh.src.db().conn(); pinned_names(&c) };
            let hidden = { let c = sh.src.db().conn(); hidden_names(&c) };
            for a in &mut artists {
                a.pinned = pins.contains(&a.name.to_lowercase());
                a.hidden = hidden.contains(&a.name.to_lowercase());
                if let Some(m) = meta.get(&a.name.to_lowercase()).cloned() {
                    a.kind = m.kind;
                    a.tag = m.tag;
                    a.tags = m.tags;
                    a.links = m.links;
                    a.notes = m.notes;
                    a.aliases = m.aliases;
                    a.verified = m.verified;
                    a.no_dates = m.no_dates;
                    a.tiers = m.tiers;
                    a.tier_list = m.tier_list;
                }
            }
            // each reward's tier and notes, by its folder
            let tiers = { let c = sh.src.db().conn(); reward_texts(&c, "tier", view) }.unwrap_or_default();
            let notes = { let c = sh.src.db().conn(); reward_texts(&c, "notes", view) }.unwrap_or_default();
            if !tiers.is_empty() || !notes.is_empty() {
                let rewards = artists
                    .iter_mut()
                    .flat_map(|a| &mut a.platforms)
                    .flat_map(|p| &mut p.months)
                    .flat_map(|m| &mut m.rewards);
                for r in rewards {
                    let full = path_key(&r.folder_path.split('/').fold(root.clone(), |p, part| p.join(part)));
                    r.tier = tiers.get(&full).cloned();
                    r.notes = notes.get(&full).cloned();
                }
            }
            // extras: MiColl's rewards can sit deeper (Extra/Sketches), so a folder counts
            // when everything MiColl has in it is an extra; the pictures right in the
            // month folder only by that folder itself
            let extras = { let c = sh.src.db().conn(); reward_extras(&c, view) }.unwrap_or_default();
            if extras.values().any(|e| *e) {
                let folder_key = |folder: &str| path_key(&folder.split('/').fold(root.clone(), |p, part| p.join(part)));
                for m in artists.iter_mut().flat_map(|a| &mut a.platforms).flat_map(|p| &mut p.months) {
                    for r in &mut m.rewards {
                        let deep = r.folder_path != m.folder_path;
                        r.extra = all_extra(&extras, &folder_key(&r.folder_path), deep);
                    }
                }
            }
            // the covers picked by hand, also as the shown cover
            let covers = { let c = sh.src.db().conn(); chosen_covers(&c, view) }.unwrap_or_default();
            let numbers = { let c = sh.src.db().conn(); period_numbers(&c, view) }.unwrap_or_default();
            let pick = |map: &HashMap<String, String>, key: &str| map.get(key).and_then(|abs| rel_inside(&root, view, Path::new(abs)));
            let own = |map: &HashMap<String, String>, key: &str| map.get(key).and_then(|abs| own_cover_file(&root, view, abs)).map(|(_, size)| size);
            let folder_key = |folder: &str| path_key(&folder.split('/').fold(root.clone(), |p, part| p.join(part)));
            for a in &mut artists {
                if let Some(r) = pick(&covers.artists, &a.name.to_lowercase()) {
                    a.preview_path = r.clone();
                    a.chosen_cover = Some(r);
                }
                for m in a.platforms.iter_mut().flat_map(|p| &mut p.months) {
                    let key = folder_key(&m.folder_path);
                    if let Some(r) = pick(&covers.periods, &key) {
                        m.cover_image = Some(r.clone());
                        m.chosen_cover = Some(r);
                    }
                    m.own_cover = own(&covers.periods, &key);
                    m.number = numbers.get(&key).copied();
                    for rw in &mut m.rewards {
                        let key = folder_key(&rw.folder_path);
                        if let Some(r) = pick(&covers.rewards, &key) {
                            rw.cover = r.clone();
                            rw.chosen_cover = Some(r);
                        }
                        rw.own_cover = own(&covers.rewards, &key);
                    }
                }
            }
            // the subfolder order picked in the viewer, per reward and per creator
            let orders = { let c = sh.src.db().conn(); folder_orders(&c, view) }.unwrap_or_default();
            if !orders.rewards.is_empty() || !orders.artists.is_empty() {
                for a in &mut artists {
                    a.folder_order = orders.artists.get(&a.name.to_lowercase()).cloned();
                    for rw in a.platforms.iter_mut().flat_map(|p| &mut p.months).flat_map(|m| &mut m.rewards) {
                        rw.folder_order = orders.rewards.get(&folder_key(&rw.folder_path)).cloned();
                    }
                }
            }
            json(req, 200, &serde_json::to_value(&artists).unwrap_or_default());
        }
        // a creator's own card image, when it's outside the collection (app data)
        "/api/card-image" => {
            let Some(name) = query_param(&url, "a") else {
                return fail(req, 400, "no creator");
            };
            let found: Option<String> = sh
                .src
                .db()
                .conn()
                .query_row(
                    "SELECT preview_image FROM artists WHERE lower(name) = lower(?1) AND preview_image <> ''",
                    [name.trim()],
                    |r| r.get(0),
                )
                .ok()
                .flatten();
            let inside = |f: &Path| rel_inside(&root, moved.get(), &moved.get().old_place(f)).is_some();
            match found.map(PathBuf::from).filter(|f| f.is_file() && !inside(f)) {
                Some(f) => serve_file(req, &f, key),
                None => fail(req, 404, "no card image"),
            }
        }
        // a month's or reward's picked cover when it's outside the collection (a crop in
        // covers/), by the folder as the gallery names it; the month is looked up first
        "/api/own-cover" => {
            // the folder as the phone names it, the maps are by the old place too
            let Some(folder) = query_param(&url, "f").and_then(|f| readable_place(&root, &f)) else {
                return fail(req, 400, "bad folder");
            };
            let view = moved.get();
            let covers = { let c = sh.src.db().conn(); chosen_covers(&c, view) }.unwrap_or_default();
            let want = path_key(&folder);
            let found = [&covers.periods, &covers.rewards]
                .into_iter()
                .find_map(|map| map.get(&want).and_then(|abs| own_cover_file(&root, view, abs)));
            match found {
                Some((f, _)) => serve_file(req, &f, key),
                None => fail(req, 404, "no own cover"),
            }
        }
        // the templates applied in MiColl, the stored file as it is (the phone checks
        // the signature itself)
        "/api/templates" => {
            let found = { let c = sh.src.db().conn(); applied_templates(&c) };
            match found {
                Ok(t) => json(req, 200, &serde_json::to_value(t).unwrap_or_default()),
                Err(e) => fail(req, 500, &e),
            }
        }
        // the creator details by lowercased name (the phone copies them on download)
        "/api/meta" => json(req, 200, &serde_json::to_value(meta()).unwrap_or_default()),
        // the gallery is always scanned fresh, nothing to do
        "/api/rescan" => json(req, 200, &serde_json::json!({ "ok": true })),
        "/api/thumb" => {
            let Some(full) = query_param(&url, "p").and_then(|p| readable_path(&root, &p, &moved)) else {
                return fail(req, 400, "bad path");
            };
            if !full.is_file() {
                return fail(req, 404, "not found");
            }
            if key.is_none() && crypto::file_is_encrypted(&full) {
                return fail(req, 503, "MiColl is locked");
            }
            // a few sizes only, every size is a file in the thumbnail cache
            let asked: u32 = query_param(&url, "s").and_then(|s| s.parse().ok()).unwrap_or(512);
            let size = [256, 512, 1024].into_iter().find(|s| *s >= asked).unwrap_or(1024);
            let jpeg = sh
                .src
                .cache()
                .and_then(|cache| crate::thumbs::thumb_jpeg(&cache, &full.to_string_lossy(), size, key));
            match jpeg {
                Ok(bytes) => {
                    let _ = req.respond(
                        tiny_http::Response::from_data(bytes)
                            .with_header(header("Content-Type", "image/jpeg"))
                            .with_header(header("Cache-Control", "public, max-age=86400"))
                            .with_header(cors()),
                    );
                }
                Err(_) => fail(req, 500, "thumb error"),
            }
        }
        "/api/file" => {
            let Some(full) = query_param(&url, "p").and_then(|p| readable_path(&root, &p, &moved)) else {
                return fail(req, 400, "bad path");
            };
            if !full.is_file() {
                return fail(req, 404, "not found");
            }
            let download = phone_download(&req);
            if send_file(req, &full, key) && download {
                sent_to_phone(sh);
            }
        }
        "/api/upload" => upload(req, sh, &root, &url, &moved),
        "/api/version" => add_version(req, sh, &root, &url, &moved),
        "/api/check" => check(req, sh, &root, &moved),
        "/api/versions" => {
            let Some(full) = query_param(&url, "p").and_then(|p| readable_path(&root, &p, &moved)) else {
                return fail(req, 400, "bad path");
            };
            let Some(orig) = full.is_file().then(|| known_original(sh, &full)).flatten() else {
                return fail(req, 404, "MiColl doesn't know this picture");
            };
            let found = { let c = sh.src.db().conn(); db::list_image_versions(&c, &orig).map_err(map_err) };
            let (versions, active) = match found {
                Ok(v) => v,
                Err(e) => return fail(req, 500, &e),
            };
            if key.is_none() && versions.iter().any(|v| crypto::file_is_encrypted(Path::new(&v.file_path))) {
                return fail(req, 503, "MiColl is locked");
            }
            // checksum and size of exactly the bytes /api/version-file sends
            let list: Vec<serde_json::Value> = versions
                .iter()
                .filter_map(|v| {
                    let (sha256, size) = content_hash_size(Path::new(&v.file_path), key)?;
                    Some(serde_json::json!({
                        "id": v.id, "label": v.label, "createdAt": v.created_at, "sha256": sha256, "size": size,
                    }))
                })
                .collect();
            json(req, 200, &serde_json::json!({ "list": list, "active": active }));
        }
        "/api/version-file" => {
            let id: Option<i64> = query_param(&url, "id").and_then(|s| s.parse().ok());
            let file: Option<String> = id.and_then(|id| {
                sh.src.db().conn().query_row("SELECT file_path FROM image_versions WHERE id = ?1", [id], |r| r.get(0)).ok()
            });
            match file.map(PathBuf::from).filter(|f| f.is_file()) {
                Some(f) => {
                    let download = phone_download(&req);
                    if send_file(req, &f, key) && download {
                        sent_to_phone(sh);
                    }
                }
                None => fail(req, 404, "no such version"),
            }
        }
        // the user's own notes: the normal ones readable, the locked ones sealed (the phone
        // opens them with the notes password itself, it never comes here)
        "/api/notes" => match sh.src.notes() {
            Ok(n) => json(req, 200, &serde_json::to_value(n).unwrap_or_default()),
            Err(e) => fail(req, 500, &e),
        },
        "/api/wm" => json(req, 200, &serde_json::json!({ "ready": sh.src.wm_ready() })),
        "/api/wm/scan" => wm_scan(req, sh, &root, &moved),
        "/api/wm/job" => match query_param(&url, "id").and_then(|id| sh.wm.get(&id)) {
            Some(job) => json(req, 200, &job.report()),
            None => fail(req, 410, "this search is gone"),
        },
        "/api/wm/file" => wm_file(req, sh, &url),
        "/api/wm/close" => {
            if *req.method() != tiny_http::Method::Post {
                return fail(req, 405, "use POST");
            }
            if let Some(id) = query_param(&url, "id") {
                sh.wm.close(&id);
            }
            json(req, 200, &serde_json::json!({ "ok": true }))
        }
        r if r == "/api/cards" || r.starts_with("/api/cards/") => cards_route(req, sh, &root, &moved, r, &url),
        "/api/expand" => {
            let (ai, hq) = sh.src.expand_models();
            json(req, 200, &serde_json::json!({ "ai": ai, "hq": ai && hq }))
        }
        "/api/expand/job" if *req.method() == tiny_http::Method::Post => expand_start(req, sh, &url),
        "/api/expand/job" => match query_param(&url, "id").and_then(|id| sh.expand.get(&id)) {
            Some(job) => json(req, 200, &job.report()),
            None => fail(req, 410, "this expand is gone"),
        },
        "/api/expand/file" => expand_file(req, sh, &url),
        "/api/expand/close" => {
            if *req.method() != tiny_http::Method::Post {
                return fail(req, 405, "use POST");
            }
            if let Some(id) = query_param(&url, "id") {
                sh.expand.close(&id);
            }
            json(req, 200, &serde_json::json!({ "ok": true }))
        }
        _ => fail(req, 404, "not found"),
    }
}

/* ---- holo cards for the phone ------------------------------------------- */

/// What the phone sends about its cards.
#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct CardsAsk {
    /// the phone's own name, it keeps it
    phone: String,
    /// so many closed packs it wants to have
    want: usize,
    /// its theme, that one's foil comes a bit more often
    theme: String,
    sfw: bool,
    /// the closed packs it opened (their codes)
    opened: Vec<String>,
    /// cards that show another of their foils now
    foils: HashMap<String, String>,
    /// cards that became a favourite card or aren't one anymore, in that order
    favs: Vec<(String, bool)>,
    on: bool,
    card: String,
    foil: String,
    /// a picture as the gallery names it
    path: String,
    slot: Option<i64>,
    /// the press: "start" or "collect"
    #[serde(rename = "do")]
    what: String,
}

/// A name the phone made up: letters, digits, "-" and "_".
fn phone_name(s: &str) -> bool {
    (8..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Everything under /api/cards. Pictures are named like in the gallery (null when the phone
/// doesn't get them there), a card's picture comes by the card's id.
fn cards_route(mut req: tiny_http::Request, sh: &Arc<Shared>, root: &Path, moved: &LazySd, route: &str, url: &str) {
    use crate::cards;
    let posts = matches!(route, "/api/cards/sync" | "/api/cards/polish" | "/api/cards/foil" | "/api/cards/fav" | "/api/cards/wish" | "/api/cards/unwish" | "/api/cards/press");
    if posts != (*req.method() == tiny_http::Method::Post) {
        return fail(req, 405, if posts { "use POST" } else { "use GET" });
    }
    let mut ask = CardsAsk { sfw: query_param(url, "sfw").as_deref() == Some("1"), ..Default::default() };
    if posts {
        let mut body = Vec::new();
        if req.as_reader().take(1024 * 1024 + 1).read_to_end(&mut body).is_err() || body.len() > 1024 * 1024 {
            return fail(req, 413, "too much at once");
        }
        ask = match serde_json::from_slice(&body) {
            Ok(a) => a,
            Err(e) => return fail(req, 400, &e.to_string()),
        };
    } else {
        ask.phone = query_param(url, "phone").unwrap_or_default();
    }
    let key = sh.src.data_key();
    let sfw = ask.sfw || sh.src.sfw();
    let view = moved.get();
    // a file as the gallery names it
    let rel = |p: &str| rel_inside(root, view, &view.old_place(Path::new(p)));

    match route {
        "/api/cards/image" => {
            let file = query_param(url, "id").and_then(|id| cards::picture_of(&sh.src.db().conn(), &id).ok().flatten());
            let Some(file) = file.map(PathBuf::from).filter(|f| f.is_file()) else {
                return fail(req, 404, "this picture isn't there");
            };
            if key.is_none() && crypto::file_is_encrypted(&file) {
                return fail(req, 503, "MiColl is locked");
            }
            let Some(size) = query_param(url, "s").and_then(|s| s.parse::<u32>().ok()) else {
                return serve_file(req, &file, key);
            };
            let size = [256, 512, 1024].into_iter().find(|s| *s >= size).unwrap_or(1024);
            let made = sh.src.cache().and_then(|c| crate::thumbs::thumb_jpeg(&c, &file.to_string_lossy(), size, key));
            return match made {
                Ok(jpeg) => card_bytes(req, jpeg, "image/jpeg"),
                Err(_) => fail(req, 500, "the picture can't be read"),
            };
        }
        "/api/cards/mask" => {
            use crate::thumbs::MaskKind;
            let ready = sh.src.mask_models();
            let (kind, ready) = match query_param(url, "kind").as_deref() {
                Some("subject") => (MaskKind::Subject, ready.0),
                Some("depth") => (MaskKind::Depth, ready.1),
                _ => return fail(req, 400, "kind is subject or depth"),
            };
            let file = query_param(url, "id").and_then(|id| cards::picture_of(&sh.src.db().conn(), &id).ok().flatten());
            let Some(file) = file.filter(|f| Path::new(f).is_file()) else {
                return fail(req, 404, "this picture isn't there");
            };
            if key.is_none() && crypto::file_is_encrypted(Path::new(&file)) {
                return fail(req, 503, "MiColl is locked");
            }
            if !ready {
                return fail(req, 424, "the model isn't there");
            }
            // one at a time, the other server threads stay free
            static ONE: Mutex<()> = Mutex::new(());
            let one = match ONE.try_lock() {
                Ok(g) => g,
                Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => return fail(req, 429, "another mask is being made"),
            };
            let made = sh.src.mask(kind, &file, key);
            drop(one);
            return match made {
                Ok(png) => card_bytes(req, png, "image/png"),
                Err(_) => fail(req, 500, "the mask couldn't be made"),
            };
        }
        _ => {}
    }

    // the rest is all in the database
    let out: Result<serde_json::Value, (u16, String)> = (|| {
        let db = |e: rusqlite::Error| (500, e.to_string());
        let no = |e: String| (409, e);
        let conn = sh.src.db().conn();
        let on = crate::luck::cards_on(&conn).map_err(db)?;
        // (what it opened counts in any case)
        if !on && route != "/api/cards/sync" {
            return Ok(serde_json::json!({ "on": false }));
        }
        let card = |c: &cards::Card| {
            let mut v = serde_json::to_value(c).unwrap_or_default();
            v["path"] = serde_json::json!(rel(&c.path));
            v
        };
        let state = |conn: &rusqlite::Connection| -> Result<serde_json::Value, (u16, String)> {
            let covers = sh.src.covers_dir().unwrap_or_default();
            let s = cards::status(conn, cards::today(conn).map_err(db)?, sfw, &covers).map_err(db)?;
            let (subject, depth) = sh.src.mask_models();
            let mut v = serde_json::to_value(&s).unwrap_or_default();
            // the packs that lie open on the PC are the PC's
            v["pending"] = serde_json::json!(s.pending.len());
            for (i, w) in s.wishes.iter().enumerate() {
                v["wishes"][i]["path"] = serde_json::json!(rel(&w.path));
                if let Some(o) = v["wishes"][i].as_object_mut() {
                    o.remove("also");
                }
            }
            v["on"] = true.into();
            v["masks"] = serde_json::json!({ "subject": subject, "depth": depth });
            Ok(v)
        };
        match route {
            "/api/cards" => state(&conn),
            "/api/cards/sync" => {
                if !phone_name(&ask.phone) {
                    return Err((400, "phone is missing".into()));
                }
                let mut opened = 0;
                for code in &ask.opened {
                    opened += cards::opened_on_phone(&conn, &ask.phone, code).map_err(db)? as usize;
                }
                if opened > 0 {
                    crate::achievements::check_cards(&conn);
                }
                for (id, foil) in &ask.foils {
                    // (a card that's gone, or the foil never was there: nothing to do)
                    let _ = cards::show_foil(&conn, id, foil);
                }
                for (id, on) in &ask.favs {
                    let _ = cards::set_fav(&conn, id, *on);
                }
                if !on {
                    return Ok(serde_json::json!({ "on": false, "opened": opened, "packs": [] }));
                }
                crate::achievements::pay_packs(&conn).map_err(db)?;
                let at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as i64);
                let today = cards::today(&conn).map_err(db)?;
                let theme = cards::theme_foil(&ask.theme);
                cards::give_phone(&conn, key, today, at, sfw, theme, &ask.phone, ask.want, &mut rand::thread_rng()).map_err(db)?;
                let packs: Vec<serde_json::Value> = cards::on_phone(&conn, sfw, &ask.phone)
                    .map_err(db)?
                    .iter()
                    .map(|(code, p)| serde_json::json!({ "code": code, "polish": p.polish, "cards": p.cards.iter().map(card).collect::<Vec<_>>() }))
                    .collect();
                Ok(serde_json::json!({ "on": true, "opened": opened, "packs": packs, "status": state(&conn)? }))
            }
            "/api/cards/mine" => {
                let mine = cards::mine(&conn, sfw).map_err(db)?;
                let favs = cards::favs(&conn).map_err(db)?;
                Ok(serde_json::json!({ "on": true, "cards": mine.iter().map(card).collect::<Vec<_>>(), "favs": favs }))
            }
            "/api/cards/shining" => {
                let covers = sh.src.covers_dir().unwrap_or_default();
                let shine = cards::shining(&conn, &covers).map_err(db)?;
                let own = own_covers(&conn, root, view).map_err(db)?;
                let mut list = Vec::new();
                for s in &shine {
                    let more = serde_json::json!({ "card": s.card, "foil": s.foil, "foils": s.foils });
                    let mut add = |name: &str, value: String| {
                        let mut v = more.clone();
                        v[name] = value.into();
                        list.push(v);
                    };
                    if let Some(p) = rel(&s.path) {
                        add("path", p);
                    } else {
                        for (name, value) in own.get(&path_key(Path::new(&s.path))).into_iter().flatten() {
                            add(name, value.clone());
                        }
                    }
                }
                Ok(serde_json::json!({ "on": true, "files": list }))
            }
            "/api/cards/album" => match query_param(url, "c") {
                None => {
                    let names: HashMap<i64, String> = conn
                        .prepare("SELECT id, name FROM artists")
                        .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
                        .map_err(db)?;
                    let pages: Vec<serde_json::Value> = cards::album(&conn, sfw)
                        .map_err(db)?
                        .iter()
                        .map(|p| {
                            let mut v = serde_json::to_value(p).unwrap_or_default();
                            v["name"] = serde_json::json!(names.get(&p.creator));
                            v
                        })
                        .collect();
                    Ok(serde_json::json!({ "on": true, "pages": pages }))
                }
                Some(c) => {
                    let places = cards::album_page(&conn, c.parse().unwrap_or(-1), sfw).map_err(db)?;
                    let places: Vec<serde_json::Value> = places
                        .iter()
                        .map(|p| {
                            let mut v = serde_json::to_value(p).unwrap_or_default();
                            let path = rel(&p.path);
                            v["path"] = serde_json::json!(path);
                            if p.card.is_some() {
                                v["card"]["path"] = serde_json::json!(path);
                            }
                            v
                        })
                        .collect();
                    Ok(serde_json::json!({ "on": true, "places": places }))
                }
            },
            "/api/cards/polish" => {
                let foil = cards::polish(&conn, &ask.card, &mut rand::thread_rng()).map_err(no)?;
                crate::achievements::check_cards(&conn);
                Ok(serde_json::json!({ "foil": foil, "status": state(&conn)? }))
            }
            "/api/cards/foil" => {
                cards::show_foil(&conn, &ask.card, &ask.foil).map_err(no)?;
                Ok(serde_json::json!({ "ok": true }))
            }
            "/api/cards/fav" => {
                cards::set_fav(&conn, &ask.card, ask.on).map_err(no)?;
                Ok(serde_json::json!({ "favs": cards::favs(&conn).map_err(db)? }))
            }
            "/api/cards/wish" => {
                let Some(full) = readable_path(root, &ask.path, moved) else { return Err((400, "bad path".into())) };
                // (as the library writes it)
                let listed: Option<String> = conn
                    .query_row("SELECT file_path FROM images WHERE lower(file_path) = lower(?1) LIMIT 1", [full.to_string_lossy()], |r| r.get(0))
                    .ok();
                let path = listed.unwrap_or_else(|| full.to_string_lossy().into_owned());
                let slot = cards::wish(&conn, key, &path, ask.slot, sfw).map_err(no)?;
                Ok(serde_json::json!({ "slot": slot, "status": state(&conn)? }))
            }
            "/api/cards/unwish" => {
                cards::unwish(&conn, ask.slot.unwrap_or(-1)).map_err(db)?;
                Ok(serde_json::json!({ "status": state(&conn)? }))
            }
            "/api/cards/press" => {
                let got = match ask.what.as_str() {
                    "start" => crate::press::start(&conn).map(|_| false),
                    "collect" => crate::press::collect(&conn),
                    _ => return Err((400, "do is start or collect".into())),
                }
                .map_err(db)?;
                Ok(serde_json::json!({ "collected": got, "status": state(&conn)? }))
            }
            _ => Err((404, "not found".into())),
        }
    })();
    match out {
        Ok(v) => {
            if posts {
                sh.src.cards_changed();
            }
            json(req, 200, &v)
        }
        // (the phone never sees where files are on the PC)
        Err((_, e)) if e.contains(['\\', '/']) => fail(req, 500, "that didn't work"),
        Err((code, e)) => fail(req, code, &e),
    }
}

/// The covers outside the collection (crops), by path_key: whose they are, a creator's by
/// name, a month's or reward's by its folder as the gallery names it.
fn own_covers(conn: &rusqlite::Connection, root: &Path, moved: &SdView) -> rusqlite::Result<HashMap<String, Vec<(&'static str, String)>>> {
    let mut out: HashMap<String, Vec<(&'static str, String)>> = HashMap::new();
    for (name, sql) in [
        ("creator", "SELECT preview_image, name FROM artists WHERE preview_image <> ''"),
        ("folder", "SELECT preview_image, folder_path FROM periods WHERE preview_image <> ''"),
        ("folder", "SELECT cover_image, folder_path FROM rewards WHERE cover_custom = 1 AND cover_image <> ''"),
    ] {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?;
        for row in rows {
            let (file, Some(whose)) = row? else { continue };
            let whose = if name == "creator" {
                whose
            } else {
                match below(&moved.old_place(Path::new(&whose)), root) {
                    Some(p) => p.to_string_lossy().replace('\\', "/"),
                    None => continue,
                }
            };
            out.entry(path_key(Path::new(&file))).or_default().push((name, whose));
        }
    }
    Ok(out)
}

fn card_bytes(req: tiny_http::Request, bytes: Vec<u8>, kind: &str) {
    let _ = req.respond(
        tiny_http::Response::from_data(bytes)
            // a Content-Length, not chunks
            .with_chunked_threshold(usize::MAX)
            .with_header(header("Content-Type", kind))
            .with_header(header("Cache-Control", "no-store"))
            .with_header(cors()),
    );
}

/* ---- expand a picture for the phone ------------------------------------- */

/// POST /api/expand/job?w=&h=&x=&y=&mode=ai|hq&people=0|1&seed=: the picture (JPEG or
/// PNG, already at its size on the canvas) in the body. Answers with the job at once,
/// the expand runs on its own thread. One at a time with the editor's (409).
fn expand_start(mut req: tiny_http::Request, sh: &Arc<Shared>, url: &str) {
    let ask = match expand_phone::Ask::parse(&|k| query_param(url, k)) {
        Ok(a) => a,
        Err(e) => return fail(req, 400, &e),
    };
    if ask.width == 0 || ask.height == 0 || ask.width > 16_000 || ask.height > 16_000 {
        return fail(req, 400, "That size is out of range.");
    }
    if let Err(e) = encrypt_key(sh) {
        return fail(req, 503, &e);
    }
    if let Some(e) = sh.src.expand_missing(&ask.mode) {
        return fail(req, 503, &e);
    }
    let mut body = Vec::new();
    if req.as_reader().take(expand_phone::MAX_BODY + 1).read_to_end(&mut body).is_err() {
        return fail(req, 400, "the picture didn't arrive");
    }
    if body.len() as u64 > expand_phone::MAX_BODY {
        return fail(req, 413, "the picture is too big");
    }
    // its size first: a small file can say it's huge
    let reader = match image::ImageReader::new(std::io::Cursor::new(&body)).with_guessed_format() {
        Ok(r) if matches!(r.format(), Some(image::ImageFormat::Jpeg | image::ImageFormat::Png)) => r,
        _ => return fail(req, 400, "send a JPEG or PNG"),
    };
    let (iw, ih) = match reader.into_dimensions() {
        Ok(d) => d,
        Err(_) => return fail(req, 400, "the picture can't be read"),
    };
    if let Err(e) = crate::expand_fits(ask.width, ask.height, iw, ih, ask.x, ask.y) {
        return fail(req, 400, &e);
    }
    let Some(claim) = crate::claim_expand() else {
        return fail(req, 409, "The PC is already expanding a picture");
    };
    let img = match image::load_from_memory(&body) {
        Ok(i) => i.to_rgba8(),
        Err(_) => return fail(req, 400, "the picture can't be read"),
    };
    drop(body);
    let sh2 = sh.clone();
    let started = sh.expand.start(claim, move |report| {
        let out = sh2.src.expand(&img, &ask, report)?;
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(out).write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
        Ok(png.into_inner())
    });
    match started {
        Some(id) => json(req, 200, &serde_json::json!({ "id": id })),
        None => fail(req, 503, "the bridge is off"),
    }
}

/// GET /api/expand/file?id=: the finished picture as a PNG (409 until it's done).
fn expand_file(req: tiny_http::Request, sh: &Arc<Shared>, url: &str) {
    let Some(job) = query_param(url, "id").and_then(|id| sh.expand.get(&id)) else {
        return fail(req, 410, "this expand is gone");
    };
    let Some(png) = job.png() else {
        return fail(req, 409, "the picture isn't done yet");
    };
    let _ = req.respond(
        tiny_http::Response::from_data(png.as_slice())
            // a Content-Length, not chunks
            .with_chunked_threshold(usize::MAX)
            .with_header(header("Content-Type", "image/png"))
            .with_header(header("Cache-Control", "no-store"))
            .with_header(cors()),
    );
}

/* ---- watermarks off for a download -------------------------------------- */

#[derive(serde::Deserialize)]
struct WmAsk {
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    corners: Vec<String>,
}

/// POST /api/wm/scan: look for a line of text in these corners of these pictures (their
/// originals). Answers with the job at once, the search runs on its own thread.
fn wm_scan(mut req: tiny_http::Request, sh: &Arc<Shared>, root: &Path, moved: &LazySd) {
    if *req.method() != tiny_http::Method::Post {
        return fail(req, 405, "use POST");
    }
    const MAX_BODY: u64 = 8 * 1024 * 1024;
    let mut body = Vec::new();
    if req.as_reader().take(MAX_BODY + 1).read_to_end(&mut body).is_err() || body.len() as u64 > MAX_BODY {
        return fail(req, 400, "too much at once");
    }
    let ask: WmAsk = match serde_json::from_slice(&body) {
        Ok(a) => a,
        Err(e) => return fail(req, 400, &e.to_string()),
    };
    let Some(corners) = wm_phone::corners_of(&ask.corners) else {
        return fail(req, 400, "no corner, or an unknown one");
    };
    if ask.files.len() > wm_phone::MAX_FILES {
        return fail(req, 400, "too many files");
    }
    if !sh.src.wm_ready() {
        return fail(req, 503, "The AI model isn't downloaded yet");
    }
    if let Err(e) = encrypt_key(sh) {
        return fail(req, 503, &e);
    }

    // the rewards they belong to (what MiColl doesn't know, videos and GIFs left out)
    let mut asked = wm_phone::Asked::new();
    let mut firsts: Vec<PathBuf> = Vec::new();
    let mut seen = HashSet::new();
    for file in ask.files.iter().filter(|f| seen.insert(f.as_str())) {
        if !crate::dup::is_image(file) || file.to_ascii_lowercase().ends_with(".gif") {
            continue;
        }
        let Some(full) = readable_path(root, file, moved).filter(|f| f.is_file()) else { continue };
        let row: Option<(i64, i64)> = sh
            .src
            .db()
            .conn()
            .query_row(
                "SELECT id, reward_id FROM images WHERE file_path = ?1 COLLATE NOCASE AND reward_id IS NOT NULL",
                [full.to_string_lossy()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        let Some((id, reward)) = row else { continue };
        let list = asked.entry(reward).or_default();
        if list.is_empty() {
            firsts.push(full);
        }
        list.push((file.clone(), id));
    }
    if asked.len() > wm_phone::MAX_REWARDS {
        return fail(req, 400, "too many rewards");
    }
    if sh.src.data_key().is_none() && firsts.iter().any(|f| crypto::file_is_encrypted(f)) {
        return fail(req, 503, "MiColl is locked");
    }

    let Some(job) = sh.wm.open(req.remote_addr().map(|a| a.ip())) else {
        return fail(req, 503, "the bridge is off");
    };
    let id = job.id.clone();
    let sh2 = sh.clone();
    sh.wm.start(job, move |stop, progress| {
        // locked meanwhile
        let key = encrypt_key(&sh2).map(|_| sh2.src.data_key()).map_err(|_| ai::STOPPED.to_string())?;
        let stop = || stop() || wm_locked(&sh2, key);
        let mut rewards = Vec::new();
        for (reward, list) in asked {
            let (pics, _, _) = crate::wm_pictures_of(&sh2.src.db().conn(), reward, true)?;
            let ids: HashSet<i64> = list.iter().map(|(_, id)| *id).collect();
            rewards.push((wm_phone::to_look_at(pics, &ids), list));
        }
        wm_phone::look(rewards, &corners, key, &stop, progress)
    });
    json(req, 200, &serde_json::json!({ "job": id }));
}

/// MiColl was locked after the work got its key.
fn wm_locked(sh: &Shared, key: Option<[u8; 32]>) -> bool {
    key.is_some() && sh.src.data_key().is_none()
}

/// GET /api/wm/file: a picture of a finished search without its watermark. Made on this
/// server thread, one at a time (429 for another): the others stay free.
fn wm_file(req: tiny_http::Request, sh: &Arc<Shared>, url: &str) {
    let Some(job) = query_param(url, "id").and_then(|id| sh.wm.get(&id)) else {
        return fail(req, 410, "this search is gone");
    };
    let Some(im) = query_param(url, "p").and_then(|p| job.found(&p)) else {
        return fail(req, 404, "nothing comes off this picture");
    };
    let Some(slot) = sh.wm.clean_slot() else {
        return fail(req, 429, "another picture is being cleaned");
    };
    let working = job.work();
    let key = sh.src.data_key();
    let stop = || job.stopped() || wm_locked(sh, key);
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sh.src.wm_clean(&im, key, &stop)));
    let stopped = stop();
    // free before it's sent: the phone asks for the next one right after
    drop(working);
    drop(slot);
    if stopped {
        return fail(req, 409, "stopped");
    }
    match made.unwrap_or_else(|_| Err("the picture couldn't be cleaned".into())) {
        Ok((bytes, ext)) => {
            let sent = req.respond(
                tiny_http::Response::from_data(bytes)
                    // a Content-Length, not chunks
                    .with_chunked_threshold(usize::MAX)
                    .with_header(header("Content-Type", if ext == "jpg" { "image/jpeg" } else { "image/png" }))
                    .with_header(header("Cache-Control", "no-store"))
                    .with_header(cors()),
            );
            if sent.is_ok() {
                sent_to_phone(sh);
            }
        }
        Err(e) if e == ai::STOPPED => fail(req, 409, "stopped"),
        // (the phone never sees where files are on the PC)
        Err(e) if e.contains(['\\', '/']) => fail(req, 500, "the picture can't be read"),
        Err(e) => fail(req, 500, &e),
    }
}

/// MiColl is locked or ends: the phone's watermark jobs stop and are forgotten.
pub fn forget_watermarks(app: &AppHandle) {
    let Some(state) = app.try_state::<BridgeState>() else { return };
    let shared = state.lock().ok().and_then(|b| b.shared.clone());
    if let Some(sh) = shared {
        sh.wm.close_all();
        sh.expand.close_all();
    }
}

/// A file with Range support (videos seek). Plain files are streamed from disk,
/// encrypted ones are decrypted in memory first.
/// A whole file the phone app itself asks for (a download, not the viewer showing a
/// picture or playing a video): its HTTP client, no range.
fn phone_download(req: &tiny_http::Request) -> bool {
    let ranged = req.headers().iter().any(|h| h.field.equiv("Range"));
    let ureq = req.headers().iter().any(|h| h.field.equiv("User-Agent") && h.value.as_str().starts_with("ureq/"));
    !ranged && ureq
}

/// Count a file that went to the phone (achievements).
fn sent_to_phone(sh: &Arc<Shared>) {
    crate::achievements::count_db(sh.src.db(), crate::achievements::key::PHONE_FILES, 1);
}

fn serve_file(req: tiny_http::Request, full: &Path, key: Option<[u8; 32]>) {
    send_file(req, full, key);
}

/// Send a file (decrypted). True when the whole file went out.
fn send_file(req: tiny_http::Request, full: &Path, key: Option<[u8; 32]>) -> bool {
    let ct = media_mime(&full.to_string_lossy());
    let cors = || header("Access-Control-Allow-Origin", "*");
    let range = req.headers().iter().find(|h| h.field.equiv("Range")).map(|h| h.value.as_str().to_string());
    let fail = |req: tiny_http::Request, code: u16| {
        let _ = req.respond(tiny_http::Response::from_string("").with_status_code(code).with_header(cors()));
        false
    };
    let partial = |req: tiny_http::Request, body: Vec<u8>, start: usize, end: usize, total: usize| {
        // a piece, not the whole file
        let _ = req.respond(
            tiny_http::Response::from_data(body)
                .with_status_code(206)
                .with_header(header("Content-Type", ct))
                .with_header(header("Accept-Ranges", "bytes"))
                .with_header(header("Content-Range", &format!("bytes {start}-{end}/{total}")))
                .with_header(cors()),
        );
        false
    };

    if !crypto::file_is_encrypted(full) {
        let Ok(mut file) = std::fs::File::open(full) else {
            return fail(req, 404);
        };
        let total = file.metadata().map(|m| m.len() as usize).unwrap_or(0);
        if let Some((start, end)) = range.as_deref().and_then(|r| parse_range(r, total)) {
            // one capped piece, the player asks for the next one
            let end = end.min(start.saturating_add(RANGE_CHUNK - 1));
            return match read_window(full, start, end - start + 1) {
                Ok(body) => partial(req, body, start, end, total),
                Err(_) => fail(req, 404),
            };
        }
        if file.seek(SeekFrom::Start(0)).is_err() {
            return fail(req, 404);
        }
        return req
            .respond(
                tiny_http::Response::from_file(file)
                    .with_header(header("Content-Type", ct))
                    .with_header(header("Accept-Ranges", "bytes"))
                    .with_header(cors()),
            )
            .is_ok();
    }

    let Some(k) = key else {
        return fail(req, 503); // locked
    };
    let data = match std::fs::read(full).map_err(map_err).and_then(|b| crypto::Dek::from_bytes(k).decrypt_bytes(&b)) {
        Ok(d) => d,
        Err(_) => return fail(req, 403),
    };
    let total = data.len();
    if let Some((start, end)) = range.as_deref().and_then(|r| parse_range(r, total)) {
        let end = end.min(start.saturating_add(RANGE_CHUNK - 1));
        return partial(req, data[start..=end].to_vec(), start, end, total);
    }
    req.respond(
        tiny_http::Response::from_data(data)
            .with_header(header("Content-Type", ct))
            .with_header(header("Accept-Ranges", "bytes"))
            .with_header(cors()),
    )
    .is_ok()
}

/* ---- phone -> PC -------------------------------------------------------- */

/// The body of a PUT, checked and written to `temp`. Returns its SHA-256 (hex) or the
/// answer to send. `encrypt`: the file gets encrypted after, that needs it once more.
fn receive(req: &mut tiny_http::Request, temp: &Path, encrypt: bool) -> Result<String, (u16, String)> {
    if *req.method() != tiny_http::Method::Put {
        return Err((405, "use PUT".into()));
    }
    let len = req.body_length().ok_or((411, "Content-Length is missing".to_string()))?;
    if len > MAX_UPLOAD {
        return Err((413, "file too big".into()));
    }
    // asked before, so a full drive doesn't end in half a file
    let need = len as u64 * if encrypt { 2 } else { 1 } + crate::space::KEEP_FREE;
    if let Some(free) = temp.parent().and_then(crate::space::free_space).filter(|f| *f < need) {
        const MB: u64 = 1024 * 1024;
        return Err((507, format!("not enough space on the PC: {} MB free, {} MB needed", free / MB, need / MB)));
    }
    let want = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("X-Sha256"))
        .map(|h| h.value.as_str().trim().to_ascii_lowercase());
    let full_disk = |e: &std::io::Error| matches!(e.raw_os_error(), Some(39) | Some(112));
    let mut file = std::fs::File::create(temp).map_err(|e| (if full_disk(&e) { 507 } else { 500 }, e.to_string()))?;
    let mut hasher = Sha256::new();
    let mut got = 0usize;
    let mut buf = vec![0u8; 1024 * 1024];
    let body = req.as_reader();
    loop {
        let n = body.read(&mut buf).map_err(|e| (400, e.to_string()))?;
        if n == 0 {
            break;
        }
        got += n;
        if got > len {
            return Err((400, "more data than Content-Length".into()));
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| (if full_disk(&e) { 507 } else { 500 }, e.to_string()))?;
    }
    file.sync_all().map_err(|e| (if full_disk(&e) { 507 } else { 500 }, e.to_string()))?;
    if got != len {
        return Err((400, "the upload was cut off".into()));
    }
    let hash: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if want.is_some_and(|w| w != hash) {
        return Err((422, "checksum doesn't match".into()));
    }
    Ok(hash)
}

/// A path as the database stores it, for comparing (backslashes, lower case).
fn path_key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// The covers picked by hand in MiColl, absolute paths as stored: creators by
/// lowercased name, months and rewards by path_key of their folder.
#[derive(Default)]
struct ChosenCovers {
    artists: HashMap<String, String>,
    periods: HashMap<String, String>,
    rewards: HashMap<String, String>,
}

/// Paths on the MiSD disk are given at their old place.
fn chosen_covers(conn: &rusqlite::Connection, moved: &SdView) -> Result<ChosenCovers, String> {
    let pairs = |sql: &str| -> Result<Vec<(String, String)>, String> {
        let mut stmt = conn.prepare(sql).map_err(map_err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(map_err)?;
        Ok(rows.flatten().map(|(k, c)| (k, moved.old_place(Path::new(&c)).to_string_lossy().into_owned())).collect())
    };
    let by_folder = |v: Vec<(String, String)>| v.into_iter().map(|(f, c)| (moved.key(&f), c)).collect();
    Ok(ChosenCovers {
        artists: pairs("SELECT name, preview_image FROM artists WHERE preview_image <> ''")?
            .into_iter()
            .map(|(n, c)| (n.to_lowercase(), c))
            .collect(),
        periods: by_folder(pairs("SELECT folder_path, preview_image FROM periods WHERE preview_image <> ''")?),
        // a reward's cover counts only when it was picked (cover_custom), not the first file
        rewards: by_folder(pairs(
            "SELECT folder_path, cover_image FROM rewards WHERE cover_custom = 1 AND cover_image <> ''",
        )?),
    })
}

/// A file as the phone sees it (relative, forward slashes), when it's a file inside the
/// served folder that /api/file would hand out. The database may write the folder in
/// another case.
fn rel_inside(root: &Path, moved: &SdView, file: &Path) -> Option<String> {
    let mut parts = file.components();
    for want in root.components() {
        let got = parts.next()?;
        if got.as_os_str().to_string_lossy().to_lowercase() != want.as_os_str().to_string_lossy().to_lowercase() {
            return None;
        }
    }
    let rel: Vec<String> = parts.map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let rel = rel.join("/");
    let full = moved.real(readable_place(root, &rel)?);
    full.is_file().then_some(rel)
}

/// The months' release numbers set in MiColl, by path_key of their folder.
fn period_numbers(conn: &rusqlite::Connection, moved: &SdView) -> Result<HashMap<String, i64>, String> {
    let mut stmt = conn
        .prepare("SELECT folder_path, number FROM periods WHERE number IS NOT NULL")
        .map_err(map_err)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(map_err)?;
    Ok(rows.flatten().map(|(f, n)| (moved.key(&f), n)).collect())
}

/// A picked cover that's a file outside the served folder (a crop in covers/), with its
/// size in bytes. None when it's in the collection or gone.
fn own_cover_file(root: &Path, moved: &SdView, abs: &str) -> Option<(PathBuf, u64)> {
    let f = PathBuf::from(abs);
    if rel_inside(root, moved, &f).is_some() {
        return None;
    }
    let size = std::fs::metadata(&f).ok().filter(|m| m.is_file())?.len();
    Some((f, size))
}

/// Every reward's is_extra, by path_key of its folder.
fn reward_extras(conn: &rusqlite::Connection, moved: &SdView) -> Result<BTreeMap<String, bool>, String> {
    let mut stmt = conn.prepare("SELECT folder_path, is_extra FROM rewards").map_err(map_err)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)))
        .map_err(map_err)?;
    Ok(rows.flatten().map(|(f, e)| (moved.key(&f), e.unwrap_or(0) != 0)).collect())
}

/// The rewards at `folder` (and below it with `deep`) are all extras, and there's one.
fn all_extra(extras: &BTreeMap<String, bool>, folder: &str, deep: bool) -> bool {
    let mut any = false;
    for (k, e) in extras.range(folder.to_string()..).take_while(|(k, _)| k.starts_with(folder)) {
        let rest = &k[folder.len()..];
        if rest.is_empty() || (deep && rest.starts_with('\\')) {
            if !e {
                return false;
            }
            any = true;
        }
    }
    any
}

/// A text column of every reward that has it set, by path_key of its folder (`tier`,
/// `notes`). Only ever called with those fixed names.
fn reward_texts(conn: &rusqlite::Connection, column: &str, moved: &SdView) -> Result<HashMap<String, String>, String> {
    // a reward without its own tier has its month's
    let value = if column == "tier" { "coalesce(nullif(trim(r.tier), ''), p.tier)".to_string() } else { format!("r.{column}") };
    let mut stmt = conn
        .prepare(&format!(
            "SELECT r.folder_path, {value} FROM rewards r LEFT JOIN periods p ON p.id = r.period_id
             WHERE {value} IS NOT NULL AND trim({value}) <> ''"
        ))
        .map_err(map_err)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(map_err)?;
    Ok(rows.flatten().map(|(f, t)| (moved.key(&f), t)).collect())
}

/// The subfolder orders picked in the viewer (settings folder_order:reward:<id> and
/// folder_order:artist:<id>), raw as saved: rewards by their folder (path_key), creators
/// by name (lowercase). Empty lists are like none (as in db::folder_order).
#[derive(Default)]
struct FolderOrders {
    rewards: HashMap<String, Vec<String>>,
    artists: HashMap<String, Vec<String>>,
}

fn folder_orders(conn: &rusqlite::Connection, moved: &SdView) -> Result<FolderOrders, String> {
    let mut out = FolderOrders::default();
    let saved: Vec<(String, String)> = {
        let mut stmt = conn
            .prepare("SELECT key, value FROM settings WHERE key LIKE 'folder_order:%' AND value IS NOT NULL")
            .map_err(map_err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(map_err)?;
        rows.flatten().collect()
    };
    for (key, raw) in saved {
        let Ok(order) = serde_json::from_str::<Vec<String>>(&raw) else { continue };
        if order.is_empty() {
            continue;
        }
        let one = |sql: &str, id: i64| conn.query_row(sql, [id], |r| r.get::<_, String>(0)).ok();
        if let Some(id) = key.strip_prefix("folder_order:reward:").and_then(|v| v.parse::<i64>().ok()) {
            // rowid: the reward's id
            if let Some(folder) = one("SELECT folder_path FROM rewards WHERE rowid = ?1", id) {
                out.rewards.insert(moved.key(&folder), order);
            }
        } else if let Some(id) = key.strip_prefix("folder_order:artist:").and_then(|v| v.parse::<i64>().ok()) {
            if let Some(name) = one("SELECT name FROM artists WHERE id = ?1", id) {
                out.artists.insert(name.to_lowercase(), order);
            }
        }
    }
    Ok(out)
}

#[derive(Serialize)]
struct TemplateDto {
    artist: String,
    name: String,
    verified: bool,
    raw: String,
}

/// Every applied template that kept its file, by creator and in the order applied.
fn applied_templates(conn: &rusqlite::Connection) -> Result<Vec<TemplateDto>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT a.name, t.name, t.verified, t.raw FROM applied_templates t
             JOIN artists a ON a.id = t.artist_id
             WHERE t.raw IS NOT NULL AND t.raw <> ''
             ORDER BY lower(a.name), t.applied_at, t.id",
        )
        .map_err(map_err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(TemplateDto { artist: r.get(0)?, name: r.get(1)?, verified: r.get::<_, i64>(2)? != 0, raw: r.get(3)? })
        })
        .map_err(map_err)?;
    Ok(rows.flatten().collect())
}

/// The versions of one original.
#[derive(Default, Debug, PartialEq)]
struct Versions {
    count: usize,
    /// id of the newest one with the watermark removed
    clean: Option<i64>,
}

/// The versions each original has (by path_key).
fn version_counts(conn: &rusqlite::Connection, moved: &SdView) -> Result<HashMap<String, Versions>, String> {
    let mut stmt = conn
        .prepare("SELECT orig_path, id, file_path, label FROM image_versions ORDER BY id")
        .map_err(map_err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?))
        })
        .map_err(map_err)?;
    let mut out: HashMap<String, Versions> = HashMap::new();
    for (orig, id, file, label) in rows.flatten() {
        let v = out.entry(moved.key(&orig)).or_default();
        v.count += 1;
        // the file is written after its row, the phone would ask for one that isn't there yet
        if label.as_deref() == Some(crate::WM_VERSION_LABEL) && Path::new(&file).is_file() {
            v.clean = Some(id);
        }
    }
    Ok(out)
}

/// SHA-256 and size of a file's content (decrypted when it's encrypted).
fn content_hash_size(path: &Path, key: Option<[u8; 32]>) -> Option<(String, u64)> {
    let mut hasher = Sha256::new();
    let size = if crypto::file_is_encrypted(path) {
        let plain = crypto::Dek::from_bytes(key?).decrypt_bytes(&std::fs::read(path).ok()?).ok()?;
        hasher.update(&plain);
        plain.len() as u64
    } else {
        let mut f = std::fs::File::open(path).ok()?;
        std::io::copy(&mut f, &mut hasher).ok()?
    };
    Some((hasher.finalize().iter().map(|b| format!("{b:02x}")).collect(), size))
}

/// SHA-256 of a file's content (decrypted when it's encrypted).
fn content_hash(path: &Path, key: Option<[u8; 32]>) -> Option<String> {
    let mut hasher = Sha256::new();
    if crypto::file_is_encrypted(path) {
        let plain = crypto::Dek::from_bytes(key?).decrypt_bytes(&std::fs::read(path).ok()?).ok()?;
        hasher.update(&plain);
    } else {
        let mut f = std::fs::File::open(path).ok()?;
        std::io::copy(&mut f, &mut hasher).ok()?;
    }
    Some(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Give `temp` the name `dest`, but never over an existing file: a hard link fails
/// when the name exists (no gap between checking and writing). Drives without hard
/// links (exFAT) get a copy into a file opened with create_new, same guarantee.
/// false = the name is taken.
fn place_new(temp: &Path, dest: &Path) -> std::io::Result<bool> {
    match std::fs::hard_link(temp, dest) {
        Ok(()) => {
            let _ = std::fs::remove_file(temp);
            return Ok(true);
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        Err(_) => {}
    }
    let mut out = match std::fs::OpenOptions::new().write(true).create_new(true).open(dest) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        Err(e) => return Err(e),
    };
    let copied = std::fs::File::open(temp).and_then(|mut src| std::io::copy(&mut src, &mut out)).and_then(|_| out.sync_all());
    if let Err(e) = copied {
        // only our own half-written file goes
        drop(out);
        let _ = std::fs::remove_file(dest);
        return Err(e);
    }
    let _ = std::fs::remove_file(temp);
    Ok(true)
}

/// "name.jpg", "name (2).jpg", "name (3).jpg" ...
fn numbered(path: &Path, n: u32) -> PathBuf {
    if n < 2 {
        return path.to_path_buf();
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let name = match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{stem} ({n}).{ext}"),
        None => format!("{stem} ({n})"),
    };
    path.with_file_name(name)
}

/// A temp file name next to the target ("." in front: the gallery and MiColl skip it).
fn temp_in(dir: &Path) -> PathBuf {
    let mut raw = [0u8; 8];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut raw);
    dir.join(format!(".micoll-upload-{}.part", raw.iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

/// The data key when new files must be encrypted, Err while that can't be done.
fn encrypt_key(sh: &Shared) -> Result<Option<[u8; 32]>, String> {
    let on = crate::enc_enabled(&sh.src.db().conn());
    match (on, sh.src.data_key()) {
        (false, _) => Ok(None),
        (true, Some(k)) => Ok(Some(k)),
        (true, None) => Err("MiColl is locked".into()),
    }
}

/// Where a file from the phone belongs: the same file is already there (at its name or
/// a numbered one), or the first free name it would get.
enum Spot {
    Same(PathBuf),
    Free(PathBuf, u32),
    Full,
}

/// `size` = the file's size, when known: a plain file of another size can't be the same,
/// so it isn't read. A name a moved reward has on the MiSD disk is taken too (the local
/// file would hide it), the same content there is the same file.
fn find_spot(full: &Path, hash: &str, size: Option<u64>, key: Option<[u8; 32]>, moved: &LazySd) -> Spot {
    for n in 1..1000 {
        let cand = numbered(full, n);
        let there: Vec<(PathBuf, std::fs::Metadata)> = std::iter::once(cand.clone())
            .chain(moved.get().on_disk(&cand))
            .filter_map(|p| std::fs::metadata(&p).ok().map(|m| (p, m)))
            .collect();
        if there.is_empty() {
            return Spot::Free(cand, n);
        }
        for (p, meta) in there {
            let other_size = size.is_some_and(|s| s != meta.len()) && !crypto::file_is_encrypted(&p);
            if !other_size && content_hash(&p, key).as_deref() == Some(hash) {
                return Spot::Same(cand);
            }
        }
    }
    Spot::Full
}

/// The original as MiColl knows it (the versions hang on that exact path).
fn known_original(sh: &Shared, full: &Path) -> Option<String> {
    sh.src.db().conn()
        .query_row(
            "SELECT file_path FROM images WHERE file_path = ?1 COLLATE NOCASE",
            [full.to_string_lossy()],
            |r| r.get(0),
        )
        .ok()
}

/// Is this picture already the original or one of its versions? Some(None) = the
/// original itself, Some(Some(id)) = that version, None = it's new.
fn same_version(
    conn: &rusqlite::Connection,
    full: &Path,
    orig: &str,
    hash: &str,
    key: Option<[u8; 32]>,
) -> Result<Option<Option<i64>>, String> {
    if content_hash(full, key).as_deref() == Some(hash) {
        return Ok(Some(None));
    }
    let (versions, _) = db::list_image_versions(conn, orig).map_err(map_err)?;
    Ok(versions
        .iter()
        .find(|v| content_hash(Path::new(&v.file_path), key).as_deref() == Some(hash))
        .map(|v| Some(v.id)))
}

/// PUT /api/upload?p=<path>: a picture or video from the phone into the collection.
/// Never into a reward on the MiSD disk (409), plugged in or not.
fn upload(mut req: tiny_http::Request, sh: &Arc<Shared>, root: &Path, url: &str, moved: &LazySd) {
    let rel_in = query_param(url, "p").unwrap_or_default();
    let Some(full) = safe_path(root, &rel_in) else {
        return fail(req, 400, "bad path");
    };
    // at least Creator/<folder>/file, and only pictures and videos
    let depth = full.strip_prefix(root).map(|r| r.components().count()).unwrap_or(0);
    if depth < 3 || !matches!(kind_for(&ext_lower(&full)), Some("image" | "video")) {
        return fail(req, 400, "only pictures and videos inside a creator folder");
    }
    let away = moved_away(&sh.src.db().conn(), root);
    if in_moved(&away, &full) {
        return fail(req, 409, "this reward is on the MiSD disk, bring it back in MiColl to add to it");
    }
    let enc = match encrypt_key(sh) {
        Ok(k) => k,
        Err(e) => return fail(req, 503, &e),
    };
    let dir = full.parent().unwrap_or(root).to_path_buf();
    // the top folder this upload makes (an undo removes it again when it's empty)
    let made = dir.ancestors().take_while(|a| *a != root && !a.exists()).last().map(Path::to_path_buf);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return fail(req, 500, &e.to_string());
    }
    let temp = temp_in(&dir);
    let hash = match receive(&mut req, &temp, enc.is_some()) {
        Ok(h) => h,
        Err((code, msg)) => {
            let _ = std::fs::remove_file(&temp);
            if let Some(m) = &made {
                remove_empty_dirs(m);
            }
            return fail(req, code, &msg);
        }
    };
    let size = std::fs::metadata(&temp).map(|m| m.len()).ok();
    if let Some(k) = enc {
        if let Err(e) = crypto::encrypt_file_in_place(&crypto::Dek::from_bytes(k), &temp) {
            let _ = std::fs::remove_file(&temp);
            return fail(req, 500, &e);
        }
    }

    // the name, or the next free number. A file with the same content is the same file
    for _ in 0..1000 {
        let (cand, n) = match find_spot(&full, &hash, size, sh.src.data_key(), moved) {
            Spot::Same(cand) => {
                let _ = std::fs::remove_file(&temp);
                return json(req, 200, &serde_json::json!({ "result": "same", "path": rel(root, &cand) }));
            }
            Spot::Free(cand, n) => (cand, n),
            Spot::Full => break,
        };
        match place_new(&temp, &cand) {
            Ok(true) => {
                let creator = rel(root, &cand).split('/').next().map(str::to_string);
                note_arrival(sh, creator.as_deref(), Some((cand.clone(), made.clone())), None);
                let result = if n == 1 { "saved" } else { "renamed" };
                return json(req, 201, &serde_json::json!({ "result": result, "path": rel(root, &cand) }));
            }
            // somebody took the name in between: next number
            Ok(false) => continue,
            Err(e) => {
                let _ = std::fs::remove_file(&temp);
                let code = if matches!(e.raw_os_error(), Some(39) | Some(112)) { 507 } else { 500 };
                return fail(req, code, &e.to_string());
            }
        }
    }
    let _ = std::fs::remove_file(&temp);
    fail(req, 409, "no free name left")
}

/// PUT /api/version?p=<original>&label=<text>: an edited version of a picture. Only
/// added to the picture's versions, the original stays the active one. The original may
/// be on the MiSD disk, the version goes where all versions go.
fn add_version(mut req: tiny_http::Request, sh: &Arc<Shared>, root: &Path, url: &str, moved: &LazySd) {
    let Some(full) = query_param(url, "p").and_then(|p| safe_path(root, &p)).map(|p| moved.get().real(p)) else {
        return fail(req, 400, "bad path");
    };
    if !full.is_file() {
        return fail(req, 404, "original not found");
    }
    let Some(orig) = known_original(sh, &full) else {
        return fail(req, 404, "MiColl doesn't know this picture yet");
    };
    let label = query_param(url, "label").map(|l| l.trim().to_string()).filter(|l| !l.is_empty());
    let enc = match encrypt_key(sh) {
        Ok(k) => k,
        Err(e) => return fail(req, 503, &e),
    };
    let dir = match sh.src.versions_dir() {
        Ok(d) => d,
        Err(e) => return fail(req, 500, &e),
    };
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return fail(req, 500, &e.to_string());
    }
    let temp = temp_in(&dir);
    let hash = match receive(&mut req, &temp, enc.is_some()) {
        Ok(h) => h,
        Err((code, msg)) => {
            let _ = std::fs::remove_file(&temp);
            return fail(req, code, &msg);
        }
    };
    // pictures only, named after what they really are
    let mut head = [0u8; 64];
    let n = std::fs::File::open(&temp).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    let ext = match image::guess_format(&head[..n]) {
        Ok(image::ImageFormat::Png) => "png",
        Ok(image::ImageFormat::Jpeg) => "jpg",
        Ok(image::ImageFormat::WebP) => "webp",
        Ok(image::ImageFormat::Gif) => "gif",
        Ok(image::ImageFormat::Bmp) => "bmp",
        _ => {
            let _ = std::fs::remove_file(&temp);
            return fail(req, 415, "only pictures can be versions");
        }
    };

    let conn = sh.src.db().conn();
    // the same picture again (the original or a version it already has) isn't new
    match same_version(&conn, &full, &orig, &hash, sh.src.data_key()) {
        Ok(None) => {}
        Ok(Some(id)) => {
            let _ = std::fs::remove_file(&temp);
            return json(req, 200, &serde_json::json!({ "result": "same", "id": id }));
        }
        Err(e) => {
            let _ = std::fs::remove_file(&temp);
            return fail(req, 500, &e);
        }
    }

    if let Some(k) = enc {
        if let Err(e) = crypto::encrypt_file_in_place(&crypto::Dek::from_bytes(k), &temp) {
            let _ = std::fs::remove_file(&temp);
            return fail(req, 500, &e);
        }
    }
    let id = match db::add_image_version(&conn, &orig, "", label.as_deref()) {
        Ok(id) => id,
        Err(e) => {
            let _ = std::fs::remove_file(&temp);
            return fail(req, 500, &e.to_string());
        }
    };
    // <id>.<ext>, never over a file that's there (left over from an old version)
    let base = dir.join(format!("{id}.{ext}"));
    let placed = (1..100).find_map(|n| {
        let cand = numbered(&base, n);
        match place_new(&temp, &cand) {
            Ok(true) => Some(Ok(cand)),
            Ok(false) => None,
            Err(e) => Some(Err(e)),
        }
    });
    let dest = match placed {
        Some(Ok(d)) => d,
        other => {
            let _ = std::fs::remove_file(&temp);
            let _ = conn.execute("DELETE FROM image_versions WHERE id = ?1", [id]);
            let msg = match other {
                Some(Err(e)) => e.to_string(),
                _ => "no free name left".into(),
            };
            return fail(req, 500, &msg);
        }
    };
    let _ = conn.execute(
        "UPDATE image_versions SET file_path = ?2 WHERE id = ?1",
        rusqlite::params![id, dest.to_string_lossy()],
    );
    drop(conn);
    note_arrival(sh, None, None, Some((PathBuf::from(&orig), id)));
    json(req, 201, &serde_json::json!({ "result": "added", "id": id }))
}

#[derive(serde::Deserialize)]
struct CheckRequest {
    #[serde(default)]
    files: Vec<CheckItem>,
    #[serde(default)]
    versions: Vec<CheckItem>,
}

#[derive(serde::Deserialize)]
struct CheckItem {
    /// the file's path (files), or the original's (versions)
    p: String,
    sha256: String,
    /// the file's size: speeds up the comparison
    #[serde(default)]
    size: Option<u64>,
}

/// Most entries one check takes (the phone asks in parts).
const MAX_CHECK: usize = 5000;

/// POST /api/check: which of these does MiColl already have? Nothing is written.
/// files: "same" + where it is, "new" + where an upload would land, or "misd" (it's for a
/// reward on the MiSD disk, an upload would answer 409).
/// versions: "same" (+ the version id, null = it's the original), "new", or "unknown"
/// (MiColl doesn't know the original, an upload would answer 404).
fn check(mut req: tiny_http::Request, sh: &Arc<Shared>, root: &Path, moved: &LazySd) {
    if *req.method() != tiny_http::Method::Post {
        return fail(req, 405, "use POST");
    }
    // encrypted files can only be compared while unlocked
    if let Err(e) = encrypt_key(sh) {
        return fail(req, 503, &e);
    }
    let mut body = Vec::new();
    if req.as_reader().take(16 * 1024 * 1024 + 1).read_to_end(&mut body).is_err() || body.len() > 16 * 1024 * 1024 {
        return fail(req, 413, "too much at once");
    }
    let ask: CheckRequest = match serde_json::from_slice(&body) {
        Ok(a) => a,
        Err(e) => return fail(req, 400, &e.to_string()),
    };
    if ask.files.len() + ask.versions.len() > MAX_CHECK {
        return fail(req, 413, "too many at once, ask in parts");
    }
    let key = sh.src.data_key();
    let hash_ok = |h: &str| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit());

    let away = moved_away(&sh.src.db().conn(), root);
    let files: Vec<serde_json::Value> = ask
        .files
        .iter()
        .map(|f| {
            let hash = f.sha256.to_ascii_lowercase();
            let full = safe_path(root, &f.p).filter(|full| {
                let depth = full.strip_prefix(root).map(|r| r.components().count()).unwrap_or(0);
                depth >= 3 && matches!(kind_for(&ext_lower(full)), Some("image" | "video"))
            });
            match full {
                // in a reward on the MiSD disk: there already, or it can't go there
                Some(full) if hash_ok(&hash) && in_moved(&away, &full) => match find_spot(&full, &hash, f.size, key, moved) {
                    Spot::Same(at) => serde_json::json!({ "p": f.p, "result": "same", "path": rel(root, &at) }),
                    _ => serde_json::json!({ "p": f.p, "result": "misd" }),
                },
                Some(full) if hash_ok(&hash) => match find_spot(&full, &hash, f.size, key, moved) {
                    Spot::Same(at) => serde_json::json!({ "p": f.p, "result": "same", "path": rel(root, &at) }),
                    Spot::Free(at, _) => serde_json::json!({ "p": f.p, "result": "new", "path": rel(root, &at) }),
                    Spot::Full => serde_json::json!({ "p": f.p, "result": "bad" }),
                },
                _ => serde_json::json!({ "p": f.p, "result": "bad" }),
            }
        })
        .collect();

    let versions: Vec<serde_json::Value> = ask
        .versions
        .iter()
        .map(|v| {
            let hash = v.sha256.to_ascii_lowercase();
            let full = safe_path(root, &v.p).map(|p| moved.get().real(p));
            let Some(full) = full.filter(|f| f.is_file() && hash_ok(&hash)) else {
                return serde_json::json!({ "p": v.p, "result": "bad" });
            };
            let Some(orig) = known_original(sh, &full) else {
                return serde_json::json!({ "p": v.p, "result": "unknown" });
            };
            let found = { let c = sh.src.db().conn(); same_version(&c, &full, &orig, &hash, key) };
            match found {
                Ok(Some(id)) => serde_json::json!({ "p": v.p, "result": "same", "id": id }),
                Ok(None) => serde_json::json!({ "p": v.p, "result": "new" }),
                Err(_) => serde_json::json!({ "p": v.p, "result": "bad" }),
            }
        })
        .collect();

    json(req, 200, &serde_json::json!({ "files": files, "versions": versions }))
}

/* ---- addresses + pairing ------------------------------------------------ */

/// Every IPv4 address of this PC, the home network first: the default route can
/// be a VPN or a virtual adapter the phone can't reach.
fn lan_addresses() -> Vec<String> {
    let mut ips: Vec<(String, String)> = local_ip_address::list_afinet_netifas()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(name, ip)| match ip {
            std::net::IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_link_local() => Some((name, v4.to_string())),
            _ => None,
        })
        .collect();
    let rank = |name: &str, ip: &str| {
        let n = name.to_lowercase();
        let virt = virtual_adapter(name, ip);
        let real = ["wi-fi", "wifi", "wlan", "wireless", "ethernet"].iter().any(|v| n.contains(v));
        let lan = if ip.starts_with("192.168.") {
            0
        } else if ip.starts_with("172.") || ip.starts_with("10.") {
            1
        } else {
            2
        };
        (virt as u8, !real as u8, lan)
    };
    ips.sort_by_key(|(name, ip)| rank(name, ip));
    ips.into_iter().map(|(_, ip)| ip).collect()
}

/// A VPN, a virtual machine's network and the like (by the adapter's name).
fn virtual_adapter(name: &str, ip: &str) -> bool {
    let n = name.to_lowercase();
    ["virtualbox", "vmware", "vethernet", "hyper-v", "wsl", "vpn", "tap", "tun", "loopback", "bluetooth"]
        .iter()
        .any(|v| n.contains(v))
        || ip.starts_with("192.168.56.")
}

/* ---- public networks ---------------------------------------------------- */

/// One IPv4 address of this PC and the network Windows says it's on.
#[derive(Clone, Debug)]
struct NetAddr {
    ip: Ipv4Addr,
    prefix: u8,
    /// the adapter's name ("Wi-Fi", "Ethernet", a VPN …)
    adapter: String,
    /// Windows calls the network public
    public: bool,
    /// the network's id and name, None when Windows has none for it
    network: Option<(String, String)>,
}

/// This PC's addresses with their networks. Asked again at most every 10 s (a laptop
/// changes Wi-Fi), `fresh` asks right away (Settings opened).
fn net_addrs(fresh: bool) -> Vec<NetAddr> {
    static CACHE: Mutex<Option<(Instant, Vec<NetAddr>)>> = Mutex::new(None);
    let Ok(mut cache) = CACHE.lock() else { return read_net_addrs() };
    match cache.as_ref() {
        Some((at, addrs)) if !fresh && at.elapsed() < Duration::from_secs(10) => addrs.clone(),
        _ => {
            let addrs = read_net_addrs();
            *cache = Some((Instant::now(), addrs.clone()));
            addrs
        }
    }
}

/// The adapters' IPv4 addresses (GetAdaptersAddresses) and what the Network List
/// Manager says about their networks. COM runs on a thread of its own, the caller can
/// be the UI thread.
#[cfg(windows)]
fn read_net_addrs() -> Vec<NetAddr> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::Networking::NetworkListManager::{INetworkListManager, NetworkListManager, NLM_NETWORK_CATEGORY_PUBLIC};
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};

    std::thread::spawn(|| unsafe {
        let guid = |g: windows::core::GUID| format!("{g:?}").to_uppercase();
        // adapter id -> (public, network id, network name)
        let mut nets: HashMap<String, (bool, String, String)> = HashMap::new();
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        if let Ok(nlm) = CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL) {
            if let Ok(conns) = nlm.GetNetworkConnections() {
                loop {
                    let mut one = [None];
                    let mut got = 0u32;
                    if conns.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
                        break;
                    }
                    let Some(c) = one[0].take() else { break };
                    let (Ok(adapter), Ok(net)) = (c.GetAdapterId(), c.GetNetwork()) else { continue };
                    let public = net.GetCategory().is_ok_and(|k| k == NLM_NETWORK_CATEGORY_PUBLIC);
                    let id = net.GetNetworkId().map(guid).unwrap_or_default();
                    let name = net.GetName().map(|n| n.to_string()).unwrap_or_default();
                    nets.insert(guid(adapter), (public, id, name));
                }
            }
        }
        if com {
            CoUninitialize();
        }

        let mut out = Vec::new();
        // u64s: the list wants 8-byte alignment
        let mut buf = vec![0u64; 2048];
        for _ in 0..3 {
            let mut size = (buf.len() * 8) as u32;
            let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
            let first = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
            match GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(first), &mut size) {
                0 => {}
                // ERROR_BUFFER_OVERFLOW: `size` says how much it needs
                111 => {
                    buf = vec![0u64; size as usize / 8 + 1];
                    continue;
                }
                _ => break,
            }
            let mut a = first as *const IP_ADAPTER_ADDRESSES_LH;
            while let Some(ad) = a.as_ref() {
                let id = ad.AdapterName.to_string().unwrap_or_default().trim_matches(|c| c == '{' || c == '}').to_uppercase();
                let adapter = ad.FriendlyName.to_string().unwrap_or_default();
                let net = nets.get(&id);
                let mut u = ad.FirstUnicastAddress;
                while let Some(ua) = u.as_ref() {
                    let sa = ua.Address.lpSockaddr;
                    if !sa.is_null() && (*sa).sa_family == AF_INET {
                        let b = (*(sa as *const SOCKADDR_IN)).sin_addr.S_un.S_un_b;
                        out.push(NetAddr {
                            ip: Ipv4Addr::new(b.s_b1, b.s_b2, b.s_b3, b.s_b4),
                            prefix: ua.OnLinkPrefixLength,
                            adapter: adapter.clone(),
                            public: net.is_some_and(|n| n.0),
                            network: net.map(|n| (n.1.clone(), n.2.clone())),
                        });
                    }
                    u = ua.Next;
                }
                a = ad.Next;
            }
            break;
        }
        out
    })
    .join()
    .unwrap_or_default()
}
#[cfg(not(windows))]
fn read_net_addrs() -> Vec<NetAddr> {
    Vec::new()
}

/// The addresses on a public network the user didn't allow: nobody there gets an
/// answer. VPNs and virtual adapters don't count, they aren't the café's Wi-Fi.
fn closed<'a>(addrs: &'a [NetAddr], trusted: &'a HashSet<String>) -> impl Iterator<Item = &'a NetAddr> + 'a {
    addrs.iter().filter(move |a| {
        a.public
            && !virtual_adapter(&a.adapter, &a.ip.to_string())
            && !a.network.as_ref().is_some_and(|(id, _)| trusted.contains(id))
    })
}

/// Same network (the first `prefix` bits). A strange prefix only matches itself.
fn same_subnet(a: Ipv4Addr, b: Ipv4Addr, prefix: u8) -> bool {
    if !(8..=32).contains(&prefix) {
        return a == b;
    }
    let mask = u32::MAX << (32 - prefix as u32);
    u32::from(a) & mask == u32::from(b) & mask
}

fn trusted_networks(conn: &rusqlite::Connection) -> HashSet<String> {
    db::get_setting(conn, TRUSTED_SETTING)
        .ok()
        .flatten()
        .map(|s| s.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect())
        .unwrap_or_default()
}

/// A public network the PC is on, for Settings.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicNetwork {
    id: String,
    name: String,
    /// the user allowed the bridge there
    allowed: bool,
}

/// 12 letters and digits, no look-alikes (0/o, 1/l), so it can also be typed.
fn new_key() -> String {
    const ABC: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut raw = [0u8; 12];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut raw);
    raw.iter().map(|b| ABC[*b as usize % ABC.len()] as char).collect()
}

/// The saved key, made on first use.
fn stored_key(conn: &rusqlite::Connection) -> Result<String, String> {
    if let Some(k) = db::get_setting(conn, KEY_SETTING).map_err(map_err)?.filter(|k| k.len() >= 8) {
        return Ok(k);
    }
    let k = new_key();
    db::set_setting(conn, KEY_SETTING, &k).map_err(map_err)?;
    Ok(k)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeInfo {
    running: bool,
    /// the address for typing on the phone (ip:port/k/key)
    address: String,
    /// the other addresses of this PC
    others: Vec<String>,
    qr_svg: String,
    /// the served folder
    folder: String,
    /// public networks the PC is on, the bridge only answers there when allowed
    public_networks: Vec<PublicNetwork>,
}

/// The addresses and the QR. Addresses on a closed public network are left out;
/// when nothing is left, `address` and `qr_svg` are empty and Settings says why.
fn info(key: &str, folder: &Path, trusted: &HashSet<String>) -> Result<BridgeInfo, String> {
    let addrs = net_addrs(true);
    let shut: HashSet<String> = closed(&addrs, trusted).map(|a| a.ip.to_string()).collect();
    let mut public_networks: Vec<PublicNetwork> = Vec::new();
    for a in addrs.iter().filter(|a| a.public && !virtual_adapter(&a.adapter, &a.ip.to_string())) {
        if let Some((id, name)) = a.network.as_ref().filter(|(id, _)| public_networks.iter().all(|p| &p.id != id)) {
            public_networks.push(PublicNetwork { id: id.clone(), name: name.clone(), allowed: trusted.contains(id) });
        }
    }
    let ips: Vec<String> = lan_addresses().into_iter().filter(|ip| !shut.contains(ip)).collect();
    let Some(first) = ips.first().cloned() else {
        if shut.is_empty() {
            return Err("No network found — is the PC on Wi-Fi or LAN?".into());
        }
        return Ok(BridgeInfo {
            running: true,
            address: String::new(),
            others: Vec::new(),
            qr_svg: String::new(),
            folder: folder.to_string_lossy().into_owned(),
            public_networks,
        });
    };
    let address = format!("{first}:{PORT}/k/{key}");
    // the qr also carries the other addresses, the phone tries them when the first fails
    let alt: Vec<String> = ips.iter().skip(1).map(|ip| format!("{ip}:{PORT}")).collect();
    let qr = if alt.is_empty() {
        format!("http://{address}/")
    } else {
        format!("http://{address}/?alt={}", alt.join(","))
    };
    let qr_svg = qrcode::QrCode::new(qr.as_bytes())
        .map_err(map_err)?
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(200, 200)
        .quiet_zone(true)
        .build();
    Ok(BridgeInfo {
        running: true,
        address,
        others: alt.iter().map(|a| format!("{a}/k/{key}")).collect(),
        qr_svg,
        folder: folder.to_string_lossy().into_owned(),
        public_networks,
    })
}

/// Turn the bridge on (again) and get the pairing QR.
#[tauri::command]
pub fn phone_bridge_start(app: AppHandle, db: State<Db>, state: State<BridgeState>) -> Result<BridgeInfo, String> {
    let (key, folder, trusted) = {
        let conn = db.conn();
        (stored_key(&conn)?, served_root(&conn)?, trusted_networks(&conn))
    };
    let mut inner = state.lock().map_err(map_err)?;
    if inner.server.is_none() {
        let shared = Arc::new(Shared::new(Box::new(AppSource(app.clone())), key.clone(), trusted.clone()));
        let server = serve(PORT, shared.clone()).map_err(|_| {
            format!("Port {PORT} is taken. Is the old MiColl Bridge program still running? Close it and try again.")
        })?;
        inner.server = Some(server);
        inner.shared = Some(shared);
    }
    info(&key, &folder, &trusted)
}

/// Listen on all networks and start the workers.
fn serve(port: u16, shared: Arc<Shared>) -> Result<Arc<tiny_http::Server>, String> {
    let server = Arc::new(tiny_http::Server::http(("0.0.0.0", port)).map_err(|e| e.to_string())?);
    for _ in 0..WORKERS {
        let (server, shared) = (server.clone(), shared.clone());
        std::thread::spawn(move || {
            for req in server.incoming_requests() {
                // one bad request must never take the worker down
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle(req, &shared)));
            }
        });
    }
    Ok(server)
}

/// Turn the bridge off (the workers end).
#[tauri::command]
pub fn phone_bridge_stop(state: State<BridgeState>) -> Result<(), String> {
    let mut inner = state.lock().map_err(map_err)?;
    if let Some(server) = inner.server.take() {
        // one unblock ends one worker, the port closes when the last one is gone
        for _ in 0..WORKERS {
            server.unblock();
        }
    }
    if let Some(sh) = inner.shared.take() {
        sh.wm.shut();
        sh.expand.shut();
    }
    Ok(())
}

/// A new pairing key: every paired phone has to scan the new QR code.
#[tauri::command]
pub fn phone_bridge_new_key(db: State<Db>, state: State<BridgeState>) -> Result<BridgeInfo, String> {
    let (key, folder, trusted) = {
        let conn = db.conn();
        let key = new_key();
        db::set_setting(&conn, KEY_SETTING, &key).map_err(map_err)?;
        // the phones can't get in any more: their closed holo packs are opened here
        crate::cards::take_back(&conn).map_err(map_err)?;
        (key, served_root(&conn)?, trusted_networks(&conn))
    };
    let inner = state.lock().map_err(map_err)?;
    if let Some(sh) = &inner.shared {
        *sh.key.write().map_err(map_err)? = key.clone();
        // nobody can ask about them any more
        sh.wm.close_all();
        sh.expand.close_all();
        // re-pairing: whoever was shut out gets another go
        if let Ok(mut m) = sh.misses.lock() {
            m.clear();
        }
    }
    let mut out = info(&key, &folder, &trusted)?;
    out.running = inner.server.is_some();
    Ok(out)
}

/// Let the bridge answer on a public network after all (`allow` false takes it back).
#[tauri::command]
pub fn phone_bridge_trust_network(id: String, allow: bool, db: State<Db>, state: State<BridgeState>) -> Result<BridgeInfo, String> {
    let (key, folder, trusted) = {
        let conn = db.conn();
        let mut trusted = trusted_networks(&conn);
        if allow {
            trusted.insert(id);
        } else {
            trusted.remove(&id);
        }
        let mut list: Vec<&str> = trusted.iter().map(String::as_str).collect();
        list.sort();
        db::set_setting(&conn, TRUSTED_SETTING, &list.join(",")).map_err(map_err)?;
        (stored_key(&conn)?, served_root(&conn)?, trusted)
    };
    let inner = state.lock().map_err(map_err)?;
    if let Some(sh) = &inner.shared {
        *sh.trusted.write().map_err(map_err)? = trusted.clone();
    }
    let mut out = info(&key, &folder, &trusted)?;
    out.running = inner.server.is_some();
    Ok(out)
}

#[cfg(test)]
mod custom_tests {
    use super::*;

    /// the phone gets the same years and cards as the desktop, from the same folders
    #[test]
    fn custom_platforms_are_read_by_their_names() {
        let base = std::env::temp_dir().join(format!("micoll_bridge_custom_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let put = |f: &str| {
            let p = base.join("Nora/Patreon").join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        };
        put("Sommer/Teil 1/Set/01.jpg");
        put("Sommer/Teil 2/02.jpg");
        put("Sommer/Loose/03.jpg");
        put("Sommer/Neu/Set/04.jpg");
        put("Sommer/Pause/_SKIPPED.txt");
        put("2025/03/Set/05.jpg");
        put("Misc/Undated/06.jpg");

        let mut view = CustomView::default();
        view.styles.insert(("nora".into(), None), "custom".into());
        view.years.insert(("nora".into(), "patreon".into(), "sommer".into()), 1);
        for (name, m) in [("teil 1", 13), ("teil 2", 14), ("pause", 15)] {
            view.months.insert(("nora".into(), "patreon".into(), 1, name.into()), m);
        }
        let artists = scan(&base, &SdView::default(), &view);
        let months = &artists[0].platforms[0].months;
        let find = |label: &str| months.iter().find(|m| m.label == label).unwrap_or_else(|| panic!("no {label}"));

        let card = find("Teil 1");
        assert_eq!((card.year, card.month, card.year_name.as_deref()), (None, Some(13), Some("Sommer")));
        assert_eq!(card.rewards[0].title, "Set");
        // its own gallery stays one reward of that card
        assert_eq!(find("Teil 2").rewards.len(), 1);
        assert!(find("Pause").skipped);
        // a word folder of folders nobody scanned yet is a card too
        assert!(find("Neu").month.unwrap() > 12);
        // the year's own card only has what's right in it
        let whole = find("Sommer");
        assert_eq!(whole.month, None);
        assert_eq!(whole.rewards.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Loose"]);
        // real dates and Misc read as always
        let dated = find("03.25");
        assert_eq!((dated.year, dated.month, dated.year_name.as_deref()), (Some(2025), Some(3), None));
        assert!(months.iter().any(|m| m.label == "Undated" && m.year.is_none() && m.year_name.is_none()));

        // the bridge sends a custom platform in the desktop's order
        view.order.insert(("nora".into(), "patreon".into(), 1, 14), 0);
        view.order.insert(("nora".into(), "patreon".into(), 1, 13), 1);
        let sorted = scan(&base, &SdView::default(), &view);
        let labels: Vec<&str> = sorted[0].platforms[0].months.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels[..3], ["Sommer", "Teil 2", "Teil 1"]);
        assert_eq!(labels.last(), Some(&"Undated"));

        // nothing changes for a platform that isn't custom
        let plain = scan(&base, &SdView::default(), &CustomView::default());
        assert!(plain[0].platforms[0].months.iter().all(|m| m.year_name.is_none()));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// a monthly year's named cards ("Videos") reach the phone as cards with their name,
    /// after the months
    #[test]
    fn named_cards_of_a_monthly_year_go_to_the_phone() {
        let base = std::env::temp_dir().join(format!("micoll_bridge_named_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let put = |f: &str| {
            let p = base.join("Nora/Patreon").join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        };
        put("2026/03/Set/01.jpg");
        put("2026/05/Set/02.jpg");
        put("2026/Clips/One/03.jpg");
        put("2026/Clips/Two/04.jpg");
        put("2026/Extras/Bonus/05.jpg");
        put("2026/Loose/06.jpg");
        put("2025/Clips/Old/07.jpg");

        let mut view = CustomView::default();
        view.styles.insert(("nora".into(), None), "monthly".into());
        view.months.insert(("nora".into(), "patreon".into(), 2026, "clips".into()), 13);
        view.months.insert(("nora".into(), "patreon".into(), 2026, "extras".into()), 14);
        let artists = scan(&base, &SdView::default(), &view);
        let months = &artists[0].platforms[0].months;
        let row: Vec<(Option<i32>, Option<u32>, &str, usize)> =
            months.iter().map(|m| (m.year, m.month, m.label.as_str(), m.rewards.len())).collect();
        assert_eq!(
            row,
            [
                (Some(2026), Some(5), "05.26", 1),
                (Some(2026), Some(3), "03.26", 1),
                (Some(2026), Some(13), "Clips", 2),
                (Some(2026), Some(14), "Extras", 1),
                (Some(2026), None, "Loose", 1),
                // the name is only a card in the year it was made in
                (Some(2025), None, "Clips", 1),
            ]
        );
        assert!(months.iter().all(|m| m.year_name.is_none()));
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    struct TestSource {
        db: Db,
        cache: PathBuf,
        versions: PathBuf,
        key: Option<[u8; 32]>,
        arrivals: Arc<Mutex<Vec<(Vec<String>, usize, usize)>>>,
    }
    impl Source for TestSource {
        fn db(&self) -> &Db {
            &self.db
        }
        fn data_key(&self) -> Option<[u8; 32]> {
            self.key
        }
        fn cache(&self) -> Result<PathBuf, String> {
            Ok(self.cache.clone())
        }
        fn versions_dir(&self) -> Result<PathBuf, String> {
            Ok(self.versions.clone())
        }
        fn notes(&self) -> Result<crate::notes::PhoneNotes, String> {
            crate::notes::phone_notes(&self.db, &crate::notes::NotesState::default(), self.key, &crate::notes::TEST_KEEPER)
        }
        fn arrived(&self, creators: &[String], files: &[FileArrival], versions: &[VersionArrival]) {
            let mut c = creators.to_vec();
            c.sort();
            self.arrivals.lock().unwrap().push((c, files.len(), versions.len()));
        }
    }

    /// the tables the bridge reads
    fn test_db(collection: &Path, encrypted: bool) -> Db {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT);
             CREATE TABLE artists (id INTEGER PRIMARY KEY, name TEXT, kind TEXT, tag TEXT, tags TEXT, links TEXT, notes TEXT,
                                   aliases TEXT, template_verified INTEGER, no_dates INTEGER, tier_list TEXT,
                                   preview_image TEXT, hidden INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE periods (id INTEGER PRIMARY KEY, folder_path TEXT, preview_image TEXT, number INTEGER, tier TEXT);
             CREATE TABLE rewards (folder_path TEXT, period_id INTEGER, tier TEXT, cover_image TEXT, cover_custom INTEGER NOT NULL DEFAULT 0,
                                   notes TEXT, is_extra INTEGER NOT NULL DEFAULT 0, sd_volume TEXT, sd_origin TEXT);
             CREATE TABLE images (id INTEGER PRIMARY KEY, file_path TEXT, reward_id INTEGER, sort INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE notes (id INTEGER PRIMARY KEY, locked INTEGER NOT NULL DEFAULT 0, data BLOB NOT NULL, deleted_at INTEGER);
             CREATE TABLE image_versions (id INTEGER PRIMARY KEY AUTOINCREMENT, orig_path TEXT,
                                          file_path TEXT, label TEXT, created_at TEXT);
             CREATE TABLE image_active_version (orig_path TEXT PRIMARY KEY, version_id INTEGER);
             CREATE TABLE applied_templates (id INTEGER PRIMARY KEY, artist_id INTEGER, name TEXT,
                                             verified INTEGER NOT NULL DEFAULT 0, coverage TEXT, raw TEXT,
                                             applied_at TEXT DEFAULT (datetime('now')));
             INSERT INTO artists (name, kind) VALUES ('Ahri', 'artist');",
        )
        .unwrap();
        db::set_setting(&conn, "collection_root", &collection.to_string_lossy()).unwrap();
        if encrypted {
            db::set_setting(&conn, "enc_enabled", "true").unwrap();
        }
        Mutex::new(conn)
    }

    fn put(url: &str, body: &[u8], sha: Option<&str>) -> (u16, serde_json::Value) {
        let mut r = ureq::put(url);
        if let Some(h) = sha {
            r = r.set("X-Sha256", h);
        }
        match r.send_bytes(body) {
            Ok(resp) => (resp.status(), serde_json::from_str(&resp.into_string().unwrap_or_default()).unwrap_or_default()),
            Err(ureq::Error::Status(code, resp)) => (code, serde_json::json!(resp.into_string().unwrap_or_default())),
            Err(e) => panic!("{e}"),
        }
    }

    fn sha_hex(b: &[u8]) -> String {
        Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
    }

    fn get(url: &str, range: Option<&str>) -> (u16, Vec<u8>) {
        let mut r = ureq::get(url);
        if let Some(v) = range {
            r = r.set("Range", v);
        }
        let resp = match r.call() {
            Ok(resp) => resp,
            Err(ureq::Error::Status(code, resp)) => return (code, resp.into_string().unwrap_or_default().into_bytes()),
            Err(e) => panic!("{e}"),
        };
        let code = resp.status();
        let mut buf = Vec::new();
        resp.into_reader().read_to_end(&mut buf).unwrap();
        (code, buf)
    }

    /// The whole server over real http: key check, gallery, thumbnail, ranges,
    /// path traversal and encrypted files (locked and unlocked).
    #[test]
    fn pins_are_read_by_name() {
        let db = test_db(Path::new("unused"), false);
        let c = db.lock().unwrap();
        c.execute("INSERT INTO artists (name, kind) VALUES ('Mira Lune', 'artist')", []).unwrap();
        // nothing pinned, or no prefs at all
        assert!(pinned_names(&c).is_empty());
        db::set_setting(&c, "ui_prefs", r#"{"micoll.pins":"[\"2\"]"}"#).unwrap();
        assert_eq!(pinned_names(&c), HashSet::from(["mira lune".to_string()]));
        // a plain list works too, broken prefs pin nothing
        db::set_setting(&c, "ui_prefs", r#"{"micoll.pins":["1","2"]}"#).unwrap();
        assert_eq!(pinned_names(&c).len(), 2);
        db::set_setting(&c, "ui_prefs", "not json").unwrap();
        assert!(pinned_names(&c).is_empty());
    }

    /// Rewards MiSD moved to its disk (one reward, a whole month, a whole creator) show
    /// at their old place while the disk is connected, with what MiColl knows about
    /// them; uploads never land on the disk; unplugged they're just left out.
    #[test]
    fn moved_rewards_show_at_their_old_place() {
        let base = std::env::temp_dir().join(format!("micoll_bridge_sd_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("MiColl");
        let disk = base.join("Disk");
        let file = |p: &Path, bytes: &[u8]| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        };
        let (march, april) = (root.join("Ahri/Patreon/2026/03"), root.join("Ahri/Patreon/2026/04"));
        let on_disk = |old: &Path| disk.join(old.strip_prefix(&root).unwrap());
        // March: Set stays, Moved went to the disk
        file(&march.join("Set/a.png"), b"aaa");
        file(&on_disk(&march.join("Moved/m.png")), b"moved");
        // April: the whole month (pictures right in it and a Pack)
        file(&on_disk(&april.join("loose.png")), b"loose");
        file(&on_disk(&april.join("Pack/p.png")), b"pack");
        // Bea: the whole creator, nothing of her is left here
        let bea = root.join("Bea/Fanbox/2025/01/Set");
        file(&on_disk(&bea.join("b.png")), b"bea");
        // the disk's own things are never shown
        file(&disk.join(sd::BACKUP_DIR).join("Ahri/Patreon/2026/03/Set/a.png"), b"aaa");
        file(&disk.join(sd::MARKER), br#"{"id":"disk-1","label":"Disk","created":"now"}"#);
        let version = base.join("versions").join("1.png");
        file(&version, b"edited");

        let src = TestSource {
            db: test_db(&base, false),
            cache: base.join("cache"),
            versions: base.join("versions"),
            key: None,
            arrivals: Arc::default(),
        };
        {
            let c = src.db.lock().unwrap();
            db::set_setting(&c, "sd_root", &disk.to_string_lossy()).unwrap();
            db::set_setting(&c, "sd_id", "disk-1").unwrap();
            // the database may write the disk in another case, always with backslashes
            let at = |p: &Path| p.to_string_lossy().replace("Disk", "DISK").replace('/', "\\");
            let moved = |old: &Path, origin: Option<&Path>| {
                c.execute(
                    "INSERT INTO rewards (folder_path, sd_volume, sd_origin) VALUES (?1, 'Disk', ?2)",
                    rusqlite::params![at(&on_disk(old)), origin.map(|o| o.to_string_lossy().into_owned())],
                )
                .unwrap();
            };
            c.execute("INSERT INTO rewards (folder_path) VALUES (?1)", [march.join("Set").to_string_lossy()]).unwrap();
            moved(&march.join("Moved"), Some(&march.join("Moved")));
            moved(&april, Some(&april));
            moved(&april.join("Pack"), Some(&april.join("Pack")));
            // no sd_origin: the disk's layout is the collection's
            moved(&bea, None);
            c.execute(
                "UPDATE rewards SET tier = 'Gold', notes = 'nice', cover_custom = 1, cover_image = ?2 WHERE folder_path = ?1",
                [at(&on_disk(&march.join("Moved"))), at(&on_disk(&march.join("Moved/m.png")))],
            )
            .unwrap();
            c.execute("UPDATE rewards SET is_extra = 1 WHERE folder_path = ?1", [at(&on_disk(&bea))]).unwrap();
            c.execute(
                "INSERT INTO periods (folder_path, preview_image, number) VALUES (?1, ?2, 7)",
                [april.to_string_lossy().into_owned(), at(&on_disk(&april.join("Pack/p.png")))],
            )
            .unwrap();
            c.execute("INSERT INTO artists (name, kind, preview_image) VALUES ('Bea', 'artist', ?1)", [at(&on_disk(&bea.join("b.png")))]).unwrap();
            c.execute("INSERT INTO images (file_path) VALUES (?1)", [at(&on_disk(&march.join("Moved/m.png")))]).unwrap();
            c.execute(
                "INSERT INTO image_versions (orig_path, file_path, label) VALUES (?1, ?2, 'Watermark removed')",
                [at(&on_disk(&march.join("Moved/m.png"))), version.to_string_lossy().into_owned()],
            )
            .unwrap();
        }
        let shared = Arc::new(Shared::new(Box::new(src), "testkey1234".into(), HashSet::new()));
        let server = serve(0, shared.clone()).unwrap();
        let k = format!("http://127.0.0.1:{}/k/testkey1234", server.server_addr().to_ip().unwrap().port());
        let gallery = || -> serde_json::Value { serde_json::from_slice(&get(&format!("{k}/api/gallery"), None).1).unwrap() };
        let artist = |g: &serde_json::Value, name: &str| g.as_array().unwrap().iter().find(|a| a["name"] == name).cloned();
        let month = |a: &serde_json::Value, folder: &str| {
            a["platforms"][0]["months"].as_array().unwrap().iter().find(|m| m["folderPath"] == folder).cloned()
        };
        let reward = |m: &serde_json::Value, title: &str| m["rewards"].as_array().unwrap().iter().find(|r| r["title"] == title).cloned();
        let paths = |r: &serde_json::Value| -> Vec<String> {
            r["images"].as_array().unwrap().iter().map(|i| i["path"].as_str().unwrap().to_string()).collect()
        };

        let g = gallery();
        assert!(!serde_json::to_string(&g).unwrap().contains(sd::BACKUP_DIR));
        let ahri = artist(&g, "Ahri").unwrap();
        assert_eq!(ahri["platforms"].as_array().unwrap().len(), 1);
        // one reward: next to the one that stayed, with its tier, notes, cover and versions
        let m3 = month(&ahri, "Ahri/Patreon/2026/03").unwrap();
        assert_eq!(m3["rewards"].as_array().unwrap().len(), 2);
        let mv = reward(&m3, "Moved").unwrap();
        assert_eq!(mv["folderPath"], "Ahri/Patreon/2026/03/Moved");
        assert_eq!(paths(&mv), ["Ahri/Patreon/2026/03/Moved/m.png"]);
        assert_eq!((mv["tier"].as_str(), mv["notes"].as_str()), (Some("Gold"), Some("nice")));
        assert_eq!(mv["chosenCover"], "Ahri/Patreon/2026/03/Moved/m.png");
        assert!(mv.get("ownCover").is_none());
        assert_eq!(mv["images"][0]["versions"], 1);
        assert_eq!(mv["images"][0]["cleanVersion"], 1);
        // a whole month: its pictures and the Pack, its number and cover
        let m4 = month(&ahri, "Ahri/Patreon/2026/04").unwrap();
        assert_eq!(paths(&reward(&m4, "04").unwrap()), ["Ahri/Patreon/2026/04/loose.png"]);
        assert_eq!(paths(&reward(&m4, "Pack").unwrap()), ["Ahri/Patreon/2026/04/Pack/p.png"]);
        assert_eq!(m4["number"], 7);
        assert_eq!(m4["chosenCover"], "Ahri/Patreon/2026/04/Pack/p.png");
        // a whole creator
        let b = artist(&g, "Bea").unwrap();
        assert!(b.get("hidden").is_none());
        assert_eq!(b["chosenCover"], "Bea/Fanbox/2025/01/Set/b.png");
        let set = reward(&month(&b, "Bea/Fanbox/2025/01").unwrap(), "Set").unwrap();
        assert_eq!(set["extra"], true);
        assert_eq!(get(&format!("{k}/api/card-image?a=Bea"), None).0, 404);

        // the files come from the disk, by the old paths only
        shared
            .src
            .db()
            .conn()
            .execute_batch("CREATE TABLE achievement_counters (key TEXT PRIMARY KEY, value INTEGER NOT NULL DEFAULT 0);")
            .unwrap();
        let enc = |p: &str| urlencoding::encode(p).into_owned();
        assert_eq!(get(&format!("{k}/api/file?p={}", enc("Ahri/Patreon/2026/03/Moved/m.png")), None), (200, b"moved".to_vec()));
        assert_eq!(get(&format!("{k}/api/file?p={}", enc("Bea/Fanbox/2025/01/Set/b.png")), None), (200, b"bea".to_vec()));
        // whole files the phone app takes count as sent to the phone, a piece (the
        // player) doesn't
        assert_eq!(get(&format!("{k}/api/file?p={}", enc("Bea/Fanbox/2025/01/Set/b.png")), Some("bytes=0-1")).0, 206);
        let sent: i64 = shared
            .src
            .db()
            .conn()
            .query_row("SELECT value FROM achievement_counters WHERE key = 'phone_files'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sent, 2);
        assert_eq!(get(&format!("{k}/api/file?p={}", enc("Ahri/Patreon/2026/04/Pack/../loose.png")), None).0, 400);
        assert_eq!(get(&format!("{k}/api/file?p={}", enc(&on_disk(&bea.join("b.png")).to_string_lossy())), None).0, 400);
        let (code, body) = get(&format!("{k}/api/versions?p={}", enc("Ahri/Patreon/2026/03/Moved/m.png")), None);
        assert_eq!(code, 200);
        let list: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(list["list"].as_array().unwrap().len(), 1);
        // a version of it goes with the others, not onto the disk
        let png = b"\x89PNG\r\n\x1a\nedited on the phone";
        let (code, body) = put(&format!("{k}/api/version?p={}", enc("Ahri/Patreon/2026/03/Moved/m.png")), png, None);
        assert_eq!((code, body["result"].as_str()), (201, Some("added")));
        assert_eq!(std::fs::read_dir(base.join("versions")).unwrap().count(), 2);

        // nothing from the phone goes into a reward on the disk (MiColl would make it a
        // second reward at the old place), next to one is fine
        let up = |p: &str| format!("{k}/api/upload?p={}", enc(p));
        assert_eq!(put(&up("Ahri/Patreon/2026/03/Moved/m.png"), b"other", None).0, 409);
        assert_eq!(put(&up("Ahri/Patreon/2026/04/new.png"), b"other", None).0, 409);
        assert!(!march.join("Moved").exists() && !april.exists());
        assert_eq!(put(&up("Ahri/Patreon/2026/03/New/n.png"), b"new one", None).0, 201);
        // check: there already, or "misd" so the phone doesn't send it
        let ask = || {
            post(
                &format!("{k}/api/check"),
                &serde_json::json!({ "files": [
                    { "p": "Bea/Fanbox/2025/01/Set/b.png", "sha256": sha_hex(b"bea") },
                    { "p": "Bea/Fanbox/2025/01/Set/b.png", "sha256": sha_hex(b"new") },
                    { "p": "Ahri/Patreon/2026/03/Set/x.png", "sha256": sha_hex(b"new") },
                ]}),
            )
            .1
        };
        let body = ask();
        assert_eq!(body["files"][0]["result"], "same");
        assert_eq!(body["files"][1]["result"], "misd");
        assert_eq!(body["files"][2]["result"], "new");

        // copied back by hand: a reward in both places, each file once
        file(&march.join("Moved/m.png"), b"moved");
        file(&march.join("Moved/h.png"), b"hand");
        let g = gallery();
        let mv = reward(&month(&artist(&g, "Ahri").unwrap(), "Ahri/Patreon/2026/03").unwrap(), "Moved").unwrap();
        assert_eq!(paths(&mv), ["Ahri/Patreon/2026/03/Moved/h.png", "Ahri/Patreon/2026/03/Moved/m.png"]);
        std::fs::remove_dir_all(march.join("Moved")).unwrap();

        // unplugged: what's on the disk is left out, no error, and still nothing goes there
        std::fs::remove_file(disk.join(sd::MARKER)).unwrap();
        let g = gallery();
        assert!(artist(&g, "Bea").is_none());
        let ahri = artist(&g, "Ahri").unwrap();
        assert!(month(&ahri, "Ahri/Patreon/2026/04").is_none());
        assert!(reward(&month(&ahri, "Ahri/Patreon/2026/03").unwrap(), "Moved").is_none());
        assert_eq!(get(&format!("{k}/api/file?p={}", enc("Bea/Fanbox/2025/01/Set/b.png")), None).0, 404);
        assert_eq!(put(&up("Ahri/Patreon/2026/03/Moved/m.png"), b"other", None).0, 409);
        let body = ask();
        assert_eq!((body["files"][0]["result"].as_str(), body["files"][1]["result"].as_str()), (Some("misd"), Some("misd")));

        for _ in 0..WORKERS {
            server.unblock();
        }
        drop(server);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// a folder is an extra when MiColl has rewards there (or below, for a subfolder
    /// reward) and all of them are extras
    #[test]
    fn extras_count_the_rewards_below() {
        let extras: BTreeMap<String, bool> = [
            ("c:\\m\\extra\\sketches", true),
            ("c:\\m\\extra\\wip", true),
            ("c:\\m\\mixed", false),
            ("c:\\m\\mixed\\bonus", true),
            ("c:\\m\\extras2", false),
            ("c:\\m", true),
        ]
        .into_iter()
        .map(|(k, e)| (k.to_string(), e))
        .collect();
        assert!(all_extra(&extras, "c:\\m\\extra", true), "only deeper rewards, all extras");
        assert!(!all_extra(&extras, "c:\\m\\mixed", true));
        assert!(!all_extra(&extras, "c:\\m\\none", true), "nothing in MiColl");
        assert!(!all_extra(&extras, "c:\\m\\extras2", true), "a longer name isn't below");
        // the pictures right in the month folder: only the folder itself counts
        assert!(all_extra(&extras, "c:\\m", false));
        assert!(!all_extra(&extras, "c:\\m\\extra", false));
    }

    #[test]
    fn serves_only_with_the_key() {
        let base = std::env::temp_dir().join(format!("micoll_bridge_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("MiColl");
        let reward = root.join("Ahri").join("Patreon").join("2026").join("03").join("Set");
        std::fs::create_dir_all(&reward).unwrap();
        std::fs::create_dir_all(root.join(indexer::GRAVEYARD_DIR).join("Old").join("Patreon").join("2025").join("01").join("R")).unwrap();
        std::fs::write(root.join(indexer::GRAVEYARD_DIR).join("Old").join("Patreon").join("2025").join("01").join("R").join("x.png"), b"x").unwrap();
        // a name that's on top too: the one on top wins
        std::fs::create_dir_all(root.join(indexer::GRAVEYARD_DIR).join("ahri").join("Patreon").join("2024").join("01").join("R")).unwrap();
        std::fs::write(root.join(indexer::GRAVEYARD_DIR).join("ahri").join("Patreon").join("2024").join("01").join("R").join("y.png"), b"y").unwrap();
        // a pause month (marker, no media) and an empty month (left out)
        let pause = root.join("Ahri").join("Patreon").join("2026").join("02");
        std::fs::create_dir_all(&pause).unwrap();
        std::fs::write(pause.join(db::SKIP_MARKER), b"skipped").unwrap();
        std::fs::create_dir_all(root.join("Ahri").join("Patreon").join("2026").join("01")).unwrap();
        image::RgbImage::from_pixel(64, 48, image::Rgb([200, 40, 90])).save(reward.join("a.png")).unwrap();
        std::fs::write(reward.join("clip.mp4"), b"0123456789").unwrap();
        let dek = crypto::generate_dek();
        std::fs::write(reward.join("secret.jpg"), dek.encrypt_bytes(b"hidden bytes")).unwrap();

        let run = |key: Option<[u8; 32]>| {
            let src = TestSource {
                db: test_db(&base, false),
                cache: base.join("cache"),
                versions: base.join("versions"),
                key,
                arrivals: Arc::default(),
            };
            // a tier on the reward and the creator's tier list
            {
                let c = src.db.lock().unwrap();
                c.execute("INSERT INTO rewards (folder_path, tier, notes) VALUES (?1, '2', 'Bonus PSD missing')", [reward.to_string_lossy()]).unwrap();
                // a release number on the month, in another spelling of the folder
                let month = reward.parent().unwrap().to_string_lossy().to_uppercase();
                c.execute("INSERT INTO periods (folder_path, preview_image, number) VALUES (?1, '', 42)", [month]).unwrap();
                c.execute(
                    r#"UPDATE artists SET tier_list = '[{"name":"1","platform":"Patreon"},{"name":"2","platform":null},{"name":"1","platform":"Fanbox"}]'"#,
                    [],
                )
                .unwrap();
                // pinned on the desktop (Ahri is id 1, 7 doesn't exist)
                db::set_setting(&c, "ui_prefs", r#"{"micoll.pins":"[\"1\",\"7\"]","micoll.accent":"sakura"}"#).unwrap();
                // hidden on the desktop's dashboard
                c.execute("UPDATE artists SET hidden = 1 WHERE name = 'AHRI' COLLATE NOCASE", []).unwrap();
            }
            let shared = Arc::new(Shared::new(Box::new(src), "testkey1234".into(), HashSet::new()));
            let server = serve(0, shared).unwrap();
            let port = server.server_addr().to_ip().unwrap().port();
            (server, format!("http://127.0.0.1:{port}"))
        };

        let (server, url) = run(None);
        assert_eq!(get(&format!("{url}/api/ping"), None).0, 401);
        assert_eq!(get(&format!("{url}/k/wrongkey123/api/ping"), None).0, 401);
        let k = format!("{url}/k/testkey1234");
        let (code, body) = get(&format!("{k}/api/ping"), None);
        assert_eq!(code, 200);
        assert!(String::from_utf8_lossy(&body).contains("micoll-bridge"));

        let (code, body) = get(&format!("{k}/api/gallery"), None);
        assert_eq!(code, 200);
        let g: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let artists = g.as_array().unwrap();
        // the graveyard's creators come along, marked; a name on top wins
        assert_eq!(artists.len(), 2);
        assert_eq!(artists[0]["name"], "Ahri");
        assert_eq!(artists[0]["kind"], "artist");
        assert!(artists[0].get("graveyard").is_none());
        assert_eq!(artists[1]["name"], "Old");
        assert_eq!(artists[1]["graveyard"], true);
        let grave = indexer::GRAVEYARD_DIR;
        assert_eq!(artists[1]["platforms"][0]["months"][0]["rewards"][0]["cover"], format!("{grave}/Old/Patreon/2025/01/R/x.png"));
        let months = artists[0]["platforms"][0]["months"].as_array().unwrap();
        // the pause goes along without rewards, the empty folder doesn't
        assert_eq!(months.len(), 2);
        assert_eq!(months[1]["label"], "02.26");
        assert_eq!(months[1]["skipped"], true);
        assert_eq!(months[1]["rewards"], serde_json::json!([]));
        assert!(months[1].get("number").is_none());
        let month = &months[0];
        assert_eq!(month["label"], "03.26");
        assert_eq!(month["skipped"], false);
        assert_eq!(month["number"], 42);
        assert_eq!(month["rewards"][0]["images"].as_array().unwrap().len(), 3);
        assert_eq!(month["rewards"][0]["cover"], "Ahri/Patreon/2026/03/Set/a.png");
        // the tier goes along, and the creator's list
        assert_eq!(month["rewards"][0]["tier"], "2");
        assert_eq!(month["rewards"][0]["notes"], "Bonus PSD missing");
        assert_eq!(artists[0]["tiers"], serde_json::json!(["1", "2"]));
        assert_eq!(artists[0]["pinned"], true);
        assert_eq!(artists[0]["hidden"], true);
        // with their platforms, in the creator's order
        assert_eq!(
            artists[0]["tierList"],
            serde_json::json!([
                { "name": "1", "platform": "Patreon" },
                { "name": "2", "platform": null },
                { "name": "1", "platform": "Fanbox" },
            ])
        );

        let (code, body) = get(&format!("{k}/api/thumb?p=Ahri%2FPatreon%2F2026%2F03%2FSet%2Fa.png&s=300"), None);
        assert_eq!(code, 200);
        assert_eq!(&body[..2], &[0xFF, 0xD8]);

        let clip = format!("{k}/api/file?p=Ahri/Patreon/2026/03/Set/clip.mp4");
        assert_eq!(get(&clip, None), (200, b"0123456789".to_vec()));
        assert_eq!(get(&clip, Some("bytes=2-5")), (206, b"2345".to_vec()));
        assert_eq!(get(&format!("{k}/api/file?p=..%2F..%2Fsecret.txt"), None).0, 400);
        assert_eq!(get(&format!("{k}/api/file?p=Ahri/none.jpg"), None).0, 404);
        // the graveyard is served like the top, hidden folders aren't
        let grave = urlencoding::encode(indexer::GRAVEYARD_DIR);
        assert_eq!(get(&format!("{k}/api/file?p={grave}/Old/Patreon/2025/01/R/x.png"), None), (200, b"x".to_vec()));
        assert_eq!(get(&format!("{k}/api/thumb?p={grave}%2FOld%2FPatreon%2F2025%2F01%2FR%2Fx.png"), None).0, 500, "not a real png, but the path is accepted");
        assert_eq!(get(&format!("{k}/api/file?p={grave}/.hidden/x.png"), None).0, 400);
        assert_eq!(get(&format!("{k}/api/file?p={grave}/{grave}/Old/x.png"), None).0, 400);
        assert_eq!(get(&format!("{k}/api/file?p={grave}/../Ahri/Patreon/2026/03/Set/clip.mp4"), None).0, 400);
        assert_eq!(get(&format!("{k}/api/file?p=Ahri/.hidden/x.png"), None).0, 400);

        // encrypted: nothing while locked
        let secret = format!("{k}/api/file?p=Ahri/Patreon/2026/03/Set/secret.jpg");
        assert_eq!(get(&secret, None).0, 503);
        for _ in 0..WORKERS {
            server.unblock();
        }
        drop(server);

        let (_server, url) = run(Some(dek.raw()));
        let secret = format!("{url}/k/testkey1234/api/file?p=Ahri/Patreon/2026/03/Set/secret.jpg");
        assert_eq!(get(&secret, None), (200, b"hidden bytes".to_vec()));
        assert_eq!(get(&secret, Some("bytes=0-5")), (206, b"hidden".to_vec()));

        let _ = std::fs::remove_dir_all(&base);
    }

    /// /api/templates hands out the stored template files byte for byte, leaves out
    /// the ones without a file and needs the key like everything else.
    #[test]
    fn sends_the_applied_templates() {
        let base = std::env::temp_dir().join(format!("micoll_bridge_tpl_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("MiColl")).unwrap();
        let src = TestSource {
            db: test_db(&base, false),
            cache: base.join("cache"),
            versions: base.join("versions"),
            key: None,
            arrivals: Arc::default(),
        };
        // a signed file: whitespace and all must stay as it is
        let signed = "{
  \"name\": \"2026\",
  \"signature\": \"abc==\"
}  ";
        {
            let c = src.db.lock().unwrap();
            c.execute("INSERT INTO artists (name, kind) VALUES ('Zed', 'artist')", []).unwrap();
            let add = |artist: &str, name: &str, verified: i64, raw: Option<&str>| {
                c.execute(
                    "INSERT INTO applied_templates (artist_id, name, verified, coverage, raw)
                     SELECT id, ?2, ?3, '[]', ?4 FROM artists WHERE name = ?1",
                    rusqlite::params![artist, name, verified, raw],
                )
                .unwrap();
            };
            add("Zed", "Old", 0, Some("{\"name\":\"Old\"}"));
            add("Ahri", "2026", 1, Some(signed));
            add("Ahri", "Lost", 0, None);
            add("Ahri", "Empty", 0, Some(""));
        }
        let shared = Arc::new(Shared::new(Box::new(src), "testkey1234".into(), HashSet::new()));
        let server = serve(0, shared).unwrap();
        let port = server.server_addr().to_ip().unwrap().port();

        let (code, body) = get(&format!("http://127.0.0.1:{port}/k/testkey1234/api/templates"), None);
        assert_eq!(code, 200);
        let t: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            t,
            serde_json::json!([
                { "artist": "Ahri", "name": "2026", "verified": true, "raw": signed },
                { "artist": "Zed", "name": "Old", "verified": false, "raw": "{\"name\":\"Old\"}" },
            ])
        );
        assert_eq!(get(&format!("http://127.0.0.1:{port}/k/wrongkey99/api/templates"), None).0, 401);

        for _ in 0..WORKERS {
            server.unblock();
        }
        drop(server);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Covers picked by hand go along as chosenCover (and as the shown cover), an
    /// automatic reward cover doesn't. A card image outside the collection comes from
    /// /api/card-image, everything else there is a 404.
    #[test]
    fn sends_the_chosen_covers() {
        let base = std::env::temp_dir().join(format!("micoll_bridge_cov_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("MiColl");
        let month = root.join("Ahri").join("Patreon").join("2026").join("03");
        let (set, other) = (month.join("Set"), month.join("Other"));
        std::fs::create_dir_all(&set).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        for f in [set.join("a.png"), set.join("b.png"), other.join("c.png")] {
            std::fs::write(f, b"img").unwrap();
        }
        let card = base.join("covers").join("ahri.jpg");
        std::fs::create_dir_all(card.parent().unwrap()).unwrap();
        std::fs::write(&card, b"card bytes").unwrap();

        let src = TestSource {
            db: test_db(&base, false),
            cache: base.join("cache"),
            versions: base.join("versions"),
            key: None,
            arrivals: Arc::default(),
        };
        {
            let c = src.db.lock().unwrap();
            // the database may spell the folder in another case and with backslashes
            let shout = |p: &Path| p.to_string_lossy().replace("MiColl", "MICOLL").replace('/', "\\");
            c.execute("INSERT INTO periods (folder_path, preview_image) VALUES (?1, ?2)", [shout(&month), shout(&set.join("b.png"))]).unwrap();
            c.execute("INSERT INTO rewards (folder_path, cover_image, cover_custom) VALUES (?1, ?2, 1)", [shout(&set), shout(&set.join("b.png"))]).unwrap();
            // picked automatically: not sent
            c.execute("INSERT INTO rewards (folder_path, cover_image, cover_custom) VALUES (?1, ?2, 0)", [shout(&other), shout(&other.join("c.png"))]).unwrap();
            c.execute("UPDATE artists SET preview_image = ?1", [card.to_string_lossy()]).unwrap();
        }
        let shared = Arc::new(Shared::new(Box::new(src), "testkey1234".into(), HashSet::new()));
        let server = serve(0, shared.clone()).unwrap();
        let k = format!("http://127.0.0.1:{}/k/testkey1234", server.server_addr().to_ip().unwrap().port());

        let (code, body) = get(&format!("{k}/api/gallery"), None);
        assert_eq!(code, 200);
        let g: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let a = &g[0];
        // the card image is outside the collection: no chosenCover, the first cover stays
        assert!(a.get("chosenCover").is_none());
        let m = &a["platforms"][0]["months"][0];
        assert_eq!(m["chosenCover"], "Ahri/Patreon/2026/03/Set/b.png");
        assert_eq!(m["coverImage"], "Ahri/Patreon/2026/03/Set/b.png");
        let rewards = m["rewards"].as_array().unwrap();
        let by_title = |t: &str| rewards.iter().find(|r| r["title"] == t).unwrap();
        assert_eq!(by_title("Set")["chosenCover"], "Ahri/Patreon/2026/03/Set/b.png");
        assert_eq!(by_title("Set")["cover"], "Ahri/Patreon/2026/03/Set/b.png");
        assert!(by_title("Other").get("chosenCover").is_none());
        // no notes set: the field is left out
        assert!(by_title("Set").get("notes").is_none());

        assert_eq!(get(&format!("{k}/api/card-image?a=ahri"), None), (200, b"card bytes".to_vec()));
        assert_eq!(get(&format!("{k}/api/card-image?a=Nobody"), None).0, 404);
        assert_eq!(get(&format!("{k}/api/card-image"), None).0, 400);

        // a creator picture inside the collection is a chosenCover, not a card image
        shared.src.db().conn().execute("UPDATE artists SET preview_image = ?1", [set.join("a.png").to_string_lossy()]).unwrap();
        let (_, body) = get(&format!("{k}/api/gallery"), None);
        let g: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(g[0]["chosenCover"], "Ahri/Patreon/2026/03/Set/a.png");
        assert_eq!(g[0]["previewPath"], "Ahri/Patreon/2026/03/Set/a.png");
        assert_eq!(get(&format!("{k}/api/card-image?a=Ahri"), None).0, 404);
        // a file that's gone isn't sent either
        std::fs::remove_file(set.join("a.png")).unwrap();
        let (_, body) = get(&format!("{k}/api/gallery"), None);
        let g: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(g[0].get("chosenCover").is_none());

        // covers inside the collection: no ownCover, /api/own-cover has nothing
        let m = &g[0]["platforms"][0]["months"][0];
        assert!(m.get("ownCover").is_none());
        assert_eq!(get(&format!("{k}/api/own-cover?f=Ahri/Patreon/2026/03"), None).0, 404);

        // crops in covers/: the size goes along, the file comes from /api/own-cover,
        // the month before the reward
        let crop = |name: &str, bytes: &[u8]| {
            let f = base.join("covers").join(name);
            std::fs::write(&f, bytes).unwrap();
            f.to_string_lossy().into_owned()
        };
        {
            let c = shared.src.db().conn();
            c.execute("UPDATE periods SET preview_image = ?1", [crop("month.jpg", b"month crop")]).unwrap();
            c.execute("UPDATE rewards SET cover_image = ?1 WHERE cover_custom = 1", [crop("set.jpg", b"set crop!!")]).unwrap();
            // picked automatically: still not sent
            c.execute("UPDATE rewards SET cover_image = ?1 WHERE cover_custom = 0", [crop("other.jpg", b"x")]).unwrap();
        }
        let (_, body) = get(&format!("{k}/api/gallery"), None);
        let g: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let m = &g[0]["platforms"][0]["months"][0];
        assert_eq!(m["ownCover"], 10);
        assert!(m.get("chosenCover").is_none());
        let rewards = m["rewards"].as_array().unwrap();
        let by_title = |t: &str| rewards.iter().find(|r| r["title"] == t).unwrap();
        assert_eq!(by_title("Set")["ownCover"], 10);
        assert!(by_title("Other").get("ownCover").is_none());
        assert_eq!(get(&format!("{k}/api/own-cover?f=Ahri/Patreon/2026/03"), None), (200, b"month crop".to_vec()));
        assert_eq!(get(&format!("{k}/api/own-cover?f=Ahri%2FPatreon%2F2026%2F03%2FSet"), None), (200, b"set crop!!".to_vec()));
        assert_eq!(get(&format!("{k}/api/own-cover?f=Ahri/Patreon/2026/03/Other"), None).0, 404);
        assert_eq!(get(&format!("{k}/api/own-cover?f=../covers"), None).0, 400);
        assert_eq!(get(&format!("{k}/api/own-cover"), None).0, 400);
        // extras: all of MiColl's rewards in the folder or below are extras
        {
            let c = shared.src.db().conn();
            let shout = |p: &Path| p.to_string_lossy().to_uppercase();
            c.execute("UPDATE rewards SET is_extra = 1 WHERE cover_custom = 0", []).unwrap();
            c.execute("INSERT INTO rewards (folder_path, is_extra) VALUES (?1, 1)", [shout(&other.join("Sketches"))]).unwrap();
            // one under Set is an extra, Set itself isn't
            c.execute("INSERT INTO rewards (folder_path, is_extra) VALUES (?1, 1)", [shout(&set.join("Bonus"))]).unwrap();
        }
        let (_, body) = get(&format!("{k}/api/gallery"), None);
        let g: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let rewards = g[0]["platforms"][0]["months"][0]["rewards"].as_array().unwrap();
        let by_title = |t: &str| rewards.iter().find(|r| r["title"] == t).unwrap();
        assert_eq!(by_title("Other")["extra"], true);
        assert!(by_title("Set").get("extra").is_none());

        let wrong = k.replace("testkey1234", "wrongkey99");
        assert_eq!(get(&format!("{wrong}/api/own-cover?f=Ahri/Patreon/2026/03"), None).0, 401);

        for _ in 0..WORKERS {
            server.unblock();
        }
        drop(server);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Uploads never replace a file: same content is skipped, other content gets a
    /// number. Versions are only added. Encrypted collections get encrypted files.
    #[test]
    fn uploads_never_overwrite() {
        for encrypted in [false, true] {
            let base = std::env::temp_dir().join(format!("micoll_bridge_up_{}_{encrypted}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let root = base.join("MiColl");
            let reward = root.join("Ahri").join("Patreon").join("2026").join("03").join("Set");
            std::fs::create_dir_all(&reward).unwrap();
            let dek = crypto::generate_dek();
            let mut png = Vec::new();
            image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            let orig = reward.join("a.png");
            if encrypted {
                std::fs::write(&orig, dek.encrypt_bytes(&png)).unwrap();
            } else {
                std::fs::write(&orig, &png).unwrap();
            }

            let arrivals: Arc<Mutex<Vec<(Vec<String>, usize, usize)>>> = Arc::default();
            let db = test_db(&base, encrypted);
            db.lock().unwrap().execute("INSERT INTO images (file_path) VALUES (?1)", [orig.to_string_lossy()]).unwrap();
            let src = TestSource {
                db,
                cache: base.join("cache"),
                versions: base.join("versions"),
                key: Some(dek.raw()),
                arrivals: arrivals.clone(),
            };
            let shared = Arc::new(Shared::new(Box::new(src), "testkey1234".into(), HashSet::new()));
            let server = serve(0, shared).unwrap();
            let k = format!("http://127.0.0.1:{}/k/testkey1234", server.server_addr().to_ip().unwrap().port());
            let up = |p: &str| format!("{k}/api/upload?p={}", urlencoding::encode(p));

            // the same picture that's there: skipped, the file stays as it was
            let before = std::fs::read(&orig).unwrap();
            let (code, body) = put(&up("Ahri/Patreon/2026/03/Set/a.png"), &png, None);
            assert_eq!((code, body["result"].as_str()), (200, Some("same")));
            assert_eq!(std::fs::read(&orig).unwrap(), before);

            // other content, same name: a new name, the old file untouched
            let (code, body) = put(&up("Ahri/Patreon/2026/03/Set/a.png"), b"other bytes", None);
            assert_eq!((code, body["result"].as_str(), body["path"].as_str()), (201, Some("renamed"), Some("Ahri/Patreon/2026/03/Set/a (2).png")));
            assert_eq!(std::fs::read(&orig).unwrap(), before);
            // and again: that one is the same now
            let (code, body) = put(&up("Ahri/Patreon/2026/03/Set/a.png"), b"other bytes", None);
            assert_eq!((code, body["path"].as_str()), (200, Some("Ahri/Patreon/2026/03/Set/a (2).png")));
            // differs only in upper/lower case: still the same file on Windows
            let (code, _) = put(&up("Ahri/Patreon/2026/03/Set/A.PNG"), &png, None);
            assert_eq!(code, 200);

            // a new reward folder for a new creator
            let (code, body) = put(&up("Neu/Patreon/2026/04/R/b.jpg"), b"jpeg bytes", Some(&sha_hex(b"jpeg bytes")));
            assert_eq!((code, body["result"].as_str()), (201, Some("saved")));
            let saved = root.join("Neu").join("Patreon").join("2026").join("04").join("R").join("b.jpg");
            assert_eq!(crypto::file_is_encrypted(&saved), encrypted);
            assert_eq!(content_hash(&saved, Some(dek.raw())), Some(sha_hex(b"jpeg bytes")));

            // refused: wrong checksum, bad paths, not media, not PUT
            assert_eq!(put(&up("Neu/Patreon/2026/04/R/c.jpg"), b"x", Some("00")).0, 422);
            assert!(!root.join("Neu").join("Patreon").join("2026").join("04").join("R").join("c.jpg").exists());
            assert_eq!(put(&up("../evil.jpg"), b"x", None).0, 400);
            assert_eq!(put(&up("Ahri/x.jpg"), b"x", None).0, 400);
            assert_eq!(put(&up("Ahri/Patreon/notes.txt"), b"x", None).0, 400);
            assert_eq!(put(&up(&format!("{}/Old/P/x.jpg", indexer::GRAVEYARD_DIR)), b"x", None).0, 400);
            assert_eq!(get(&up("Ahri/Patreon/2026/03/Set/z.png"), None).0, 405);
            // no temp files left behind
            let parts = walkdir::WalkDir::new(&root).into_iter().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".part")).count();
            assert_eq!(parts, 0);

            // versions: only added, never the active one, the same one twice is "same"
            let ver = format!("{k}/api/version?p={}&label=phone", urlencoding::encode("Ahri/Patreon/2026/03/Set/a.png"));
            let mut edited = Vec::new();
            image::RgbImage::from_pixel(8, 8, image::Rgb([9, 9, 9]))
                .write_to(&mut std::io::Cursor::new(&mut edited), image::ImageFormat::Jpeg)
                .unwrap();
            let (code, body) = put(&ver, &edited, None);
            assert_eq!((code, body["result"].as_str()), (201, Some("added")));
            let id = body["id"].as_i64().unwrap();
            let (code, body) = put(&ver, &edited, None);
            assert_eq!((code, body["result"].as_str(), body["id"].as_i64()), (200, Some("same"), Some(id)));
            assert_eq!(put(&ver, &png, None).1["result"], "same");
            assert_eq!(put(&ver, b"not a picture", None).0, 415);

            // the way back: counted in the gallery, listed with the checksum of exactly
            // what version-file sends, and that's the bytes the phone sent
            let gal = get(&format!("{k}/api/gallery"), None).1;
            let g: serde_json::Value = serde_json::from_slice(&gal).unwrap();
            let imgs = g.as_array().unwrap().iter().find(|a| a["name"] == "Ahri").unwrap()["platforms"][0]["months"][0]["rewards"][0]["images"].clone();
            let a = imgs.as_array().unwrap().iter().find(|i| i["name"] == "a.png").unwrap();
            assert_eq!(a["versions"].as_u64(), Some(1));
            assert!(a.get("cleanVersion").is_none());
            assert!(imgs.as_array().unwrap().iter().filter(|i| i["name"] != "a.png").all(|i| i.get("versions").is_none()));
            let vl = format!("{k}/api/versions?p={}", urlencoding::encode("Ahri/Patreon/2026/03/Set/a.png"));
            let (code, body) = get(&vl, None);
            assert_eq!(code, 200);
            let list: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(list["list"][0]["id"].as_i64(), Some(id));
            assert_eq!(list["list"][0]["sha256"].as_str(), Some(sha_hex(&edited).as_str()));
            assert_eq!(list["list"][0]["size"].as_u64(), Some(edited.len() as u64));
            assert_eq!(list["list"][0]["label"].as_str(), Some("phone"));
            // the original stays the active one
            assert!(list["active"].is_null());
            assert_eq!(get(&format!("{k}/api/version-file?id={id}"), None), (200, edited.clone()));
            assert_eq!(get(&format!("{k}/api/version-file?id=999"), None).0, 404);
            assert_eq!(get(&format!("{k}/api/versions?p={}", urlencoding::encode("Ahri/none.png")), None).0, 404);
            drop(server);

            // MiColl re-read both creators once, after the phone stopped
            std::thread::sleep(SETTLE * 3);
            let got = arrivals.lock().unwrap().clone();
            let files: usize = got.iter().map(|a| a.1).sum();
            let versions: usize = got.iter().map(|a| a.2).sum();
            assert_eq!((files, versions), (2, 1));
            assert!(got.iter().any(|a| a.0 == vec!["Ahri".to_string(), "Neu".to_string()]));

            let vfile = std::fs::read_dir(base.join("versions")).unwrap().flatten().map(|e| e.path()).collect::<Vec<_>>();
            assert_eq!(vfile.len(), 1);
            assert_eq!(vfile[0].file_name().unwrap().to_string_lossy(), format!("{id}.jpg"));
            assert_eq!(crypto::file_is_encrypted(&vfile[0]), encrypted);
            let _ = std::fs::remove_dir_all(&base);
        }
    }

    /// What MiColl does when the phone stopped sending: the creator (new or known)
    /// is read in like F5, against the real database.
    #[test]
    fn arrivals_show_up_in_micoll() {
        let base = std::env::temp_dir().join(format!("micoll_bridge_idx_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("MiColl");
        let reward = root.join("Neu").join("Patreon").join("2026").join("04").join("Set");
        std::fs::create_dir_all(&reward).unwrap();
        image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3])).save(reward.join("a.png")).unwrap();
        let conn = db::open(&base.join("micoll.db")).unwrap();

        reindex_creator(&conn, &root, "Neu").unwrap();
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM images i JOIN rewards r ON r.id = i.reward_id JOIN periods p ON p.id = r.period_id
                 JOIN artists a ON a.id = p.artist_id WHERE a.name = 'Neu'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);

        // a second picture later: the same creator, now two
        image::RgbImage::from_pixel(8, 8, image::Rgb([4, 5, 6])).save(reward.join("b.png")).unwrap();
        reindex_creator(&conn, &root, "Neu").unwrap();
        let artists: i64 = conn.query_row("SELECT COUNT(*) FROM artists WHERE name = 'Neu'", [], |r| r.get(0)).unwrap();
        let images: i64 = conn.query_row("SELECT COUNT(*) FROM images", [], |r| r.get(0)).unwrap();
        assert_eq!((artists, images), (1, 2));

        // where they landed: one reward, two files and a version of the first one
        let a = reward.join("a.png");
        let places = arrived_places(&conn, &[a.clone(), reward.join("b.png"), root.join("gone.png")], &[a]);
        assert_eq!(places.len(), 1);
        let p = &places[0];
        assert_eq!((p.creator.as_str(), p.reward.as_str(), p.files, p.versions), ("Neu", "Set", 2, 1));
        let period: i64 = conn.query_row("SELECT period_id FROM rewards WHERE id = ?1", [p.reward_id], |r| r.get(0)).unwrap();
        assert_eq!(period, p.period_id);

        // in the history, and undone from there: a creator the phone made goes again,
        // the files to the "Recycle Bin" (a folder here, not the real one)
        let bin = base.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let recycle = |p: &Path| std::fs::rename(p, bin.join(p.file_name().unwrap())).map_err(|e| e.to_string());
        log_arrivals(&conn, &root, &[(reward.join("a.png"), Some(root.join("Neu"))), (reward.join("b.png"), Some(root.join("Neu")))], &[]);
        let row = history::latest_open(&conn).unwrap().unwrap();
        assert_eq!((row.action.as_str(), row.kind.as_str(), row.count), ("phone", "image", 2));
        assert_eq!(row.artist.as_deref(), Some("Neu"));
        assert!(history::undoable(&row));
        assert_eq!(row.items[0].back, Some(p.reward_id));
        undo_phone(&conn, &row, &recycle).unwrap();
        assert!(!root.join("Neu").exists());
        assert!(bin.join("a.png").is_file() && bin.join("b.png").is_file());
        let artists: i64 = conn.query_row("SELECT COUNT(*) FROM artists WHERE name = 'Neu'", [], |r| r.get(0)).unwrap();
        assert_eq!(artists, 0);

        // into a reward that was there before: it stays, only what came is taken back
        let old = root.join("Alt").join("Patreon").join("2026").join("05").join("Set");
        std::fs::create_dir_all(&old).unwrap();
        image::RgbImage::from_pixel(8, 8, image::Rgb([7, 7, 7])).save(old.join("mine.png")).unwrap();
        reindex_creator(&conn, &root, "Alt").unwrap();
        image::RgbImage::from_pixel(8, 8, image::Rgb([8, 8, 8])).save(old.join("phone.png")).unwrap();
        reindex_creator(&conn, &root, "Alt").unwrap();
        log_arrivals(&conn, &root, &[(old.join("phone.png"), None)], &[]);
        let row = history::latest_open(&conn).unwrap().unwrap();
        // something changed in between: nothing is touched
        std::fs::rename(old.join("phone.png"), old.join("moved.png")).unwrap();
        assert!(undo_phone(&conn, &row, &recycle).unwrap_err().starts_with("undo:changed:"));
        assert!(old.join("mine.png").is_file() && old.join("moved.png").is_file());
        std::fs::rename(old.join("moved.png"), old.join("phone.png")).unwrap();
        undo_phone(&conn, &row, &recycle).unwrap();
        assert!(old.join("mine.png").is_file() && !old.join("phone.png").exists());
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM images WHERE file_path LIKE '%Alt%'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 1);

        // a version from the phone: removed again, its file to the bin
        let vfile = base.join("v1.png");
        std::fs::write(&vfile, b"v").unwrap();
        let mine = old.join("mine.png");
        let vid = db::add_image_version(&conn, &mine.to_string_lossy(), &vfile.to_string_lossy(), Some("Phone")).unwrap();
        log_arrivals(&conn, &root, &[], &[(mine.clone(), vid)]);
        let row = history::latest_open(&conn).unwrap().unwrap();
        assert_eq!((row.action.as_str(), row.kind.as_str()), ("phone", "version"));
        assert!(history::undoable(&row));
        undo_phone(&conn, &row, &recycle).unwrap();
        assert!(bin.join("v1.png").is_file());
        assert!(db::list_image_versions(&conn, &mine.to_string_lossy()).unwrap().0.is_empty());
        drop(conn);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn only_file_transfers_keep_the_pc_awake() {
        for r in ["/api/file", "/api/version-file", "/api/upload", "/api/version"] {
            assert!(moves_files(r), "{r}");
        }
        for r in ["/api/ping", "/api/gallery", "/api/thumb", "/api/meta", "/api/templates", "/"] {
            assert!(!moves_files(r), "{r}");
        }
    }

    /// The newest "Watermark removed" version is named, never an own edit and never one
    /// whose file isn't there.
    #[test]
    fn the_version_without_watermark_is_told_apart() {
        let base = std::env::temp_dir().join(format!("micoll-bridge-clean-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE image_versions (id INTEGER PRIMARY KEY, orig_path TEXT NOT NULL, file_path TEXT NOT NULL, label TEXT);")
            .unwrap();
        let file = |n: &str| {
            let f = base.join(n);
            std::fs::write(&f, b"v").unwrap();
            f.to_string_lossy().into_owned()
        };
        let wm = Some(crate::WM_VERSION_LABEL);
        for (id, orig, f, label) in [
            (1, "C:/c/a.png", file("1.png"), wm),
            (2, "C:/c/a.png", file("2.png"), wm),
            (3, "C:/c/a.png", file("3.png"), None),
            (4, "C:/c/a.png", file("4.png"), Some("Phone")),
            // being written / lost
            (5, "C:/c/a.png", String::new(), wm),
            (6, "C:/c/a.png", base.join("gone.png").to_string_lossy().into_owned(), wm),
            (7, "C:/c/b.png", file("7.png"), None),
            (8, "C:/c/c.png", String::new(), wm),
        ] {
            conn.execute("INSERT INTO image_versions VALUES (?1, ?2, ?3, ?4)", rusqlite::params![id, orig, f, label]).unwrap();
        }
        let got = version_counts(&conn, &SdView::default()).unwrap();
        let of = |p: &str| got.get(&path_key(Path::new(p)));
        assert_eq!(of("C:/c/a.png"), Some(&Versions { count: 6, clean: Some(2) }));
        assert_eq!(of("C:/c/b.png"), Some(&Versions { count: 1, clean: None }));
        assert_eq!(of("C:/c/c.png"), Some(&Versions { count: 1, clean: None }));
        assert_eq!(of("C:/c/d.png"), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    fn post(url: &str, body: &serde_json::Value) -> (u16, serde_json::Value) {
        match ureq::post(url).set("Content-Type", "application/json").send_string(&body.to_string()) {
            Ok(resp) => (resp.status(), serde_json::from_str(&resp.into_string().unwrap_or_default()).unwrap_or_default()),
            Err(ureq::Error::Status(code, resp)) => (code, serde_json::json!(resp.into_string().unwrap_or_default())),
            Err(e) => panic!("{e}"),
        }
    }

    /// A real library for the cards: MiColl's own tables, pictures in the served folder.
    struct CardsTest {
        base: TestSource,
        changed: Arc<std::sync::atomic::AtomicUsize>,
        covers: PathBuf,
    }
    impl Source for CardsTest {
        fn db(&self) -> &Db {
            &self.base.db
        }
        fn data_key(&self) -> Option<[u8; 32]> {
            None
        }
        fn cache(&self) -> Result<PathBuf, String> {
            self.base.cache()
        }
        fn versions_dir(&self) -> Result<PathBuf, String> {
            self.base.versions_dir()
        }
        fn arrived(&self, _: &[String], _: &[FileArrival], _: &[VersionArrival]) {}
        fn covers_dir(&self) -> Result<PathBuf, String> {
            Ok(self.covers.clone())
        }
        fn cards_changed(&self) {
            self.changed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        fn mask_models(&self) -> (bool, bool) {
            (true, false)
        }
        fn mask(&self, _: crate::thumbs::MaskKind, _: &str, _: Option<[u8; 32]>) -> Result<Vec<u8>, String> {
            Ok(b"a mask".to_vec())
        }
    }

    /// Holo cards over real http: closed packs go along, come back opened, and the album,
    /// the wishes, the pictures and the press are there for the phone.
    #[test]
    fn the_phone_opens_holo_packs() {
        let base = std::env::temp_dir().join(format!("micoll_bridge_cards_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("MiColl");
        let set = root.join("Nora").join("Patreon").join("2026").join("03").join("Set");
        let covers = base.join("covers");
        std::fs::create_dir_all(&set).unwrap();
        std::fs::create_dir_all(&covers).unwrap();
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        db::set_setting(&conn, "collection_root", &base.to_string_lossy()).unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        conn.execute("INSERT INTO artists(id, name) VALUES(1, 'Nora')", []).unwrap();
        conn.execute(
            "INSERT INTO periods(id, artist_id, label, folder_path) VALUES(1, 1, '03', ?1)",
            [s(set.parent().unwrap())],
        )
        .unwrap();
        conn.execute("INSERT INTO rewards(id, period_id, title, folder_path) VALUES(1, 1, 'Set', ?1)", [s(&set)]).unwrap();
        for i in 0..40u8 {
            let f = set.join(format!("{i:02}.png"));
            image::RgbImage::from_pixel(8, 12, image::Rgb([i * 6, 20, 90])).save(&f).unwrap();
            let size = std::fs::metadata(&f).unwrap().len() as i64;
            conn.execute("INSERT INTO images(reward_id, file_path, size) VALUES(1, ?1, ?2)", rusqlite::params![s(&f), size]).unwrap();
        }
        let changed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let src = CardsTest {
            base: TestSource {
                db: Mutex::new(conn),
                cache: base.join("cache"),
                versions: base.join("versions"),
                key: None,
                arrivals: Arc::default(),
            },
            changed: changed.clone(),
            covers: covers.clone(),
        };
        let sh = Arc::new(Shared::new(Box::new(src), "k".repeat(32), HashSet::new()));
        let server = serve(0, sh.clone()).unwrap();
        let url = format!("http://127.0.0.1:{}/k/{}", server.server_addr().to_ip().unwrap().port(), "k".repeat(32));
        let read = |p: &str| -> (u16, serde_json::Value) {
            let (code, b) = get(&format!("{url}{p}"), None);
            (code, serde_json::from_slice(&b).unwrap_or(serde_json::json!(String::from_utf8_lossy(&b))))
        };
        let sync = |more: serde_json::Value| {
            let mut ask = serde_json::json!({ "phone": "test-phone", "want": 3, "theme": "sakura" });
            ask.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            post(&format!("{url}/api/cards/sync"), &ask)
        };

        assert_eq!(read("/api/ping").1["cards"], 1);
        // the start packs: 2 and the day's one
        assert_eq!(read("/api/cards").1["packs"], 3);
        assert_eq!(get(&format!("{url}/api/cards/sync"), None).0, 405);
        assert_eq!(sync(serde_json::json!({ "phone": "" })).0, 400);
        let (code, first) = sync(serde_json::json!({}));
        assert_eq!((code, first["packs"].as_array().unwrap().len()), (200, 3));
        assert_eq!((&first["status"]["packs"], &first["status"]["onPhone"]), (&serde_json::json!(0), &serde_json::json!(3)));
        assert!(changed.load(std::sync::atomic::Ordering::SeqCst) > 0);
        // an answer that got lost: the same packs again
        assert_eq!(sync(serde_json::json!({})).1["packs"], first["packs"]);
        let card = first["packs"][0]["cards"][0].clone();
        let path = card["path"].as_str().unwrap();
        assert!(path.starts_with("Nora/Patreon/2026/03/Set/"), "{path}");
        assert_eq!((&card["creator"], &card["title"]), (&serde_json::json!("Nora"), &serde_json::json!("Set")));

        // its picture and mask by the id, the depth model isn't there
        let id = card["id"].as_str().unwrap();
        let (code, bytes) = get(&format!("{url}/api/cards/image?id={id}"), None);
        assert_eq!((code, bytes), (200, std::fs::read(root.join(path)).unwrap()));
        let (code, bytes) = get(&format!("{url}/api/cards/image?id={id}&s=512"), None);
        assert_eq!((code, bytes.starts_with(&[0xff, 0xd8])), (200, true));
        assert_eq!(get(&format!("{url}/api/cards/mask?id={id}&kind=subject"), None), (200, b"a mask".to_vec()));
        assert_eq!(get(&format!("{url}/api/cards/mask?id={id}&kind=depth"), None).0, 424);
        assert_eq!(get(&format!("{url}/api/cards/image?id=nothing"), None).0, 404);

        // nothing shines before it's opened there
        assert_eq!(read("/api/cards/shining").1["files"], serde_json::json!([]));
        assert_eq!(read("/api/cards/mine").1["cards"], serde_json::json!([]));
        let code_1 = first["packs"][0]["code"].clone();
        let (_, second) = sync(serde_json::json!({ "opened": [code_1, "made-up"], "want": 0 }));
        assert_eq!((&second["opened"], second["packs"].as_array().unwrap().len()), (&serde_json::json!(1), 2));
        assert_eq!(second["status"]["pulled"], 5);
        assert_eq!(read("/api/cards/mine").1["cards"].as_array().unwrap().len(), 5);
        let shine = read("/api/cards/shining").1["files"].clone();
        assert_eq!(shine.as_array().unwrap().len(), 5);
        assert!(shine.as_array().unwrap().iter().any(|f| f["path"] == card["path"] && f["card"] == card["id"]));

        // the picture is the creator's and the month's cover too, cropped
        {
            let c = sh.src.db().conn();
            let crop = covers.join("crop.jpg");
            std::fs::write(&crop, b"crop").unwrap();
            c.execute("INSERT INTO cover_crops(name, orig_path) VALUES('crop.jpg', (SELECT file_path FROM holo_cards WHERE id = ?1))", [id]).unwrap();
            c.execute("UPDATE artists SET preview_image = ?1", [s(&crop)]).unwrap();
            c.execute("UPDATE periods SET preview_image = ?1", [s(&crop)]).unwrap();
        }
        let shine = read("/api/cards/shining").1["files"].clone();
        let has = |k: &str, v: &str| shine.as_array().unwrap().iter().any(|f| f[k] == v && f["card"] == card["id"]);
        assert!(has("creator", "Nora") && has("folder", "Nora/Patreon/2026/03"), "{shine}");

        // the album
        let pages = read("/api/cards/album").1["pages"].clone();
        assert_eq!((&pages[0]["name"], &pages[0]["total"], &pages[0]["pulled"]), (&serde_json::json!("Nora"), &serde_json::json!(40), &serde_json::json!(5)));
        let places = read("/api/cards/album?c=1").1["places"].clone();
        let places = places.as_array().unwrap();
        assert_eq!((places.len(), places.iter().filter(|p| p["card"].is_object()).count()), (40, 5));
        assert!(places.iter().all(|p| p["path"].as_str().is_some_and(|p| p.starts_with("Nora/"))));

        // wishes: by the path as the gallery names it
        let free = places.iter().find(|p| p["card"].is_null()).unwrap()["path"].clone();
        let (code, w) = post(&format!("{url}/api/cards/wish"), &serde_json::json!({ "path": free }));
        assert_eq!((code, &w["slot"], &w["status"]["wishes"][0]["path"]), (200, &serde_json::json!(0), &free));
        assert_eq!(post(&format!("{url}/api/cards/wish"), &serde_json::json!({ "path": "../secret.png" })).0, 400);
        let (_, w) = post(&format!("{url}/api/cards/unwish"), &serde_json::json!({ "slot": 0 }));
        assert_eq!(w["status"]["wishes"], serde_json::json!([]));

        // polish: the start one, then there's none left
        let (code, p) = post(&format!("{url}/api/cards/polish"), &serde_json::json!({ "card": id }));
        assert_eq!((code, &p["status"]["polish"]), (200, &serde_json::json!(0)), "{p}");
        assert_eq!(post(&format!("{url}/api/cards/polish"), &serde_json::json!({ "card": id })).0, 409);
        // back to the old foil, together with a sync (picked while the PC was off)
        let (code, _) = sync(serde_json::json!({ "want": 0, "foils": { id: card["foil"], "gone": "gold" } }));
        assert_eq!(code, 200);
        let mine = read("/api/cards/mine").1["cards"].clone();
        assert!(mine.as_array().unwrap().iter().any(|c| c["id"] == card["id"] && c["foil"] == card["foil"]));

        // favourite cards: right away, or later with a sync
        let other = mine.as_array().unwrap().iter().find(|c| c["id"] != card["id"]).unwrap()["id"].clone();
        let (code, f) = post(&format!("{url}/api/cards/fav"), &serde_json::json!({ "card": id, "on": true }));
        assert_eq!((code, &f["favs"]), (200, &serde_json::json!([id])));
        assert_eq!(post(&format!("{url}/api/cards/fav"), &serde_json::json!({ "card": "gone", "on": true })).0, 409);
        assert_eq!(get(&format!("{url}/api/cards/fav"), None).0, 405);
        assert_eq!(sync(serde_json::json!({ "want": 0, "favs": [[id, false], [other, true], ["gone", true], [id, true]] })).0, 200);
        assert_eq!(read("/api/cards/mine").1["favs"], serde_json::json!([id, other]));

        // the press
        let (code, p) = post(&format!("{url}/api/cards/press"), &serde_json::json!({ "do": "start" }));
        assert_eq!((code, &p["status"]["press"]["active"]), (200, &serde_json::json!(true)));
        assert_eq!(post(&format!("{url}/api/cards/press"), &serde_json::json!({ "do": "collect" })).1["collected"], false);

        // switched off: nothing is drawn or shown, but what was opened counts
        db::set_setting(&sh.src.db().conn(), "ui_prefs", r#"{"micoll.holoCards":"false"}"#).unwrap();
        assert_eq!(read("/api/cards").1, serde_json::json!({ "on": false }));
        let (_, off) = sync(serde_json::json!({ "opened": [first["packs"][1]["code"]] }));
        assert_eq!(off, serde_json::json!({ "on": false, "opened": 1, "packs": [] }));
        drop(server);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A library with a cleaner that needs no model: it works until `slow` is over (asking
    /// stop as LaMa does between its pieces), then paints what comes off white.
    struct WmTest {
        base: TestSource,
        key: Arc<Mutex<Option<[u8; 32]>>>,
        ready: Arc<std::sync::atomic::AtomicBool>,
        slow: Arc<std::sync::atomic::AtomicU64>,
        /// (running now, most at a time, stopped in the middle)
        seen: Arc<Mutex<(u32, u32, u32)>>,
        /// the real thing, with the model in this folder
        lama: Option<PathBuf>,
    }
    impl Source for WmTest {
        fn db(&self) -> &Db {
            &self.base.db
        }
        fn data_key(&self) -> Option<[u8; 32]> {
            *self.key.lock().unwrap()
        }
        fn cache(&self) -> Result<PathBuf, String> {
            self.base.cache()
        }
        fn versions_dir(&self) -> Result<PathBuf, String> {
            self.base.versions_dir()
        }
        fn arrived(&self, creators: &[String], files: &[FileArrival], versions: &[VersionArrival]) {
            self.base.arrived(creators, files, versions)
        }
        fn wm_ready(&self) -> bool {
            self.ready.load(std::sync::atomic::Ordering::Relaxed)
        }
        fn wm_clean(&self, im: &WmImage, key: Option<[u8; 32]>, stop: &dyn Fn() -> bool) -> Result<(Vec<u8>, &'static str), String> {
            if let Some(data) = &self.lama {
                return crate::wm_clean_file(data, im, key, stop);
            }
            let count = |now: i32, stopped: u32| {
                let mut s = self.seen.lock().unwrap();
                s.0 = s.0.wrapping_add_signed(now);
                s.1 = s.1.max(s.0);
                s.2 += stopped;
            };
            count(1, 0);
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(self.slow.load(std::sync::atomic::Ordering::Relaxed)) {
                if stop() {
                    count(-1, 1);
                    return Err(ai::STOPPED.into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            count(-1, 0);
            let (mut img, jpeg) = crate::wm_load(&im.shown, key)?;
            let mask = crate::wm_mask(im, img.width(), img.height());
            for (x, y, p) in mask.enumerate_pixels() {
                if p[0] > 0 {
                    img.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
                }
            }
            crate::encode_version(img, jpeg)
        }
        fn expand_models(&self) -> (bool, bool) {
            let r = self.ready.load(std::sync::atomic::Ordering::Relaxed);
            (r, r)
        }
        fn expand_missing(&self, _mode: &str) -> Option<String> {
            (!self.ready.load(std::sync::atomic::Ordering::Relaxed)).then(|| "The AI model isn't downloaded yet.".to_string())
        }
        /// Works until `slow` is over (asking stop as LaMa does between its strips), then
        /// lays the picture on a grey canvas.
        fn expand(&self, img: &image::RgbaImage, ask: &expand_phone::Ask, report: &dyn Fn(&str, u32, u32)) -> Result<image::RgbaImage, String> {
            if let Some(data) = &self.lama {
                return crate::expand_picture(data, img, ask.width, ask.height, ask.x, ask.y, &ask.mode, ask.seed, ask.people, report);
            }
            let count = |now: i32, stopped: u32| {
                let mut s = self.seen.lock().unwrap();
                s.0 = s.0.wrapping_add_signed(now);
                s.1 = s.1.max(s.0);
                s.2 += stopped;
            };
            count(1, 0);
            let start = Instant::now();
            let slow = Duration::from_millis(self.slow.load(std::sync::atomic::Ordering::Relaxed));
            while start.elapsed() < slow {
                if ai::STOP.load(std::sync::atomic::Ordering::SeqCst) {
                    count(-1, 1);
                    return Err(ai::STOPPED.into());
                }
                report("", (start.elapsed().as_millis() * 8 / slow.as_millis().max(1)) as u32, 8);
                std::thread::sleep(Duration::from_millis(5));
            }
            count(-1, 0);
            let mut out = image::RgbaImage::from_pixel(ask.width, ask.height, image::Rgba([128, 128, 128, 255]));
            image::imageops::replace(&mut out, img, ask.x as i64, ask.y as i64);
            Ok(out)
        }
    }

    fn post_bytes(url: &str, body: &[u8]) -> (u16, serde_json::Value) {
        match ureq::post(url).send_bytes(body) {
            Ok(resp) => (resp.status(), serde_json::from_str(&resp.into_string().unwrap_or_default()).unwrap_or_default()),
            Err(ureq::Error::Status(code, resp)) => (code, serde_json::json!(resp.into_string().unwrap_or_default())),
            Err(e) => panic!("{e}"),
        }
    }

    /// The phone has a picture expanded here: the sizes are checked, one expand runs at a
    /// time (the editor's too), the result comes as a PNG, and closing stops it.
    #[test]
    fn a_picture_is_expanded_for_the_phone_one_at_a_time() {
        let _one = crate::EXPAND_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // (a collection with something in it, else the bridge has nothing to serve)
        let b = wm_bridge("expand", &[(&format!("{WM_SET}/1.jpg"), wm_bytes(64, 48, 1, false, true), 1)], None, None);
        let (code, body) = get(&format!("{}/api/ping", b.k), None);
        assert_eq!(code, 200);
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap()["expand"], 1);
        let (code, body) = get(&format!("{}/api/expand", b.k), None);
        assert_eq!((code, serde_json::from_slice::<serde_json::Value>(&body).unwrap()), (200, serde_json::json!({ "ai": true, "hq": true })));

        let pic = wm_bytes(300, 200, 1, false, true);
        let start = |q: &str, body: &[u8]| post_bytes(&format!("{}/api/expand/job?{q}", b.k), body);
        let job = |id: &str| -> serde_json::Value {
            let (code, body) = get(&format!("{}/api/expand/job?id={id}", b.k), None);
            assert_eq!(code, 200, "{}", String::from_utf8_lossy(&body));
            serde_json::from_slice(&body).unwrap()
        };
        // the sizes
        assert_eq!(start("w=20000&h=500&x=0&y=0&mode=ai", &pic).0, 400);
        assert_eq!(start("w=0&h=500&x=0&y=0&mode=ai", &pic).0, 400);
        assert_eq!(start("w=400&h=300&x=150&y=0&mode=ai", &pic), (400, serde_json::json!("The image doesn't fit on that canvas.")));
        assert_eq!(start("w=400&h=300&x=0&y=101&mode=ai", &pic).0, 400);
        assert_eq!(start("w=500&h=300&x=0&y=0&mode=blur", &pic).0, 400);
        assert_eq!(start("w=500&h=300&x=0&y=0&mode=ai", b"not a picture").0, 400);
        // a small PNG that says it's huge is turned away by its header
        let mut huge = wm_bytes(16, 16, 1, false, false);
        huge[16..20].copy_from_slice(&40_000u32.to_be_bytes());
        assert_eq!(start("w=500&h=300&x=0&y=0&mode=ai", &huge).0, 400);

        // one at a time: the phone's second, and the editor's
        b.slow.store(600, std::sync::atomic::Ordering::Relaxed);
        let (code, v) = start("w=500&h=300&x=100&y=50&mode=ai&seed=3", &pic);
        assert_eq!(code, 200, "{v}");
        let id = v["id"].as_str().unwrap().to_string();
        b.wait_until_working();
        assert_eq!(start("w=500&h=300&x=100&y=50&mode=ai", &pic), (409, serde_json::json!("The PC is already expanding a picture")));
        assert!(crate::claim_expand().is_none());
        assert_eq!(get(&format!("{}/api/expand/file?id={id}", b.k), None).0, 409);
        let r = job(&id);
        assert_eq!((r["state"].as_str(), r["phase"].clone()), (Some("running"), serde_json::Value::Null));
        let t = Instant::now();
        let r = loop {
            let r = job(&id);
            if r["state"] != "running" {
                break r;
            }
            assert!(t.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!((r["state"].as_str(), r["progress"].as_f64(), r["error"].clone()), (Some("done"), Some(1.0), serde_json::Value::Null));
        let (code, png) = get(&format!("{}/api/expand/file?id={id}", b.k), None);
        assert_eq!(code, 200);
        let out = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap().to_rgba8();
        assert_eq!(out.dimensions(), (500, 300));
        assert_eq!(out.get_pixel(5, 5).0, [128, 128, 128, 255]);
        assert_ne!(out.get_pixel(250, 150).0, [128, 128, 128, 255]);
        // fetched and closed: gone, and nothing was saved
        assert_eq!(post(&format!("{}/api/expand/close?id={id}", b.k), &serde_json::json!({})).0, 200);
        assert_eq!(get(&format!("{}/api/expand/job?id={id}", b.k), None).0, 410);
        assert_eq!(get(&format!("{}/api/expand/file?id={id}", b.k), None).0, 410);
        assert_eq!(b.rows("image_versions"), 0);

        // closing one that runs stops it, and the place is free again
        b.slow.store(10_000, std::sync::atomic::Ordering::Relaxed);
        let (code, v) = start("w=500&h=300&x=0&y=0&mode=hq&people=1", &pic);
        assert_eq!(code, 200, "{v}");
        let id = v["id"].as_str().unwrap().to_string();
        b.wait_until_working();
        assert_eq!(post(&format!("{}/api/expand/close?id={id}", b.k), &serde_json::json!({})).0, 200);
        let t = Instant::now();
        while b.seen.lock().unwrap().2 == 0 {
            assert!(t.elapsed() < Duration::from_secs(5), "it didn't stop");
            std::thread::sleep(Duration::from_millis(5));
        }
        let claim = loop {
            if let Some(c) = crate::claim_expand() {
                break c;
            }
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        };
        drop(claim);
        assert_eq!(get(&format!("{}/api/expand/job?id={id}", b.k), None).0, 410);

        // no model: 503
        b.ready.store(false, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(start("w=500&h=300&x=0&y=0&mode=ai", &pic), (503, serde_json::json!("The AI model isn't downloaded yet.")));
        assert_eq!(get(&format!("{}/api/expand", b.k), None).1, br#"{"ai":false,"hq":false}"#);
        let _ = std::fs::remove_dir_all(&b.base);
    }

    /// With the real LaMa (WM_APPDATA = a folder with models/): the phone's expand over
    /// HTTP, the result in WM_OUT.
    #[test]
    #[ignore]
    fn an_expand_with_lama_for_the_phone() {
        let (Ok(data), Ok(out)) = (std::env::var("WM_APPDATA"), std::env::var("WM_OUT")) else { return };
        let _one = crate::EXPAND_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let b = wm_bridge("expand_lama", &[(&format!("{WM_SET}/1.jpg"), wm_bytes(64, 48, 1, false, true), 1)], None, Some(PathBuf::from(data)));
        let pic = wm_bytes(600, 400, 2, true, true);
        let (code, v) = post_bytes(&format!("{}/api/expand/job?w=900&h=400&x=150&y=0&mode=ai", b.k), &pic);
        assert_eq!(code, 200, "{v}");
        let id = v["id"].as_str().unwrap().to_string();
        let t = Instant::now();
        loop {
            let (_, body) = get(&format!("{}/api/expand/job?id={id}", b.k), None);
            let r: serde_json::Value = serde_json::from_slice(&body).unwrap();
            eprintln!("{r}");
            if r["state"] != "running" {
                assert_eq!(r["state"], "done", "{r}");
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(300));
            std::thread::sleep(Duration::from_millis(500));
        }
        let (code, png) = get(&format!("{}/api/expand/file?id={id}", b.k), None);
        assert_eq!(code, 200);
        std::fs::write(out, &png).unwrap();
        let _ = std::fs::remove_dir_all(&b.base);
    }

    /// A gentle picture with a line of "letters" at the bottom right.
    fn wm_picture(w: u32, h: u32, seed: u32, text: bool) -> image::RgbImage {
        let mut img = image::RgbImage::from_fn(w, h, |x, y| {
            let v = 70 + (seed % 5) as u8 * 12 + (x * 60 / w) as u8 + (y * 40 / h) as u8;
            image::Rgb([v, v.saturating_sub(10), v.saturating_add(5)])
        });
        if text {
            let ch = (h / 50).max(20);
            let (x0, y0) = (w - ch * 14, h - ch * 2);
            let st = (ch / 10).max(2);
            for i in 0..16u32 {
                let lx = x0 + i * (ch * 7 / 10);
                for yy in y0..y0 + ch {
                    for dx in 0..st {
                        img.put_pixel(lx + dx, yy, image::Rgb([225, 225, 225]));
                        if i % 3 != 1 || yy < y0 + ch / 2 {
                            img.put_pixel(lx + ch / 2 + dx, yy, image::Rgb([225, 225, 225]));
                        }
                    }
                }
                for xx in lx..lx + ch / 2 + st {
                    for dy in 0..st {
                        img.put_pixel(xx, if i % 2 == 0 { y0 + dy } else { y0 + ch / 2 + dy }, image::Rgb([225, 225, 225]));
                    }
                }
            }
        }
        img
    }

    fn wm_bytes(w: u32, h: u32, seed: u32, text: bool, jpeg: bool) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let img = image::DynamicImage::ImageRgb8(wm_picture(w, h, seed, text));
        if jpeg {
            img.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95)).unwrap();
        } else {
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        }
        out.into_inner()
    }

    /// Asked until the search is over: its last answer.
    fn wm_wait(k: &str, job: &str) -> serde_json::Value {
        for _ in 0..1200 {
            let (code, body) = get(&format!("{k}/api/wm/job?id={job}"), None);
            assert_eq!(code, 200, "{}", String::from_utf8_lossy(&body));
            let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
            if v["state"] != "scan" {
                return v;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the search doesn't end");
    }

    struct WmBridge {
        base: PathBuf,
        shared: Arc<Shared>,
        _server: Arc<tiny_http::Server>,
        /// http://…/k/<key>
        k: String,
        key: Arc<Mutex<Option<[u8; 32]>>>,
        ready: Arc<std::sync::atomic::AtomicBool>,
        slow: Arc<std::sync::atomic::AtomicU64>,
        seen: Arc<Mutex<(u32, u32, u32)>>,
    }

    /// files = (path as the phone names it, bytes, reward)
    fn wm_bridge(name: &str, files: &[(&str, Vec<u8>, i64)], key: Option<[u8; 32]>, lama: Option<PathBuf>) -> WmBridge {
        let base = std::env::temp_dir().join(format!("micoll_bridge_wm_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("MiColl");
        std::fs::create_dir_all(base.join("versions")).unwrap();
        let db = test_db(&base, key.is_some());
        for (i, (p, bytes, reward)) in files.iter().enumerate() {
            let full = p.split('/').fold(root.clone(), |d, part| d.join(part));
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(&full, bytes).unwrap();
            db.lock()
                .unwrap()
                .execute(
                    "INSERT INTO images (file_path, reward_id, sort) VALUES (?1, ?2, ?3)",
                    rusqlite::params![full.to_string_lossy(), reward, i as i64],
                )
                .unwrap();
        }
        let key = Arc::new(Mutex::new(key));
        let (ready, slow) = (Arc::new(std::sync::atomic::AtomicBool::new(true)), Arc::default());
        let seen: Arc<Mutex<(u32, u32, u32)>> = Arc::default();
        let src = WmTest {
            base: TestSource { db, cache: base.join("cache"), versions: base.join("versions"), key: None, arrivals: Arc::default() },
            key: key.clone(),
            ready: ready.clone(),
            slow: Arc::clone(&slow),
            seen: seen.clone(),
            lama,
        };
        let shared = Arc::new(Shared::new(Box::new(src), "testkey1234".into(), HashSet::new()));
        let server = serve(0, shared.clone()).unwrap();
        let k = format!("http://127.0.0.1:{}/k/testkey1234", server.server_addr().to_ip().unwrap().port());
        WmBridge { base, shared, _server: server, k, key, ready, slow, seen }
    }

    impl WmBridge {
        fn scan(&self, files: &[&str], corners: &[&str]) -> (u16, serde_json::Value) {
            post(&format!("{}/api/wm/scan", self.k), &serde_json::json!({ "files": files, "corners": corners }))
        }
        fn job(&self, files: &[&str]) -> String {
            let (code, body) = self.scan(files, &["br"]);
            assert_eq!(code, 200, "{body}");
            body["job"].as_str().unwrap().to_string()
        }
        fn file_url(&self, job: &str, p: &str) -> String {
            format!("{}/api/wm/file?id={job}&p={}", self.k, urlencoding::encode(p))
        }
        fn close(&self, job: &str) {
            assert_eq!(post(&format!("{}/api/wm/close?id={job}", self.k), &serde_json::json!({})).0, 200);
        }
        fn gone(&self, job: &str) -> bool {
            get(&format!("{}/api/wm/job?id={job}", self.k), None).0 == 410
        }
        fn rows(&self, table: &str) -> i64 {
            self.shared.src.db().conn().query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
        }
        fn wait_until_working(&self) {
            let t = Instant::now();
            while self.seen.lock().unwrap().0 == 0 {
                assert!(t.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    const WM_SET: &str = "Nora/Patreon/2026/03/Set";

    /// The phone gets a picture without its watermark, and nothing of it is kept here.
    #[test]
    fn a_watermark_comes_off_for_the_phone_and_nothing_is_saved() {
        let at = |n: &str| format!("{WM_SET}/{n}");
        let names = ["1.jpg", "2.png", "3.jpg", "4.jpg"].map(at);
        let mut files: Vec<(&str, Vec<u8>, i64)> =
            names.iter().enumerate().map(|(i, n)| (n.as_str(), wm_bytes(900, 700, i as u32, true, n.ends_with("jpg")), 1)).collect();
        let (plain, gif, video) = (at("5.jpg"), at("6.gif"), at("7.mp4"));
        files.push((&plain, wm_bytes(640, 900, 3, false, true), 1));
        files.push((&gif, b"GIF89a".to_vec(), 1));
        files.push((&video, b"video".to_vec(), 1));
        let grave = format!("{}/Bea/Patreon/2026/01/Set/g.jpg", indexer::GRAVEYARD_DIR);
        let grave = grave.as_str();
        files.push((grave, wm_bytes(900, 700, 1, true, true), 2));
        let b = wm_bridge("off", &files, None, None);
        // the first one shows an edited version with nothing on it: the original counts
        let root = b.base.join("MiColl");
        let first = names[0].split('/').fold(root.clone(), |d, p| d.join(p));
        {
            let version = b.base.join("versions").join("1.jpg");
            std::fs::write(&version, wm_bytes(900, 700, 0, false, true)).unwrap();
            let c = b.shared.src.db().conn();
            db::add_image_version(&c, &first.to_string_lossy(), &version.to_string_lossy(), Some("x")).unwrap();
            db::set_active_version(&c, &first.to_string_lossy(), Some(1)).unwrap();
        }
        let all_files = || -> Vec<(PathBuf, Vec<u8>)> {
            let mut out = Vec::new();
            let mut todo = vec![b.base.clone()];
            while let Some(d) = todo.pop() {
                for e in std::fs::read_dir(d).unwrap().flatten() {
                    if e.path().is_dir() {
                        todo.push(e.path());
                    } else {
                        out.push((e.path(), std::fs::read(e.path()).unwrap()));
                    }
                }
            }
            out.sort();
            out
        };
        let before = (all_files(), b.rows("image_versions"), b.rows("image_active_version"), b.rows("images"), b.rows("settings"));

        // no key, no answer
        let bare = b.k.replace("testkey1234", "wrongkey1234");
        for route in ["/api/wm", "/api/wm/job?id=x", "/api/wm/file?id=x&p=y"] {
            assert_eq!(get(&format!("{bare}{route}"), None).0, 401, "{route}");
        }
        assert_eq!(post(&format!("{bare}/api/wm/scan"), &serde_json::json!({})).0, 401);
        assert_eq!(post(&format!("{bare}/api/wm/close?id=x"), &serde_json::json!({})).0, 401);

        // the model
        assert_eq!(get(&format!("{}/api/wm", b.k), None), (200, br#"{"ready":true}"#.to_vec()));
        b.ready.store(false, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(get(&format!("{}/api/wm", b.k), None), (200, br#"{"ready":false}"#.to_vec()));
        assert_eq!(b.scan(&[&names[0]], &["br"]), (503, serde_json::json!("The AI model isn't downloaded yet")));
        b.ready.store(true, std::sync::atomic::Ordering::Relaxed);

        // asked the wrong way
        assert_eq!(b.scan(&[&names[0]], &[]).0, 400);
        assert_eq!(b.scan(&[&names[0]], &["br", "middle"]).0, 400);
        assert_eq!(b.scan(&vec!["x.jpg"; 2001], &["br"]).0, 400);
        assert_eq!(post(&format!("{}/api/wm/scan", b.k), &serde_json::json!("no")).0, 400);
        assert_eq!(get(&format!("{}/api/wm/scan", b.k), None).0, 405);
        assert_eq!(get(&format!("{}/api/wm/close?id=x", b.k), None).0, 405);
        assert!(b.gone("x") && b.gone(""));
        assert_eq!(get(&format!("{}/api/wm/job", b.k), None).0, 410);
        assert_eq!(get(&b.file_url("x", &names[0]), None).0, 410);
        b.close("unknown");

        // unknown ones, videos, GIFs and bad paths are left out, the phone's own spelling
        let odd = names[1].to_uppercase().replace("NORA", "Nora");
        let unknown = at("not there.jpg");
        let files = [names[0].as_str(), &odd, &names[2], &names[0], &plain, &gif, &video, &unknown, "../x.jpg", "C:/x.jpg", grave];
        let job = b.job(&files);
        assert!(job.len() == 32 && job.bytes().all(|c| c.is_ascii_hexdigit()));
        let got = wm_wait(&b.k, &job);
        assert_eq!(got["state"], "ready", "{got}");
        assert_eq!((got["done"].as_u64(), got["total"].as_u64()), (Some(6), Some(6)));
        let mut want = vec![names[0].as_str(), &odd, &names[2], grave];
        want.sort();
        assert_eq!(got["found"], serde_json::json!(want));

        // the pictures: as their original, the watermark gone
        let white = |p: &image::Rgb<u8>| p.0.iter().filter(|v| **v > 245).count() == 3;
        for (p, kind) in [(names[0].as_str(), "image/jpeg"), (&odd, "image/png"), (grave, "image/jpeg")] {
            let resp = ureq::get(&b.file_url(&job, p)).call().unwrap();
            assert_eq!(resp.status(), 200);
            assert_eq!(resp.header("Content-Type"), Some(kind));
            assert_eq!(resp.header("Cache-Control"), Some("no-store"));
            assert!(resp.header("Transfer-Encoding").is_none() && resp.header("Accept-Ranges").is_none());
            let len: usize = resp.header("Content-Length").unwrap().parse().unwrap();
            let mut body = Vec::new();
            resp.into_reader().read_to_end(&mut body).unwrap();
            assert_eq!(body.len(), len);
            let img = image::load_from_memory(&body).unwrap().to_rgb8();
            assert_eq!(img.dimensions(), (900, 700));
            let painted = img.pixels().filter(|p| white(p)).count();
            assert!(painted > 300, "{p}: {painted}");
        }
        // a Range changes nothing
        assert_eq!(get(&b.file_url(&job, &names[0]), Some("bytes=0-9")).0, 200);
        // nothing comes off that one, or it wasn't asked for
        for p in [plain.as_str(), &gif, &unknown, &names[3], &names[1], "../x.jpg"] {
            assert_eq!(get(&b.file_url(&job, p), None).0, 404, "{p}");
        }

        // a new search ends the old one of the same device; nothing known: nothing found
        let second = b.job(&[&unknown, &gif]);
        assert!(b.gone(&job));
        assert_eq!(wm_wait(&b.k, &second)["found"], serde_json::json!([]));
        // one of many: the others help, only the asked one is found
        let third = b.job(&[&names[3]]);
        let got = wm_wait(&b.k, &third);
        assert_eq!((got["found"].clone(), got["total"].as_u64()), (serde_json::json!([names[3]]), Some(5)));
        b.close(&third);
        b.close(&third);
        assert!(b.gone(&third));
        assert_eq!(get(&b.file_url(&third, &names[3]), None).0, 410);

        // nothing was written: no version, no row, no file, the originals as they were
        let after = (all_files(), b.rows("image_versions"), b.rows("image_active_version"), b.rows("images"), b.rows("settings"));
        assert!(before == after);
        assert!(b.shared.pending.lock().unwrap().versions.is_empty());

        // a picture that's gone meanwhile: an error without the PC's folders
        let job = b.job(&[&names[2]]);
        wm_wait(&b.k, &job);
        std::fs::remove_file(names[2].split('/').fold(root, |d, p| d.join(p))).unwrap();
        assert_eq!(get(&b.file_url(&job, &names[2]), None), (500, b"the picture can't be read".to_vec()));
        let _ = std::fs::remove_dir_all(&b.base);
    }

    /// Close stops a picture in the middle; one at a time; the bridge going off, MiColl
    /// getting locked and a new key end everything.
    #[test]
    fn watermark_jobs_stop_when_they_should() {
        let names = ["1.jpg", "2.jpg"].map(|n| format!("{WM_SET}/{n}"));
        let key = [9u8; 32];
        let enc = |b: Vec<u8>| crypto::Dek::from_bytes(key).encrypt_bytes(&b);
        let mut files: Vec<(&str, Vec<u8>, i64)> =
            names.iter().enumerate().map(|(i, n)| (n.as_str(), enc(wm_bytes(900, 700, i as u32, true, true)), 1)).collect();
        // more rewards than one search takes
        let many: Vec<String> = (0..6).map(|i| format!("Nora/Patreon/2026/04/Set {i}/a.jpg")).collect();
        files.extend(many.iter().enumerate().map(|(i, n)| (n.as_str(), enc(wm_bytes(300, 200, 0, false, true)), 10 + i as i64)));
        let b = wm_bridge("stop", &files, Some(key), None);
        let slow = |ms: u64| b.slow.store(ms, std::sync::atomic::Ordering::Relaxed);
        let asked: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(b.scan(&asked, &["br"]).0, 400);
        assert_eq!(b.scan(&asked[..5], &["br"]).0, 200);

        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let job = b.job(&names);
        assert_eq!(wm_wait(&b.k, &job)["found"], serde_json::json!(names));
        // encrypted ones come decrypted
        let (code, body) = get(&b.file_url(&job, names[0]), None);
        assert_eq!(code, 200);
        assert!(body.starts_with(&[0xFF, 0xD8, 0xFF]));

        // closed in the middle of a picture
        slow(20_000);
        let fetch = |p: &str| {
            let url = b.file_url(&job, p);
            std::thread::spawn(move || get(&url, None))
        };
        let t = Instant::now();
        let running = fetch(names[0]);
        b.wait_until_working();
        // another one isn't taken, the rest of the bridge answers
        assert_eq!(get(&b.file_url(&job, names[1]), None).0, 429);
        assert_eq!(get(&format!("{}/api/ping", b.k), None).0, 200);
        assert_eq!(wm_wait(&b.k, &job)["state"], "ready");
        // (the window's own stop has nothing to do with it)
        crate::wm_stop();
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(b.seen.lock().unwrap().0, 1);
        crate::WM_STOP.store(false, std::sync::atomic::Ordering::Relaxed);
        b.close(&job);
        assert_eq!(running.join().unwrap().0, 409);
        assert!(t.elapsed() < Duration::from_secs(5) && b.gone(&job));
        // and closing here doesn't stop the window's work
        assert!(!crate::wm_stopped());

        // locked in the middle: stopped, and nothing new until it's unlocked
        let job = b.job(&names);
        wm_wait(&b.k, &job);
        let url = b.file_url(&job, names[0]);
        let running = std::thread::spawn(move || get(&url, None));
        b.wait_until_working();
        *b.key.lock().unwrap() = None;
        assert_eq!(running.join().unwrap().0, 409);
        assert_eq!(b.scan(&names, &["br"]), (503, serde_json::json!("MiColl is locked")));
        // (what `lock` does)
        b.shared.wm.close_all();
        *b.key.lock().unwrap() = Some(key);
        assert!(b.gone(&job));
        // encryption is off, but this file is still encrypted
        b.shared.src.db().conn().execute("UPDATE settings SET value = 'false' WHERE key = 'enc_enabled'", []).unwrap();
        *b.key.lock().unwrap() = None;
        assert_eq!(b.scan(&names, &["br"]).0, 503);
        *b.key.lock().unwrap() = Some(key);

        // the bridge goes off
        let job = b.job(&names);
        wm_wait(&b.k, &job);
        let url = b.file_url(&job, names[0]);
        let running = std::thread::spawn(move || get(&url, None));
        b.wait_until_working();
        b.shared.wm.shut();
        assert_eq!(running.join().unwrap().0, 409);
        assert!(b.gone(&job));
        assert_eq!(b.scan(&names, &["br"]).0, 503);
        let seen = *b.seen.lock().unwrap();
        assert_eq!(seen, (0, 1, 3));
        assert_eq!(b.rows("image_versions"), 0);
        assert_eq!(std::fs::read_dir(b.base.join("versions")).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&b.base);
    }

    /// A reward MiSD moved is asked for by its old place.
    #[test]
    fn watermarks_come_off_moved_rewards_too() {
        let file = format!("{WM_SET}/m.jpg");
        let b = wm_bridge("sd", &[(&file, wm_bytes(900, 700, 1, true, true), 1)], None, None);
        let old = WM_SET.split('/').fold(b.base.join("MiColl"), |d, p| d.join(p));
        let disk = b.base.join("Disk");
        let moved = WM_SET.split('/').fold(disk.clone(), |d, p| d.join(p));
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::rename(&old, &moved).unwrap();
        std::fs::write(disk.join(sd::MARKER), br#"{"id":"disk-1","label":"Disk","created":"now"}"#).unwrap();
        {
            let c = b.shared.src.db().conn();
            db::set_setting(&c, "sd_root", &disk.to_string_lossy()).unwrap();
            db::set_setting(&c, "sd_id", "disk-1").unwrap();
            c.execute(
                "INSERT INTO rewards (folder_path, sd_volume, sd_origin) VALUES (?1, 'Disk', ?2)",
                [moved.to_string_lossy(), old.to_string_lossy()],
            )
            .unwrap();
            c.execute("UPDATE images SET file_path = ?1", [moved.join("m.jpg").to_string_lossy().replace("Disk", "DISK")]).unwrap();
        }
        let job = b.job(&[&file]);
        assert_eq!(wm_wait(&b.k, &job)["found"], serde_json::json!([file]));
        assert_eq!(get(&b.file_url(&job, &file), None).0, 200);
        b.close(&job);
        let _ = std::fs::remove_dir_all(&b.base);
    }

    /// The real model over real pictures (WM_MODELS = a folder with models/, WM_PICS = a
    /// folder of pictures, WM_OUT = where the results go), with the times. Not part of the
    /// normal run.
    #[test]
    #[ignore]
    fn watermarks_off_with_the_real_model() {
        let dir = |v: &str| std::env::var(v).map(PathBuf::from).unwrap_or_else(|_| panic!("{v}"));
        let mut pics: Vec<PathBuf> = std::fs::read_dir(dir("WM_PICS")).unwrap().flatten().map(|e| e.path()).collect();
        pics.retain(|p| crate::dup::is_image(&p.to_string_lossy()));
        pics.sort();
        let names: Vec<String> = pics.iter().map(|p| format!("{WM_SET}/{}", name_of(p))).collect();
        let files: Vec<(&str, Vec<u8>, i64)> =
            names.iter().zip(&pics).map(|(n, p)| (n.as_str(), std::fs::read(p).unwrap(), 1)).collect();
        let b = wm_bridge("real", &files, None, Some(dir("WM_MODELS")));
        let asked: Vec<&str> = names.iter().map(String::as_str).collect();
        let t = Instant::now();
        let job = b.job(&asked);
        let got = wm_wait(&b.k, &job);
        let found: Vec<String> = serde_json::from_value(got["found"].clone()).unwrap();
        println!("search: {:.1} s, {} of {} found", t.elapsed().as_secs_f32(), found.len(), names.len());
        for p in &found {
            let t = Instant::now();
            let (code, body) = get(&b.file_url(&job, p), None);
            println!("{p}: {code}, {:.1} s, {} KB", t.elapsed().as_secs_f32(), body.len() / 1024);
            std::fs::write(dir("WM_OUT").join(p.rsplit('/').next().unwrap()), body).unwrap();
        }
        // closed in the middle of one
        if let Some(p) = found.first() {
            let url = b.file_url(&job, p);
            let running = std::thread::spawn(move || get(&url, None));
            std::thread::sleep(Duration::from_millis(700));
            let t = Instant::now();
            b.close(&job);
            println!("closed: {} after {:.1} s", running.join().unwrap().0, t.elapsed().as_secs_f32());
        }
        assert_eq!(b.rows("image_versions"), 0);
        let _ = std::fs::remove_dir_all(&b.base);
    }

    /// GET /api/notes: behind the pairing key; the notes as notes.rs gives them.
    #[test]
    fn notes_come_to_the_phone() {
        let base = std::env::temp_dir().join(format!("micoll_bridge_notes_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("MiColl/Nora")).unwrap();
        let src = TestSource { db: test_db(&base, false), cache: base.join("cache"), versions: base.join("versions"), key: None, arrivals: Arc::default() };
        {
            let c = src.db.lock().unwrap();
            let st = crate::notes::NotesState::default();
            let n = crate::notes::Notes { conn: &c, state: &st, dek: None, keeper: &crate::notes::TEST_KEEPER };
            n.save_full(None, "Hello", "from the PC", None, false, false, false).unwrap();
        }
        let shared = Arc::new(Shared::new(Box::new(src), "testkey1234".into(), HashSet::new()));
        let server = serve(0, shared).unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        assert_eq!(get(&format!("http://127.0.0.1:{port}/k/wrongkey123/api/notes"), None).0, 401);
        let (code, body) = get(&format!("http://127.0.0.1:{port}/k/testkey1234/api/notes"), None);
        assert_eq!(code, 200);
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["notes"][0]["title"], "Hello");
        assert_eq!(v["notes"][0]["text"], "from the PC");
        assert!(v["locked"].as_array().unwrap().is_empty() && v["vault"].is_null() && v["normalClosed"] == false);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The subfolder order picked in the viewer goes along raw, per reward (only its own)
    /// and per creator; nothing saved (or an empty list) leaves the fields out.
    #[test]
    fn folder_order_comes_to_the_phone() {
        let base = std::env::temp_dir().join(format!("micoll_bridge_forder_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let month = base.join("MiColl/Nora/Patreon/2026/03");
        let set = month.join("Set");
        let plain = month.join("Plain");
        for f in [set.join("Backstage/a.png"), set.join("Photoshoot/b.png"), plain.join("Backstage/c.png")] {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(&f, b"x").unwrap();
        }
        let src = TestSource { db: test_db(&base, false), cache: base.join("cache"), versions: base.join("versions"), key: None, arrivals: Arc::default() };
        let (set_id, nora_id) = {
            let c = src.db.lock().unwrap();
            c.execute("INSERT INTO artists (name, kind) VALUES ('Nora', 'artist')", []).unwrap();
            let nora = c.last_insert_rowid();
            // the database may spell the folder with backslashes
            let back = |p: &Path| p.to_string_lossy().replace('/', "\\");
            c.execute("INSERT INTO rewards (folder_path) VALUES (?1)", [back(&set)]).unwrap();
            let set_id = c.last_insert_rowid();
            c.execute("INSERT INTO rewards (folder_path) VALUES (?1)", [back(&plain)]).unwrap();
            (set_id, nora)
        };
        let shared = Arc::new(Shared::new(Box::new(src), "testkey1234".into(), HashSet::new()));
        let server = serve(0, shared.clone()).unwrap();
        let k = format!("http://127.0.0.1:{}/k/testkey1234", server.server_addr().to_ip().unwrap().port());
        let gallery = || -> serde_json::Value { serde_json::from_slice(&get(&format!("{k}/api/gallery"), None).1).unwrap() };
        let reward = |g: &serde_json::Value, t: &str| {
            g[0]["platforms"][0]["months"][0]["rewards"].as_array().unwrap().iter().find(|r| r["title"] == t).unwrap().clone()
        };

        // nothing saved: no fields
        let g = gallery();
        assert_eq!(g[0]["name"], "Nora");
        assert!(g[0].get("folderOrder").is_none());
        assert!(reward(&g, "Set").get("folderOrder").is_none());

        // one for the reward, one for the creator: raw, as saved
        {
            let c = shared.src.db().conn();
            db::set_setting(&c, &format!("folder_order:reward:{set_id}"), r#"["Photoshoot 📸","Backstage"]"#).unwrap();
            db::set_setting(&c, &format!("folder_order:artist:{nora_id}"), r#"["Backstage"]"#).unwrap();
        }
        let g = gallery();
        assert_eq!(g[0]["folderOrder"], serde_json::json!(["Backstage"]));
        assert_eq!(reward(&g, "Set")["folderOrder"], serde_json::json!(["Photoshoot 📸", "Backstage"]));
        // the other reward has none of its own (the phone falls back to the creator's)
        assert!(reward(&g, "Plain").get("folderOrder").is_none());

        // empty lists are like none
        {
            let c = shared.src.db().conn();
            db::set_setting(&c, &format!("folder_order:reward:{set_id}"), "[]").unwrap();
            db::set_setting(&c, &format!("folder_order:artist:{nora_id}"), "[]").unwrap();
        }
        let g = gallery();
        assert!(g[0].get("folderOrder").is_none());
        assert!(reward(&g, "Set").get("folderOrder").is_none());

        for _ in 0..WORKERS {
            server.unblock();
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The check answers what an upload would do, without anything sent or written.
    #[test]
    fn check_says_what_is_there() {
        for encrypted in [false, true] {
            let base = std::env::temp_dir().join(format!("micoll_bridge_chk_{}_{encrypted}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let root = base.join("MiColl");
            let reward = root.join("Ahri").join("Patreon").join("2026").join("03").join("Set");
            std::fs::create_dir_all(&reward).unwrap();
            let dek = crypto::generate_dek();
            let mut png = Vec::new();
            image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            let orig = reward.join("a.png");
            let store = |p: &Path, b: &[u8]| std::fs::write(p, if encrypted { dek.encrypt_bytes(b) } else { b.to_vec() }).unwrap();
            store(&orig, &png);
            store(&reward.join("b (2).jpg"), b"second b");
            store(&reward.join("b.jpg"), b"first b");

            let db = test_db(&base, encrypted);
            db.lock().unwrap().execute("INSERT INTO images (file_path) VALUES (?1)", [orig.to_string_lossy()]).unwrap();
            let src = TestSource { db, cache: base.join("cache"), versions: base.join("versions"), key: Some(dek.raw()), arrivals: Arc::default() };
            let server = serve(0, Arc::new(Shared::new(Box::new(src), "testkey1234".into(), HashSet::new()))).unwrap();
            let k = format!("http://127.0.0.1:{}/k/testkey1234", server.server_addr().to_ip().unwrap().port());

            let before: Vec<_> = walkdir::WalkDir::new(&base).into_iter().flatten().map(|e| e.path().to_path_buf()).collect();
            let ask = serde_json::json!({
                "files": [
                    { "p": "Ahri/Patreon/2026/03/Set/a.png", "sha256": sha_hex(&png), "size": png.len() },
                    // the same name, different content (no size given)
                    { "p": "Ahri/Patreon/2026/03/Set/A.PNG", "sha256": sha_hex(b"other") },
                    // already there under its numbered name
                    { "p": "Ahri/Patreon/2026/03/Set/b.jpg", "sha256": sha_hex(b"second b"), "size": 8 },
                    { "p": "Neu/Patreon/2026/04/R/c.jpg", "sha256": sha_hex(b"c") },
                    { "p": "../x.jpg", "sha256": sha_hex(b"c") },
                    { "p": "Ahri/Patreon/notes.txt", "sha256": sha_hex(b"c") },
                    { "p": "Ahri/Patreon/2026/03/Set/d.jpg", "sha256": "nothex" }
                ],
                "versions": [
                    { "p": "Ahri/Patreon/2026/03/Set/a.png", "sha256": sha_hex(&png) },
                    { "p": "Ahri/Patreon/2026/03/Set/a.png", "sha256": sha_hex(b"edit") },
                    { "p": "Ahri/Patreon/2026/03/Set/b.jpg", "sha256": sha_hex(b"edit") },
                    { "p": "Ahri/none.png", "sha256": sha_hex(b"edit") }
                ]
            });
            let (code, got) = post(&format!("{k}/api/check"), &ask);
            assert_eq!(code, 200);
            let res = |list: &str, i: usize, field: &str| got[list][i][field].as_str().map(str::to_string);
            assert_eq!(res("files", 0, "result").as_deref(), Some("same"));
            assert_eq!(res("files", 0, "path").as_deref(), Some("Ahri/Patreon/2026/03/Set/a.png"));
            assert_eq!(res("files", 1, "result").as_deref(), Some("new"));
            assert_eq!(res("files", 1, "path").as_deref(), Some("Ahri/Patreon/2026/03/Set/A (2).PNG"));
            assert_eq!(res("files", 2, "result").as_deref(), Some("same"));
            assert_eq!(res("files", 2, "path").as_deref(), Some("Ahri/Patreon/2026/03/Set/b (2).jpg"));
            assert_eq!(res("files", 3, "result").as_deref(), Some("new"));
            assert_eq!(res("files", 3, "path").as_deref(), Some("Neu/Patreon/2026/04/R/c.jpg"));
            for i in 4..7 {
                assert_eq!(res("files", i, "result").as_deref(), Some("bad"), "file {i}");
            }
            assert_eq!(res("versions", 0, "result").as_deref(), Some("same"));
            assert!(got["versions"][0]["id"].is_null());
            assert_eq!(res("versions", 1, "result").as_deref(), Some("new"));
            assert_eq!(res("versions", 2, "result").as_deref(), Some("unknown"));
            assert_eq!(res("versions", 3, "result").as_deref(), Some("bad"));

            // a version that was added is "same" with its id afterwards
            let ver = format!("{k}/api/version?p={}", urlencoding::encode("Ahri/Patreon/2026/03/Set/a.png"));
            let mut edited = Vec::new();
            image::RgbImage::from_pixel(8, 8, image::Rgb([9, 9, 9]))
                .write_to(&mut std::io::Cursor::new(&mut edited), image::ImageFormat::Png)
                .unwrap();
            let id = put(&ver, &edited, None).1["id"].as_i64().unwrap();
            let again = serde_json::json!({ "versions": [{ "p": "Ahri/Patreon/2026/03/Set/a.png", "sha256": sha_hex(&edited) }] });
            let (_, got2) = post(&format!("{k}/api/check"), &again);
            assert_eq!((got2["versions"][0]["result"].as_str(), got2["versions"][0]["id"].as_i64()), (Some("same"), Some(id)));

            // nothing written by the check itself (only the version file above)
            let after: Vec<_> = walkdir::WalkDir::new(&root).into_iter().flatten().map(|e| e.path().to_path_buf()).collect();
            assert_eq!(after, before.into_iter().filter(|p| p.starts_with(&root)).collect::<Vec<_>>());
            assert_eq!(get(&format!("{k}/api/check"), None).0, 405);
            assert_eq!(post(&format!("{k}/api/check"), &serde_json::json!("nonsense")).0, 400);
            drop(server);
            let _ = std::fs::remove_dir_all(&base);
        }
    }

    #[test]
    fn keys_can_be_typed() {
        let k = new_key();
        assert_eq!(k.len(), 12);
        assert!(k.chars().all(|c| "abcdefghijkmnpqrstuvwxyz23456789".contains(c)));
        assert!(same_key("abc", "abc") && !same_key("abc", "abd") && !same_key("abc", "abcd"));
    }

    /// Many different wrong keys shut the device out (even with the right key then),
    /// an old key repeated doesn't, and a new key lets everybody try again.
    #[test]
    fn key_guessers_get_shut_out() {
        let base = std::env::temp_dir().join(format!("micoll_bridge_guess_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("MiColl").join("Ahri")).unwrap();
        let src = TestSource {
            db: test_db(&base, false),
            cache: base.join("cache"),
            versions: base.join("versions"),
            key: None,
            arrivals: Arc::default(),
        };
        let shared = Arc::new(Shared::new(Box::new(src), "testkey1234".into(), HashSet::new()));

        let phone: IpAddr = "192.168.1.20".parse().unwrap();
        for _ in 0..50 {
            assert!(!shared.wrong_key(phone, "oldkey123456"));
        }
        assert!(!shared.shut_out(phone));

        let server = serve(0, shared.clone()).unwrap();
        let url = format!("http://127.0.0.1:{}", server.server_addr().to_ip().unwrap().port());
        assert_eq!(get(&format!("{url}/k/testkey1234/api/ping"), None).0, 200);
        for i in 0..MISS_LIMIT {
            assert_eq!(get(&format!("{url}/k/guess{i:07}/api/ping"), None).0, 401);
        }
        assert_eq!(get(&format!("{url}/k/testkey1234/api/ping"), None).0, 429);
        assert!(!shared.shut_out(phone), "only the guesser is out");

        shared.misses.lock().unwrap().clear();
        assert_eq!(get(&format!("{url}/k/testkey1234/api/ping"), None).0, 200);
        for _ in 0..WORKERS {
            server.unblock();
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Public networks are closed unless allowed, VPNs never count as public.
    #[test]
    fn public_networks_stay_closed() {
        let addr = |ip: &str, adapter: &str, public: bool, id: &str| NetAddr {
            ip: ip.parse().unwrap(),
            prefix: 24,
            adapter: adapter.into(),
            public,
            network: Some((id.into(), "Network".into())),
        };
        let addrs = vec![
            addr("192.168.1.5", "Wi-Fi", true, "CAFE"),
            addr("10.0.0.5", "Ethernet", false, "HOME"),
            addr("10.8.0.2", "WireGuard VPN", true, "VPN"),
        ];
        let none = HashSet::new();
        let shut: Vec<_> = closed(&addrs, &none).map(|a| a.ip.to_string()).collect();
        assert_eq!(shut, ["192.168.1.5"]);
        let allowed: HashSet<String> = ["CAFE".to_string()].into();
        assert_eq!(closed(&addrs, &allowed).count(), 0);

        let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
        assert!(same_subnet(ip("192.168.1.5"), ip("192.168.1.77"), 24));
        assert!(!same_subnet(ip("192.168.1.5"), ip("192.168.2.77"), 24));
        assert!(same_subnet(ip("10.0.0.5"), ip("10.200.3.4"), 8));
        // a broken prefix doesn't close the whole world
        assert!(!same_subnet(ip("192.168.1.5"), ip("8.8.8.8"), 0));
    }

    #[cfg(windows)]
    #[test]
    fn reads_the_real_network() {
        // the real adapters: at least loopback-free addresses, without panicking
        let _ = read_net_addrs();
    }
}
