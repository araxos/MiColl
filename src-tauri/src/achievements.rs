//! Achievements (the "Achievements" page): coins for what the user did and for how the
//! library looks. Every coin is a row of four tiers (Bronze, Silver, Gold, Holo) or, for
//! the secret ones, a single tier. Nothing leaves the PC: counters and earned coins are
//! two tables in micoll.db, so they're in the backups too.
//!
//! - Actions (an expand, a removed watermark, a file sent to the phone ...) are counted
//!   where the work is done, with `add`. They only count from the version that brought
//!   this in, except Art and Clean, which start from the versions already saved.
//! - The state of the library (pictures, creators, hearts, notes ...) is counted with
//!   SQL each time it's looked at, so it's always right without counting anything.
//! - A coin once earned stays, also when what it counted is deleted or undone.
//! - What's reached is told to the window with the event `achievements-earned`.

use std::sync::OnceLock;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::db::{Db, DbLock};

/// The event with the coins just reached (a list of `Earned`).
pub const EVENT: &str = "achievements-earned";
/// The app, so counting anywhere can tell the window.
static APP: OnceLock<AppHandle> = OnceLock::new();

/// Set once the counters that start from the past were filled in.
const SEEDED: &str = "ach_seeded";
/// Set once the user saw the page (the first visit shows what was already earned).
const SEEN: &str = "ach_seen";
/// The last day MiColl was open (for Loyalty), "YYYY-MM-DD" local.
const LAST_DAY: &str = "ach_last_day";
/// The version of the last start (Up to Date).
const LAST_VERSION: &str = "ach_last_version";
/// What the inbox held at the last look (Clean Desk).
const INBOX_LAST: &str = "ach_inbox_last";

/// Clicks on "Check for updates" that make Up to Date.
const UPDATE_CHECKS_FOR_COIN: i64 = 5;
const GIB: i64 = 1024 * 1024 * 1024;
const HOUR: i64 = 3600;

/// Counter keys. The frontend may only add the ones in `FRONTEND_KEYS`.
pub mod key {
    pub const EXPAND: &str = "expand";
    pub const EDITS: &str = "edits";
    pub const ERASED: &str = "erased";
    pub const WATERMARKS: &str = "watermarks";
    pub const UPSCALED: &str = "upscaled";
    pub const DAYS: &str = "days";
    pub const MISD_BYTES: &str = "misd_bytes";
    pub const PHONE_FILES: &str = "phone_files";
    pub const SAVER_SECONDS: &str = "saver_seconds";
    /// seconds a video played in the viewer or the picture-in-picture window
    pub const VIDEO_SECONDS: &str = "video_seconds";
    pub const NIGHT_OWL: &str = "night_owl";
    pub const DEJA_VU: &str = "deja_vu";
    pub const UNDOS: &str = "undos";
    pub const CLEAN_DESK: &str = "clean_desk";
    pub const LOCKS: &str = "locks";
    pub const UP_TO_DATE: &str = "up_to_date";
    pub const UPDATE_CHECKS: &str = "update_checks";
    pub const WAIFU: &str = "waifu";
    /// a template made in the editor ("Create template"), not imported
    pub const OWN_TEMPLATE: &str = "own_template";
}

/// What only the UI sees: pins live in localStorage, the update check button, which
/// lock was by hand, a template made in the editor (an imported one goes the same way).
pub const FRONTEND_KEYS: &[&str] = &[key::WAIFU, key::UPDATE_CHECKS, key::LOCKS, key::OWN_TEMPLATE];
/// Of those, the ones that count once (a second time changes nothing).
pub const ONCE_KEYS: &[&str] = &[key::WAIFU, key::OWN_TEMPLATE];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    /// counts for the MiCollector
    Main,
    Bonus,
    Secret,
    /// the MiCollector itself
    Crown,
}

impl Group {
    fn as_str(self) -> &'static str {
        match self {
            Group::Main => "main",
            Group::Bonus => "bonus",
            Group::Secret => "secret",
            Group::Crown => "crown",
        }
    }
}

/// Where a coin's number comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    /// a stored counter
    Counter(&'static str),
    /// pictures and videos of the creator with the most
    BestCreator,
    /// pictures and videos of all creators
    Media,
    /// creators, also hidden ones and those in the graveyard
    Creators,
    /// pictures with a heart
    Hearts,
    /// own notes (not in the trash) and the notes written on rewards and month cards
    Notes,
    /// rewards with a cover the user set
    Covers,
    /// templates applied to creators
    Templates,
    /// wished rewards that arrived (each once, see the trigger)
    Wishes,
    /// booster packs opened, all their cards turned over
    Packs,
    /// pulled cards that have the gold foil
    GoldCards,
    /// main rows on Holo
    MainOnHolo,
}

pub struct Coin {
    pub id: &'static str,
    pub group: Group,
    /// lucide icon name for the front
    pub icon: &'static str,
    pub source: Source,
    /// what each tier needs, lowest first (1 entry for a single-tier coin)
    pub needs: &'static [i64],
    /// the tier names (English in every language)
    pub names: &'static [&'static str],
}

const MAIN_COUNT: i64 = 13;

