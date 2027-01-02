//! Holo cards: a picture shines as a holo once its card was pulled from a pack.
//!
//! - A pack has 5 cards. One comes per day (at most 5 wait), one per achievement tier
//!   reached, two at the start. Everything is drawn and stored here in one transaction,
//!   before the window shows anything: closing MiColl in the middle loses nothing and
//!   draws nothing again.
//! - The pool is every still picture of the library that's on show (no hidden creators,
//!   no graveyard, no nsfw ones in SFW mode) and can be read right now. Each picture has
//!   one card, copies of the same file share it. A pulled card can come again, but always
//!   in a foil it doesn't have yet (`holo_again`); with all of them it's out of the pool.
//!   A new card is likelier than one that comes again (`new_chance`).
//! - With "only portrait pictures" on, landscape ones without a card aren't in the game at
//!   all, and the pulled ones don't come again. What was pulled already stays.
//! - Wishes: with all 5 places taken every card can be one of them (`wish_chance`), and
//!   the 300th card since the last hit is one for sure. With fewer the count rests. A wish
//!   stays when it came true, until its card has every foil.
//! - The phone gets up to 3 packs along, drawn here and closed (`give_phone`). They come
//!   from the same packs, their cards can't be drawn again, and the phone says later which
//!   ones it opened. They can be taken back at any time (`take_back`), then they're opened
//!   here: what's in them never changes.
//! - A card belongs to its picture: the path goes along with every rename and move
//!   (db::PATH_COLUMNS), and by its fingerprint it's found again wherever the file
//!   comes back (`rejoin`). A deleted picture's card waits, unseen, until then.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path};

use rand::seq::SliceRandom;
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::fileprint::{of_file, Print};

pub const PACK_SIZE: usize = 5;
pub const WISHES: usize = 5;
/// So many packs can be opened together.
pub const AT_ONCE: usize = 2;
/// So many days of daily packs wait at most.
const DAILY_DAYS: i64 = 5;
/// one daily pack for every so many pictures, at least 1 and at most BONUS_MAX
const BONUS_EVERY: usize = 20_000;
const BONUS_MAX: i64 = 5;
const START_EXTRA: i64 = 2;
const START_POLISH: i64 = 1;
/// A gift with the first release that has holo cards, once for everyone who has it.
/// Later versions give nothing.
const GIFT: i64 = 50;
const GIFT_IN: &str = "0.16.0";
/// Every this many opened packs hold a polish.
const POLISH_EVERY: i64 = 50;
/// Every gold card, pulled or polished, brings so many packs.
const FOR_GOLD: i64 = 1;
/// ... and in any other one with this chance per card (of 1000)
const POLISH_CHANCE: u32 = 1;
/// The card since the last hit that is a wish for sure. Until WISH_RISES the chance stays
/// the same, then it goes up, from WISH_HOT on steeply (wish_chance).
const WISH_AT: i64 = 300;
const WISH_RISES: i64 = 200;
const WISH_HOT: i64 = 280;
/// A jump this far ahead is more likely a broken clock than a long break: it only counts
/// once a second day came after it (else one wrong start would stop the daily packs).
const LONG_JUMP: i64 = 366;

/// The foils; the names are the ones the window draws (holoPicture.ts).
pub const RAINBOW: &str = "prism";
pub const GOLD: &str = "gold";
const RARE: [&str; 4] = ["pearl", "neon", "blossoms", "embers"];
pub const FOILS: [&str; 6] = [RAINBOW, RARE[0], RARE[1], RARE[2], RARE[3], GOLD];
/// How often each theme foil comes when one does, and the one of the theme in use:
/// a third instead of a quarter (PackOpening.tsx says so).
const RARE_WEIGHT: u32 = 2;
const THEME_WEIGHT: u32 = 3;

/// The foil that belongs to a theme (the other themes have none).
pub fn theme_foil(theme: &str) -> Option<&'static str> {
    Some(match theme {
        "iridescent" => "pearl",
        "cyberpunk" => "neon",
        "sakura" => "blossoms",
        "corruptruby" => "embers",
        _ => return None,
    })
}

pub fn ensure_tables(conn: &Connection) -> rusqlite::Result<()> {
    create_tables(conn)?;
    // (tables from before these were noted)
    let _ = conn.execute("ALTER TABLE holo_again ADD COLUMN wish INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE holo_packs ADD COLUMN misses INTEGER", []);
    // the gift: 0 = not given, 1 = given, 2 = the window told about it
    let _ = conn.execute("ALTER TABLE holo_state ADD COLUMN gift INTEGER NOT NULL DEFAULT 0", []);
    // a pack the phone took along: which phone, the pack's name there, and if it was taken
    // back (the name isn't the id: after an old backup an id can be another pack)
    let _ = conn.execute("ALTER TABLE holo_packs ADD COLUMN phone TEXT", []);
    let _ = conn.execute("ALTER TABLE holo_packs ADD COLUMN code TEXT", []);
    let _ = conn.execute("ALTER TABLE holo_packs ADD COLUMN back INTEGER NOT NULL DEFAULT 0", []);
    // when its last card was turned over (unix seconds; before this was noted: NULL)
    let _ = conn.execute("ALTER TABLE holo_packs ADD COLUMN seen INTEGER", []);
    // the favourite cards, a higher number was added later (0 = it's none)
    let _ = conn.execute("ALTER TABLE holo_cards ADD COLUMN fav INTEGER NOT NULL DEFAULT 0", []);
    Ok(())
}

fn create_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS holo_state (
            id       INTEGER PRIMARY KEY CHECK (id = 1),
            -- the start packs were given
            started  INTEGER NOT NULL DEFAULT 0,
            -- the newest day a daily pack was given for (days since the epoch, local)
            last_day INTEGER NOT NULL DEFAULT 0,
            -- a day too far ahead to believe right away (LONG_JUMP), 0 = none
            far_day  INTEGER NOT NULL DEFAULT 0,
            daily    INTEGER NOT NULL DEFAULT 0,
            extra    INTEGER NOT NULL DEFAULT 0,
            polish   INTEGER NOT NULL DEFAULT 0,
            opened   INTEGER NOT NULL DEFAULT 0,
            -- cards since the last wish hit (only counted with all places taken)
            misses   INTEGER NOT NULL DEFAULT 0
        );
        INSERT OR IGNORE INTO holo_state(id) VALUES (1);
        CREATE TABLE IF NOT EXISTS holo_packs (
            id       INTEGER PRIMARY KEY,
            -- unix seconds
            at       INTEGER NOT NULL,
            -- polishes found in it
            polish   INTEGER NOT NULL DEFAULT 0,
            -- all its cards were turned over
            revealed INTEGER NOT NULL DEFAULT 0,
            -- the wish count before it, that's what shows until it's turned over
            misses   INTEGER
        );
        CREATE TABLE IF NOT EXISTS holo_cards (
            -- never changes, also the phone's name for it
            id        TEXT PRIMARY KEY,
            file_path TEXT NOT NULL,
            -- the picture's fingerprint (fileprint.rs)
            size      INTEGER NOT NULL,
            hash      TEXT NOT NULL,
            -- the foil it shows, and all it has (comma separated)
            foil      TEXT NOT NULL,
            foils     TEXT NOT NULL,
            pack      INTEGER NOT NULL,
            pos       INTEGER NOT NULL,
            wish      INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_holo_cards_path ON holo_cards(file_path);
        -- pulled cards that came again: the pack, and the new foil. The card gets it once
        -- the pack is turned over
        CREATE TABLE IF NOT EXISTS holo_again (
            pack INTEGER NOT NULL,
            pos  INTEGER NOT NULL,
            card TEXT NOT NULL,
            foil TEXT NOT NULL,
            PRIMARY KEY (pack, pos)
        );
        CREATE TABLE IF NOT EXISTS holo_wishes (
            slot      INTEGER PRIMARY KEY,
            file_path TEXT NOT NULL,
            size      INTEGER NOT NULL,
            hash      TEXT NOT NULL
        );
        -- fingerprints of the pictures that have the same size as another one: that's how
        -- copies of the same file are known. disk = the size in images it was noted for
        CREATE TABLE IF NOT EXISTS holo_twins (
            file_path TEXT PRIMARY KEY,
            disk      INTEGER NOT NULL,
            size      INTEGER NOT NULL,
            hash      TEXT NOT NULL
        );
        -- which pictures are landscape, noted while only portrait ones are drawn
        CREATE TABLE IF NOT EXISTS holo_shapes (
            file_path TEXT PRIMARY KEY,
            disk      INTEGER NOT NULL,
            wide      INTEGER NOT NULL
        );",
    )
}

/// Why a pack didn't open (the window has the words for it).
#[derive(Debug, PartialEq, Eq)]
pub enum No {
    Packs,
    Cards,
    Db(String),
}

impl From<rusqlite::Error> for No {
    fn from(e: rusqlite::Error) -> Self {
        No::Db(e.to_string())
    }
}

impl std::fmt::Display for No {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            No::Packs => f.write_str("no-packs"),
            No::Cards => f.write_str("no-cards"),
            No::Db(e) => f.write_str(e),
        }
    }
}

/* ---- packs that come --------------------------------------------------------- */

/// Today as a day number, local.
pub fn today(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("SELECT CAST(julianday(date('now', 'localtime')) - 2440587.5 AS INTEGER)", [], |r| r.get(0))
}

/// How many packs a day brings with so many pictures.
fn daily_bonus(pictures: usize) -> i64 {
    ((pictures / BONUS_EVERY) as i64).clamp(1, BONUS_MAX)
}

/// The number of pictures that brings one more a day, None = it's the most already.
fn next_bonus(pictures: usize) -> Option<usize> {
    let bonus = daily_bonus(pictures);
    (bonus < BONUS_MAX).then_some((bonus as usize + 1) * BONUS_EVERY)
}

/// Give the packs of the days since the last look, `bonus` for each (the first look: the
/// start packs). A clock put back gives nothing until the newest day seen is over.
fn give_daily(conn: &Connection, today: i64, bonus: i64) -> rusqlite::Result<()> {
    let (started, last, far): (bool, i64, i64) = conn
        .query_row("SELECT started, last_day, far_day FROM holo_state", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    if !started {
        conn.execute(
            "UPDATE holo_state SET started = 1, last_day = ?1, daily = ?4, extra = extra + ?2, polish = polish + ?3",
            params![today, START_EXTRA, START_POLISH, bonus],
        )?;
    } else if today - last > LONG_JUMP && !(far > 0 && today > far && today - far <= LONG_JUMP) {
        if far != today {
            conn.execute("UPDATE holo_state SET far_day = ?1", params![today])?;
        }
    } else if today > last {
        // (the ones that wait stay, also when the library got smaller)
        conn.execute(
            "UPDATE holo_state SET last_day = ?1, far_day = 0, daily = MAX(daily, MIN(?2, daily + ?3))",
            params![today, DAILY_DAYS * bonus, (today - last) * bonus],
        )?;
    }
    Ok(())
}

/// Packs for coins (achievements.rs says how many).
pub fn give_packs(conn: &Connection, n: i64) -> rusqlite::Result<()> {
    conn.execute("UPDATE holo_state SET extra = extra + ?1", params![n])?;
    Ok(())
}

/// The packs of the release, if this version gives them and they didn't come yet.
pub fn give_gift(conn: &Connection, version: &str) -> rusqlite::Result<()> {
    if version == GIFT_IN {
        conn.execute("UPDATE holo_state SET extra = extra + ?1, gift = 1 WHERE gift = 0", params![GIFT])?;
    }
    Ok(())
}

/// How many packs the window has to tell about, only the first time (else 0).
pub fn tell_gift(conn: &Connection) -> rusqlite::Result<i64> {
    Ok(conn.execute("UPDATE holo_state SET gift = 2 WHERE gift = 1", [])? as i64 * GIFT)
}

/* ---- the pool ---------------------------------------------------------------- */

/// Pictures that can be a card: still ones the window can show.
pub fn is_card_picture(path: &str) -> bool {
    const EXTS: [&str; 7] = ["jpg", "jpeg", "jfif", "png", "webp", "bmp", "avif"];
    Path::new(path).extension().and_then(|e| e.to_str()).is_some_and(|e| EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The setting "only portrait pictures".
const UPRIGHT: &str = "cards_upright";

pub fn upright(conn: &Connection) -> rusqlite::Result<bool> {
    Ok(crate::db::get_setting(conn, UPRIGHT)?.as_deref() == Some("true"))
}

pub fn set_upright(conn: &Connection, on: bool) -> rusqlite::Result<()> {
    crate::db::set_setting(conn, UPRIGHT, if on { "true" } else { "false" })
}

/// The creator types the packs draw from, comma separated. Empty = all.
const TYPES: &str = "cards_types";
/// Those there are (creatorTypes.tsx), and the creators without one.
const KINDS: [&str; 9] =
    ["Animator", "Artist", "Celeb", "Character", "Cosplayer", "Group", "Model", "Other", NO_KIND];
const NO_KIND: &str = "none";

/// The known types in a list like "Artist,Cosplayer".
fn kinds(list: &str) -> Vec<&'static str> {
    let all: Vec<&str> = list.split(',').map(|k| if k.trim() == "Artist-Animator" { "Artist" } else { k.trim() }).collect();
    KINDS.into_iter().filter(|k| all.contains(k)).collect()
}

/// Only these types are drawn, empty = all.
fn only_types(conn: &Connection) -> rusqlite::Result<Vec<&'static str>> {
    Ok(kinds(&crate::db::get_setting(conn, TYPES)?.unwrap_or_default()))
}

pub fn set_types(conn: &Connection, types: &[String]) -> rusqlite::Result<()> {
    crate::db::set_setting(conn, TYPES, &kinds(&types.join(",")).join(","))
}

/// The types of a creator, NO_KIND without one.
fn kinds_of(kind: Option<&str>) -> Vec<&'static str> {
    let of = kinds(kind.unwrap_or_default());
    if of.is_empty() { vec![NO_KIND] } else { of }
}

/// How many pictures on show each type has, copies once.
fn type_counts(conn: &Connection, library: &[Picture], sfw: bool) -> rusqlite::Result<Vec<TypeCount>> {
    let mut stmt = conn.prepare("SELECT id, kind FROM artists")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, kinds_of(r.get::<_, Option<String>>(1)?.as_deref()))))?;
    let of: HashMap<i64, Vec<&'static str>> = rows.collect::<rusqlite::Result<_>>()?;
    let twins = twins(conn)?;
    let mut prints = HashSet::new();
    let mut n: HashMap<&str, usize> = HashMap::new();
    for p in on_show_of(library, sfw) {
        for k in of.get(&p.creator).into_iter().flatten() {
            if twins.get(&p.path).is_none_or(|t| prints.insert((*k, t))) {
                *n.entry(*k).or_default() += 1;
            }
        }
    }
    Ok(KINDS.iter().filter_map(|k| n.get(k).map(|&pictures| TypeCount { kind: k.to_string(), pictures })).collect())
}

/// The landscape pictures that aren't drawn, none with the setting off. One whose shape
/// isn't known yet counts as portrait until it's drawn or `note_shapes` got to it.
fn wide(conn: &Connection) -> rusqlite::Result<HashSet<String>> {
    if !upright(conn)? {
        return Ok(HashSet::new());
    }
    let mut stmt = conn.prepare("SELECT file_path FROM holo_shapes WHERE wide = 1")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// Is this one left out for being landscape? Looks at the file if it isn't known.
fn is_wide(conn: &Connection, path: &str, key: Option<[u8; 32]>) -> rusqlite::Result<bool> {
    if !upright(conn)? {
        return Ok(false);
    }
    let known: Option<bool> =
        conn.query_row("SELECT wide FROM holo_shapes WHERE file_path = ?1", params![path], |r| r.get(0)).optional()?;
    if let Some(w) = known {
        return Ok(w);
    }
    let w = crate::shape::is_landscape(path, key).unwrap_or(false);
    conn.execute(
        "INSERT OR REPLACE INTO holo_shapes(file_path, disk, wide)
         VALUES(?1, IFNULL((SELECT MAX(size) FROM images WHERE file_path = ?1), 0), ?2)",
        params![path, w],
    )?;
    Ok(w)
}

/// The paths of all pictures on show, each once.
fn on_show(conn: &Connection, sfw: bool) -> rusqlite::Result<Vec<String>> {
    Ok(shown(conn, sfw)?.into_iter().map(|(p, _)| p).collect())
}

/// ... with the creator each belongs to.
fn shown(conn: &Connection, sfw: bool) -> rusqlite::Result<Vec<(String, i64)>> {
    Ok(on_show_of(&library(conn)?, sfw).map(|p| (p.path.clone(), p.creator)).collect())
}

/// Those of the library that are on show, each once.
fn on_show_of(library: &[Picture], sfw: bool) -> impl Iterator<Item = &Picture> {
    let mut seen = HashSet::new();
    library.iter().filter(move |p| !p.wide && !(sfw && p.nsfw) && seen.insert(p.path.as_str()))
}

/// A picture that can be a card, of a creator who isn't hidden.
struct Picture {
    path: String,
    creator: i64,
    /// not on show in SFW mode
    nsfw: bool,
    /// left out by the setting "only portrait pictures"
    wide: bool,
    /// on show, but of a creator type the packs don't draw from
    off: bool,
}

/// How many pictures count for the daily packs, copies once. The SFW mode and the setting
/// "only portrait pictures" don't change it.
fn counted(conn: &Connection, library: &[Picture]) -> rusqlite::Result<usize> {
    let twins = twins(conn)?;
    let (mut paths, mut prints) = (HashSet::new(), HashSet::new());
    Ok(library.iter().filter(|p| paths.insert(&p.path) && twins.get(&p.path).is_none_or(|t| prints.insert(t))).count())
}

fn library(conn: &Connection) -> rusqlite::Result<Vec<Picture>> {
    // (creator, tagged nsfw and left out for its type)
    let only = only_types(conn)?;
    let creators: HashMap<i64, (bool, bool)> = {
        let mut stmt = conn.prepare("SELECT id, tags, kind FROM artists WHERE hidden = 0 AND graveyard = 0")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?, kinds_of(r.get::<_, Option<String>>(2)?.as_deref())))
        })?;
        let mut ok = HashMap::new();
        for row in rows {
            let (id, tags, kinds) = row?;
            let nsfw = serde_json::from_str::<Vec<String>>(tags.as_deref().unwrap_or("[]"))
                .is_ok_and(|t| t.iter().any(|t| t.trim().eq_ignore_ascii_case("nsfw")));
            ok.insert(id, (nsfw, !only.is_empty() && !kinds.iter().any(|k| only.contains(k))));
        }
        ok
    };
    let mut stmt = conn.prepare(
        "SELECT i.file_path, p.artist_id FROM images i
           JOIN rewards r ON r.id = i.reward_id
           JOIN periods p ON p.id = r.period_id
          WHERE r.status = 'owned' ORDER BY i.id",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    // (a card that's there already stays, and so does the picture it's for)
    let mut out_of_it = wide(conn)?;
    if !out_of_it.is_empty() {
        let mut stmt = conn.prepare(
            "SELECT file_path FROM holo_cards
             UNION SELECT t.file_path FROM holo_twins t JOIN holo_cards c ON c.size = t.size AND c.hash = t.hash",
        )?;
        for path in stmt.query_map([], |r| r.get::<_, String>(0))? {
            out_of_it.remove(&path?);
        }
    }
    let mut out = Vec::new();
    for row in rows {
        let (path, creator) = row?;
        if let (Some(&(nsfw, off)), true) = (creators.get(&creator), is_card_picture(&path)) {
            out.push(Picture { nsfw, wide: out_of_it.contains(&path), off, path, creator });
        }
    }
    // (a picture two creators share is drawn for either of them)
    if out.iter().any(|p| p.off) {
        let on: HashSet<String> = out.iter().filter(|p| !p.off).map(|p| p.path.clone()).collect();
        out.iter_mut().for_each(|p| p.off &= !on.contains(&p.path));
    }
    Ok(out)
}