pub const COINS: &[Coin] = &[
    Coin { id: "micollector", group: Group::Crown, icon: "Crown", source: Source::MainOnHolo, needs: &[MAIN_COUNT], names: &["MiCollector"] },
    // main rows
    Coin { id: "wallpaper", group: Group::Main, icon: "Expand", source: Source::Counter(key::EXPAND), needs: &[50, 200, 500, 1000], names: &["Stretch Goal", "Widescreen", "Edge Lord", "Beyond the Frame"] },
    Coin { id: "art", group: Group::Main, icon: "Palette", source: Source::Counter(key::EDITS), needs: &[250, 1000, 2500, 5000], names: &["Doodler", "Retoucher", "Pixel Surgeon", "Maestro"] },
    Coin { id: "eraser", group: Group::Main, icon: "Eraser", source: Source::Counter(key::ERASED), needs: &[25, 100, 500, 1000], names: &["Smudger", "Now You See It", "Vanishing Act", "Illusionist"] },
    Coin { id: "clean", group: Group::Main, icon: "Sparkles", source: Source::Counter(key::WATERMARKS), needs: &[25, 100, 500, 1000], names: &["Sponge", "Scrubber", "Spotless", "Clean Freak"] },
    Coin { id: "sharp", group: Group::Main, icon: "ZoomIn", source: Source::Counter(key::UPSCALED), needs: &[25, 100, 500, 1000], names: &["Zoom & Enhance", "Sharp Eye", "Pixel Pumper", "Ultra HD"] },
    Coin { id: "devotion", group: Group::Main, icon: "Flame", source: Source::BestCreator, needs: &[100, 500, 1000, 2500], names: &["Fan", "Stan", "Simp", "Down Bad"] },
    Coin { id: "treasure", group: Group::Main, icon: "Gem", source: Source::Media, needs: &[1_000, 10_000, 50_000, 100_000], names: &["Collector", "Archivist", "Curator", "Hoarder"] },
    Coin { id: "talent", group: Group::Main, icon: "Users", source: Source::Creators, needs: &[15, 60, 125, 250], names: &["Scout", "Talent Agent", "Patron", "Medici"] },
    Coin { id: "love", group: Group::Main, icon: "Heart", source: Source::Hearts, needs: &[10, 100, 500, 1000], names: &["Crush", "Smitten", "Lovestruck", "Obsessed"] },
    Coin { id: "quill", group: Group::Main, icon: "Feather", source: Source::Notes, needs: &[1, 5, 15, 30], names: &["Scribbler", "Journalist", "Chronicler", "Historian"] },
    Coin { id: "cover", group: Group::Main, icon: "BookImage", source: Source::Covers, needs: &[10, 40, 80, 150], names: &["Judge a Book", "Cover Story", "Art Director", "One of a Kind"] },
    Coin { id: "templates", group: Group::Main, icon: "BadgeCheck", source: Source::Templates, needs: &[1, 5, 15, 30], names: &["By the Book", "Fact Checker", "Verified", "Encyclopedia"] },
    Coin { id: "packs", group: Group::Main, icon: "BoosterPack", source: Source::Packs, needs: &[100, 400, 1000, 2000], names: &["Just the Tip", "Ripper", "Whale", "Degenerate"] },
    // bonus rows
    Coin { id: "misd", group: Group::Bonus, icon: "HardDrive", source: Source::Counter(key::MISD_BYTES), needs: &[10 * GIB, 100 * GIB, 1024 * GIB, 5 * 1024 * GIB], names: &["Packer", "Mover", "Moving Company", "Warehouse"] },
    Coin { id: "phone", group: Group::Bonus, icon: "Smartphone", source: Source::Counter(key::PHONE_FILES), needs: &[100, 1_000, 5_000, 10_000], names: &["Pocket Gallery", "Carry-on", "Backpacker", "Walking Museum"] },
    Coin { id: "dream", group: Group::Bonus, icon: "Moon", source: Source::Counter(key::SAVER_SECONDS), needs: &[HOUR, 24 * HOUR, 100 * HOUR, 500 * HOUR], names: &["Daydreamer", "Night Light", "Gallery Guard", "Dream Keeper"] },
    Coin { id: "cinema", group: Group::Bonus, icon: "Popcorn", source: Source::Counter(key::VIDEO_SECONDS), needs: &[HOUR, 10 * HOUR, 50 * HOUR, 200 * HOUR], names: &["Popcorn", "Tissue Box", "Edger", "Gooner"] },
    Coin { id: "wish", group: Group::Bonus, icon: "Star", source: Source::Wishes, needs: &[1, 10, 50, 100], names: &["Wish Granted", "Lucky Star", "Shooting Star", "Genie"] },
    Coin { id: "loyalty", group: Group::Bonus, icon: "CalendarCheck", source: Source::Counter(key::DAYS), needs: &[7, 30, 100, 365], names: &["Regular", "Habit", "Devotee", "Lifer"] },
    Coin { id: "gold", group: Group::Bonus, icon: "Pickaxe", source: Source::GoldCards, needs: &[20], names: &["Gold Digger"] },
    // secret ones
    Coin { id: "night_owl", group: Group::Secret, icon: "Clock", source: Source::Counter(key::NIGHT_OWL), needs: &[1], names: &["Night Owl"] },
    Coin { id: "deja_vu", group: Group::Secret, icon: "Repeat", source: Source::Counter(key::DEJA_VU), needs: &[1], names: &["Déjà-vu"] },
    Coin { id: "oops", group: Group::Secret, icon: "Undo2", source: Source::Counter(key::UNDOS), needs: &[25], names: &["Oops"] },
    Coin { id: "clean_desk", group: Group::Secret, icon: "Inbox", source: Source::Counter(key::CLEAN_DESK), needs: &[1], names: &["Clean Desk"] },
    Coin { id: "panic", group: Group::Secret, icon: "Lock", source: Source::Counter(key::LOCKS), needs: &[3], names: &["Panic!"] },
    Coin { id: "up_to_date", group: Group::Secret, icon: "RefreshCw", source: Source::Counter(key::UP_TO_DATE), needs: &[1], names: &["Up to Date"] },
    Coin { id: "waifu", group: Group::Secret, icon: "Pin", source: Source::Counter(key::WAIFU), needs: &[1], names: &["Waifu"] },
    Coin { id: "structure", group: Group::Secret, icon: "LayoutTemplate", source: Source::Counter(key::OWN_TEMPLATE), needs: &[1], names: &["I Need Structure"] },
];