/// The picture of the library a file stands for: itself, or the one it was edited or
/// cropped from.
fn original(conn: &Connection, path: &str) -> rusqlite::Result<String> {
    if conn.prepare_cached("SELECT 1 FROM images WHERE file_path = ?1")?.exists(params![path])? {
        return Ok(path.into());
    }
    let name = Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let orig: Option<String> = conn
        .prepare_cached(
            "SELECT orig_path FROM image_versions WHERE file_path = ?1
             UNION ALL SELECT orig_path FROM cover_crops WHERE name = ?2 AND orig_path IS NOT NULL LIMIT 1",
        )?
        .query_row(params![path, name], |r| r.get(0))
        .optional()?;
    Ok(orig.unwrap_or_else(|| path.into()))
}

fn twins(conn: &Connection) -> rusqlite::Result<HashMap<String, Print>> {
    let mut stmt = conn.prepare("SELECT file_path, size, hash FROM holo_twins")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?;
    rows.collect()
}

/// The pool as it is now: what can still be pulled, and how many pictures there are.
struct Pool {
    /// one path per picture without a card (the wished one of several copies)
    left: Vec<String>,
    /// the pictures whose card can come again in another foil (the wished copy here too)
    again: Vec<String>,
    /// ... the ones that can once the pack they're in is turned over
    waiting: Vec<String>,
    /// all pictures on show, copies counted once
    total: usize,
    /// of those, the pulled ones (not the ones lying face down in an opened pack)
    pulled: usize,
}

/// The wishes by slot: (slot, path, fingerprint).
fn wishes(conn: &Connection) -> rusqlite::Result<Vec<(i64, String, Print)>> {
    let mut stmt = conn.prepare("SELECT slot, file_path, size, hash FROM holo_wishes ORDER BY slot")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, (r.get(2)?, r.get(3)?))))?;
    rows.collect()
}

fn pool(conn: &Connection, library: &[Picture], sfw: bool) -> rusqlite::Result<Pool> {
    let twins = twins(conn)?;
    // the pulled ones: if they were turned over, and if they can come again
    #[derive(Clone, Copy, PartialEq)]
    enum More {
        Now,
        Later,
        Never,
    }
    let mut paths: HashMap<String, (bool, More)> = HashMap::new();
    let mut prints: HashMap<Print, (bool, More)> = HashMap::new();
    {
        let mut stmt = conn.prepare(&format!(
            "SELECT file_path, size, hash, pack IN (SELECT id FROM holo_packs WHERE revealed = 1), foils, id IN ({FACE_DOWN}) FROM holo_cards"
        ))?;
        let rows = stmt.query_map([], |r| {
            let open = r.get::<_, bool>(3)?;
            let down = r.get::<_, bool>(5)?;
            // (the foil that's face down counts already)
            let foils = r.get::<_, String>(4)? + if down { ",new" } else { "" };
            let more = match () {
                _ if has_all(&foils) => More::Never,
                _ if open && !down => More::Now,
                _ => More::Later,
            };
            Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?), (open, more)))
        })?;
        for row in rows {
            let (p, print, card) = row?;
            paths.insert(p, card);
            prints.insert(print, card);
        }
    }
    let wished: HashSet<String> = wishes(conn)?.into_iter().map(|w| w.1).collect();
    let wide = wide(conn)?;
    let mut out = Pool { left: Vec::new(), again: Vec::new(), waiting: Vec::new(), total: 0, pulled: 0 };
    // copies of one file: where the first of them stands (None = nowhere)
    let mut copies: HashMap<&Print, Option<(Option<More>, usize)>> = HashMap::new();
    // (the ones that aren't drawn last, so of copies one that is stands for them)
    let mut shown: Vec<&Picture> = on_show_of(library, sfw).collect();
    shown.sort_by_key(|p| p.off);
    for (path, off) in shown.into_iter().map(|p| (p.path.clone(), p.off)) {
        let print = twins.get(&path);
        let card = paths.get(&path).or_else(|| print.and_then(|p| prints.get(p))).copied();
        let more = card.map(|c| if wide.contains(&path) { More::Never } else { c.1 });
        if let Some(first) = print.and_then(|p| copies.get(p)) {
            if let (Some((list, i)), true) = (*first, wished.contains(&path)) {
                match list {
                    None => out.left[i] = path,
                    Some(More::Now) => out.again[i] = path,
                    Some(_) => out.waiting[i] = path,
                }
            }
            continue;
        }
        out.total += 1;
        out.pulled += card.is_some_and(|c| c.0) as usize;
        let list = match more {
            _ if off => None,
            None => Some(&mut out.left),
            Some(More::Now) => Some(&mut out.again),
            Some(More::Later) => Some(&mut out.waiting),
            Some(More::Never) => None,
        };
        let at = list.map(|l| {
            l.push(path.clone());
            (more, l.len() - 1)
        });
        if let Some(p) = print {
            copies.insert(p, at);
        }
    }
    Ok(out)
}

/// Is the drive (or network share) of a path there? Asked once per drive.
#[derive(Default)]
pub(crate) struct Drives(HashMap<String, bool>);

impl Drives {
    pub(crate) fn there(&mut self, path: &str) -> bool {
        let mut parts = Path::new(path).components();
        let Some(Component::Prefix(p)) = parts.next() else { return true };
        let root = format!("{}\\", p.as_os_str().to_string_lossy());
        *self.0.entry(root).or_insert_with_key(|r| Path::new(r).exists())
    }
}

/* ---- opening a pack ---------------------------------------------------------- */

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub id: String,
    pub path: String,
    pub foil: String,
    pub foils: Vec<String>,
    /// it was a wish
    pub wish: bool,
    /// in a pack: it was there already, now it came with another foil
    pub again: bool,
    /// whose picture it is and the reward it's in (None = the picture is gone)
    pub creator: Option<String>,
    pub title: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Pack {
    pub id: i64,
    pub cards: Vec<Card>,
    /// polishes found in it
    pub polish: i64,
}

/// The cards that lie face down in an opened pack again.
const FACE_DOWN: &str = "SELECT g.card FROM holo_again g JOIN holo_packs k ON k.id = g.pack WHERE k.revealed = 0";

fn has_all(foils: &str) -> bool {
    foils.split(',').count() >= FOILS.len()
}

/// 85 % rainbow, 14 % one of the theme foils, 1 % gold. `theme` = the foil of the theme in
/// use, it comes a bit more often than the other three. A foil the card `has` never comes:
/// instead of a second rainbow there's a theme foil, gold stays at 1 % until only it is left.
fn draw_foil(has: &[String], theme: Option<&str>, rng: &mut impl Rng) -> &'static str {
    let new = |f: &&str| !has.iter().any(|h| h == f);
    let roll = rng.gen_range(0..100);
    if roll == 99 && new(&GOLD) {
        return GOLD;
    }
    if roll < 85 && new(&RAINBOW) {
        return RAINBOW;
    }
    let rare: Vec<&'static str> = RARE.into_iter().filter(new).collect();
    match rare.choose_weighted(rng, |f| if theme == Some(*f) { THEME_WEIGHT } else { RARE_WEIGHT }) {
        Ok(f) => f,
        Err(_) if new(&RAINBOW) => RAINBOW,
        Err(_) => GOLD,
    }
}

/// How likely (0-1) the next card is a new one, with so many new ones left and so many that
/// can come again: a new one counts one and a half times, and it's never below 60 %.
fn new_chance(new: usize, again: usize) -> f64 {
    match (new, again) {
        (0, _) => 0.0,
        (_, 0) => 1.0,
        _ => (new as f64 * 1.5 / (new as f64 * 1.5 + again as f64)).max(0.6),
    }
}

/// Take a random one out of `from`.
fn take(from: &mut Vec<String>, rng: &mut impl Rng) -> Option<String> {
    (!from.is_empty()).then(|| {
        let i = rng.gen_range(0..from.len());
        from.swap_remove(i)
    })
}

/// The chance (in %) that the `n`th card since the last wish is one.
fn wish_chance(n: i64) -> f64 {
    let way = |from: i64, to: i64| (n - from) as f64 / (to - from) as f64;
    match n {
        ..=WISH_RISES => 0.3,
        ..=250 => 0.3 + 0.7 * way(WISH_RISES, 250),
        ..=WISH_HOT => 1.0 + way(250, WISH_HOT),
        ..WISH_AT => 2.0 + 98.0 * way(WISH_HOT, WISH_AT).powi(3),
        _ => 100.0,
    }
}

/// Is the next card a wish, after so many that weren't?
fn wish_due(misses: i64, rng: &mut impl Rng) -> bool {
    rng.gen::<f64>() * 100.0 < wish_chance(misses + 1)
}

/// Open a pack: draw its cards and store them. `theme` = the foil of the theme in use.
pub fn open_pack(
    conn: &Connection,
    key: Option<[u8; 32]>,
    today: i64,
    at: i64,
    sfw: bool,
    theme: Option<&str>,
    rng: &mut impl Rng,
) -> Result<Pack, No> {
    // (on its own: the day counts also when there's no pack to open)
    let library = library(conn)?;
    give_daily(conn, today, daily_bonus(counted(conn, &library)?))?;
    let tx = conn.unchecked_transaction()?;
    let pack = draw_pack(&tx, key, &library, at, sfw, theme, rng)?;
    tx.commit()?;
    Ok(pack)
}

/// ... inside the transaction `tx`.
fn draw_pack(
    tx: &Connection,
    key: Option<[u8; 32]>,
    library: &[Picture],
    at: i64,
    sfw: bool,
    theme: Option<&str>,
    rng: &mut impl Rng,
) -> Result<Pack, No> {
    // the daily ones first, only they stop coming at a limit
    let took = tx.execute(
        "UPDATE holo_state SET extra = extra - (daily = 0), daily = daily - (daily > 0), opened = opened + 1
          WHERE daily + extra > 0",
        [],
    )?;
    if took == 0 {
        return Err(No::Packs);
    }
    let (opened, mut misses): (i64, i64) =
        tx.query_row("SELECT opened, misses FROM holo_state", [], |r| Ok((r.get(0)?, r.get(1)?)))?;

    let mut drives = Drives::default();
    let Pool { mut left, mut again, .. } = pool(tx, library, sfw)?;
    left.retain(|p| drives.there(p));
    again.retain(|p| drives.there(p));
    let all_wishes = wishes(tx)?;
    let mut wished: Vec<String> =
        all_wishes.iter().map(|w| w.1.clone())            .filter(|p| (left.contains(p) || again.contains(p)) && Path::new(p).exists()).collect();
    // all places taken (or as many as there are cards left)
    let wishing = !wished.is_empty() && wished.len() >= WISHES.min(left.len() + again.len());
    // (by the fingerprint too: a copy of the wished file is the same card)
    let is_wish = |path: &str, print: &Print| all_wishes.iter().any(|w| w.1 == path || w.2 == *print);

    tx.execute("INSERT INTO holo_packs(at, misses) VALUES(?1, ?2)", params![at, misses])?;
    let pack = tx.last_insert_rowid();
    let mut drawn_cards = 0;
    let mut polish = (opened % POLISH_EVERY == 0) as i64;
    while drawn_cards < PACK_SIZE {
        let by_wish = wishing && wish_due(misses, rng);
        // the first one that can be read and has a foil to give
        let drawn = loop {
            let from_wishes = by_wish && !wished.is_empty();
            let path = if from_wishes {
                take(&mut wished, rng)
            } else if rng.gen::<f64>() < new_chance(left.len(), again.len()) {
                take(&mut left, rng)
            } else {
                take(&mut again, rng)
            };
            let Some(path) = path else { break None };
            if from_wishes {
                left.retain(|p| p != &path);
                again.retain(|p| p != &path);
            } else {
                wished.retain(|p| p != &path);
            }
            let Some(print) = of_file(Path::new(&path), key) else { continue };
            if is_wide(tx, &path, key)? {
                continue;
            }
            let card = card_at(tx, &path, &print)?;
            match card {
                Some((_, _, false)) => continue,
                Some((id, foils, _)) => break Some((path, print, Some((id, foils)))),
                None => break Some((path, print, None)),
            }
        };
        let Some((path, print, card)) = drawn else { break };
        polish += (rng.gen_range(0..1000) < POLISH_CHANCE) as i64;
        let hit = is_wish(&path, &print);
        misses = if hit { 0 } else { misses + wishing as i64 };
        if let Some((id, foils)) = card {
            tx.execute(
                "INSERT INTO holo_again(pack, pos, card, foil, wish) VALUES(?1, ?2, ?3, ?4, ?5)",
                params![pack, drawn_cards as i64, id, draw_foil(&split(&foils), theme, rng), hit],
            )?;
            drawn_cards += 1;
            continue;
        }
        let foil = draw_foil(&[], theme, rng);
        let id = format!("{:016x}", rng.gen::<u64>());
        tx.execute(
            "INSERT INTO holo_cards(id, file_path, size, hash, foil, foils, pack, pos, wish)
             VALUES(?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, ?8)",
            params![id, path, print.0, print.1, foil, pack, drawn_cards as i64, hit],
        )?;
        drawn_cards += 1;
    }
    if drawn_cards == 0 {
        return Err(No::Cards);
    }
    tx.execute("UPDATE holo_packs SET polish = ?2 WHERE id = ?1", params![pack, polish])?;
    tx.execute("UPDATE holo_state SET misses = ?1, polish = polish + ?2", params![misses, polish])?;
    let cards = cards_of(tx, pack)?;
    Ok(Pack { id: pack, cards, polish })
}

/// The card of a picture: its id, its foils, and if it can come again (not when it has
/// them all, or still lies face down).
fn card_at(conn: &Connection, path: &str, print: &Print) -> rusqlite::Result<Option<(String, String, bool)>> {
    conn.prepare_cached(&format!(
        "SELECT id, foils, pack IN (SELECT id FROM holo_packs WHERE revealed = 1) AND id NOT IN ({FACE_DOWN})
           FROM holo_cards WHERE file_path = ?1 OR (size = ?2 AND hash = ?3) ORDER BY file_path = ?1 DESC LIMIT 1"
    ))?
    .query_row(params![path, print.0, print.1], |r| {
        let foils: String = r.get(1)?;
        let more = r.get::<_, bool>(2)? && !has_all(&foils);
        Ok((r.get(0)?, foils, more))
    })
    .optional()
}

fn split(foils: &str) -> Vec<String> {
    foils.split(',').map(str::to_string).collect()
}

const CARDS: &str = "SELECT c.id, c.file_path, c.foil, c.foils, c.wish, a.name, r.title FROM holo_cards c
           LEFT JOIN images i ON i.id = (SELECT MIN(id) FROM images WHERE file_path = c.file_path)
           LEFT JOIN rewards r ON r.id = i.reward_id
           LEFT JOIN periods p ON p.id = r.period_id
           LEFT JOIN artists a ON a.id = p.artist_id";

fn card_of(r: &rusqlite::Row) -> rusqlite::Result<Card> {
    Ok(Card {
        id: r.get(0)?,
        path: r.get(1)?,
        foil: r.get(2)?,
        foils: split(&r.get::<_, String>(3)?),
        wish: r.get(4)?,
        again: false,
        creator: r.get(5)?,
        title: r.get(6)?,
    })
}

/// The cards of a pack as they lie in it.
fn cards_of(conn: &Connection, pack: i64) -> rusqlite::Result<Vec<Card>> {
    let mut stmt = conn.prepare(&format!("{CARDS} WHERE c.pack = ?1 ORDER BY c.pos"))?;
    let mut cards = stmt.query_map(params![pack], card_of)?.collect::<rusqlite::Result<Vec<Card>>>()?;
    let mut one = conn.prepare(&format!("{CARDS} WHERE c.id = ?1"))?;
    for (pos, id, foil, wish) in came_again(conn, pack)? {
        let Some(mut card) = one.query_row(params![id], card_of).optional()? else { continue };
        if !card.foils.contains(&foil) {
            card.foils.push(foil.clone());
        }
        card = Card { foil, wish, again: true, ..card };
        cards.insert(pos.min(cards.len()), card);
    }
    Ok(cards)
}