/// The tables as db.rs makes them, and the counters that start from the past.
pub fn ensure_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS achievement_counters (
            key   TEXT PRIMARY KEY,
            value INTEGER NOT NULL DEFAULT 0
        );
        -- one row per tier reached; a coin's tier is its highest row
        CREATE TABLE IF NOT EXISTS achievement_coins (
            coin TEXT NOT NULL,
            tier INTEGER NOT NULL,
            -- unix seconds
            at   INTEGER NOT NULL,
            PRIMARY KEY (coin, tier)
        );
        -- the wished rewards that arrived, each once (also if it goes and comes again)
        CREATE TABLE IF NOT EXISTS achievement_wishes (
            reward_id INTEGER PRIMARY KEY
        );
        -- a wish comes true wherever its files come from (rescan, import, a moved file)
        CREATE TRIGGER IF NOT EXISTS achievement_wish_granted
        AFTER UPDATE OF status ON rewards
        WHEN OLD.status = 'missing' AND NEW.status = 'owned' AND NEW.wished > 0
        BEGIN
            INSERT OR IGNORE INTO achievement_wishes(reward_id) VALUES (NEW.id);
        END;",
    )?;
    // a tier not looked at yet on the page (its NEW badge); the ones from before were
    let has_seen = conn
        .prepare("SELECT 1 FROM pragma_table_info('achievement_coins') WHERE name = 'seen'")?
        .exists([])?;
    if !has_seen {
        conn.execute("ALTER TABLE achievement_coins ADD COLUMN seen INTEGER NOT NULL DEFAULT 1", [])?;
    }
    ensure_packs(conn)?;
    seed(conn)
}

/// The column with how many packs each tier brought already (cards.rs), what's missing is
/// given by pay_packs. Its forerunner "paid" only said that a tier had brought its packs:
/// one, the last tier two.
fn ensure_packs(conn: &Connection) -> rusqlite::Result<()> {
    let has = |column: &str| {
        conn.prepare("SELECT 1 FROM pragma_table_info('achievement_coins') WHERE name = ?1")?.exists([column])
    };
    if has("packs")? {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute("ALTER TABLE achievement_coins ADD COLUMN packs INTEGER NOT NULL DEFAULT 0", [])?;
    if has("paid")? {
        tx.execute("UPDATE achievement_coins SET packs = 1 WHERE paid = 1", [])?;
        for c in COINS {
            tx.execute(
                "UPDATE achievement_coins SET packs = 2 WHERE paid = 1 AND coin = ?1 AND tier >= ?2",
                params![c.id, c.needs.len() as i64],
            )?;
        }
        tx.execute("ALTER TABLE achievement_coins DROP COLUMN paid", [])?;
    }
    tx.commit()
}

/// What a tier brings: Bronze 1 booster pack, Silver 2, Gold 3, and the last one of a coin
/// (Holo, or the only one it has) 5.
fn packs_for(coin: &str, tier: i64) -> i64 {
    match COINS.iter().find(|c| c.id == coin) {
        Some(c) if tier >= c.needs.len() as i64 => 5,
        Some(_) => tier,
        None => 0,
    }
}

/// Give the packs the reached tiers didn't bring yet.
pub fn pay_packs(conn: &Connection) -> rusqlite::Result<()> {
    let had: Vec<(String, i64, i64)> = conn
        .prepare_cached("SELECT coin, tier, packs FROM achievement_coins")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let due: Vec<(&str, i64, i64)> =
        had.iter().map(|(c, t, had)| (c.as_str(), *t, packs_for(c, *t) - had)).filter(|d| d.2 > 0).collect();
    if due.is_empty() {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    for (coin, tier, n) in &due {
        tx.execute("UPDATE achievement_coins SET packs = packs + ?3 WHERE coin = ?1 AND tier = ?2", params![coin, tier, n])?;
    }
    crate::cards::give_packs(&tx, due.iter().map(|d| d.2).sum())?;
    tx.commit()?;
    if let Some(app) = APP.get() {
        let _ = app.emit(crate::cards::EVENT, ());
    }
    Ok(())
}

/* ---- counting from the app -------------------------------------------------- */

/// Remember the app (once, at the start) so what's reached can be told.
pub fn init(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

/// Tell the window what was reached.
pub fn tell(earned: &[Earned]) {
    if earned.is_empty() {
        return;
    }
    if let Some(app) = APP.get() {
        let _ = app.emit(EVENT, earned);
    }
}

fn told(got: rusqlite::Result<Vec<Earned>>, what: &str) {
    match got {
        Ok(e) => tell(&e),
        Err(e) => eprintln!("achievements ({what}): {e}"),
    }
}

/// Count something that was done (with the DB already at hand) and tell what it reached.
/// Never fails: a count that can't be stored is only logged.
pub fn count(conn: &Connection, k: &str, n: i64) {
    told(add(conn, k, n), k);
}

/// The same, taking the DB lock (don't call it while holding it).
pub fn count_db(db: &Db, k: &str, n: i64) {
    count(&db.conn(), k, n);
}

/// Count a flag (only the first time does anything).
pub fn count_once(conn: &Connection, k: &str) {
    told(once(conn, k), k);
}

/// Look at the library and tell what it reached.
pub fn check(conn: &Connection) {
    told(check_all(conn), "library");
}

/// A pack was opened or a card polished: only the coins about cards.
pub fn check_cards(conn: &Connection) {
    let coins: Vec<&Coin> = COINS.iter().filter(|c| matches!(c.source, Source::Packs | Source::GoldCards)).collect();
    told(award(conn, &coins), "cards");
}

/// The inbox holds `n` items now; from some to none is Clean Desk.
pub fn inbox_now(conn: &Connection, n: usize) {
    let last: usize = setting(conn, INBOX_LAST).ok().flatten().and_then(|v| v.parse().ok()).unwrap_or(0);
    if last != n {
        let _ = set_setting(conn, INBOX_LAST, &n.to_string());
    }
    if last > 0 && n == 0 {
        count_once(conn, key::CLEAN_DESK);
    }
}

/// Once a minute while MiColl runs: a new day for Loyalty (MiColl left on over night),
/// and Night Owl when the window is on screen between 3:00 and 3:59.
pub fn keep(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
        let visible = app
            .get_webview_window("main")
            .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(true));
        let db = app.state::<Db>();
        let conn = db.conn();
        told(open_today(&conn), "day");
        if visible && local_hour(&conn) == Some(3) {
            count_once(&conn, key::NIGHT_OWL);
        }
    });
}

fn local_hour(conn: &Connection) -> Option<i64> {
    conn.query_row("SELECT CAST(strftime('%H', 'now', 'localtime') AS INTEGER)", [], |r| r.get(0))
        .ok()
}