/// The cards of a pack that were there already: (place, card, new foil, it was a wish).
fn came_again(conn: &Connection, pack: i64) -> rusqlite::Result<Vec<(usize, String, String, bool)>> {
    let mut stmt = conn.prepare("SELECT pos, card, foil, wish FROM holo_again WHERE pack = ?1 ORDER BY pos")?;
    let rows = stmt.query_map(params![pack], |r| Ok((r.get::<_, i64>(0)? as usize, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    rows.collect()
}

/// Take the wishes off whose card has every foil now.
fn drop_full_wishes(conn: &Connection) -> rusqlite::Result<()> {
    for (slot, path, print) in wishes(conn)? {
        if card_at(conn, &path, &print)?.is_some_and(|(_, foils, _)| has_all(&foils)) {
            unwish(conn, slot)?;
        }
    }
    Ok(())
}

/// All cards that were turned over and whose picture is on show, the newest first.
pub fn mine(conn: &Connection, sfw: bool) -> rusqlite::Result<Vec<Card>> {
    let shown: HashSet<String> = slots(conn, sfw)?.into_iter().filter_map(|s| s.card).map(|c| c.0).collect();
    let mut stmt = conn.prepare(&format!("{CARDS} ORDER BY c.pack DESC, c.pos"))?;
    let rows = stmt.query_map([], card_of)?;
    rows.filter(|c| c.as_ref().map_or(true, |c| shown.contains(&c.id))).collect()
}

/// A card as it came out of a pack.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pull {
    /// The pull's own name: a card can come several times.
    pub pull: String,
    /// unix seconds
    pub at: i64,
    /// (with the foil it came in)
    #[serde(flatten)]
    pub card: Card,
}

/// The last `most` cards that were pulled, the newest first, also the ones that came again.
/// Only those whose picture is on show.
pub fn recent(conn: &Connection, sfw: bool, most: usize) -> rusqlite::Result<Vec<Pull>> {
    let shown: HashSet<String> = slots(conn, sfw)?.into_iter().filter_map(|s| s.card).map(|c| c.0).collect();
    // (the first foil of a card is the one it was drawn with)
    let mut pulls = conn.prepare(
        "SELECT x.pack, x.pos, x.card, x.foil, x.wish, x.again, IFNULL(p.seen, p.at) AS t
           FROM (SELECT pack, pos, id AS card, foils AS foil, wish, 0 AS again FROM holo_cards
                 UNION ALL SELECT pack, pos, card, foil, wish, 1 FROM holo_again) x
           JOIN holo_packs p ON p.id = x.pack
          WHERE p.revealed = 1 ORDER BY t DESC, x.pack DESC, x.pos",
    )?;
    let mut one = conn.prepare(&format!("{CARDS} WHERE c.id = ?1"))?;
    let mut rows = pulls.query([])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        if out.len() == most {
            break;
        }
        let id: String = r.get(2)?;
        if !shown.contains(&id) {
            continue;
        }
        let Some(card) = one.query_row(params![id], card_of).optional()? else { continue };
        let foil = split(&r.get::<_, String>(3)?).into_iter().next().unwrap_or(card.foil);
        out.push(Pull {
            pull: format!("{}-{}", r.get::<_, i64>(0)?, r.get::<_, i64>(1)?),
            at: r.get(6)?,
            card: Card { foil, wish: r.get(4)?, again: r.get(5)?, ..card },
        });
    }
    Ok(out)
}

/// The oldest opened packs whose cards weren't all turned over (MiColl was closed), as many
/// as can be opened at once. One with a picture that's hidden now waits until it's on show again.
fn unrevealed(conn: &Connection, sfw: bool) -> rusqlite::Result<Vec<Pack>> {
    closed(conn, sfw, None, AT_ONCE)
}

/// The closed packs of a phone, or (None) the ones that are opened here.
fn closed(conn: &Connection, sfw: bool, phone: Option<&str>, most: usize) -> rusqlite::Result<Vec<Pack>> {
    let packs: Vec<(i64, i64)> = {
        let mut stmt = conn.prepare(
            "SELECT id, polish FROM holo_packs
              WHERE revealed = 0 AND CASE WHEN back = 1 THEN NULL ELSE phone END IS ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![phone], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut out = Vec::new();
    if packs.is_empty() {
        return Ok(out);
    }
    let shown: HashSet<String> = on_show(conn, sfw)?.into_iter().collect();
    for (id, polish) in packs {
        let cards = cards_of(conn, id)?;
        // (a deleted picture hides nothing)
        if cards.iter().all(|c| c.creator.is_none() || shown.contains(&c.path)) {
            out.push(Pack { id, cards, polish });
            if out.len() == most {
                break;
            }
        }
    }
    Ok(out)
}

/// All cards of a pack were turned over. The ones that came again get their new foil, and
/// show it if it's a rarer one than what they show now.
pub fn revealed(conn: &Connection, pack: i64) -> rusqlite::Result<()> {
    let rank = |f: &str| if f == GOLD { 2 } else { (f != RAINBOW) as i32 };
    let tx = conn.unchecked_transaction()?;
    let first = tx.execute(
        "UPDATE holo_packs SET revealed = 1, seen = CAST(strftime('%s', 'now') AS INTEGER) WHERE id = ?1 AND revealed = 0",
        params![pack],
    )?;
    if first > 0 {
        // (now, not when it was drawn: the number of packs would tell what's inside)
        let gold: i64 = tx.query_row(
            "SELECT (SELECT COUNT(*) FROM holo_cards WHERE pack = ?1 AND foils = ?2)
                  + (SELECT COUNT(*) FROM holo_again WHERE pack = ?1 AND foil = ?2)",
            params![pack, GOLD],
            |r| r.get(0),
        )?;
        give_packs(&tx, gold * FOR_GOLD)?;
        for (_, id, new, _) in came_again(&tx, pack)? {
            let now = tx.query_row("SELECT foil, foils FROM holo_cards WHERE id = ?1", params![id], |r| {
                Ok((r.get::<_, String>(0)?, split(&r.get::<_, String>(1)?)))
            });
            let Some((foil, mut foils)) = now.optional()? else { continue };
            if !foils.contains(&new) {
                foils.push(new.clone());
            }
            let show = if rank(&new) > rank(&foil) { new } else { foil };
            tx.execute("UPDATE holo_cards SET foil = ?2, foils = ?3 WHERE id = ?1", params![id, show, foils.join(",")])?;
        }
        drop_full_wishes(&tx)?;
    }
    tx.commit()
}

/// The rewards on the MiSD disk that new cards of a pack are from.
pub fn away_rewards(conn: &Connection, pack: i64) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT r.id FROM holo_cards c JOIN images i ON i.file_path = c.file_path
           JOIN rewards r ON r.id = i.reward_id WHERE c.pack = ?1 AND r.sd_volume IS NOT NULL",
    )?;
    let rows = stmt.query_map(params![pack], |r| r.get(0))?;
    rows.collect()
}

/* ---- packs for the phone ----------------------------------------------------- */

/// So many closed packs a phone has along at most.
pub const FOR_PHONE: usize = 3;

/// The closed packs that are on a phone right now.
const AWAY: &str = "revealed = 0 AND back = 0 AND phone IS NOT NULL";

/// Give the phone packs until it has `want` closed ones (also the ones it can't show right
/// now count). Every new one is drawn like any other. Fine when there are fewer.
#[allow(clippy::too_many_arguments)]
pub fn give_phone(
    conn: &Connection,
    key: Option<[u8; 32]>,
    today: i64,
    at: i64,
    sfw: bool,
    theme: Option<&str>,
    phone: &str,
    want: usize,
    rng: &mut impl Rng,
) -> rusqlite::Result<()> {
    let has: i64 =
        conn.query_row(&format!("SELECT COUNT(*) FROM holo_packs WHERE {AWAY} AND phone = ?1"), params![phone], |r| r.get(0))?;
    let library = library(conn)?;
    give_daily(conn, today, daily_bonus(counted(conn, &library)?))?;
    for _ in has as usize..want.min(FOR_PHONE) {
        // (drawn and given together, else a closed pack would wait here)
        let tx = conn.unchecked_transaction()?;
        match draw_pack(&tx, key, &library, at, sfw, theme, rng) {
            Ok(pack) => {
                let code = format!("{:016x}", rng.gen::<u64>());
                tx.execute("UPDATE holo_packs SET phone = ?2, code = ?3 WHERE id = ?1", params![pack.id, phone, code])?;
                tx.commit()?;
            }
            Err(No::Packs | No::Cards) => break,
            Err(No::Db(e)) => return Err(rusqlite::Error::InvalidParameterName(e)),
        }
    }
    Ok(())
}

/// The phone's closed packs with their names there. One with a picture that's hidden now
/// waits here until it's on show again.
pub fn on_phone(conn: &Connection, sfw: bool, phone: &str) -> rusqlite::Result<Vec<(String, Pack)>> {
    let mut out = Vec::new();
    for pack in closed(conn, sfw, Some(phone), usize::MAX)? {
        out.push((conn.query_row("SELECT code FROM holo_packs WHERE id = ?1", params![pack.id], |r| r.get(0))?, pack));
    }
    Ok(out)
}

/// The phone opened this pack (it may have been taken back since). False = it isn't one
/// that phone has closed.
pub fn opened_on_phone(conn: &Connection, phone: &str, code: &str) -> rusqlite::Result<bool> {
    let pack: Option<i64> = conn
        .query_row("SELECT id FROM holo_packs WHERE phone = ?1 AND code = ?2 AND revealed = 0", params![phone, code], |r| r.get(0))
        .optional()?;
    let Some(pack) = pack else { return Ok(false) };
    revealed(conn, pack)?;
    Ok(true)
}

/// Take all packs back from the phones, they're opened here now. Returns how many.
pub fn take_back(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(&format!("UPDATE holo_packs SET back = 1 WHERE {AWAY}"), [])
}

/// The picture of a card that was turned over or is on a phone.
pub fn picture_of(conn: &Connection, card: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT file_path FROM holo_cards WHERE id = ?1", params![card], |r| r.get(0)).optional()
}

/// How many are on phones, and the polishes in them (nobody has seen those yet).
fn away(conn: &Connection) -> rusqlite::Result<(i64, i64)> {
    conn.query_row(&format!("SELECT COUNT(*), IFNULL(SUM(polish), 0) FROM holo_packs WHERE {AWAY}"), [], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })
}

/// The cards since the last wish, as far as the packs that were turned over tell: what a
/// closed one brought isn't in it, so the count never gives away what's inside.
fn misses_shown(conn: &Connection) -> rusqlite::Result<i64> {
    let now: i64 = conn.query_row("SELECT misses FROM holo_state", [], |r| r.get(0))?;
    // from the oldest closed pack on: (the count before it, turned over, a wish in it)
    let packs: Vec<(i64, bool, bool)> = conn
        .prepare(
            "SELECT IFNULL(misses, ?1), revealed,
                    EXISTS(SELECT 1 FROM holo_cards c WHERE c.pack = p.id AND c.wish = 1)
                    OR EXISTS(SELECT 1 FROM holo_again g WHERE g.pack = p.id AND g.wish = 1)
               FROM holo_packs p WHERE id >= (SELECT MIN(id) FROM holo_packs WHERE revealed = 0) ORDER BY id",
        )?
        .query_map(params![now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let Some(first) = packs.first() else { return Ok(now) };
    let mut shown = first.0;
    for (i, (before, open, hit)) in packs.iter().enumerate() {
        let after = packs.get(i + 1).map_or(now, |p| p.0);
        match (open, hit) {
            (true, true) => shown = after,
            (true, false) => shown += (after - before).max(0),
            _ => {}
        }
    }
    // (a wish still lies in a closed one, so it can go on past the sure one)
    Ok(shown.min(WISH_AT - 1))
}

/* ---- foils ------------------------------------------------------------------- */

fn foils_of(conn: &Connection, card: &str) -> Result<Vec<String>, String> {
    conn.query_row("SELECT foils FROM holo_cards WHERE id = ?1", params![card], |r| r.get::<_, String>(0))
        .optional()
        .map_err(|e| e.to_string())?
        .map(|f| f.split(',').map(str::to_string).collect())
        .ok_or_else(|| "This card isn't there anymore.".into())
}

/// Polish a card: a random foil it doesn't have yet (1 % gold, or gold for sure when only
/// that is missing). The card shows it, the old ones stay. Returns the new foil.
pub fn polish(conn: &Connection, card: &str, rng: &mut impl Rng) -> Result<String, String> {
    let e = |e: rusqlite::Error| e.to_string();
    let tx = conn.unchecked_transaction().map_err(e)?;
    let mut has = foils_of(&tx, card)?;
    // (also not the one it has face down in an opened pack)
    let coming: Option<String> = tx
        .query_row(
            "SELECT foil FROM holo_again WHERE card = ?1 AND pack IN (SELECT id FROM holo_packs WHERE revealed = 0)",
            params![card],
            |r| r.get(0),
        )
        .optional()
        .map_err(e)?;
    let new = |f: &str| !has.iter().chain(&coming).any(|h| h == f);
    let missing: Vec<&str> = FOILS.into_iter().filter(|f| f != &GOLD && new(f)).collect();
    let gold = new(GOLD);
    let new = match missing.choose(rng) {
        Some(f) => {
            if gold && rng.gen_range(0..100) == 0 {
                GOLD
            } else {
                f
            }
        }
        None if gold => GOLD,
        None => return Err("This card has every foil.".into()),
    };
    let unseen = away(&tx).map_err(e)?.1;
    if tx.execute("UPDATE holo_state SET polish = polish - 1 WHERE polish > ?1", params![unseen]).map_err(e)? == 0 {
        return Err("There's no polish left.".into());
    }
    has.push(new.into());
    tx.execute("UPDATE holo_cards SET foil = ?2, foils = ?3 WHERE id = ?1", params![card, new, has.join(",")]).map_err(e)?;
    if new == GOLD {
        give_packs(&tx, FOR_GOLD).map_err(e)?;
    }
    drop_full_wishes(&tx).map_err(e)?;
    tx.commit().map_err(e)?;
    Ok(new.into())
}

/// Show another of the card's own foils.
pub fn show_foil(conn: &Connection, card: &str, foil: &str) -> Result<(), String> {
    if !foils_of(conn, card)?.iter().any(|f| f == foil) {
        return Err("This card doesn't have that foil.".into());
    }
    conn.execute("UPDATE holo_cards SET foil = ?2 WHERE id = ?1", params![card, foil]).map_err(|e| e.to_string())?;
    Ok(())
}

/// The favourite cards, the last added one first. Also those whose picture is hidden right now.
pub fn favs(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT id FROM holo_cards WHERE fav > 0 ORDER BY fav DESC")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// Add a card to the favourite cards or take it off. One that is in keeps its place.
pub fn set_fav(conn: &Connection, card: &str, on: bool) -> Result<(), String> {
    foils_of(conn, card)?;
    let set = if on {
        "UPDATE holo_cards SET fav = (SELECT MAX(fav) + 1 FROM holo_cards) WHERE id = ?1 AND fav = 0"
    } else {
        "UPDATE holo_cards SET fav = 0 WHERE id = ?1"
    };
    conn.execute(set, params![card]).map_err(|e| e.to_string())?;
    Ok(())
}

/* ---- wishes ------------------------------------------------------------------ */

/// Wish for a picture, on `slot` (whatever was there goes) or on the first free place.
/// Only pictures that can still be pulled (also in another foil); an edited version or a cropped cover stands
/// for its original. The count stays as it is.
pub fn wish(conn: &Connection, key: Option<[u8; 32]>, path: &str, slot: Option<i64>, sfw: bool) -> Result<i64, String> {
    let e = |e: rusqlite::Error| e.to_string();
    let path = &*original(conn, path).map_err(e)?;
    let now = wishes(conn).map_err(e)?;
    let print = of_file(Path::new(path), key).ok_or("wish-unreadable")?;
    if let Some(w) = now.iter().find(|w| w.1 == path || w.2 == print) {
        return Ok(w.0);
    }
    if card_at(conn, path, &print).map_err(e)?.is_some_and(|(_, foils, _)| has_all(&foils)) {
        return Err("wish-pulled".into());
    }
    if is_wide(conn, path, key).map_err(e)? {
        return Err("wish-wide".into());
    }
    match on_show_of(&library(conn).map_err(e)?, sfw).find(|p| p.path == path) {
        None => return Err("wish-foreign".into()),
        Some(p) if p.off => return Err("wish-type".into()),
        Some(_) => {}
    }
    let slot = match slot {
        Some(s) if (0..WISHES as i64).contains(&s) => s,
        Some(_) => return Err("There are only 5 wishes.".into()),
        // a free place, or the one of a picture that's not in the library anymore
        None => {
            let mut listed = conn.prepare("SELECT 1 FROM images WHERE file_path = ?1").map_err(e)?;
            let mut free = None;
            for s in (0..WISHES as i64).rev() {
                let taken = match now.iter().find(|w| w.0 == s) {
                    Some(w) => listed.exists(params![w.1]).map_err(e)?,
                    None => false,
                };
                if !taken {
                    free = Some(s);
                }
            }
            free.ok_or("wishes-full")?
        }
    };
    conn.execute(
        "INSERT OR REPLACE INTO holo_wishes(slot, file_path, size, hash) VALUES(?1, ?2, ?3, ?4)",
        params![slot, path, print.0, print.1],
    )
    .map_err(e)?;
    Ok(slot)
}

/// Why each of these pictures can't be wished for (the words of `wish`, and "wish-moving"
/// for videos and GIFs), None = it can. Reads no file: a shape nobody looked at yet passes.
pub fn wish_check(conn: &Connection, paths: &[String], sfw: bool) -> rusqlite::Result<Vec<Option<&'static str>>> {
    let library = library(conn)?;
    let on: HashMap<&str, bool> = on_show_of(&library, sfw).map(|p| (p.path.as_str(), p.off)).collect();
    let (wide, twins) = (wide(conn)?, twins(conn)?);
    paths
        .iter()
        .map(|p| {
            let path = original(conn, p)?;
            if !is_card_picture(&path) {
                return Ok(Some("wish-moving"));
            }
            let none = (-1, String::new());
            if card_at(conn, &path, twins.get(&path).unwrap_or(&none))?.is_some_and(|(_, foils, _)| has_all(&foils)) {
                return Ok(Some("wish-pulled"));
            }
            if wide.contains(&path) {
                return Ok(Some("wish-wide"));
            }
            Ok(match on.get(path.as_str()) {
                None => Some("wish-foreign"),
                Some(true) => Some("wish-type"),
                Some(false) => None,
            })
        })
        .collect()
}

pub fn unwish(conn: &Connection, slot: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM holo_wishes WHERE slot = ?1", params![slot])?;
    Ok(())
}

/* ---- what the window shows --------------------------------------------------- */

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Wish {
    pub slot: i64,
    pub path: String,
    /// its edited versions and the covers cropped from it
    pub also: Vec<String>,
    /// the foils its card has already (0 = not pulled yet)
    pub foils: usize,
    pub creator: Option<String>,
    pub title: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct TypeCount {
    pub kind: String,
    pub pictures: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub packs: i64,
    /// of those, the daily ones (at most `daily_max` wait)
    pub daily: i64,
    pub daily_max: i64,
    /// how many a day brings, the pictures that count for it, and how many it takes for one
    /// more (None = it's the most)
    pub daily_bonus: i64,
    pub pictures: usize,
    pub next_bonus: Option<usize>,
    pub polish: i64,
    pub opened: i64,
    /// the wishes that can come true right now (not the hidden or unreachable ones)
    pub wishes: Vec<Wish>,
    /// the places of wishes that can't be shown or reached now
    pub resting_slots: Vec<i64>,
    /// how many it takes for wishes to count
    pub wishes_needed: usize,
    /// cards since the last hit (not the ones of a pack that lies face down), and the one
    /// that is a wish for sure
    pub misses: i64,
    pub wish_at: i64,
    /// from these counts on the chance goes up, and steeply
    pub wish_rises: i64,
    pub wish_hot: i64,
    /// the creator types with pictures, and the ones that are drawn (empty = all)
    pub types: Vec<TypeCount>,
    pub only_types: Vec<&'static str>,
    /// pictures on show, copies counted once
    pub total: usize,
    /// of those, the ones with a card (once it was turned over)
    pub pulled: usize,
    /// the opened packs that weren't turned over completely
    pub pending: Vec<Pack>,
    /// the closed packs that are on the phone (not in `packs`)
    pub on_phone: i64,
    /// the pack press (a finished pack in it isn't one of `packs`)
    pub press: crate::press::Press,
}

/// `covers` = the folder with the cropped covers.
pub fn status(conn: &Connection, today: i64, sfw: bool, covers: &Path) -> rusqlite::Result<Status> {
    let library = library(conn)?;
    let pictures = counted(conn, &library)?;
    let bonus = daily_bonus(pictures);
    give_daily(conn, today, bonus)?;
    let mut drives = Drives::default();
    let pool = pool(conn, &library, sfw)?;
    // (what lies face down in a pack isn't given away)
    let open_foils = |id: &str| -> rusqlite::Result<usize> {
        let foils: Option<String> = conn
            .prepare_cached("SELECT foils FROM holo_cards WHERE id = ?1 AND pack IN (SELECT id FROM holo_packs WHERE revealed = 1)")?
            .query_row(params![id], |r| r.get(0))
            .optional()?;
        Ok(foils.map_or(0, |f| split(&f).len()))
    };
    let all = wishes(conn)?;
    let (mut usable, mut resting): (Vec<Wish>, Vec<i64>) = (Vec::new(), Vec::new());
    // (one that lies face down in a pack goes on counting)
    let can_come = || pool.left.iter().chain(&pool.again).chain(&pool.waiting);
    for (slot, path, print) in all {
        if drives.there(&path) && can_come().any(|p| *p == path) && Path::new(&path).exists() {
            let foils = match card_at(conn, &path, &print)? {
                Some((id, ..)) => open_foils(&id)?,
                None => 0,
            };
            usable.push(Wish { foils, ..wish_of(conn, slot, path, covers)? });
        } else {
            resting.push(slot);
        }
    }
    let reachable = can_come().filter(|p| drives.there(p)).take(WISHES).count();
    let (types, only_types) = (type_counts(conn, &library, sfw)?, only_types(conn)?);
    let (on_phone, unseen) = away(conn)?;
    let misses = misses_shown(conn)?;
    let state = "SELECT daily, extra, polish, opened FROM holo_state";
    conn.query_row(state, [], |r| {
        let (daily, extra): (i64, i64) = (r.get(0)?, r.get(1)?);
        Ok(Status {
            packs: daily + extra,
            daily,
            daily_max: DAILY_DAYS * bonus,
            daily_bonus: bonus,
            pictures,
            next_bonus: next_bonus(pictures),
            polish: (r.get::<_, i64>(2)? - unseen).max(0),
            opened: r.get(3)?,
            resting_slots: resting,
            wishes: usable,
            wishes_needed: reachable,
            misses,
            wish_at: WISH_AT,
            wish_rises: WISH_RISES,
            wish_hot: WISH_HOT,
            types,
            only_types,
            total: pool.total,
            pulled: pool.pulled,
            pending: unrevealed(conn, sfw)?,
            on_phone,
            press: crate::press::status(conn)?,
        })
    })
}

fn wish_of(conn: &Connection, slot: i64, path: String, covers: &Path) -> rusqlite::Result<Wish> {
    let (creator, title) = conn
        .query_row(
            "SELECT a.name, r.title FROM images i
               JOIN rewards r ON r.id = i.reward_id JOIN periods p ON p.id = r.period_id JOIN artists a ON a.id = p.artist_id
              WHERE i.file_path = ?1 ORDER BY i.id LIMIT 1",
            params![path],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or_default();
    let mut also: Vec<String> = Vec::new();
    for (sql, crop) in [
        ("SELECT file_path FROM image_versions WHERE orig_path = ?1", false),
        ("SELECT name FROM cover_crops WHERE orig_path = ?1", true),
    ] {
        let mut stmt = conn.prepare_cached(sql)?;
        for f in stmt.query_map(params![path], |r| r.get::<_, String>(0))? {
            let f = f?;
            also.push(if crop { covers.join(f).to_string_lossy().into_owned() } else { f });
        }
    }
    Ok(Wish { slot, path, also, foils: 0, creator, title })
}

/* ---- the album ---------------------------------------------------------------- */

/// A creator's page in the album. Covers = the pictures the rewards and creators show.
#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AlbumPage {
    pub creator: i64,
    pub covers: usize,
    pub covers_pulled: usize,
    pub total: usize,
    pub pulled: usize,
}

/// A place on such a page, with its card or still empty.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub path: String,
    pub reward: i64,
    pub title: String,
    pub period: Option<String>,
    pub cover: bool,
    pub card: Option<Card>,
    /// the wish place it's on
    pub wish: Option<i64>,
}

struct Slot {
    creator: i64,
    path: String,
    cover: bool,
    /// its card (id, foil, foils, was a wish), once it was turned over
    card: Option<(String, String, String, bool)>,
    wish: Option<i64>,
}

/// Every picture on show has one place, where the first of its copies is. A card lying
/// face down in an opened pack isn't in the album yet.
fn slots(conn: &Connection, sfw: bool) -> rusqlite::Result<Vec<Slot>> {
    let twins = twins(conn)?;
    let mut by_path = HashMap::new();
    let mut by_print = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT file_path, size, hash, id, foil, foils, wish FROM holo_cards
              WHERE pack IN (SELECT id FROM holo_packs WHERE revealed = 1)",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let card: (String, String, String, bool) = (r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?);
            by_print.insert((r.get::<_, i64>(1)?, r.get::<_, String>(2)?), card.clone());
            by_path.insert(r.get::<_, String>(0)?, card);
        }
    }
    let mut wished: HashMap<String, i64> = HashMap::new();
    let mut wished_prints: HashMap<Print, i64> = HashMap::new();
    for (slot, path, print) in wishes(conn)? {
        wished.insert(path, slot);
        wished_prints.insert(print, slot);
    }
    let mut covers: HashSet<String> = HashSet::new();
    {
        let mut stmt = conn.prepare(
            "SELECT cover_image FROM rewards WHERE status = 'owned' AND cover_image <> ''
             UNION SELECT preview_image FROM artists WHERE preview_image <> ''",
        )?;
        for path in stmt.query_map([], |r| r.get::<_, String>(0))? {
            covers.insert(original(conn, &path?)?);
        }
    }
    let mut out: Vec<Slot> = Vec::new();
    let mut copies: HashMap<&Print, usize> = HashMap::new();
    for (path, creator) in shown(conn, sfw)? {
        let print = twins.get(&path);
        let cover = covers.contains(&path);
        let card = by_path.get(&path).or_else(|| print.and_then(|p| by_print.get(p))).cloned();
        let wish = wished.get(&path).or_else(|| print.and_then(|p| wished_prints.get(p))).copied();
        if let Some(p) = print {
            if let Some(first) = copies.get(p) {
                let first = &mut out[*first];
                first.cover |= cover;
                first.card = first.card.take().or(card);
                continue;
            }
            copies.insert(p, out.len());
        }
        out.push(Slot { creator, path, cover, card, wish });
    }
    Ok(out)
}

/// The album's pages: every creator with pictures on show.
pub fn album(conn: &Connection, sfw: bool) -> rusqlite::Result<Vec<AlbumPage>> {
    let mut by: HashMap<i64, AlbumPage> = HashMap::new();
    for s in slots(conn, sfw)? {
        let page = by.entry(s.creator).or_insert_with(|| AlbumPage { creator: s.creator, ..Default::default() });
        let has = s.card.is_some() as usize;
        page.total += 1;
        page.pulled += has;
        if s.cover {
            page.covers += 1;
            page.covers_pulled += has;
        }
    }
    let mut out: Vec<AlbumPage> = by.into_values().collect();
    out.sort_by_key(|p| p.creator);
    Ok(out)
}

/// The places on a creator's page, the newest rewards first.
pub fn album_page(conn: &Connection, creator: i64, sfw: bool) -> rusqlite::Result<Vec<Place>> {
    let mut slots: HashMap<String, Slot> =
        slots(conn, sfw)?.into_iter().filter(|s| s.creator == creator).map(|s| (s.path.clone(), s)).collect();
    let mut stmt = conn.prepare(
        "SELECT i.file_path, r.id, r.title, p.label, a.name FROM images i
           JOIN rewards r ON r.id = i.reward_id
           JOIN periods p ON p.id = r.period_id
           JOIN artists a ON a.id = p.artist_id
          WHERE a.id = ?1 AND r.status = 'owned'
          ORDER BY p.year DESC, p.month DESC, p.id, r.title, r.id, i.sort, i.id",
    )?;
    let mut rows = stmt.query(params![creator])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let Some(s) = slots.remove(&r.get::<_, String>(0)?) else { continue };
        let (title, name): (String, String) = (r.get(2)?, r.get(4)?);
        out.push(Place {
            card: s.card.map(|(id, foil, foils, wish)| Card {
                id,
                path: s.path.clone(),
                foil,
                foils: split(&foils),
                wish,
                again: false,
                creator: Some(name),
                title: Some(title.clone()),
            }),
            path: s.path,
            reward: r.get(1)?,
            title,
            period: r.get(3)?,
            cover: s.cover,
            wish: s.wish,
        });
    }
    Ok(out)
}

/// A file that shines: the picture of a card, a copy of it, an edited version of it or a
/// cover cropped from it.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Shining {
    pub path: String,
    pub card: String,
    pub foil: String,
    pub foils: Vec<String>,
}

/// Every file that shines. `covers` = the folder with the cropped covers.
pub fn shining(conn: &Connection, covers: &Path) -> rusqlite::Result<Vec<Shining>> {
    type Has = (String, String, String);
    let mut by_path: HashMap<String, Has> = HashMap::new();
    let mut by_print: HashMap<Print, Has> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT file_path, size, hash, id, foil, foils FROM holo_cards
              WHERE file_path IN (SELECT file_path FROM images)
                AND pack IN (SELECT id FROM holo_packs WHERE revealed = 1)",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?), (r.get(3)?, r.get(4)?, r.get(5)?)))
        })?;
        for row in rows {
            let (path, print, card) = row?;
            by_print.insert(print, card.clone());
            by_path.insert(path, card);
        }
    }
    if by_path.is_empty() {
        return Ok(Vec::new());
    }
    for (path, print) in twins(conn)? {
        if let Some(card) = by_print.get(&print) {
            by_path.entry(path).or_insert_with(|| card.clone());
        }
    }
    let mut more = Vec::new();
    for (sql, crop) in [
        ("SELECT file_path, orig_path FROM image_versions", false),
        ("SELECT name, orig_path FROM cover_crops WHERE orig_path IS NOT NULL", true),
    ] {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (file, orig) = row?;
            if let Some(card) = by_path.get(&orig) {
                let file = if crop { covers.join(file).to_string_lossy().into_owned() } else { file };
                more.push((file, card.clone()));
            }
        }
    }
    by_path.extend(more);
    let mut out: Vec<Shining> =
        by_path.into_iter().map(|(path, (card, foil, foils))| Shining { path, card, foil, foils: split(&foils) }).collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/* ---- upkeep in the background ------------------------------------------------ */

/// What the library's pictures look like at a glance: when it's the same as last time
/// there's nothing to look after.
pub type Glance = (i64, i64, i64);

pub fn glance(conn: &Connection) -> rusqlite::Result<Glance> {
    conn.query_row("SELECT COUNT(*), IFNULL(MAX(id), 0), IFNULL(SUM(size), 0) FROM images", [], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })
}

/// The pictures that have the size of another one and no fingerprint for it yet:
/// (path, size). Drops the ones of pictures that are gone.
fn unknown_twins(conn: &Connection) -> rusqlite::Result<Vec<(String, i64)>> {
    conn.execute("DELETE FROM holo_twins WHERE file_path NOT IN (SELECT file_path FROM images)", [])?;
    let known: HashMap<String, i64> = {
        let mut stmt = conn.prepare("SELECT file_path, disk FROM holo_twins")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut sizes: HashMap<i64, HashSet<String>> = HashMap::new();
    let mut stmt = conn.prepare("SELECT file_path, size FROM images WHERE size > 0")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (path, size) = row?;
        if is_card_picture(&path) {
            sizes.entry(size).or_default().insert(path);
        }
    }
    // (an encrypted copy is a little bigger than a plain one)
    let over = crate::crypto::OVERHEAD as i64;
    let mut out = Vec::new();
    for (size, paths) in &sizes {
        if paths.len() > 1 || sizes.contains_key(&(size + over)) || sizes.contains_key(&(size - over)) {
            out.extend(paths.iter().filter(|p| known.get(*p) != Some(size)).map(|p| (p.clone(), *size)));
        }
    }
    out.sort();
    Ok(out)
}

/// Note the fingerprints of possible copies, `round` at a time, the files are read
/// without holding the DB. Returns how many were noted (fewer than `round` = that's all).
pub fn note_twins(db: &crate::db::Db, key: Option<[u8; 32]>, round: usize) -> usize {
    use crate::db::DbLock;
    let Ok(todo) = unknown_twins(&db.conn()) else { return 0 };
    let mut drives = Drives::default();
    let found: Vec<(String, i64, Print)> = todo
        .into_iter()
        .filter(|(p, _)| drives.there(p))
        // (the ones that can't be read don't count, else they'd be in the way forever)
        .filter_map(|(p, disk)| of_file(Path::new(&p), key).map(|f| (p, disk, f)))
        .take(round)
        .collect();
    let conn = db.conn();
    let Ok(tx) = conn.unchecked_transaction() else { return 0 };
    let mut noted = 0;
    for (path, disk, print) in &found {
        noted += tx
            .execute(
                "INSERT OR REPLACE INTO holo_twins(file_path, disk, size, hash) VALUES(?1, ?2, ?3, ?4)",
                params![path, disk, print.0, print.1],
            )
            .unwrap_or(0);
    }
    if tx.commit().is_ok() { noted } else { 0 }
}

/// The pictures whose shape isn't known yet (or that changed since): (path, size).
fn unknown_shapes(conn: &Connection) -> rusqlite::Result<Vec<(String, i64)>> {
    conn.execute("DELETE FROM holo_shapes WHERE file_path NOT IN (SELECT file_path FROM images)", [])?;
    let mut stmt = conn.prepare(
        "SELECT i.file_path, IFNULL(MAX(i.size), 0) FROM images i LEFT JOIN holo_shapes s ON s.file_path = i.file_path
          GROUP BY i.file_path HAVING MAX(s.disk) IS NOT IFNULL(MAX(i.size), 0)",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?;
    rows.filter(|r| r.as_ref().map_or(true, |r| is_card_picture(&r.0))).collect()
}

/// Note which pictures are landscape, while only portrait ones are drawn. The files are
/// read without holding the DB. `more` is called when some more are known.
pub fn note_shapes(db: &crate::db::Db, thumbs: &Path, key: Option<[u8; 32]>, more: impl Fn()) {
    use crate::db::DbLock;
    let todo = {
        let conn = db.conn();
        if !upright(&conn).unwrap_or(false) {
            return;
        }
        unknown_shapes(&conn).unwrap_or_default()
    };
    let mut drives = Drives::default();
    let todo: Vec<(String, i64)> = todo.into_iter().filter(|t| drives.there(&t.0)).collect();
    for part in todo.chunks(500) {
        let paths: Vec<String> = part.iter().map(|t| t.0.clone()).collect();
        let shapes = crate::shape::landscapes(&paths, thumbs, key);
        let conn = db.conn();
        // (turned off again meanwhile)
        if !upright(&conn).unwrap_or(false) {
            return;
        }
        let Ok(tx) = conn.unchecked_transaction() else { return };
        let mut noted = 0;
        for ((path, disk), wide) in part.iter().zip(shapes) {
            // one that's there but can't be told counts as portrait, one that's gone is
            // looked at again
            if wide.is_none() && !Path::new(path).exists() {
                continue;
            }
            noted += tx
                .execute(
                    "INSERT OR REPLACE INTO holo_shapes(file_path, disk, wide) VALUES(?1, ?2, ?3)",
                    params![path, disk, wide == Some(true)],
                )
                .unwrap_or(0);
        }
        let ok = tx.commit().is_ok();
        drop(conn);
        if ok && noted > 0 {
            more();
        }
    }
}

/// Cards and wishes whose picture is gone go to the picture with the same fingerprint, if
/// there is one now (moved in the Explorer, or added again). An unplugged drive isn't
/// gone. Returns how many found their picture again.
pub fn rejoin(conn: &Connection, key: Option<[u8; 32]>) -> rusqlite::Result<usize> {
    let mut drives = Drives::default();
    let mut lost: Vec<(&str, String, Print)> = Vec::new();
    for table in ["holo_cards", "holo_wishes"] {
        let mut stmt = conn.prepare(&format!(
            "SELECT DISTINCT file_path, size, hash, file_path IN (SELECT file_path FROM images) FROM {table}"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?), r.get::<_, bool>(3)?))
        })?;
        for row in rows {
            let (path, print, listed) = row?;
            if !listed || (drives.there(&path) && !Path::new(&path).exists()) {
                lost.push((table, path, print));
            }
        }
    }
    if lost.is_empty() {
        return Ok(0);
    }
    let over = crate::crypto::OVERHEAD as i64;
    let sizes: HashSet<i64> = lost.iter().flat_map(|(_, _, p)| [p.0, p.0 + over]).collect();
    let mut near: HashMap<i64, Vec<String>> = HashMap::new();
    let mut stmt = conn.prepare("SELECT file_path, size FROM images WHERE size > 0")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (path, size) = row?;
        if sizes.contains(&size) {
            near.entry(size).or_default().push(path);
        }
    }
    let mut found = 0;
    for (table, old, print) in lost {
        let new = [print.0, print.0 + over]
            .iter()
            .flat_map(|s| near.get(s).into_iter().flatten())
            .find(|p| **p != old && drives.there(p) && of_file(Path::new(p), key).as_ref() == Some(&print));
        if let Some(new) = new {
            found += conn.execute(
                &format!("UPDATE {table} SET file_path = ?2 WHERE file_path = ?1 AND size = ?3 AND hash = ?4"),
                params![old, new, print.0, print.1],
            )?;
        }
    }
    Ok(found)
}