/// Art and Clean count the versions that were already saved: from the editor (no label)
/// and with the watermark taken away. Only once, after that they're counted as they
/// happen.
fn seed(conn: &Connection) -> rusqlite::Result<()> {
    if setting(conn, SEEDED)?.is_some() {
        return Ok(());
    }
    let count = |sql: &str| -> rusqlite::Result<i64> { conn.query_row(sql, [], |r| r.get(0)) };
    let edits = count("SELECT COUNT(*) FROM image_versions WHERE label IS NULL")?;
    let marks = count(&format!(
        "SELECT COUNT(*) FROM image_versions WHERE label = '{}'",
        crate::WM_VERSION_LABEL
    ))?;
    let tx = conn.unchecked_transaction()?;
    add_raw(&tx, key::EDITS, edits)?;
    add_raw(&tx, key::WATERMARKS, marks)?;
    set_setting(&tx, SEEDED, "1")?;
    tx.commit()
}

fn setting(conn: &Connection, k: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", params![k], |r| r.get(0))
        .optional()
}

fn set_setting(conn: &Connection, k: &str, v: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![k, v],
    )?;
    Ok(())
}

fn add_raw(conn: &Connection, k: &str, n: i64) -> rusqlite::Result<i64> {
    conn.query_row(
        "INSERT INTO achievement_counters(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = value + excluded.value
         RETURNING value",
        params![k, n],
        |r| r.get(0),
    )
}

fn counter(conn: &Connection, k: &str) -> rusqlite::Result<i64> {
    Ok(conn
        .query_row("SELECT value FROM achievement_counters WHERE key = ?1", params![k], |r| r.get(0))
        .optional()?
        .unwrap_or(0))
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// A coin (or a higher tier of one) that was just reached.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Earned {
    pub coin: String,
    /// 1 = Bronze … 4 = Holo; a single-tier coin is 1
    pub tier: i64,
    pub name: String,
}

/// Count something that was done. Returns what was reached by it (the caller tells the
/// window). n ≤ 0 counts nothing.
pub fn add(conn: &Connection, k: &str, n: i64) -> rusqlite::Result<Vec<Earned>> {
    if n <= 0 {
        return Ok(Vec::new());
    }
    let value = add_raw(conn, k, n)?;
    // five clicks on "Check for updates" are Up to Date too
    if k == key::UPDATE_CHECKS && value >= UPDATE_CHECKS_FOR_COIN && counter(conn, key::UP_TO_DATE)? == 0 {
        add_raw(conn, key::UP_TO_DATE, 1)?;
    }
    let touched: Vec<&Coin> = COINS
        .iter()
        .filter(|c| matches!(c.source, Source::Counter(ck) if ck == k || (k == key::UPDATE_CHECKS && ck == key::UP_TO_DATE)))
        .collect();
    award(conn, &touched)
}

/// Like `add`, but a flag: counted only the first time (Night Owl, Déjà-vu …).
pub fn once(conn: &Connection, k: &str) -> rusqlite::Result<Vec<Earned>> {
    if counter(conn, k)? > 0 {
        return Ok(Vec::new());
    }
    add(conn, k, 1)
}

/// A day MiColl was open (call at the start and now and then). `today` is the local
/// date ("YYYY-MM-DD"), each new one counts once.
pub fn open_on(conn: &Connection, today: &str) -> rusqlite::Result<Vec<Earned>> {
    if setting(conn, LAST_DAY)?.as_deref() == Some(today) {
        return Ok(Vec::new());
    }
    set_setting(conn, LAST_DAY, today)?;
    add(conn, key::DAYS, 1)
}

/// Today counts for Loyalty (the local date, as SQLite sees it).
pub fn open_today(conn: &Connection) -> rusqlite::Result<Vec<Earned>> {
    let today: String = conn.query_row("SELECT date('now', 'localtime')", [], |r| r.get(0))?;
    open_on(conn, &today)
}

/// MiColl started: a day for Loyalty, and an update for Up to Date.
pub fn started(conn: &Connection, version: &str) -> rusqlite::Result<Vec<Earned>> {
    let mut got = open_today(conn)?;
    got.extend(started_as(conn, version)?);
    Ok(got)
}

/// MiColl started as `version`. Newer than the last start = it was updated.
pub fn started_as(conn: &Connection, version: &str) -> rusqlite::Result<Vec<Earned>> {
    let last = setting(conn, LAST_VERSION)?;
    set_setting(conn, LAST_VERSION, version)?;
    match last {
        Some(old) if newer(version, &old) => once(conn, key::UP_TO_DATE),
        _ => Ok(Vec::new()),
    }
}

/// "0.12.1" > "0.12.0"; anything that isn't numbers is never newer.
fn newer(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Option<Vec<u64>> {
        s.trim().trim_start_matches('v').split('.').map(|p| p.parse().ok()).collect()
    };
    match (parse(a), parse(b)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// Look at every coin (the library may have changed). Returns what was reached.
pub fn check_all(conn: &Connection) -> rusqlite::Result<Vec<Earned>> {
    award(conn, &COINS.iter().collect::<Vec<_>>())
}

/// Store the tiers the given coins reached and didn't have yet; the MiCollector is looked
/// at after them.
fn award(conn: &Connection, coins: &[&Coin]) -> rusqlite::Result<Vec<Earned>> {
    let mut lib = Library::new(conn);
    let mut out = Vec::new();
    let at = now();
    let crown = COINS.iter().find(|c| c.group == Group::Crown).expect("crown");
    for coin in coins.iter().filter(|c| c.group != Group::Crown).copied().chain([crown]) {
        let value = lib.value(coin.source)?;
        let had = tier_of(conn, coin.id)?;
        let reached = coin.needs.iter().take_while(|&&need| value >= need).count() as i64;
        for tier in (had + 1)..=reached {
            conn.execute(
                "INSERT OR IGNORE INTO achievement_coins(coin, tier, at, seen) VALUES(?1, ?2, ?3, 0)",
                params![coin.id, tier, at],
            )?;
            out.push(Earned { coin: coin.id.into(), tier, name: coin.names[(tier - 1) as usize].into() });
        }
    }
    pay_packs(conn)?;
    Ok(out)
}

fn tier_of(conn: &Connection, coin: &str) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT IFNULL(MAX(tier), 0) FROM achievement_coins WHERE coin = ?1",
        params![coin],
        |r| r.get(0),
    )
}

/// Pictures and videos: no archives, and only rewards the user has (borrowed collabs
/// aren't rows of their own, so they never count twice).
const MEDIA_WHERE: &str = "i.file_path NOT LIKE '%.zip' AND i.file_path NOT LIKE '%.rar'
    AND i.file_path NOT LIKE '%.7z' AND i.file_path NOT LIKE '%.cbz' AND i.file_path NOT LIKE '%.cbr'
    AND i.file_path NOT LIKE '%.tar' AND i.file_path NOT LIKE '%.gz'
    AND r.status = 'owned'";

/// The numbers of the library, each looked up once per check.
struct Library<'c> {
    conn: &'c Connection,
    best: Option<Best>,
}

#[derive(Clone)]
struct Best {
    count: i64,
    name: Option<String>,
    tags: Option<String>,
}

impl<'c> Library<'c> {
    fn new(conn: &'c Connection) -> Self {
        Self { conn, best: None }
    }

    fn count(&self, sql: &str) -> rusqlite::Result<i64> {
        self.conn.query_row(sql, [], |r| r.get(0))
    }

    fn best(&mut self) -> rusqlite::Result<Best> {
        if let Some(b) = &self.best {
            return Ok(b.clone());
        }
        let b = self
            .conn
            .query_row(
                &format!(
                    "SELECT COUNT(*) AS n, a.name, a.tags FROM images i
                     JOIN rewards r ON r.id = i.reward_id
                     JOIN periods p ON p.id = r.period_id
                     JOIN artists a ON a.id = p.artist_id
                     WHERE {MEDIA_WHERE}
                     GROUP BY a.id ORDER BY n DESC, a.name LIMIT 1"
                ),
                [],
                |r| Ok(Best { count: r.get(0)?, name: r.get(1)?, tags: r.get(2)? }),
            )
            .optional()?
            .unwrap_or(Best { count: 0, name: None, tags: None });
        self.best = Some(b.clone());
        Ok(b)
    }

    fn value(&mut self, source: Source) -> rusqlite::Result<i64> {
        match source {
            Source::Counter(k) => counter(self.conn, k),
            Source::BestCreator => Ok(self.best()?.count),
            Source::Media => self.count(&format!(
                "SELECT COUNT(*) FROM images i JOIN rewards r ON r.id = i.reward_id WHERE {MEDIA_WHERE}"
            )),
            Source::Creators => self.count("SELECT COUNT(*) FROM artists"),
            Source::Hearts => self.count("SELECT COUNT(*) FROM favorites"),
            Source::Notes => self.count(
                "SELECT (SELECT COUNT(*) FROM notes WHERE deleted_at IS NULL)
                      + (SELECT COUNT(*) FROM rewards WHERE TRIM(COALESCE(notes, '')) <> '')
                      + (SELECT COUNT(*) FROM periods WHERE TRIM(COALESCE(notes, '')) <> '')",
            ),
            Source::Covers => self.count("SELECT COUNT(*) FROM rewards WHERE cover_custom = 1"),
            Source::Templates => self.count("SELECT COUNT(*) FROM applied_templates"),
            Source::Wishes => self.count("SELECT COUNT(*) FROM achievement_wishes"),
            Source::Packs => self.count("SELECT COUNT(*) FROM holo_packs WHERE revealed = 1"),
            Source::GoldCards => self.count(
                "SELECT COUNT(*) FROM holo_cards WHERE foils LIKE '%gold%'
                  AND pack IN (SELECT id FROM holo_packs WHERE revealed = 1)",
            ),
            Source::MainOnHolo => {
                let ids: Vec<&str> = COINS.iter().filter(|c| c.group == Group::Main).map(|c| c.id).collect();
                let mut n = 0;
                for id in ids {
                    if tier_of(self.conn, id)? >= 4 {
                        n += 1;
                    }
                }
                Ok(n)
            }
        }
    }
}

/// One coin as the page shows it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoinState {
    pub id: &'static str,
    pub group: &'static str,
    pub icon: &'static str,
    /// tier reached, 0 = locked
    pub tier: i64,
    /// how many tiers there are (1 or 4)
    pub tiers: usize,
    pub value: i64,
    pub needs: &'static [i64],
    pub names: &'static [&'static str],
    /// when each reached tier was reached (unix seconds), lowest first
    pub dates: Vec<i64>,
    /// a tier reached that wasn't looked at on the page yet (NEW)
    pub fresh: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub coins: Vec<CoinState>,
    /// reached by this look (the library changed since the last one)
    pub earned: Vec<Earned>,
    /// the page was never opened before
    pub first_visit: bool,
    /// the creator Devotion counts, for the back of the coin
    pub best_creator: Option<String>,
    /// that creator is tagged nsfw (hidden in SFW and safe mode)
    pub best_creator_nsfw: bool,
}