/// Told to the window when cards, wishes, packs or polishes changed.
pub const EVENT: &str = "cards-changed";

/// The upkeep, soon after the start and then every minute: copies of the same file, cards
/// that find their picture again, and the pictures old cropped covers were cut from.
pub fn start(app: tauri::AppHandle, thumbs: std::path::PathBuf, covers: std::path::PathBuf) {
    use crate::db::DbLock;
    use tauri::{Emitter, Manager};
    let started = crate::luck::now();
    std::thread::spawn(move || {
        let wait = |s| std::thread::sleep(std::time::Duration::from_secs(s));
        wait(25);
        let mut last: Option<Glance> = None;
        // crops that couldn't be looked for completely: again after the next start
        let mut tried: HashSet<String> = HashSet::new();
        for round in 0u64.. {
            let db = app.state::<crate::db::Db>();
            let key = crate::session_key(&app.state::<crate::DekState>());
            let (locked, now) = {
                let conn = db.conn();
                (key.is_none() && crate::enc_enabled(&conn), glance(&conn).ok())
            };
            // (every ten minutes too: a drive may be there again)
            if !locked && (now != last || round % 10 == 0) {
                last = now;
                // (an import of this run is drawn when the window says it's done)
                crate::luck::run(&app, started);
                const ROUND: usize = 300;
                let mut changed = false;
                loop {
                    let noted = note_twins(&db, key, ROUND);
                    changed |= noted > 0;
                    if noted < ROUND {
                        break;
                    }
                    wait(1);
                }
                let found = rejoin(&db.conn(), key);
                match found {
                    Ok(n) => changed |= n > 0,
                    Err(e) => crate::elog!("micoll: looking for the cards' pictures skipped: {e}"),
                }
                note_shapes(&db, &thumbs, key, || {
                    let _ = app.emit(EVENT, ());
                });
                // (a copy of a pulled picture shines too)
                if changed {
                    let _ = app.emit(EVENT, ());
                }
            }
            if !locked {
                let lost = crate::crops::lost(&db.conn(), &covers).unwrap_or_default();
                for l in lost.into_iter().filter(|l| !tried.contains(&l.crop)).collect::<Vec<_>>() {
                    crate::crops::rescue(&db, &l, &thumbs, key, crate::COVER_MAX_EDGE);
                    tried.insert(l.crop);
                }
            }
            wait(60);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;
    use std::path::PathBuf;

    /// A test library on disk that removes itself.
    struct Lib {
        conn: Connection,
        dir: PathBuf,
    }

    impl Drop for Lib {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Lib {
        /// Creator 1 (reward 1) with `n` different pictures.
        fn new(name: &str, n: usize) -> Lib {
            let dir = std::env::temp_dir().join(format!("micoll_cards_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let conn = Connection::open_in_memory().unwrap();
            crate::db::migrate(&conn).unwrap();
            let lib = Lib { conn, dir };
            lib.creator(1, "[]");
            for i in 0..n {
                lib.picture(1, &format!("{i:04}.jpg"), format!("picture {i}").as_bytes());
            }
            lib
        }

        fn creator(&self, id: i64, tags: &str) {
            self.conn.execute("INSERT INTO artists(id, name, tags) VALUES(?1, 'Nora ' || ?1, ?2)", params![id, tags]).unwrap();
            self.conn
                .execute("INSERT INTO periods(id, artist_id, label, folder_path) VALUES(?1, ?1, 'p', 'k' || ?1)", params![id])
                .unwrap();
            self.conn
                .execute(
                    "INSERT INTO rewards(id, period_id, title, folder_path) VALUES(?1, ?1, 't', ?2)",
                    params![id, self.dir.join(format!("r{id}")).to_string_lossy()],
                )
                .unwrap();
        }

        fn picture(&self, reward: i64, name: &str, content: &[u8]) -> String {
            let path = self.dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, content).unwrap();
            let path = path.to_string_lossy().into_owned();
            self.list(reward, &path);
            path
        }

        fn list(&self, reward: i64, path: &str) {
            let size = std::fs::metadata(path).unwrap().len() as i64;
            self.conn
                .execute("INSERT INTO images(reward_id, file_path, size) VALUES(?1, ?2, ?3)", params![reward, path, size])
                .unwrap();
        }

        fn unlist(&self, path: &str) {
            self.conn.execute("DELETE FROM images WHERE file_path = ?1", params![path]).unwrap();
        }

        fn packs(&self, n: i64) {
            self.conn.execute("UPDATE holo_state SET extra = ?1", params![n]).unwrap();
        }

        fn open(&self, rng: &mut StdRng) -> Result<Pack, No> {
            open_pack(&self.conn, None, 100, 0, false, None, rng)
        }

        fn wish(&self, path: &str) -> i64 {
            wish(&self.conn, None, path, None, false).unwrap()
        }

        fn misses(&self) -> i64 {
            self.conn.query_row("SELECT misses FROM holo_state", [], |r| r.get(0)).unwrap()
        }

        fn status(&self, day: i64) -> Status {
            status(&self.conn, day, false, Path::new("K")).unwrap()
        }

        fn turn_over(&self) {
            self.conn.execute("UPDATE holo_packs SET revealed = 1", []).unwrap();
        }

        fn note_twins(&self) {
            for (path, disk) in unknown_twins(&self.conn).unwrap() {
                let p = of_file(Path::new(&path), None).unwrap();
                self.conn
                    .execute("INSERT OR REPLACE INTO holo_twins VALUES(?1, ?2, ?3, ?4)", params![path, disk, p.0, p.1])
                    .unwrap();
            }
        }
    }

    fn rng(seed: u64) -> StdRng {
        StdRng::seed_from_u64(seed)
    }

    #[test]
    fn every_picture_comes_once_and_the_last_pack_is_smaller() {
        let lib = Lib::new("once", 503);
        lib.packs(200);
        let mut rng = rng(1);
        let mut seen = HashSet::new();
        for n in 0..101 {
            let pack = lib.open(&mut rng).unwrap();
            assert_eq!(pack.cards.len(), if n < 100 { 5 } else { 3 });
            for c in pack.cards {
                assert!(FOILS.contains(&c.foil.as_str()));
                assert!(seen.insert(c.path), "pulled twice");
            }
        }
        assert_eq!(seen.len(), 503);
        // nothing left: the pack stays
        let packs = lib.status(100).packs;
        assert_eq!(lib.open(&mut rng), Err(No::Cards));
        assert_eq!(lib.status(100).packs, packs);
        // (they count once they were turned over)
        assert_eq!((lib.status(100).pulled, lib.status(100).total), (0, 503));
        lib.conn.execute("UPDATE holo_packs SET revealed = 1", []).unwrap();
        assert_eq!((lib.status(100).pulled, lib.status(100).total), (503, 503));
    }

    #[test]
    fn copies_of_a_file_are_one_card() {
        for noted in [true, false] {
            let lib = Lib::new(&format!("copies{noted}"), 4);
            let a = lib.picture(1, "x/a.png", b"the same file");
            let b = lib.picture(1, "y/b.png", b"the same file");
            if noted {
                lib.note_twins();
                assert_eq!(lib.status(100).total, 5);
            }
            lib.packs(9);
            let mut rng = rng(3);
            let mut all = Vec::new();
            while let Ok(p) = lib.open(&mut rng) {
                all.extend(p.cards);
            }
            assert_eq!(all.len(), 5, "noted: {noted}");
            assert_eq!(all.iter().filter(|c| c.path == a || c.path == b).count(), 1);
            // the other copy shines too
            lib.conn.execute("UPDATE holo_packs SET revealed = 1", []).unwrap();
            lib.note_twins();
            let shining = shining(&lib.conn, Path::new("covers")).unwrap();
            assert!([&a, &b].iter().all(|p| shining.iter().any(|s| &s.path == *p)));
        }
    }

    #[test]
    fn hidden_dead_nsfw_and_missing_pictures_stay_out() {
        let lib = Lib::new("pool", 0);
        let shown = lib.picture(1, "ok.webp", b"ok");
        lib.picture(1, "film.mp4", b"a film");
        lib.picture(1, "moving.gif", b"a gif");
        let gone = lib.picture(1, "gone.jpg", b"gone");
        std::fs::remove_file(gone).unwrap();
        lib.creator(2, "[]");
        lib.creator(3, "[]");
        lib.creator(4, r#"["2D"," NSFW "]"#);
        lib.creator(5, "[]");
        lib.conn
            .execute_batch(
                "UPDATE artists SET hidden = 1 WHERE id = 2; UPDATE artists SET graveyard = 1 WHERE id = 3;
                 UPDATE rewards SET status = 'missing' WHERE id = 5;",
            )
            .unwrap();
        lib.picture(2, "2.jpg", b"hidden");
        lib.picture(3, "3.jpg", b"dead");
        let nsfw = lib.picture(4, "4.jpg", b"nsfw one");
        lib.picture(5, "5.jpg", b"a wish of a reward");
        lib.packs(5);
        let sfw = open_pack(&lib.conn, None, 100, 0, true, None, &mut rng(1)).unwrap();
        assert_eq!(sfw.cards.iter().map(|c| c.path.clone()).collect::<Vec<_>>(), [shown]);
        let rest = lib.open(&mut rng(1)).unwrap();
        assert_eq!(rest.cards.iter().map(|c| c.path.clone()).collect::<Vec<_>>(), [nsfw]);
    }

    #[test]
    fn a_drive_that_is_not_there_is_not_drawn_from() {
        let lib = Lib::new("drive", 1);
        lib.conn.execute("INSERT INTO images(reward_id, file_path, size) VALUES(1, ?1, 5)", params![r"\\.\nowhere\x\a.jpg"]).unwrap();
        lib.packs(2);
        assert_eq!(lib.open(&mut rng(1)).unwrap().cards.len(), 1);
        assert_eq!(lib.open(&mut rng(1)), Err(No::Cards));
    }

    #[test]
    fn packs_at_the_start_and_every_day() {
        let lib = Lib::new("days", 30);
        let s = lib.status(1000);
        assert_eq!((s.packs, s.daily, s.polish), (3, 1, 1));
        assert_eq!(lib.status(1000).packs, 3, "the same day gives no more");
        assert_eq!(lib.status(1001).packs, 4);
        // at most 5 daily ones wait
        assert_eq!(lib.status(1030).packs, 7);
        assert_eq!(lib.status(1031).packs, 7);
        // the daily ones are used first
        open_pack(&lib.conn, None, 1031, 0, false, None, &mut rng(1)).unwrap();
        assert_eq!((lib.status(1031).daily, lib.status(1031).packs), (4, 6));
    }

    #[test]
    fn the_gift_of_the_release_comes_once() {
        let lib = Lib::new("gift", 30);
        let extra = || lib.conn.query_row("SELECT extra FROM holo_state", [], |r| r.get::<_, i64>(0)).unwrap();
        for later in ["0.15.1", "0.16.1", "0.17.0", "1.0.0"] {
            give_gift(&lib.conn, later).unwrap();
        }
        assert_eq!((extra(), tell_gift(&lib.conn).unwrap()), (0, 0));
        give_gift(&lib.conn, GIFT_IN).unwrap();
        assert_eq!(extra(), GIFT);
        // not again: the next start, the version after it, new tables, all cards given back
        ensure_tables(&lib.conn).unwrap();
        give_gift(&lib.conn, GIFT_IN).unwrap();
        assert_eq!(extra(), GIFT);
        assert_eq!((tell_gift(&lib.conn).unwrap(), tell_gift(&lib.conn).unwrap()), (GIFT, 0));
        give_gift(&lib.conn, GIFT_IN).unwrap();
        assert_eq!((extra(), tell_gift(&lib.conn).unwrap()), (GIFT, 0));
        // on top of the start packs and the day's one
        assert_eq!(lib.status(1000).packs, GIFT + 3);
    }

    #[test]
    fn a_big_library_brings_more_packs_a_day() {
        let of = [(0, 1), (39_999, 1), (40_000, 2), (59_999, 2), (60_000, 3), (80_000, 4), (99_999, 4), (100_000, 5), (250_000, 5)];
        for (pictures, packs) in of {
            assert_eq!(daily_bonus(pictures), packs, "{pictures}");
        }
        assert_eq!([0, 39_999, 40_000, 99_999, 100_000].map(next_bonus), [Some(40_000), Some(40_000), Some(60_000), Some(100_000), None]);

        // days that were missed: at most five of them
        let lib = Lib::new("bonus", 1);
        let daily = |day, bonus| {
            give_daily(&lib.conn, day, bonus).unwrap();
            lib.conn.query_row("SELECT daily, extra FROM holo_state", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap()
        };
        assert_eq!(daily(1000, 3), (3, 2), "the start: two and a day's");
        assert_eq!(daily(1000, 3).0, 3);
        assert_eq!(daily(1001, 3).0, 6);
        assert_eq!(daily(1003, 3).0, 12);
        assert_eq!(daily(1010, 3).0, 15);
        assert_eq!(daily(1020, 5).0, 25);
        // the library got smaller: what waits stays, but nothing comes on top
        assert_eq!(daily(1021, 1).0, 25);
        lib.conn.execute("UPDATE holo_state SET daily = 4", []).unwrap();
        assert_eq!((daily(1022, 1).0, daily(1030, 1).0), (5, 5));
    }

    #[test]
    fn what_counts_for_the_daily_packs() {
        let lib = Lib::new("counted", 3);
        lib.picture(1, "film.mp4", b"a film");
        lib.picture(1, "moving.gif", b"a gif");
        lib.picture(1, "x/a.png", b"the same file");
        lib.picture(1, "y/b.png", b"the same file");
        lib.note_twins();
        lib.creator(2, r#"["nsfw"]"#);
        lib.picture(2, "n.jpg", b"nsfw");
        lib.creator(3, "[]");
        lib.picture(3, "h.jpg", b"hidden");
        lib.conn.execute("UPDATE artists SET hidden = 1 WHERE id = 3", []).unwrap();
        // a landscape one, left out of the packs
        let wide = lib.dir.join("0000.jpg").to_string_lossy().into_owned();
        set_upright(&lib.conn, true).unwrap();
        lib.conn.execute("INSERT INTO holo_shapes VALUES(?1, 9, 1)", params![wide]).unwrap();
        let s = status(&lib.conn, 100, true, Path::new("K")).unwrap();
        assert_eq!((s.pictures, s.total, s.daily_bonus, s.daily_max, s.next_bonus), (5, 3, 1, 5, Some(40_000)));
        // the pulled ones go on counting
        lib.packs(1);
        lib.open(&mut rng(1)).unwrap();
        lib.turn_over();
        let s = lib.status(100);
        assert_eq!((s.pictures, s.pulled), (5, 4));
    }

    #[test]
    fn turning_the_clock_gives_no_extra_packs() {
        let lib = Lib::new("clock", 200);
        let mut rng = rng(5);
        let mut open_all = |day| {
            let mut n = 0;
            while open_pack(&lib.conn, None, day, 0, false, None, &mut rng).is_ok() {
                n += 1;
            }
            n
        };
        assert_eq!(open_all(1000), 3);
        // two days ahead gives them early, but not again
        assert_eq!(open_all(1002), 2);
        for day in [900, 1000, 1001, 1002] {
            assert_eq!(open_all(day), 0, "day {day}");
        }
        assert_eq!(open_all(1003), 1);
        // a broken clock (years ahead) does nothing, the real days go on
        assert_eq!(open_all(30_000), 0);
        assert_eq!(open_all(30_000), 0);
        assert_eq!(open_all(1004), 1);
        // ahead and back again and again: never more than the days that were
        let mut more = 0;
        for _ in 0..5 {
            more += open_all(1500) + open_all(1004);
        }
        assert_eq!(more, 0, "too far ahead");
        // a real break of over a year: the second day is believed
        assert_eq!(open_all(2000), 0);
        assert_eq!(open_all(2001), 5);
        assert_eq!(open_all(2002), 1);
    }

    #[test]
    fn a_wish_comes_with_card_300_at_the_latest() {
        let lib = Lib::new("sure", 1200);
        for seed in 0..12 {
            lib.conn.execute_batch("DELETE FROM holo_cards; DELETE FROM holo_wishes; UPDATE holo_state SET misses = 0;").unwrap();
            let wished: Vec<String> = (0..5).map(|i| lib.dir.join(format!("{i:04}.jpg")).to_string_lossy().into_owned()).collect();
            wished.iter().for_each(|p| {
                lib.wish(p);
            });
            lib.packs(61);
            let mut rng = rng(seed);
            let mut n = 0;
            let hit = 'open: loop {
                let cards = lib.open(&mut rng).unwrap().cards;
                let after = cards.iter().rev().take_while(|c| !c.wish).count() as i64;
                for c in cards {
                    n += 1;
                    if c.wish {
                        break 'open (c, after);
                    }
                    assert!(n < 300, "card {n} without a wish (seed {seed})");
                }
            };
            let (hit, after) = hit;
            assert!(wished.contains(&hit.path));
            // it stays, and the count starts again with the cards after it
            assert_eq!(lib.misses(), after);
            assert_eq!(lib.status(100).wishes.len(), 5);
        }
    }

    #[test]
    fn the_chance_for_a_wish_goes_up() {
        let of = [
            (1, 0.3),
            (200, 0.3),
            (220, 0.58),
            (250, 1.0),
            (280, 2.0),
            (285, 3.53125),
            (290, 14.25),
            (295, 43.34375),
            (300, 100.0),
            (400, 100.0),
        ];
        for (n, percent) in of {
            assert!((wish_chance(n) - percent).abs() < 1e-9, "{n}: {}", wish_chance(n));
        }
        assert!((1..300).all(|n| wish_chance(n) <= wish_chance(n + 1)), "it never goes down");
        assert!(wish_chance(299) < 100.0);
    }

    #[test]
    fn a_wish_comes_after_about_187_cards() {
        let mut rng = rng(8);
        let by_chance = (0..1_000_000).filter(|_| wish_due(0, &mut rng)).count();
        assert!((2_800..3_200).contains(&by_chance), "0.3 %: {by_chance}");
        let at_290 = (0..100_000).filter(|_| wish_due(289, &mut rng)).count();
        assert!((13_800..14_700).contains(&at_290), "14.25 %: {at_290}");
        // the last one before the sure one is still only a chance
        assert!((0..1000).any(|_| !wish_due(298, &mut rng)));
        assert!((0..1000).all(|_| wish_due(299, &mut rng) && wish_due(400, &mut rng)));
        let runs = 20_000;
        let cards: i64 = (0..runs).map(|_| (0..).find(|&misses| wish_due(misses, &mut rng)).unwrap() + 1).sum();
        assert!((184..=190).contains(&(cards / runs)), "{}", cards / runs);
    }

    #[test]
    fn the_count_from_before_stays() {
        let lib = Lib::new("before", 300);
        // a pack from before the count was noted in it
        lib.conn
            .execute_batch(
                "DROP TABLE holo_packs;
                 CREATE TABLE holo_packs(id INTEGER PRIMARY KEY, at INTEGER NOT NULL, polish INTEGER NOT NULL DEFAULT 0, revealed INTEGER NOT NULL DEFAULT 0);
                 INSERT INTO holo_packs(at) VALUES(0);
                 UPDATE holo_state SET misses = 87;",
            )
            .unwrap();
        ensure_tables(&lib.conn).unwrap();
        ensure_tables(&lib.conn).unwrap();
        let s = lib.status(100);
        assert_eq!((s.misses, s.wish_at), (87, 300));
    }

    #[test]
    fn a_gold_card_brings_a_pack() {
        let lib = Lib::new("goldpack", 12);
        lib.status(100);
        lib.packs(9);
        let packs = || lib.status(100).packs;
        // a new gold one and one that came again in gold
        let first = lib.open(&mut rng(1)).unwrap();
        lib.conn.execute("UPDATE holo_cards SET foil = 'prism', foils = 'prism'", []).unwrap();
        let before = packs();
        revealed(&lib.conn, first.id).unwrap();
        assert_eq!(packs(), before, "none without gold");
        let second = lib.open(&mut rng(2)).unwrap();
        let fresh = second.cards.iter().find(|c| !c.again).unwrap().id.clone();
        lib.conn.execute("UPDATE holo_cards SET foil = 'prism', foils = 'prism'", []).unwrap();
        lib.conn.execute("DELETE FROM holo_again", []).unwrap();
        lib.conn.execute("UPDATE holo_cards SET foil = 'gold', foils = 'gold' WHERE id = ?1", params![fresh]).unwrap();
        lib.conn
            .execute("INSERT INTO holo_again(pack, pos, card, foil) VALUES(?1, 9, ?2, 'gold')", params![second.id, first.cards[0].id])
            .unwrap();
        let before = packs();
        assert_eq!(before, packs(), "nothing tells before it's turned over");
        revealed(&lib.conn, second.id).unwrap();
        assert_eq!(packs(), before + 2);
        revealed(&lib.conn, second.id).unwrap();
        assert_eq!(packs(), before + 2, "only once");
        // polished to gold: the last foil that's missing
        let card = &first.cards[1].id;
        lib.conn.execute("UPDATE holo_state SET polish = 2", []).unwrap();
        lib.conn.execute("UPDATE holo_cards SET foils = 'prism,pearl,neon,blossoms' WHERE id = ?1", params![card]).unwrap();
        let mut r = rng(1);
        let one = polish(&lib.conn, card, &mut r).unwrap();
        assert_eq!(packs(), before + 2 + (one == GOLD) as i64);
        lib.conn.execute("UPDATE holo_cards SET foils = 'prism,pearl,neon,blossoms,embers' WHERE id = ?1", params![card]).unwrap();
        let now = packs();
        assert_eq!(polish(&lib.conn, card, &mut r).unwrap(), GOLD);
        assert_eq!(packs(), now + 1);
    }

    #[test]
    fn favourite_cards_stay_in_the_order_they_were_added() {
        let lib = Lib::new("favs", 6);
        lib.packs(5);
        let first = lib.open(&mut rng(1)).unwrap();
        let id = |i: usize| first.cards[i].id.clone();
        // (one can be added while the pack still lies open)
        for i in [2, 0, 4] {
            set_fav(&lib.conn, &id(i), true).unwrap();
        }
        assert_eq!(favs(&lib.conn).unwrap(), [id(4), id(0), id(2)]);
        set_fav(&lib.conn, &id(2), true).unwrap();
        assert_eq!(favs(&lib.conn).unwrap(), [id(4), id(0), id(2)], "it was in already");
        set_fav(&lib.conn, &id(0), false).unwrap();
        set_fav(&lib.conn, &id(0), false).unwrap();
        set_fav(&lib.conn, &id(0), true).unwrap();
        assert_eq!(favs(&lib.conn).unwrap(), [id(0), id(4), id(2)]);
        // the pack, new foils and the next start change nothing
        revealed(&lib.conn, first.id).unwrap();
        polish(&lib.conn, &id(0), &mut rng(3)).unwrap();
        let second = lib.open(&mut rng(2)).unwrap();
        revealed(&lib.conn, second.id).unwrap();
        ensure_tables(&lib.conn).unwrap();
        assert_eq!(favs(&lib.conn).unwrap(), [id(0), id(4), id(2)]);
        assert!(set_fav(&lib.conn, "gone", true).is_err());
    }

    #[test]
    fn the_last_pulls_come_first() {
        let lib = Lib::new("recent", 6);
        lib.status(100);
        lib.packs(5);
        let first = lib.open(&mut rng(1)).unwrap();
        assert!(recent(&lib.conn, false, 50).unwrap().is_empty(), "nothing before it's turned over");
        revealed(&lib.conn, first.id).unwrap();
        // one card is left, the others come again
        let second = lib.open(&mut rng(2)).unwrap();
        revealed(&lib.conn, second.id).unwrap();
        lib.conn.execute("UPDATE holo_packs SET seen = 1000 + id", []).unwrap();
        // what a card gets later doesn't change how it was pulled
        polish(&lib.conn, &first.cards[0].id, &mut rng(3)).unwrap();
        let all = recent(&lib.conn, false, 50).unwrap();
        let of = |p: &Pack| p.cards.iter().map(|c| (c.id.clone(), c.foil.clone(), c.again)).collect::<Vec<_>>();
        let got: Vec<_> = all.iter().map(|p| (p.card.id.clone(), p.card.foil.clone(), p.card.again)).collect();
        assert_eq!(got, [of(&second), of(&first)].concat());
        assert!(second.cards.iter().any(|c| c.again));
        assert_eq!(all.iter().map(|p| &p.pull).collect::<HashSet<_>>().len(), all.len());
        assert_eq!(recent(&lib.conn, false, 3).unwrap(), all[..3]);
        // the time it was turned over counts, not when it was drawn (a phone's pack)
        lib.conn.execute("UPDATE holo_packs SET seen = 5000 WHERE id = ?1", params![first.id]).unwrap();
        assert_eq!(recent(&lib.conn, false, 1).unwrap()[0].card.id, first.cards[0].id);
        // from before the time was noted: when it was drawn
        lib.conn.execute("UPDATE holo_packs SET seen = NULL, at = 7", []).unwrap();
        assert_eq!(recent(&lib.conn, false, 1).unwrap()[0].at, 7);
        lib.conn.execute("UPDATE artists SET hidden = 1", []).unwrap();
        assert!(recent(&lib.conn, false, 50).unwrap().is_empty());
    }

    fn phone(lib: &Lib, name: &str, want: usize, seed: u64) -> Vec<(String, Pack)> {
        give_phone(&lib.conn, None, 100, 0, false, None, name, want, &mut rng(seed)).unwrap();
        on_phone(&lib.conn, false, name).unwrap()
    }

    #[test]
    fn a_phone_takes_closed_packs_along() {
        let lib = Lib::new("phone", 60);
        lib.status(100);
        lib.packs(6);
        let before = lib.status(100).packs;
        let packs = phone(&lib, "phone-one", 9, 1);
        assert_eq!(packs.len(), FOR_PHONE, "never more than three");
        let s = lib.status(100);
        assert_eq!((s.packs, s.on_phone, s.pending.len(), s.pulled), (before - 3, 3, 0, 0));
        // asked again it's the same ones, nothing is drawn twice
        assert_eq!(phone(&lib, "phone-one", 3, 2), packs);
        assert_eq!(lib.status(100).packs, before - 3);
        // what's in them isn't drawn here
        let away: HashSet<String> = packs.iter().flat_map(|p| p.1.cards.iter().map(|c| c.id.clone())).collect();
        let here = lib.open(&mut rng(3)).unwrap();
        assert!(here.cards.iter().all(|c| !away.contains(&c.id)));
        // a second phone has its own
        let other = phone(&lib, "phone-two", 1, 4);
        assert_eq!(other.len(), 1);
        assert!(!opened_on_phone(&lib.conn, "phone-two", &packs[0].0).unwrap(), "not its pack");

        // opened there: they're in the album, said twice it's once
        assert!(opened_on_phone(&lib.conn, "phone-one", &packs[1].0).unwrap());
        assert!(!opened_on_phone(&lib.conn, "phone-one", &packs[1].0).unwrap());
        assert!(!opened_on_phone(&lib.conn, "phone-one", "made up").unwrap());
        let s = lib.status(100);
        assert_eq!((s.on_phone, s.pulled), (3, 5));
        let mine: HashSet<String> = mine(&lib.conn, false).unwrap().into_iter().map(|c| c.id).collect();
        assert!(packs[1].1.cards.iter().all(|c| mine.contains(&c.id)));
        // and the next one takes its place
        assert_eq!(phone(&lib, "phone-one", 3, 5).len(), 3);
    }

    #[test]
    fn packs_come_back_from_a_phone() {
        let lib = Lib::new("phoneback", 60);
        lib.status(100);
        lib.packs(6);
        let packs = phone(&lib, "phone-one", 3, 1);
        assert_eq!(take_back(&lib.conn).unwrap(), 3);
        let s = lib.status(100);
        assert_eq!((s.on_phone, s.pending.len()), (0, AT_ONCE));
        assert_eq!(s.pending[0].cards, packs[0].1.cards, "the same cards");
        assert!(on_phone(&lib.conn, false, "phone-one").unwrap().is_empty());
        // the phone had opened one before it heard of it
        assert!(opened_on_phone(&lib.conn, "phone-one", &packs[0].0).unwrap());
        assert_eq!(lib.status(100).pending[0].cards, packs[1].1.cards);
        // the other one is opened here, then the phone says it too
        revealed(&lib.conn, packs[1].1.id).unwrap();
        assert!(!opened_on_phone(&lib.conn, "phone-one", &packs[1].0).unwrap());
        assert_eq!(lib.status(100).pulled, 10);
    }

    #[test]
    fn a_phone_gets_no_more_than_there_is() {
        let lib = Lib::new("phonefew", 7);
        lib.status(100);
        lib.packs(0);
        lib.conn.execute("UPDATE holo_state SET daily = 1", []).unwrap();
        assert_eq!(phone(&lib, "phone-one", 3, 1).len(), 1);
        assert_eq!(lib.status(100).packs, 0);
        // cards run out: no pack is lost for it
        lib.packs(5);
        let all = phone(&lib, "phone-one", 3, 2);
        assert_eq!(all.iter().map(|p| p.1.cards.len()).sum::<usize>(), 7);
        assert_eq!((all.len(), lib.status(100).packs), (2, 4));
    }

    #[test]
    fn a_closed_pack_on_the_phone_gives_nothing_away() {
        let lib = Lib::new("phonewish", 200);
        lib.status(100);
        for i in 0..WISHES {
            lib.wish(&lib.dir.join(format!("{i:04}.jpg")).to_string_lossy());
        }
        lib.packs(20);
        lib.conn.execute("UPDATE holo_state SET misses = 298, polish = 1", []).unwrap();
        // the second card is the wish for sure
        let packs = phone(&lib, "phone-one", 1, 1);
        assert!(packs[0].1.cards.iter().any(|c| c.wish));
        lib.conn.execute("UPDATE holo_packs SET polish = 1", []).unwrap();
        lib.conn.execute("UPDATE holo_state SET polish = 2", []).unwrap();
        let s = lib.status(100);
        assert_eq!((s.misses, s.polish), (298, 1), "neither the wish nor the polish in it");
        // packs opened here go on counting, up to the one before the sure one
        let here = lib.open(&mut rng(2)).unwrap();
        assert_eq!(lib.status(100).misses, 298);
        revealed(&lib.conn, here.id).unwrap();
        assert_eq!(lib.status(100).misses, if here.cards.iter().any(|c| c.wish) { lib.misses() } else { 299 });
        // only the polish that was seen can be used
        polish(&lib.conn, &here.cards[0].id, &mut rng(3)).unwrap();
        assert!(polish(&lib.conn, &here.cards[1].id, &mut rng(3)).is_err());
        opened_on_phone(&lib.conn, "phone-one", &packs[0].0).unwrap();
        let s = lib.status(100);
        assert_eq!((s.misses, s.polish), (lib.misses(), 1));
    }

    #[test]
    fn hidden_pictures_wait_in_the_phones_pack() {
        let lib = Lib::new("phonehidden", 10);
        lib.status(100);
        lib.packs(1);
        lib.conn.execute("UPDATE holo_state SET daily = 0", []).unwrap();
        assert_eq!(phone(&lib, "phone-one", 1, 1).len(), 1);
        lib.conn.execute("UPDATE artists SET hidden = 1", []).unwrap();
        lib.packs(3);
        // it still counts, so no other one is drawn for it
        assert!(phone(&lib, "phone-one", 1, 2).is_empty());
        assert_eq!(lib.status(100).packs, 3);
        lib.conn.execute("UPDATE artists SET hidden = 0", []).unwrap();
        assert_eq!(phone(&lib, "phone-one", 1, 3).len(), 1);
    }

    #[test]
    fn a_face_down_pack_gives_nothing_away() {
        let lib = Lib::new("facedown", 5);
        (0..5).for_each(|i| {
            lib.wish(&lib.dir.join(format!("{i:04}.jpg")).to_string_lossy());
        });
        lib.packs(9);
        lib.conn.execute("UPDATE holo_state SET misses = 120", []).unwrap();
        let mut rng = rng(4);
        for had in 0..3 {
            let before = lib.status(100);
            assert!(before.wishes.iter().all(|w| w.foils == had));
            let pack = lib.open(&mut rng).unwrap();
            let s = lib.status(100);
            assert_eq!((s.misses, &s.wishes), (before.misses, &before.wishes));
            revealed(&lib.conn, pack.id).unwrap();
            assert_eq!(lib.status(100).misses, 0);
        }
    }

    #[test]
    fn the_count_rests_with_fewer_than_five_wishes() {
        let lib = Lib::new("rest", 300);
        for i in 0..5 {
            lib.wish(&lib.dir.join(format!("{i:04}.jpg")).to_string_lossy());
        }
        lib.packs(60);
        lib.conn.execute("UPDATE holo_state SET misses = 298", []).unwrap();
        // swapping a wish keeps the count
        let other = lib.dir.join("0050.jpg").to_string_lossy().into_owned();
        assert_eq!(wish(&lib.conn, None, &other, Some(2), false).unwrap(), 2);
        assert_eq!(lib.misses(), 298);
        // four wishes: nothing is counted
        unwish(&lib.conn, 0).unwrap();
        let mut rng = rng(9);
        let pack = lib.open(&mut rng).unwrap();
        assert!(pack.cards.iter().all(|c| !c.wish), "the seed hit one by chance, take another");
        assert_eq!(lib.misses(), 298);
        // five again: the count goes on with 299, and 300 is one for sure. The wishes stay,
        // so the rest of the pack counts already
        lib.wish(&lib.dir.join("0060.jpg").to_string_lossy());
        let cards = lib.open(&mut rng).unwrap().cards;
        assert!(cards[0].wish || cards[1].wish);
        let after = cards.iter().rev().take_while(|c| !c.wish).count() as i64;
        // (the count tells nothing about a pack that wasn't turned over)
        assert_eq!((lib.status(100).misses, lib.misses()), (298, after));
        lib.turn_over();
        let s = lib.status(100);
        assert_eq!((s.misses, s.wish_at, s.wishes.len()), (after, 300, 5));
    }

    #[test]
    fn a_wish_that_comes_by_chance_counts_too() {
        let lib = Lib::new("chance", 5);
        let p = lib.dir.join("0003.jpg").to_string_lossy().into_owned();
        lib.wish(&p);
        lib.conn.execute("UPDATE holo_state SET misses = 40, extra = 1", []).unwrap();
        let pack = lib.open(&mut rng(1)).unwrap();
        assert!(pack.cards.iter().find(|c| c.path == p).unwrap().wish);
        assert_eq!((lib.misses(), wishes(&lib.conn).unwrap().len()), (0, 1));
    }

    #[test]
    fn with_few_cards_left_fewer_wishes_are_enough() {
        let lib = Lib::new("few", 3);
        for i in 0..3 {
            lib.wish(&lib.dir.join(format!("{i:04}.jpg")).to_string_lossy());
        }
        let s = lib.status(100);
        assert_eq!((s.wishes.len(), s.wishes_needed), (3, 3));
    }

    #[test]
    fn a_wish_stays_until_its_card_has_every_foil() {
        let lib = Lib::new("stays", 12);
        let path = |i| lib.dir.join(format!("{i:04}.jpg")).to_string_lossy().into_owned();
        (0..5).for_each(|i| {
            lib.wish(&path(i));
        });
        lib.packs(900);
        let mut rng = rng(12);
        let mut stars = 0;
        let mut gone = 0;
        while let Ok(pack) = lib.open(&mut rng) {
            // face down they go on counting, but not the one that gets its last foil
            let last = pack.cards.iter().filter(|c| c.wish && c.foils.len() == 6).count();
            assert_eq!(lib.status(100).wishes.len(), 5 - gone - last);
            stars += pack.cards.iter().filter(|c| c.wish).count();
            assert!(pack.cards.iter().all(|c| c.wish == wishes(&lib.conn).unwrap().iter().any(|w| w.1 == c.path)));
            revealed(&lib.conn, pack.id).unwrap();
            let s = lib.status(100);
            let full = mine(&lib.conn, false).unwrap().iter().filter(|c| c.foils.len() == 6 && (0..5).any(|i| c.path == path(i))).count();
            gone = full;
            assert_eq!((s.wishes.len(), s.resting_slots.len()), (5 - full, 0));
            assert!(s.wishes.iter().all(|w| w.foils < 6));
        }
        assert_eq!((gone, stars), (5, 30), "every foil of every wish");
        assert_eq!(lib.status(100).wishes_needed, 0);
        // a pulled card can be wished as long as a foil is missing, the last polish ends it
        assert_eq!(wish(&lib.conn, None, &path(7), None, false).unwrap_err(), "wish-pulled");
        let id = mine(&lib.conn, false).unwrap().into_iter().find(|c| c.path == path(7)).unwrap().id;
        lib.conn.execute("UPDATE holo_cards SET foils = 'prism,pearl,neon,embers' WHERE id = ?1", params![id]).unwrap();
        lib.conn.execute("UPDATE holo_state SET polish = 9", []).unwrap();
        lib.wish(&path(7));
        assert_eq!((lib.status(100).wishes[0].foils, lib.status(100).wishes_needed), (4, 1));
        polish(&lib.conn, &id, &mut rng).unwrap();
        assert_eq!(lib.status(100).wishes[0].foils, 5);
        polish(&lib.conn, &id, &mut rng).unwrap();
        assert!(wishes(&lib.conn).unwrap().is_empty());
    }

    #[test]
    fn a_wished_copy_of_a_pulled_picture_comes_again() {
        let lib = Lib::new("wishcopy", 0);
        let a = lib.picture(1, "x/a.png", b"the same file");
        let b = lib.picture(1, "y/b.png", b"the same file");
        lib.note_twins();
        lib.packs(9);
        let mut rng = rng(4);
        let first = lib.open(&mut rng).unwrap();
        revealed(&lib.conn, first.id).unwrap();
        let other = if first.cards[0].path == a { b } else { a };
        lib.wish(&other);
        let s = lib.status(100);
        assert_eq!((s.wishes.len(), s.wishes[0].foils, s.wishes_needed), (1, 1, 1));
        let again = lib.open(&mut rng).unwrap();
        assert!(again.cards[0].wish && again.cards[0].again);
        assert_eq!(again.cards[0].id, first.cards[0].id);
    }

    #[test]
    fn only_cards_not_complete_yet_can_be_wished() {
        let lib = Lib::new("wish", 12);
        lib.packs(1);
        let pack = lib.open(&mut rng(1)).unwrap();
        lib.conn.execute("UPDATE holo_cards SET foils = 'prism,pearl,neon,blossoms,embers,gold'", []).unwrap();
        assert!(wish(&lib.conn, None, &pack.cards[0].path, None, false).is_err());
        assert!(wish(&lib.conn, None, r"C:\not\here.jpg", None, false).is_err());
        let left = pool(&lib.conn, &library(&lib.conn).unwrap(), false).unwrap().left;
        for p in &left[..5] {
            lib.wish(p);
        }
        assert_eq!(lib.wish(&left[1]), 1, "wished already: its place");
        assert_eq!(wish(&lib.conn, None, &left[5], None, false).unwrap_err(), "wishes-full");
        assert!(wish(&lib.conn, None, &left[5], Some(5), false).is_err());
        // a deleted picture's place can be taken
        lib.unlist(&left[3]);
        assert_eq!(lib.wish(&left[5]), 3);
    }

    #[test]
    fn the_check_says_what_a_wish_would_say() {
        let lib = Lib::new("check", 3);
        let at = |i: usize| lib.dir.join(format!("{i:04}.jpg")).to_string_lossy().into_owned();
        lib.creator(2, r#"["nsfw"]"#);
        lib.creator(3, "[]");
        lib.conn.execute("UPDATE artists SET kind = 'Model' WHERE id = 3", []).unwrap();
        lib.conn.execute("UPDATE artists SET kind = 'Artist' WHERE id < 3", []).unwrap();
        let (secret, model) = (lib.picture(2, "s.jpg", b"secret"), lib.picture(3, "m.jpg", b"model"));
        let (gif, wide) = (lib.picture(1, "g.gif", b"gif"), lib.picture(1, "w.jpg", b"wide"));
        lib.conn.execute("INSERT INTO holo_shapes(file_path, disk, wide) VALUES(?1, 4, 1)", params![wide]).unwrap();
        // a cover cropped from a picture stands for it, one from elsewhere doesn't count
        lib.conn.execute("INSERT INTO cover_crops VALUES('crop.jpg', ?1)", params![at(1)]).unwrap();
        lib.packs(1);
        let pack = lib.open(&mut rng(1)).unwrap();
        revealed(&lib.conn, pack.id).unwrap();
        lib.conn.execute("DELETE FROM holo_cards WHERE file_path <> ?1", params![pack.cards[0].path]).unwrap();
        let full = pack.cards[0].path.clone();
        lib.conn.execute("UPDATE holo_cards SET foils = ?1", params![FOILS.join(",")]).unwrap();
        set_types(&lib.conn, &["Artist".into()]).unwrap();
        set_upright(&lib.conn, true).unwrap();
        let crop = lib.dir.join("covers").join("crop.jpg").to_string_lossy().into_owned();
        let ask = [at(0), crop, secret, model, gif, wide, full, "K:/own.jpg".into()];
        for sfw in [false, true] {
            let said = wish_check(&lib.conn, &ask, sfw).unwrap();
            for (path, said) in ask.iter().zip(said) {
                // (a file that can't be read and a GIF have other words there)
                if path.ends_with("own.jpg") || path.ends_with(".gif") {
                    assert_eq!(said, Some(if path.ends_with("gif") { "wish-moving" } else { "wish-foreign" }));
                    continue;
                }
                assert_eq!(wish(&lib.conn, None, path, Some(0), sfw).err().as_deref(), said, "{path}, sfw {sfw}");
                unwish(&lib.conn, 0).unwrap();
            }
        }
    }

    #[test]
    fn a_hidden_wish_rests_without_getting_lost() {
        let lib = Lib::new("hidden", 20);
        lib.creator(4, r#"["nsfw"]"#);
        let secret = lib.picture(4, "s.jpg", b"secret");
        for i in 0..4 {
            lib.wish(&lib.dir.join(format!("{i:04}.jpg")).to_string_lossy());
        }
        lib.wish(&secret);
        lib.conn.execute("UPDATE holo_state SET misses = 299, extra = 3", []).unwrap();
        let s = status(&lib.conn, 100, true, Path::new("K")).unwrap();
        assert_eq!((s.wishes.len(), s.resting_slots.len()), (4, 1));
        assert!(!s.wishes.iter().any(|w| w.path == secret));
        let pack = open_pack(&lib.conn, None, 100, 0, true, None, &mut rng(2)).unwrap();
        if pack.cards.iter().all(|c| !c.wish) {
            assert_eq!(lib.misses(), 299);
        }
        assert!(wishes(&lib.conn).unwrap().iter().any(|w| w.1 == secret));
    }

    #[test]
    fn the_foils_come_as_often_as_they_should() {
        let mut rng = rng(11);
        let mut n: HashMap<&str, f64> = HashMap::new();
        for _ in 0..200_000 {
            *n.entry(draw_foil(&[], None, &mut rng)).or_default() += 100.0 / 200_000.0;
        }
        assert!((n[RAINBOW] - 85.0).abs() < 0.5, "{n:?}");
        assert!((n[GOLD] - 1.0).abs() < 0.15, "{n:?}");
        assert!(RARE.iter().all(|f| (n[f] - 3.5).abs() < 0.25), "{n:?}");
        // a theme only moves the shares of the theme foils: a third instead of a quarter
        for theme in ["iridescent", "cyberpunk", "sakura", "corruptruby"] {
            let own = theme_foil(theme).unwrap();
            let mut n: HashMap<&str, f64> = HashMap::new();
            for _ in 0..200_000 {
                *n.entry(draw_foil(&[], Some(own), &mut rng)).or_default() += 100.0 / 200_000.0;
            }
            assert!((n[RAINBOW] - 85.0).abs() < 0.5 && (n[GOLD] - 1.0).abs() < 0.15, "{n:?}");
            assert!(RARE.iter().all(|f| (n[f] - if *f == own { 14.0 / 3.0 } else { 28.0 / 9.0 }).abs() < 0.25), "{n:?}");
        }
        assert_eq!(theme_foil("rose"), None);
        // a second time: never one it has, gold stays rare until it's the last
        let has = |f: &[&str]| f.iter().map(|f| f.to_string()).collect::<Vec<_>>();
        let two = has(&[RAINBOW, "neon"]);
        let mut gold = 0;
        for _ in 0..50_000 {
            let f = draw_foil(&two, Some("neon"), &mut rng);
            assert!(f != RAINBOW && f != "neon");
            gold += (f == GOLD) as i32;
        }
        assert!((400..600).contains(&gold), "{gold}");
        let rares = has(&["pearl", "neon", "blossoms", "embers", GOLD]);
        let most = has(&["pearl", "neon", "blossoms", "embers", RAINBOW]);
        assert!((0..500).all(|_| draw_foil(&rares, None, &mut rng) == RAINBOW && draw_foil(&most, None, &mut rng) == GOLD));
    }

    #[test]
    fn a_card_comes_again_until_it_has_every_foil() {
        let lib = Lib::new("again", 7);
        lib.packs(200);
        let mut rng = rng(21);
        let mut foils: HashMap<String, Vec<String>> = HashMap::new();
        let mut packs = 0;
        loop {
            let pack = match lib.open(&mut rng) {
                Ok(p) => p,
                Err(e) => break assert_eq!(e, No::Cards),
            };
            packs += 1;
            // closed in the middle: the same pack again
            assert_eq!(lib.status(100).pending, [pack.clone()]);
            let mut here = HashSet::new();
            for c in &pack.cards {
                assert!(here.insert(c.id.clone()), "twice in one pack");
                let had = foils.entry(c.id.clone()).or_default();
                assert_eq!(c.again, !had.is_empty());
                assert!(!had.contains(&c.foil), "the same foil again");
                had.push(c.foil.clone());
                assert_eq!(&c.foils, had);
            }
            revealed(&lib.conn, pack.id).unwrap();
            revealed(&lib.conn, pack.id).unwrap();
            for c in mine(&lib.conn, false).unwrap() {
                assert_eq!(foils[&c.id], c.foils);
                assert!(c.foils.contains(&c.foil));
            }
        }
        // every picture in every foil, each once, and still one card and place per picture
        assert_eq!(foils.len(), 7);
        assert!(foils.values().all(|f| f.len() == 6));
        assert!(packs >= 9, "{packs}");
        let s = lib.status(100);
        assert_eq!((s.pulled, s.total, s.opened), (7, 7, packs));
        assert_eq!(mine(&lib.conn, false).unwrap().len(), 7);
        // gold shows once it's there
        assert!(mine(&lib.conn, false).unwrap().iter().all(|c| c.foil == GOLD));
    }

    #[test]
    fn new_cards_are_likelier_than_ones_that_come_again() {
        assert_eq!(new_chance(50, 50), 0.6);
        assert_eq!((new_chance(0, 9), new_chance(9, 0)), (0.0, 1.0));
        // never less than 60 %, and with many new ones left it's more
        assert_eq!(new_chance(1, 5000), 0.6);
        assert!((new_chance(900, 100) - 0.931).abs() < 0.001);

        // as many new ones as pulled ones, a card each time from the same state
        let lib = Lib::new("likelier", 20);
        lib.packs(99);
        let mut rng = rng(8);
        while lib.status(100).pulled < 20 {
            let p = lib.open(&mut rng).unwrap();
            revealed(&lib.conn, p.id).unwrap();
        }
        lib.conn.execute_batch("UPDATE holo_cards SET foil = 'prism', foils = 'prism'; DELETE FROM holo_again;").unwrap();
        for i in 0..20 {
            lib.picture(1, &format!("new{i}.jpg"), format!("new {i}").as_bytes());
        }
        let n = pool(&lib.conn, &library(&lib.conn).unwrap(), false).unwrap();
        assert_eq!((n.left.len(), n.again.len()), (20, 20));
        lib.conn.execute_batch("CREATE TEMP TABLE c AS SELECT * FROM holo_cards; CREATE TEMP TABLE p AS SELECT * FROM holo_packs;").unwrap();
        let mut new = 0;
        for _ in 0..400 {
            lib.packs(1);
            new += lib.open(&mut rng).unwrap().cards.iter().filter(|c| !c.again).count();
            lib.conn
                .execute_batch(
                    "DELETE FROM holo_again; DELETE FROM holo_cards; DELETE FROM holo_packs;
                     INSERT INTO holo_packs SELECT * FROM p; INSERT INTO holo_cards SELECT * FROM c;",
                )
                .unwrap();
        }
        assert!((1130..1270).contains(&new), "{new} of 2000");
    }

    #[test]
    fn two_packs_at_once_share_no_card() {
        let lib = Lib::new("two", 14);
        lib.packs(20);
        let mut rng = rng(6);
        for _ in 0..4 {
            let (a, b) = (lib.open(&mut rng).unwrap(), lib.open(&mut rng).unwrap());
            let ids: HashSet<&String> = a.cards.iter().chain(&b.cards).map(|c| &c.id).collect();
            assert_eq!(ids.len(), a.cards.len() + b.cards.len());
            // closed in the middle: both are still there
            assert_eq!(lib.status(100).pending, [a.clone(), b.clone()]);
            revealed(&lib.conn, a.id).unwrap();
            assert_eq!(lib.status(100).pending, [b.clone()]);
            revealed(&lib.conn, b.id).unwrap();
        }
    }

    #[test]
    fn a_second_foil_is_there_when_the_pack_is_turned_over() {
        let lib = Lib::new("second", 1);
        lib.packs(9);
        let mut rng = rng(2);
        let first = lib.open(&mut rng).unwrap();
        // still face down: it can't come again yet
        assert_eq!(lib.open(&mut rng), Err(No::Cards));
        revealed(&lib.conn, first.id).unwrap();
        let id = first.cards[0].id.clone();
        lib.conn.execute("UPDATE holo_cards SET foil = 'prism', foils = 'prism'", []).unwrap();
        lib.conn.execute("UPDATE holo_state SET polish = 9", []).unwrap();
        let again = lib.open(&mut rng).unwrap();
        let new = again.cards[0].foil.clone();
        assert_eq!((again.cards.len(), again.cards[0].id == id, again.cards[0].again), (1, true, true));
        assert_eq!(foils_of(&lib.conn, &id).unwrap(), [RAINBOW]);
        assert_eq!(lib.open(&mut rng), Err(No::Cards));
        // a polish meanwhile gives another one
        for _ in 0..4 {
            assert_ne!(polish(&lib.conn, &id, &mut rng).unwrap(), new);
        }
        assert!(polish(&lib.conn, &id, &mut rng).is_err());
        revealed(&lib.conn, again.id).unwrap();
        assert_eq!(foils_of(&lib.conn, &id).unwrap().len(), 6);
        // the shown foil stays unless the new one is rarer
        for (shown, new, then) in [("prism", "neon", "neon"), ("neon", "prism", "neon"), ("neon", "pearl", "neon"), (GOLD, "neon", GOLD), ("pearl", GOLD, GOLD)] {
            lib.conn.execute("UPDATE holo_cards SET foil = ?1, foils = ?1", params![shown]).unwrap();
            lib.conn.execute("UPDATE holo_packs SET revealed = 0 WHERE id = ?1", params![again.id]).unwrap();
            lib.conn.execute("UPDATE holo_again SET foil = ?1", params![new]).unwrap();
            revealed(&lib.conn, again.id).unwrap();
            assert_eq!(mine(&lib.conn, false).unwrap()[0].foil, then, "{shown} + {new}");
        }
    }

    #[test]
    fn a_polish_never_gives_a_foil_the_card_has() {
        let lib = Lib::new("polish", 5);
        lib.packs(1);
        let mut rng = rng(4);
        let card = lib.open(&mut rng).unwrap().cards[0].id.clone();
        lib.conn.execute("UPDATE holo_state SET polish = 6", []).unwrap();
        for n in 2..=6 {
            let before = foils_of(&lib.conn, &card).unwrap();
            let new = polish(&lib.conn, &card, &mut rng).unwrap();
            assert!(!before.contains(&new));
            assert_eq!(foils_of(&lib.conn, &card).unwrap().len(), n);
            // it shows, and the old ones are still there to pick
            assert!(show_foil(&lib.conn, &card, &before[0]).is_ok());
        }
        // all six: refused, and no polish is lost
        assert!(polish(&lib.conn, &card, &mut rng).is_err());
        assert_eq!(lib.status(100).polish, 1);
        // only gold missing: gold for sure
        lib.conn.execute("UPDATE holo_cards SET foil = 'neon', foils = 'neon,prism,pearl,embers,blossoms'", []).unwrap();
        assert!(show_foil(&lib.conn, &card, GOLD).is_err(), "not its own");
        assert_eq!(polish(&lib.conn, &card, &mut rng).unwrap(), GOLD);
        // the list and what shines know all its foils
        lib.conn.execute("UPDATE holo_packs SET revealed = 1", []).unwrap();
        let own = mine(&lib.conn, false).unwrap().into_iter().find(|c| c.id == card).unwrap();
        assert_eq!((own.foils.len(), own.foil.as_str()), (6, GOLD));
        let lit = shining(&lib.conn, Path::new("K")).unwrap().into_iter().find(|s| s.card == card).unwrap();
        assert_eq!((lit.foils, lit.foil), (own.foils, own.foil));
        assert!(polish(&lib.conn, "x", &mut rng).is_err());
    }

    #[test]
    fn every_fiftieth_pack_has_a_polish() {
        let lib = Lib::new("fiftieth", 520);
        lib.packs(100);
        let mut rng = rng(6);
        let found: Vec<i64> = (0..100).map(|_| lib.open(&mut rng).unwrap().polish).collect();
        assert!(found[49] >= 1 && found[99] >= 1, "{found:?}");
        // hardly any besides them (500 cards, 0.1 % each)
        assert!(found.iter().sum::<i64>() <= 5, "{found:?}");
        assert_eq!(lib.status(100).polish, 1 + found.iter().sum::<i64>());
    }

    #[test]
    fn a_pack_is_stored_before_anyone_sees_it() {
        let lib = Lib::new("pending", 30);
        lib.packs(2);
        let mut rng = rng(7);
        let first = lib.open(&mut rng).unwrap();
        lib.open(&mut rng).unwrap();
        // closed in the middle: the same pack again, and it doesn't shine before
        assert_eq!(lib.status(100).pending[0], first);
        assert!(shining(&lib.conn, Path::new("covers")).unwrap().is_empty());
        revealed(&lib.conn, first.id).unwrap();
        assert_eq!(shining(&lib.conn, Path::new("covers")).unwrap().len(), 5);
        assert!(lib.status(100).pending.iter().all(|p| p.id != first.id));
        assert_eq!(first.cards[0].creator.as_deref(), Some("Nora 1"));
        assert_eq!(first.cards[0].title.as_deref(), Some("t"));
    }

    #[test]
    fn files_that_are_gone_dont_hold_up_the_search_for_copies() {
        let mut lib = Lib::new("holdup", 0);
        for n in 0..5 {
            let p = lib.picture(1, &format!("a/{n}.png"), b"soon gone");
            std::fs::remove_file(p).unwrap();
        }
        let (a, b) = (lib.picture(1, "x/a.png", b"the same"), lib.picture(1, "y/b.png", b"the same"));
        let db = std::sync::Mutex::new(std::mem::replace(&mut lib.conn, Connection::open_in_memory().unwrap()));
        assert_eq!(note_twins(&db, None, 3), 2);
        assert_eq!(note_twins(&db, None, 3), 0);
        let twins = twins(&db.into_inner().unwrap()).unwrap();
        assert_eq!(twins[&a], twins[&b]);
    }

    #[test]
    fn the_album_has_a_place_for_every_picture() {
        let lib = Lib::new("album", 3);
        lib.creator(2, r#"["nsfw"]"#);
        let a = lib.picture(1, "x/a.png", b"the same file");
        let b = lib.picture(2, "y/b.png", b"the same file");
        let c = lib.picture(2, "y/c.png", b"another");
        lib.note_twins();
        // the copy and a crop are covers: so is the first one's place
        lib.conn.execute("UPDATE rewards SET cover_image = ?1 WHERE id = 2", params![b]).unwrap();
        lib.conn.execute("INSERT INTO cover_crops VALUES('crop.jpg', ?1)", params![c]).unwrap();
        lib.conn.execute("UPDATE artists SET preview_image = 'K/crop.jpg' WHERE id = 2", []).unwrap();
        let page = |creator, covers, covers_pulled, total, pulled| AlbumPage { creator, covers, covers_pulled, total, pulled };
        assert_eq!(album(&lib.conn, false).unwrap(), [page(1, 1, 0, 4, 0), page(2, 1, 0, 1, 0)]);
        // in SFW mode the page is gone, and what it shows is no cover anymore
        assert_eq!(album(&lib.conn, true).unwrap(), [page(1, 0, 0, 4, 0)]);

        assert_eq!(wish(&lib.conn, None, "K/crop.jpg", Some(3), false), Ok(3), "a crop stands for its original");
        assert_eq!(lib.status(100).wishes[0].path, c);
        assert_eq!(lib.status(100).wishes[0].also, [Path::new("K").join("crop.jpg").to_string_lossy()]);
        assert_eq!(lib.status(100).wishes[0].creator.as_deref(), Some("Nora 2"));
        let places = album_page(&lib.conn, 2, false).unwrap();
        assert_eq!((places.len(), &places[0].path, places[0].cover, places[0].wish), (1, &c, true, Some(3)));

        // face down it isn't in the album, turned over it is
        let pack = lib.open(&mut rng(1)).unwrap();
        assert_eq!(pack.cards.len(), 5);
        assert_eq!(album(&lib.conn, false).unwrap()[0].pulled, 0);
        revealed(&lib.conn, pack.id).unwrap();
        assert_eq!(album(&lib.conn, false).unwrap(), [page(1, 1, 1, 4, 4), page(2, 1, 1, 1, 1)]);
        let places = album_page(&lib.conn, 1, false).unwrap();
        assert!(places.iter().all(|p| p.card.is_some()));
        assert_eq!(places.iter().filter(|p| p.cover).map(|p| &p.path).collect::<Vec<_>>(), [&a]);
    }

    #[test]
    fn a_pack_with_hidden_pictures_waits_for_them() {
        let lib = Lib::new("waits", 0);
        lib.creator(4, r#"["nsfw"]"#);
        lib.picture(4, "s.jpg", b"secret");
        lib.packs(1);
        let pack = lib.open(&mut rng(1)).unwrap();
        assert_eq!(status(&lib.conn, 100, true, Path::new("K")).unwrap().pending, []);
        assert_eq!(status(&lib.conn, 100, false, Path::new("K")).unwrap().pending, [pack]);
    }

    #[test]
    fn a_card_follows_its_picture() {
        let lib = Lib::new("follow", 0);
        let old = lib.picture(1, r"set\a.jpg", b"one picture");
        lib.packs(1);
        let id = lib.open(&mut rng(1)).unwrap().cards[0].id.clone();
        let at = || -> (String, String) {
            lib.conn.query_row("SELECT id, file_path FROM holo_cards", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
        };
        // renamed in MiColl: the path goes along
        let dir = lib.dir.to_string_lossy().into_owned();
        crate::db::relink_folder(&lib.conn, &format!(r"{dir}\set"), &format!(r"{dir}\other")).unwrap();
        std::fs::rename(lib.dir.join("set"), lib.dir.join("other")).unwrap();
        let moved = format!(r"{dir}\other\a.jpg");
        assert_ne!(moved, old);
        assert_eq!(at(), (id.clone(), moved.clone()));
        // moved in the Explorer: found by its fingerprint
        std::fs::create_dir_all(lib.dir.join("third")).unwrap();
        let third = format!(r"{dir}\third\b.jpg");
        std::fs::rename(&moved, &third).unwrap();
        lib.list(1, &third);
        assert_eq!(rejoin(&lib.conn, None).unwrap(), 1);
        assert_eq!(at(), (id.clone(), third.clone()));
        // deleted: out of the album, but still known ...
        lib.conn.execute("UPDATE holo_packs SET revealed = 1", []).unwrap();
        lib.unlist(&third);
        lib.unlist(&moved);
        std::fs::remove_file(&third).unwrap();
        assert_eq!(rejoin(&lib.conn, None).unwrap(), 0);
        assert!(shining(&lib.conn, Path::new("covers")).unwrap().is_empty());
        // ... and there again as soon as the picture is
        let back = lib.picture(1, r"new\c.jpg", b"one picture");
        assert_eq!(rejoin(&lib.conn, None).unwrap(), 1);
        assert_eq!(at(), (id, back.clone()));
        assert_eq!(shining(&lib.conn, Path::new("covers")).unwrap()[0].path, back);
    }

    #[test]
    fn versions_and_cropped_covers_shine_with_their_picture() {
        let lib = Lib::new("shine", 1);
        let pic = lib.dir.join("0000.jpg").to_string_lossy().into_owned();
        lib.conn
            .execute("INSERT INTO image_versions(orig_path, file_path) VALUES(?1, 'C:\\v\\1.jpg')", params![pic])
            .unwrap();
        let covers = Path::new(r"C:\covers");
        crate::crops::made(&lib.conn, &covers.join("cover_1.jpg"), &pic).unwrap();
        // cut from the edited version: still the picture's
        crate::crops::made(&lib.conn, &covers.join("cover_2.jpg"), r"C:\v\1.jpg").unwrap();
        lib.packs(1);
        let pack = lib.open(&mut rng(1)).unwrap();
        revealed(&lib.conn, pack.id).unwrap();
        let shining: Vec<String> = shining(&lib.conn, covers).unwrap().into_iter().map(|s| s.path).collect();
        for p in [&pic, r"C:\v\1.jpg", r"C:\covers\cover_1.jpg", r"C:\covers\cover_2.jpg"] {
            assert!(shining.iter().any(|s| s == p), "{p} doesn't shine");
        }
    }

    #[test]
    fn only_portrait_pictures_when_asked() {
        let lib = Lib::new("upright", 0);
        let png = |w, h, shade: u8| {
            let mut b = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_pixel(w, h, image::Rgb([shade, 0, 0])).write_to(&mut b, image::ImageFormat::Png).unwrap();
            b.into_inner()
        };
        let had = lib.picture(1, "had.png", &png(30, 20, 1));
        lib.packs(9);
        let mut rng = rng(3);
        // a landscape one pulled before, and one still face down
        let first = lib.open(&mut rng).unwrap();
        revealed(&lib.conn, first.id).unwrap();
        let down = lib.picture(1, "down.png", &png(31, 20, 2));
        lib.conn.execute("UPDATE holo_cards SET foils = 'prism,pearl,neon,blossoms,embers,gold'", []).unwrap();
        let waiting = lib.open(&mut rng).unwrap();
        assert_eq!(waiting.cards[0].path, down);
        lib.conn.execute("UPDATE holo_cards SET foil = 'prism', foils = 'prism' WHERE file_path = ?1", params![had]).unwrap();

        let tall = lib.picture(1, "tall.png", &png(20, 30, 3));
        let square = lib.picture(1, "square.png", &png(20, 20, 4));
        let wide = lib.picture(1, "wide.png", &png(30, 20, 5));
        lib.wish(&wide);
        set_upright(&lib.conn, true).unwrap();
        // not known yet: it's found out when it's drawn or wished
        assert_eq!(lib.status(100).total, 5);
        unwish(&lib.conn, 0).unwrap();
        assert_eq!(wish(&lib.conn, None, &wide, None, false).unwrap_err(), "wish-wide");
        assert_eq!(wish(&lib.conn, None, &had, None, false).unwrap_err(), "wish-wide");
        assert_eq!(lib.status(100).total, 4);
        // the pack that waits is still there, what was pulled too
        assert_eq!(lib.status(100).pending, [waiting.clone()]);
        assert_eq!(mine(&lib.conn, false).unwrap().len(), 1);
        let mut drawn: Vec<String> = lib.open(&mut rng).unwrap().cards.into_iter().map(|c| c.path).collect();
        drawn.sort();
        assert_eq!(drawn, [square, tall.clone()]);
        lib.conn.execute("UPDATE holo_packs SET revealed = 1", []).unwrap();
        for _ in 0..3 {
            let p = lib.open(&mut rng).unwrap();
            revealed(&lib.conn, p.id).unwrap();
            assert!(p.cards.iter().all(|c| c.path != had && c.path != down && c.path != wide), "a landscape one again");
        }
        assert_eq!(album(&lib.conn, false).unwrap()[0].total, 4);
        // off: everything is in it again
        set_upright(&lib.conn, false).unwrap();
        assert_eq!(lib.status(100).total, 5);
        assert!(lib.open(&mut rng).unwrap().cards.iter().any(|c| c.path == wide));
    }

    #[test]
    fn only_the_creator_types_asked_for() {
        let lib = Lib::new("types", 0);
        let kind = |id: i64, kind: &str| {
            lib.creator(id, "[]");
            lib.conn.execute("UPDATE artists SET kind = ?2 WHERE id = ?1", params![id, kind]).unwrap();
            (0..3).map(|i| lib.picture(id, &format!("{id}_{i}.jpg"), format!("{id} {i}").as_bytes())).collect::<Vec<_>>()
        };
        let (cos, both, model) = (kind(2, "Cosplayer"), kind(3, "Cosplayer,Model"), kind(4, "Model"));
        let old = kind(5, "Artist-Animator");
        let plain = lib.picture(1, "plain.jpg", b"no type");
        // the same file at a cosplayer (there twice) and at one who is left out
        lib.picture(4, "copy_a.jpg", b"a copy");
        let copy = lib.picture(2, "copy_b.jpg", b"a copy");
        lib.picture(2, "copy_c.jpg", b"a copy");
        lib.note_twins();
        let only = |t: &[&str]| set_types(&lib.conn, &t.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
        let can = || {
            let mut p = pool(&lib.conn, &library(&lib.conn).unwrap(), false).unwrap().left;
            p.sort();
            p
        };
        let all = |of: &[&[String]]| {
            let mut p = of.concat();
            p.sort();
            p
        };
        let copies = [copy];
        assert_eq!(can().len(), 14);
        only(&["Cosplayer"]);
        assert_eq!(can(), all(&[&cos, &both, &copies]));
        only(&["Model", "Cosplayer", "Nonsense"]);
        assert_eq!(can().len(), 10);
        only(&["Artist"]);
        assert_eq!(can(), all(&[&old]));
        only(&["none"]);
        assert_eq!(can(), [plain]);

        // the album and the daily packs stay as they are
        let s = lib.status(100);
        assert_eq!((s.total, s.pictures, s.only_types), (14, 14, vec!["none"]));
        let counts: Vec<(&str, usize)> = s.types.iter().map(|t| (t.kind.as_str(), t.pictures)).collect();
        assert_eq!(counts, [("Artist", 3), ("Cosplayer", 7), ("Model", 7), ("none", 1)]);

        // a wish of another type rests and comes back
        only(&[]);
        lib.wish(&model[0]);
        lib.wish(&cos[0]);
        only(&["Cosplayer"]);
        let s = lib.status(100);
        assert_eq!((s.wishes.len(), s.resting_slots), (1, vec![0]));
        assert_eq!(wish(&lib.conn, None, &model[1], None, false).unwrap_err(), "wish-type");

        // only they are drawn, also when their cards come again
        lib.packs(30);
        let mut rng = rng(5);
        for _ in 0..4 {
            let p = lib.open(&mut rng).unwrap();
            assert!(p.cards.iter().all(|c| cos.contains(&c.path) || both.contains(&c.path) || copies.contains(&c.path)));
            revealed(&lib.conn, p.id).unwrap();
        }
        // a pack that lies there can be turned over with another type picked
        let p = lib.open(&mut rng).unwrap();
        only(&["Artist"]);
        assert_eq!(lib.status(100).pending.iter().map(|x| x.id).collect::<Vec<_>>(), [p.id]);
        // nobody of that type: the pack stays
        only(&["Celeb"]);
        let had = lib.status(100).packs;
        assert!(matches!(lib.open(&mut rng), Err(No::Cards)));
        assert_eq!(lib.status(100).packs, had);
        only(&[]);
        assert_eq!(lib.status(100).wishes.len(), 2);
    }

    #[test]
    fn the_shapes_are_noted_once() {
        let mut lib = Lib::new("shapes", 0);
        let png = |w, h| {
            let mut b = std::io::Cursor::new(Vec::new());
            image::RgbImage::new(w, h).write_to(&mut b, image::ImageFormat::Png).unwrap();
            b.into_inner()
        };
        let wide = lib.picture(1, "a.png", &png(30, 20));
        lib.picture(1, "b.png", &png(20, 30));
        lib.picture(1, "c.avif", b"can't be told");
        let gone = lib.picture(1, "gone.png", &png(30, 20));
        std::fs::remove_file(gone).unwrap();
        let db = std::sync::Mutex::new(std::mem::replace(&mut lib.conn, Connection::open_in_memory().unwrap()));
        let told = std::cell::Cell::new(0);
        let note = || note_shapes(&db, &lib.dir.join("thumbs"), None, || told.set(told.get() + 1));
        note();
        assert_eq!(told.get(), 0, "it's off");
        set_upright(&db.lock().unwrap(), true).unwrap();
        note();
        note();
        assert_eq!(told.get(), 1);
        let conn = db.lock().unwrap();
        assert_eq!(super::wide(&conn).unwrap().into_iter().collect::<Vec<_>>(), [wide]);
        assert_eq!(unknown_shapes(&conn).unwrap().len(), 1, "only the one that's gone");
    }

    #[test]
    fn a_big_library_is_quick() {
        let lib = Lib::new("big", 1);
        let tx = lib.conn.unchecked_transaction().unwrap();
        for i in 0..60_000 {
            tx.execute(
                "INSERT INTO images(reward_id, file_path, size) VALUES(1, ?1, ?2)",
                params![lib.dir.join(format!("many/{i}.jpg")).to_string_lossy(), i],
            )
            .unwrap();
        }
        tx.execute("INSERT INTO holo_shapes SELECT file_path, size, id % 2 FROM images", []).unwrap();
        set_upright(&tx, true).unwrap();
        tx.commit().unwrap();
        assert!(lib.status(100).total <= 30_001);
        set_upright(&lib.conn, false).unwrap();
        let t = std::time::Instant::now();
        assert_eq!(lib.status(100).total, 60_001);
        eprintln!("status over 60000 pictures: {:?}", t.elapsed());
        assert!(t.elapsed().as_secs() < 3);
    }
}