/// Everything the page shows. Checks the library first, so what it reached is stored.
pub fn overview(conn: &Connection) -> rusqlite::Result<Overview> {
    let earned = check_all(conn)?;
    let mut lib = Library::new(conn);
    let mut coins = Vec::with_capacity(COINS.len());
    for c in COINS {
        let mut stmt = conn.prepare_cached("SELECT at FROM achievement_coins WHERE coin = ?1 ORDER BY tier")?;
        let dates = stmt.query_map(params![c.id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
        coins.push(CoinState {
            id: c.id,
            group: c.group.as_str(),
            icon: c.icon,
            tier: dates.len() as i64,
            tiers: c.needs.len(),
            value: lib.value(c.source)?,
            needs: c.needs,
            names: c.names,
            dates,
            fresh: is_fresh(conn, c.id)?,
        });
    }
    let best = lib.best()?;
    let nsfw = best
        .tags
        .as_deref()
        .and_then(|t| serde_json::from_str::<Vec<String>>(t).ok())
        .is_some_and(|tags| tags.iter().any(|t| t.trim().eq_ignore_ascii_case("nsfw")));
    Ok(Overview {
        coins,
        earned,
        first_visit: setting(conn, SEEN)?.is_none(),
        best_creator: best.name,
        best_creator_nsfw: nsfw,
    })
}

fn is_fresh(conn: &Connection, coin: &str) -> rusqlite::Result<bool> {
    conn.prepare_cached("SELECT 1 FROM achievement_coins WHERE coin = ?1 AND seen = 0")?.exists(params![coin])
}

/// The coins with a tier not looked at yet (the dot on the Achievements button).
pub fn fresh_coins(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT DISTINCT coin FROM achievement_coins WHERE seen = 0 ORDER BY coin")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// A coin was looked at (the mouse on it): its NEW badge goes. True when it had one.
pub fn coin_seen(conn: &Connection, coin: &str) -> rusqlite::Result<bool> {
    Ok(conn.execute("UPDATE achievement_coins SET seen = 1 WHERE coin = ?1 AND seen = 0", params![coin])? > 0)
}

/// The page was seen (the first-visit animation ran).
pub fn mark_seen(conn: &Connection) -> rusqlite::Result<()> {
    set_setting(conn, SEEN, "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let dir = std::env::temp_dir().join(format!("mc-ach-{}-{}", std::process::id(), now_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::db::open(&dir.join("micoll.db")).unwrap()
    }

    fn now_nanos() -> u128 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    }

    fn tier(c: &Connection, id: &str) -> i64 {
        tier_of(c, id).unwrap()
    }

    /// A creator with one reward of `n` files (named like `ext`).
    fn creator(c: &Connection, name: &str, n: usize, ext: &str) {
        c.execute("INSERT INTO artists(name) VALUES(?1)", [name]).unwrap();
        let a = c.last_insert_rowid();
        c.execute(
            "INSERT INTO periods(artist_id, label, folder_path) VALUES(?1, 'x', ?2)",
            params![a, format!("C:/lib/{name}/p")],
        )
        .unwrap();
        let p = c.last_insert_rowid();
        c.execute(
            "INSERT INTO rewards(period_id, title, folder_path) VALUES(?1, 'r', ?2)",
            params![p, format!("C:/lib/{name}/p/r")],
        )
        .unwrap();
        let r = c.last_insert_rowid();
        for i in 0..n {
            c.execute(
                "INSERT INTO images(reward_id, file_path) VALUES(?1, ?2)",
                params![r, format!("C:/lib/{name}/p/r/{i}.{ext}")],
            )
            .unwrap();
        }
    }

    #[test]
    fn every_coin_is_well_formed() {
        let mut ids = std::collections::HashSet::new();
        let mut main = 0;
        for c in COINS {
            assert!(ids.insert(c.id), "{} twice", c.id);
            assert_eq!(c.needs.len(), c.names.len(), "{}", c.id);
            assert!(c.needs.windows(2).all(|w| w[0] < w[1]), "{}", c.id);
            let tiers = if matches!(c.group, Group::Main | Group::Bonus) && c.id != "gold" { 4 } else { 1 };
            assert_eq!(c.needs.len(), tiers, "{}", c.id);
            if c.group == Group::Main {
                main += 1;
            }
        }
        assert_eq!(main, MAIN_COUNT);
    }

    #[test]
    fn every_tier_brings_its_packs_once() {
        let c = db();
        let start = extra(&c);
        let mut all = 0;
        for (more, packs) in [(50, 1), (150, 2), (300, 3), (500, 5), (500, 0)] {
            add(&c, key::EXPAND, more).unwrap(); // Bronze, Silver, Gold, Holo, nothing new
            all += packs;
            assert_eq!(extra(&c) - start, all);
        }
        assert_eq!(all, 11);
        add(&c, key::ERASED, 500).unwrap(); // three at once
        assert_eq!(extra(&c) - start, 11 + 6);
        once(&c, key::WAIFU).unwrap(); // only one tier, so its last
        assert_eq!(extra(&c) - start, 17 + 5);
        // reached before there were packs: once, later
        c.execute("INSERT INTO achievement_coins(coin, tier, at) VALUES('art', 1, 0), ('gone', 1, 0)", []).unwrap();
        for _ in 0..2 {
            pay_packs(&c).unwrap();
            assert_eq!(extra(&c) - start, 23);
        }
    }

    fn extra(c: &Connection) -> i64 {
        c.query_row("SELECT extra FROM holo_state", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn coins_paid_the_old_way_get_only_the_difference() {
        let c = db();
        // as it was: a tier had brought its packs (1, the last one 2) or not
        c.execute_batch(
            "ALTER TABLE achievement_coins DROP COLUMN packs;
             ALTER TABLE achievement_coins ADD COLUMN paid INTEGER NOT NULL DEFAULT 0;
             INSERT INTO achievement_coins(coin, tier, at, paid)
             VALUES('art', 1, 0, 1), ('art', 2, 0, 1), ('art', 3, 0, 1), ('art', 4, 0, 1),
                   ('waifu', 1, 0, 1), ('love', 1, 0, 0), ('love', 2, 0, 0), ('gone', 1, 0, 1);",
        )
        .unwrap();
        let start = extra(&c);
        for _ in 0..3 {
            ensure_tables(&c).unwrap();
            pay_packs(&c).unwrap();
            // art 0+1+2+3, waifu 3, love 1+2
            assert_eq!(extra(&c) - start, 12);
        }
    }

    #[test]
    fn opened_packs_and_gold_cards_count() {
        let c = db();
        for i in 0..101 {
            c.execute("INSERT INTO holo_packs(id, at, revealed) VALUES(?1, 0, ?2)", params![i, i < 100]).unwrap();
            c.execute(
                "INSERT INTO holo_cards(id, file_path, size, hash, foil, foils, pack, pos, wish) VALUES(?1, ?1, 1, ?1, 'prism', 'prism,gold', ?2, 0, 0)",
                params![format!("c{i}"), i],
            )
            .unwrap();
        }
        check_cards(&c);
        // (the pack that isn't turned over yet doesn't count)
        assert_eq!((tier(&c, "packs"), tier(&c, "gold")), (1, 1));
        c.execute("UPDATE holo_cards SET foils = 'prism'", []).unwrap();
        assert_eq!(Library::new(&c).value(Source::GoldCards).unwrap(), 0);
    }

    #[test]
    fn the_past_versions_count_for_art_and_clean_once() {
        let dir = std::env::temp_dir().join(format!("mc-ach-seed-{}", now_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("micoll.db");
        {
            let c = crate::db::open(&path).unwrap();
            // a fresh db is seeded with nothing; make it look like one from before
            c.execute("DELETE FROM settings WHERE key = ?1", [SEEDED]).unwrap();
            c.execute("DELETE FROM achievement_counters", []).unwrap();
            for (f, label) in [("1.png", None), ("2.png", None), ("3.png", Some(crate::WM_VERSION_LABEL)), ("4.png", Some("Phone")), ("5.png", Some("edited.png"))] {
                c.execute(
                    "INSERT INTO image_versions(orig_path, file_path, label) VALUES('C:/a.png', ?1, ?2)",
                    params![f, label],
                )
                .unwrap();
            }
        }
        for _ in 0..2 {
            let c = crate::db::open(&path).unwrap();
            assert_eq!(counter(&c, key::EDITS).unwrap(), 2);
            assert_eq!(counter(&c, key::WATERMARKS).unwrap(), 1);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn counting_reaches_the_tiers_and_tells_them_once() {
        let c = db();
        assert!(add(&c, key::EXPAND, 49).unwrap().is_empty());
        let got = add(&c, key::EXPAND, 1).unwrap();
        assert_eq!(got, vec![Earned { coin: "wallpaper".into(), tier: 1, name: "Stretch Goal".into() }]);
        // a jump over two tiers tells both
        let got = add(&c, key::EXPAND, 450).unwrap();
        assert_eq!(got.iter().map(|e| e.tier).collect::<Vec<_>>(), vec![2, 3]);
        assert_eq!(tier(&c, "wallpaper"), 3);
        assert!(add(&c, key::EXPAND, 1).unwrap().is_empty());
        assert!(add(&c, key::EXPAND, 0).unwrap().is_empty());
        assert!(add(&c, key::EXPAND, -5).unwrap().is_empty());
    }

    #[test]
    fn the_library_counts_without_archives_and_the_best_creator_wins() {
        let c = db();
        creator(&c, "Nora", 120, "png");
        creator(&c, "Bea", 30, "mp4");
        creator(&c, "Zip", 500, "zip");
        let got = check_all(&c).unwrap();
        assert!(got.contains(&Earned { coin: "devotion".into(), tier: 1, name: "Fan".into() }));
        let o = overview(&c).unwrap();
        let v = |id: &str| o.coins.iter().find(|x| x.id == id).unwrap().value;
        assert_eq!(v("devotion"), 120);
        assert_eq!(v("treasure"), 150);
        assert_eq!(v("talent"), 3);
        assert_eq!(o.best_creator.as_deref(), Some("Nora"));
        assert!(!o.best_creator_nsfw);
        // a wished reward that isn't there yet doesn't count
        c.execute("UPDATE rewards SET status = 'missing' WHERE title = 'r' AND folder_path LIKE '%Nora%'", []).unwrap();
        assert_eq!(Library::new(&c).value(Source::Media).unwrap(), 30);
    }

    #[test]
    fn a_coin_stays_when_what_it_counted_is_gone() {
        let c = db();
        creator(&c, "Nora", 100, "png");
        check_all(&c).unwrap();
        assert_eq!(tier(&c, "devotion"), 1);
        c.execute("DELETE FROM images", []).unwrap();
        assert!(check_all(&c).unwrap().is_empty());
        let o = overview(&c).unwrap();
        let d = o.coins.iter().find(|x| x.id == "devotion").unwrap();
        assert_eq!((d.tier, d.value, d.dates.len()), (1, 0, 1));
    }

    #[test]
    fn an_nsfw_best_creator_is_marked() {
        let c = db();
        creator(&c, "Nora", 3, "png");
        c.execute("UPDATE artists SET tags = '[\"cosplay\",\" NSFW \"]'", []).unwrap();
        assert!(overview(&c).unwrap().best_creator_nsfw);
    }

    #[test]
    fn hearts_notes_covers_and_templates_are_counted() {
        let c = db();
        creator(&c, "Nora", 0, "png");
        for i in 0..10 {
            c.execute("INSERT INTO favorites(file_path) VALUES(?1)", [format!("C:/{i}.png")]).unwrap();
        }
        c.execute("INSERT INTO wallpaper_favs(file_path) VALUES('C:/w.png')", []).unwrap();
        c.execute("INSERT INTO notes(locked, data) VALUES(0, x'00')", []).unwrap();
        c.execute("INSERT INTO notes(locked, data) VALUES(1, x'00')", []).unwrap();
        c.execute("INSERT INTO notes(locked, data, deleted_at) VALUES(0, x'00', 5)", []).unwrap();
        c.execute("UPDATE rewards SET cover_custom = 1", []).unwrap();
        // a note on a reward counts like an own one, an empty one doesn't
        c.execute("UPDATE rewards SET notes = 'got it in the sale'", []).unwrap();
        c.execute("UPDATE periods SET notes = 'bonus set comes later'", []).unwrap();
        c.execute("INSERT INTO applied_templates(artist_id, name, coverage) VALUES(1, 'mine', '[]')", []).unwrap();
        let o = overview(&c).unwrap();
        let v = |id: &str| o.coins.iter().find(|x| x.id == id).unwrap().value;
        assert_eq!((v("love"), v("quill"), v("cover"), v("templates")), (10, 4, 1, 1));
        let t = |id: &str| o.coins.iter().find(|x| x.id == id).unwrap().tier;
        assert_eq!((t("love"), t("quill"), t("cover"), t("templates")), (1, 1, 0, 1));
    }

    #[test]
    fn loyalty_counts_each_day_once() {
        let c = db();
        for day in ["2026-12-01", "2026-12-01", "2026-12-02", "2026-12-02", "2026-12-03"] {
            open_on(&c, day).unwrap();
        }
        assert_eq!(counter(&c, key::DAYS).unwrap(), 3);
    }

    #[test]
    fn a_start_counts_today_and_remembers_the_version() {
        let c = db();
        started(&c, "0.12.1").unwrap();
        started(&c, "0.12.1").unwrap();
        assert_eq!(counter(&c, key::DAYS).unwrap(), 1);
        assert_eq!(setting(&c, LAST_VERSION).unwrap().as_deref(), Some("0.12.1"));
        assert_eq!(started(&c, "0.13.0").unwrap()[0].coin, "up_to_date");
    }

    #[test]
    fn up_to_date_by_a_newer_start_or_five_checks() {
        let c = db();
        assert!(started_as(&c, "0.12.1").unwrap().is_empty()); // the first start isn't an update
        assert!(started_as(&c, "0.12.1").unwrap().is_empty());
        assert!(started_as(&c, "0.12.0").unwrap().is_empty());
        assert_eq!(started_as(&c, "0.13.0").unwrap().len(), 1);
        assert!(started_as(&c, "0.14.0").unwrap().is_empty()); // only once

        let c = db();
        for _ in 0..4 {
            assert!(add(&c, key::UPDATE_CHECKS, 1).unwrap().is_empty());
        }
        let got = add(&c, key::UPDATE_CHECKS, 1).unwrap();
        assert_eq!(got, vec![Earned { coin: "up_to_date".into(), tier: 1, name: "Up to Date".into() }]);
        assert!(add(&c, key::UPDATE_CHECKS, 1).unwrap().is_empty());
        assert!(newer("0.10.0", "0.9.9") && !newer("1.0", "x") && !newer("0.9.0", "0.9.0"));
    }

    #[test]
    fn once_counts_a_flag_one_time_and_panic_needs_three() {
        let c = db();
        assert_eq!(once(&c, key::NIGHT_OWL).unwrap().len(), 1);
        assert!(once(&c, key::NIGHT_OWL).unwrap().is_empty());
        assert_eq!(counter(&c, key::NIGHT_OWL).unwrap(), 1);
        assert!(add(&c, key::LOCKS, 2).unwrap().is_empty());
        assert_eq!(add(&c, key::LOCKS, 1).unwrap()[0].name, "Panic!");
    }

    #[test]
    fn misd_counts_bytes_in_gib() {
        let c = db();
        assert!(add(&c, key::MISD_BYTES, 10 * GIB - 1).unwrap().is_empty());
        assert_eq!(add(&c, key::MISD_BYTES, 1).unwrap()[0].name, "Packer");
    }

    #[test]
    fn all_main_rows_on_holo_make_the_micollector() {
        let c = db();
        let mains: Vec<&Coin> = COINS.iter().filter(|x| x.group == Group::Main).collect();
        for (i, m) in mains.iter().enumerate() {
            for t in 1..=4 {
                c.execute("INSERT INTO achievement_coins(coin, tier, at) VALUES(?1, ?2, 1)", params![m.id, t]).unwrap();
            }
            let got = check_all(&c).unwrap();
            let crowned = got.iter().any(|e| e.coin == "micollector");
            assert_eq!(crowned, i == mains.len() - 1, "after {}", m.id);
        }
        // bonus and secret coins aren't needed
        assert_eq!(tier(&c, "micollector"), 1);
        assert_eq!(tier(&c, "misd"), 0);
    }

    #[test]
    fn a_wish_counts_once_when_its_files_arrive() {
        let c = db();
        creator(&c, "Nora", 0, "png");
        c.execute("UPDATE rewards SET status = 'missing', wished = 1", []).unwrap();
        c.execute("INSERT INTO rewards(period_id, title, folder_path, status) VALUES(1, 'plain', 'C:/x', 'missing')", []).unwrap();
        c.execute("UPDATE rewards SET status = 'owned'", []).unwrap();
        // gone and back again is still one
        c.execute("UPDATE rewards SET status = 'missing' WHERE wished = 1", []).unwrap();
        c.execute("UPDATE rewards SET status = 'owned'", []).unwrap();
        assert_eq!(Library::new(&c).value(Source::Wishes).unwrap(), 1);
        assert_eq!(check_all(&c).unwrap().iter().find(|e| e.coin == "wish").unwrap().name, "Wish Granted");
    }

    /// A tier reached is NEW until the coin is looked at; the next tier is NEW again.
    #[test]
    fn a_new_tier_is_fresh_until_seen() {
        let c = db();
        assert!(fresh_coins(&c).unwrap().is_empty());
        // 25 upscaled: Sharp's bronze
        let got = add(&c, key::UPSCALED, 25).unwrap();
        let first = got.first().expect("something reached").coin.clone();
        assert_eq!(first, "sharp");
        assert!(fresh_coins(&c).unwrap().contains(&first));
        assert!(overview(&c).unwrap().coins.iter().find(|x| x.id == first).unwrap().fresh);
        assert!(coin_seen(&c, &first).unwrap());
        assert!(!coin_seen(&c, &first).unwrap());
        assert!(!fresh_coins(&c).unwrap().contains(&first));
        // the next tier: NEW again
        c.execute("INSERT INTO achievement_coins(coin, tier, at, seen) VALUES(?1, 9, 1, 0)", params![first]).unwrap();
        assert!(fresh_coins(&c).unwrap().contains(&first));
    }

    /// Tiers from before the NEW badge (rows without the column) count as seen.
    #[test]
    fn old_tiers_are_seen() {
        let c = db();
        c.execute("INSERT INTO achievement_coins(coin, tier, at) VALUES('sharp', 1, 1)", []).unwrap();
        assert!(fresh_coins(&c).unwrap().is_empty());
        // the column comes only once (a second start finds it)
        ensure_tables(&c).unwrap();
    }

    #[test]
    fn clean_desk_when_the_inbox_empties() {
        let c = db();
        inbox_now(&c, 0);
        assert_eq!(counter(&c, key::CLEAN_DESK).unwrap(), 0);
        inbox_now(&c, 3);
        inbox_now(&c, 1);
        assert_eq!(counter(&c, key::CLEAN_DESK).unwrap(), 0);
        inbox_now(&c, 0);
        assert_eq!(counter(&c, key::CLEAN_DESK).unwrap(), 1);
        inbox_now(&c, 2);
        inbox_now(&c, 0);
        assert_eq!(counter(&c, key::CLEAN_DESK).unwrap(), 1);
    }

    #[test]
    fn the_hour_is_read() {
        let c = db();
        assert!(local_hour(&c).is_some_and(|h| (0..24).contains(&h)));
    }

    #[test]
    fn the_first_visit_is_told_once() {
        let c = db();
        assert!(overview(&c).unwrap().first_visit);
        mark_seen(&c).unwrap();
        assert!(!overview(&c).unwrap().first_visit);
    }
}
