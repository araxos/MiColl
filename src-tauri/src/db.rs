//! SQLite database for MiColl.
//! The folders on disk are the truth for files, the database stores how MiColl
//! reads them (artist/period/reward, status, previews, settings). Files are never moved
//! here.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub type Db = std::sync::Mutex<Connection>;

/// Locking the DB. A command that panics while holding the lock poisons the mutex, and
/// a plain `lock()` would then fail every later command until MiColl restarts. The
/// connection itself is still fine (an open transaction rolls back on unwind), so take
/// it back like the indexer does.
pub trait DbLock {
    fn conn(&self) -> std::sync::MutexGuard<'_, Connection>;
}

impl DbLock for Db {
    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Root {
    pub id: i64,
    pub path: String,
    pub label: Option<String>,
    pub default_platform: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ImageItem {
    pub id: i64,
    /// Path of the ORIGINAL file (key for versions/favourites and all file actions).
    pub file_path: String,
    /// The path that's shown: the active version if one is selected, else the original.
    pub display_path: String,
    /// Number of edit versions (0 = only the original).
    pub version_count: i64,
    /// True when the original is shown.
    pub on_original: bool,
    pub rel_name: String,
    /// Marked as favourite wallpaper (saved by path in wallpaper_favs, survives
    /// re-indexing).
    pub fav_wallpaper: bool,
    /// In the "Favourites" collection (images and videos, saved by path in favorites).
    pub favorite: bool,
    /// Ids of the user collections this file is in. Empty in the light get_library load.
    pub collections: Vec<i64>,
}

/// One user collection (the "+" tabs on a creator page). Global.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRow {
    pub id: i64,
    pub name: String,
}

/// Another creator credited on a reward (collab).
#[derive(Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CollabRef {
    pub artist_id: i64,
    pub artist_name: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Reward {
    pub id: i64,
    pub title: String,
    pub category: Option<String>,
    pub folder_path: String,
    pub cover_image: Option<String>,
    /// True if the user picked the cover (the indexer sets cover_image by itself).
    /// Needed for "Reset cover".
    pub cover_custom: bool,
    pub status: String,
    /// True if the files are directly in the month folder (a "root" reward).
    pub is_root: bool,
    /// An extra (sketches, PSDs, wallpapers) next to the real rewards.
    /// Still in the month, but not used for the card mosaic.
    pub is_extra: bool,
    /// Only part of the release is in the folder (marked by the user, a badge on the tile).
    pub is_partial: bool,
    /// The creator's tier it came with ("2", "Gold" …), the user's mark. None = not set.
    /// Like is_partial a rescan keeps it. Loaded as the month's tier when the reward has
    /// none of its own (tier_inherited then says so).
    pub tier: Option<String>,
    /// The tier shown is the month's (the reward has no own one).
    pub tier_inherited: bool,
    /// How the user got it: "free", "paid" or "leaked" (the user's mark). Loaded as the
    /// month's when the reward has none of its own (access_inherited then says so).
    pub access: Option<String>,
    pub access_inherited: bool,
    /// The user's notes ("Tier 3, bonus PSD still missing"). A rescan keeps them.
    pub notes: Option<String>,
    /// A short note shown on the card under the tier ("Bonus PSD"), CARD_NOTE_MAX long.
    pub card_note: Option<String>,
    /// The user's tags ("2B", "Bunny", "Halloween"), to find rewards across creators.
    /// Stored as a JSON array in rewards.tags, a rescan keeps them.
    pub tags: Vec<String>,
    /// Number of media files (from a column, so the dashboard doesn't need image rows).
    pub image_count: i64,
    /// MiSD: queued for the next move.
    pub sd_marked: bool,
    /// MiSD: disk label if the reward is on the external disk.
    pub sd_volume: Option<String>,
    /// MiSD: queued for the next backup.
    pub sd_backup_marked: bool,
    /// MiSD: disk label if a backup copy exists (the local files stay).
    /// Unlike sd_volume this doesn't restrict anything.
    pub sd_backup: Option<String>,
    /// MiSD: date of the backup (YYYY-MM-DD) for the tooltip.
    pub sd_backup_at: Option<String>,
    /// Added but never opened -> "new" badge. Set on insert, cleared when the viewer
    /// opens it, a rescan never sets it again.
    pub fresh: bool,
    /// Is it on the wishlist and who owns the row:
    ///
    /// | value | meaning |
    /// |---|---|
    /// | 0 | not wished |
    /// | 1 | wished, the row only exists because of the wish |
    /// | 2 | wished, but the row was already there (a template lists it) |
    ///
    /// Template placeholders aren't wishes. A row we created can be deleted,
    /// a template's row can only lose the flag.
    pub wished: i64,
    /// Only on a BORROWED copy in a collaborator's tree: the real owner.
    /// None on the real row. Borrowed = view only, never counted, edited or deleted.
    pub collab_from: Option<CollabRef>,
    /// All creators this reward is credited to (on the real row and the borrowed copy).
    pub collab_with: Vec<CollabRef>,
    /// All images. Empty in the light get_library load, loaded per artist with
    /// artist_images.
    pub images: Vec<ImageItem>,
}

/// Images of one reward (from artist_images).
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RewardImages {
    pub reward_id: i64,
    pub images: Vec<ImageItem>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Period {
    pub id: i64,
    pub platform: Option<String>,
    pub year: Option<i64>,
    pub month: Option<i64>,
    /// Drop number for numbered periods ("#51"). None otherwise.
    pub number: Option<i64>,
    /// The year's name in the custom style ("Summer"). None for a real year.
    pub year_name: Option<String>,
    /// Where the custom style's drag put the year and this card. None = not dragged yet,
    /// those follow in the order they were made.
    pub year_pos: Option<i64>,
    pub month_pos: Option<i64>,
    /// How many months this period covers (1 = normal). March+April = month=3, span=2.
    pub span: i64,
    pub label: String,
    pub folder_path: String,
    pub needs_review: bool,
    /// The artist took a break this month (shown as "Break", not counted).
    /// A _SKIPPED.txt marker on disk.
    pub skipped: bool,
    /// Verified by an applied template that contains this period.
    pub verified: bool,
    /// Preview picked for this month (None -> first reward cover).
    pub preview_image: Option<String>,
    /// Official count from a template (None = not tracked, the frontend uses the indexed
    /// count).
    pub official_total: Option<i64>,
    /// Always open the reward overview on click (set at import, "Open as folder cards").
    pub open_as_cards: bool,
    /// The month's tier: every reward in it without its own tier has this one.
    pub tier: Option<String>,
    /// The month's free / paid / leaked mark, for its rewards without their own.
    pub access: Option<String>,
    /// Private notes on the month card (like a reward's).
    pub notes: Option<String>,
    /// A fake period that only holds borrowed collab rewards (negative id, no DB row).
    /// Never pass it to a command that takes a period_id.
    pub collab_only: bool,
    pub rewards: Vec<Reward>,
}

/// Release style of one platform (see Artist::platform_styles).
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PlatformStyle {
    pub platform: String,
    pub style: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Artist {
    pub id: i64,
    pub name: String,
    pub preview_image: Option<String>,
    pub no_dates: bool,
    /// Platforms of this artist without dates (override or the artist default).
    pub no_dates_platforms: Vec<String>,
    /// How the creator releases: "monthly" | "numbered" | "none" | "custom" (no_dates = "none").
    pub release_style: String,
    /// Release style per platform (override or the artist default).
    pub platform_styles: Vec<PlatformStyle>,
    /// Class: "heart" | "star" | "diamond" | "eye" | "new" | None.
    pub tag: Option<String>,
    /// JSON array of tags.
    pub tags: Option<String>,
    /// JSON array of other names (search finds them too).
    pub aliases: Option<String>,
    /// JSON array of the creator's tiers (the list in Details; tiers set on rewards are
    /// added to it).
    pub tier_list: Option<String>,
    /// JSON array of {label, url} links.
    pub links: Option<String>,
    /// User notes.
    pub notes: Option<String>,
    /// Creator type, comma separated (options in src/lib/creatorTypes.tsx, not checked
    /// here).
    pub kind: Option<String>,
    /// When the content was last changed (ISO string, sorted as text).
    pub updated_at: Option<String>,
    /// Name of the applied template, if any.
    pub template_source: Option<String>,
    /// True only for official templates -> "Verified" badge.
    pub template_verified: bool,
    /// "Wallpaper favourites" is on for this artist.
    pub wallpaper_fav: bool,
    /// Hidden from the dashboard. Nothing is deleted, search and "show hidden" still find
    /// it.
    pub hidden: bool,
    /// In the graveyard: off the dashboard, only shown by the graveyard button. Nothing is
    /// deleted.
    pub graveyard: bool,
    pub periods: Vec<Period>,
}

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    // never wait forever on a lock, an error is better than a frozen window
    let _ = conn.busy_timeout(std::time::Duration::from_secs(15));
    // fold the WAL into the db file on open. Before this the WAL was never checkpointed
    // and a crash lost all artist data on 2026-07-02.
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    // auto checkpoint when the WAL gets bigger than this (~2 MB). Big changes also
    // call checkpoint() right away.
    let _ = conn.pragma_update(None, "wal_autocheckpoint", 512);
    conn.pragma_update(None, "foreign_keys", "ON")?;
    migrate(&conn)?;
    Ok(conn)
}

/// Fold the WAL into the db file and truncate it. Call after big changes so they're
/// safe on disk right away. Best effort, a busy checkpoint is skipped.
pub fn checkpoint(conn: &Connection) {
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
}

/// Copy the database (db + WAL, BEFORE it's opened) into <data>/backups/, once
/// per day, keeping the newest BACKUP_KEEP. Never blocks startup.
///
/// How many daily backups are kept (7 = one week).
pub const BACKUP_KEEP: usize = 7;

pub fn backup_rotate(data_dir: &Path) -> std::io::Result<()> {
    let db = data_dir.join("micoll.db");
    if !db.is_file() {
        return Ok(()); // first launch — nothing to back up yet
    }
    // a damaged db must not push the good backups out, so nothing is copied or deleted
    // until it passes the check (read-only, the WAL isn't folded yet)
    let checked = Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| e.to_string())
        .and_then(|c| quick_check(&c));
    if let Err(e) = checked {
        return Err(std::io::Error::other(format!("the database failed its check ({e}), old backups kept")));
    }
    let dir = data_dir.join("backups");
    std::fs::create_dir_all(&dir)?;

    // one backup per day (the name sorts by date)
    let today = {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let days = secs / 86_400;
        // date from days since epoch (Howard Hinnant's algorithm)
        let z = days as i64 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = if m <= 2 { y + 1 } else { y };
        format!("{y:04}{m:02}{d:02}")
    };
    let dest = dir.join(format!("micoll-{today}.db"));
    if !dest.exists() {
        std::fs::copy(&db, &dest)?;
        let wal = data_dir.join("micoll.db-wal");
        let dest_wal = dir.join(format!("micoll-{today}.db-wal"));
        if wal.is_file() && std::fs::metadata(&wal).map(|m| m.len() > 0).unwrap_or(false) {
            let _ = std::fs::copy(&wal, &dest_wal);
        } else {
            let _ = std::fs::remove_file(&dest_wal); // stale sidecar from an older same-day copy
        }
    }

    // keep only the newest BACKUP_KEEP daily backups (with their WAL files), the
    // before-restore copies have their own limit
    let mut snaps: Vec<String> = std::fs::read_dir(&dir)?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| {
            n.strip_prefix("micoll-")
                .and_then(|s| s.strip_suffix(".db"))
                .is_some_and(|s| s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    snaps.sort();
    for old in snaps.iter().rev().skip(BACKUP_KEEP) {
        let _ = std::fs::remove_file(dir.join(old));
        let _ = std::fs::remove_file(dir.join(format!("{old}-wal")));
    }
    Ok(())
}

/// `PRAGMA quick_check`, Err with SQLite's first complaint.
pub fn quick_check(conn: &Connection) -> Result<(), String> {
    let first: String = conn
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if first == "ok" {
        Ok(())
    } else {
        Err(first)
    }
}

/// Copy made of the live db right before a restore: micoll-before-restore-<unix secs>.db.
pub const BEFORE_RESTORE_PREFIX: &str = "micoll-before-restore-";
/// How many of those are kept.
pub const BEFORE_RESTORE_KEEP: usize = 3;

fn sidecars(p: &Path) -> [std::path::PathBuf; 2] {
    let s = p.to_string_lossy();
    [format!("{s}-wal").into(), format!("{s}-shm").into()]
}

/// Put src_db (+ its WAL) in place of the live db at `path` and reopen it into `live`.
/// The backup is copied to a temp file next to the db, checked and folded there first, so
/// a bad backup or a failed copy never touches the live db. The live db is saved into
/// `keep_dir` as micoll-before-restore-….db before it's replaced, and put back if the
/// restored one won't open. Returns that copy's path.
pub fn restore_into(
    live: &mut Connection,
    path: &Path,
    src_db: &Path,
    src_wal: Option<&Path>,
    keep_dir: &Path,
) -> Result<std::path::PathBuf, String> {
    let tmp = path.with_file_name("micoll.db.restoring");
    let clear_tmp = || {
        let _ = std::fs::remove_file(&tmp);
        for f in sidecars(&tmp) {
            let _ = std::fs::remove_file(f);
        }
    };
    clear_tmp();
    let staged = (|| -> Result<(), String> {
        std::fs::copy(src_db, &tmp).map_err(|e| e.to_string())?;
        if let Some(w) = src_wal.filter(|w| w.is_file()) {
            std::fs::copy(w, &sidecars(&tmp)[0]).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(&tmp).map_err(|e| e.to_string())?;
        quick_check(&conn).map_err(|e| format!("That backup is damaged ({e}), nothing was changed."))?;
        // fold the WAL in, the temp file is then complete on its own
        conn.query_row("PRAGMA journal_mode=DELETE", [], |_| Ok(()))
            .map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(e) = staged {
        clear_tmp();
        return Err(e);
    }
    for f in sidecars(&tmp) {
        let _ = std::fs::remove_file(f);
    }

    // the safety copy, from the open connection so it has everything in the WAL too
    std::fs::create_dir_all(keep_dir).map_err(|e| e.to_string())?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let keep = keep_dir.join(format!("{BEFORE_RESTORE_PREFIX}{secs}.db"));
    let _ = std::fs::remove_file(&keep);
    let vacuumed = live
        .execute("VACUUM INTO ?1", rusqlite::params![keep.to_string_lossy()])
        .is_ok();
    checkpoint(live);

    // release the file locks (needed on Windows)
    drop(std::mem::replace(live, Connection::open_in_memory().map_err(|e| e.to_string())?));
    let reopen_old = |live: &mut Connection| {
        if let Ok(c) = open(path) {
            *live = c;
        }
    };
    if !vacuumed {
        // a damaged live db can fail VACUUM, take the raw files then
        let raw = std::fs::copy(path, &keep).map(|_| ()).and_then(|_| {
            let [wal, _] = sidecars(path);
            if wal.is_file() {
                std::fs::copy(&wal, &sidecars(&keep)[0])?;
            }
            Ok(())
        });
        if let Err(e) = raw {
            clear_tmp();
            reopen_old(live);
            return Err(format!("Couldn’t save a copy of the current library first ({e}), nothing was changed."));
        }
    }
    for f in sidecars(path) {
        let _ = std::fs::remove_file(f);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        clear_tmp();
        reopen_old(live);
        return Err(format!("Couldn’t put the backup in place ({e}), nothing was changed."));
    }
    match open(path) {
        Ok(c) => *live = c,
        Err(e) => {
            // back to how it was
            for f in sidecars(path) {
                let _ = std::fs::remove_file(f);
            }
            let _ = std::fs::copy(&keep, path);
            let [keep_wal, _] = sidecars(&keep);
            if keep_wal.is_file() {
                let _ = std::fs::copy(&keep_wal, &sidecars(path)[0]);
            }
            reopen_old(live);
            return Err(format!("The backup didn’t open ({e}), your library was put back."));
        }
    }

    // only the newest few before-restore copies
    let mut copies: Vec<(u64, String)> = std::fs::read_dir(keep_dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter_map(|n| {
                    let secs = n.strip_prefix(BEFORE_RESTORE_PREFIX)?.strip_suffix(".db")?.parse().ok()?;
                    Some((secs, n))
                })
                .collect()
        })
        .unwrap_or_default();
    copies.sort();
    for (_, old) in copies.iter().rev().skip(BEFORE_RESTORE_KEEP) {
        let _ = std::fs::remove_file(keep_dir.join(old));
        let _ = std::fs::remove_file(keep_dir.join(format!("{old}-wal")));
    }
    Ok(keep)
}

pub(crate) fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS settings (
            key   TEXT PRIMARY KEY,
            value TEXT
        );

        CREATE TABLE IF NOT EXISTS roots (
            id               INTEGER PRIMARY KEY,
            path             TEXT NOT NULL UNIQUE,
            label            TEXT,
            default_platform TEXT
        );

        CREATE TABLE IF NOT EXISTS artists (
            id              INTEGER PRIMARY KEY,
            name            TEXT NOT NULL UNIQUE,
            preview_image   TEXT,
            manual          INTEGER NOT NULL DEFAULT 0,
            no_dates        INTEGER NOT NULL DEFAULT 0,
            release_style   TEXT,
            tag             TEXT,
            links           TEXT,
            kind            TEXT,
            template_source TEXT,
            template_meta   TEXT,
            template_verified INTEGER NOT NULL DEFAULT 0,
            created_at      TEXT DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS periods (
            id           INTEGER PRIMARY KEY,
            artist_id    INTEGER NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
            platform     TEXT,
            year         INTEGER,
            month        INTEGER,
            number       INTEGER,
            span         INTEGER NOT NULL DEFAULT 1,
            label        TEXT NOT NULL,
            folder_path  TEXT NOT NULL UNIQUE,
            needs_review INTEGER NOT NULL DEFAULT 0,
            preview_image TEXT,
            official_total INTEGER,
            skipped  INTEGER NOT NULL DEFAULT 0,
            verified INTEGER NOT NULL DEFAULT 0,
            open_as_cards INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS rewards (
            id          INTEGER PRIMARY KEY,
            period_id   INTEGER NOT NULL REFERENCES periods(id) ON DELETE CASCADE,
            title       TEXT NOT NULL,
            category    TEXT,
            folder_path TEXT NOT NULL UNIQUE,
            cover_image TEXT,
            status      TEXT NOT NULL DEFAULT 'owned',
            image_count INTEGER NOT NULL DEFAULT 0,
            is_root     INTEGER NOT NULL DEFAULT 0,
            is_extra    INTEGER NOT NULL DEFAULT 0,
            is_partial  INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS images (
            id        INTEGER PRIMARY KEY,
            reward_id INTEGER NOT NULL REFERENCES rewards(id) ON DELETE CASCADE,
            file_path TEXT NOT NULL,
            rel_name  TEXT,
            sort      INTEGER NOT NULL DEFAULT 0
        );

        -- Images the user marked as an artist's "favourite wallpaper". Keyed by
        -- absolute file path (not image id) so a mark survives re-indexing, which
        -- recreates image rows. The virtual "Fav. Wallpaper" folder is built from
        -- these without ever moving the files.
        CREATE TABLE IF NOT EXISTS wallpaper_favs (
            file_path TEXT PRIMARY KEY
        );

        -- The general "Favourites" collection (always on; any media incl. videos).
        -- Keyed by absolute path, same as wallpaper_favs, so it survives re-indexing.
        CREATE TABLE IF NOT EXISTS favorites (
            file_path TEXT PRIMARY KEY
        );

        -- User-made collections — the "+" tab next to Favourites and Fav. Wallpaper.
        -- Deliberately NOT scoped to an artist: membership is a global path mark, the
        -- same shape as favorites/wallpaper_favs, and each creator's page shows the
        -- slice of a collection that belongs to that creator. So one "Cosplay" group
        -- can span creators while still reading per-creator on their pages.
        CREATE TABLE IF NOT EXISTS collections (
            id         INTEGER PRIMARY KEY,
            name       TEXT NOT NULL,
            sort       INTEGER NOT NULL DEFAULT 0,
            created_at TEXT DEFAULT (datetime('now'))
        );
        -- Membership, keyed by absolute path so it survives re-indexing like the two
        -- built-in collections above.
        CREATE TABLE IF NOT EXISTS collection_items (
            collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
            file_path     TEXT NOT NULL,
            PRIMARY KEY (collection_id, file_path)
        );
        CREATE INDEX IF NOT EXISTS idx_collection_items_path ON collection_items(file_path);

        -- The user's own notes, sealed (notes.rs).
        CREATE TABLE IF NOT EXISTS notes (
            id         INTEGER PRIMARY KEY,
            locked     INTEGER NOT NULL DEFAULT 0,
            data       BLOB NOT NULL,
            deleted_at INTEGER
        );

        -- Wallpaper Hub: desktop slideshows over pictures of any creator (wallsets.rs).
        -- Pictures by absolute path like collections, so they survive re-indexing.
        CREATE TABLE IF NOT EXISTS wall_sets (
            id         INTEGER PRIMARY KEY,
            name       TEXT NOT NULL,
            minutes    INTEGER NOT NULL DEFAULT 10,
            fit        TEXT NOT NULL DEFAULT 'fill',
            shuffle    INTEGER NOT NULL DEFAULT 1,
            sort       INTEGER NOT NULL DEFAULT 0,
            created_at TEXT DEFAULT (datetime('now'))
        );
        CREATE TABLE IF NOT EXISTS artist_cover_history (
            artist_id INTEGER NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
            image     TEXT NOT NULL,
            at        INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (artist_id, image)
        );
        CREATE TABLE IF NOT EXISTS wall_set_items (
            set_id    INTEGER NOT NULL,
            file_path TEXT NOT NULL,
            sort      INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (set_id, file_path)
        );
        CREATE INDEX IF NOT EXISTS idx_wall_set_items_path ON wall_set_items(file_path);

        -- Non-destructive edit "versions" of an image. The ORIGINAL file is never
        -- modified; each edit is a separate file in app-data. Keyed by the original
        -- image's absolute path (NOT images.id, which a rescan deletes+recreates) so
        -- versions survive re-indexing — same rationale as favorites/wallpaper_favs.
        CREATE TABLE IF NOT EXISTS image_versions (
            id         INTEGER PRIMARY KEY,
            orig_path  TEXT NOT NULL,
            file_path  TEXT NOT NULL,
            label      TEXT,
            created_at TEXT DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_versions_orig ON image_versions(orig_path);

        -- Which version is currently displayed for an image. No row = the ORIGINAL is
        -- active. Keyed by original path so the choice also survives re-indexing.
        CREATE TABLE IF NOT EXISTS image_active_version (
            orig_path  TEXT PRIMARY KEY,
            version_id INTEGER NOT NULL REFERENCES image_versions(id) ON DELETE CASCADE
        );

        -- Templates applied to an artist. An artist can carry several (e.g. one
        -- per platform / per year). Each records the period scope it "owns" so
        -- overlapping templates can be detected and rejected at apply time.
        CREATE TABLE IF NOT EXISTS applied_templates (
            id         INTEGER PRIMARY KEY,
            artist_id  INTEGER NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
            name       TEXT NOT NULL,
            verified   INTEGER NOT NULL DEFAULT 0,
            coverage   TEXT NOT NULL,
            raw        TEXT,
            applied_at TEXT DEFAULT (datetime('now')),
            UNIQUE(artist_id, name)
        );

        -- icons of creator-link sites (siteicon.rs); data NULL = the site has none
        CREATE TABLE IF NOT EXISTS site_icons (
            host       TEXT PRIMARY KEY,
            mime       TEXT,
            data       BLOB,
            fetched_at INTEGER NOT NULL
        );

        -- Per-platform "posts without dates" overrides. When a row is present it
        -- wins over the artist-level `no_dates` default for that one platform, so an
        -- artist can keep dated months on (say) Patreon while a gallery platform
        -- skips the year/month level entirely. Keyed by the platform's display name
        -- ("Unsorted" for a null platform, matching the organize/UI sentinel).
        CREATE TABLE IF NOT EXISTS platform_no_dates (
            artist_id INTEGER NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
            platform  TEXT NOT NULL,
            no_dates  INTEGER NOT NULL DEFAULT 0,
            release_style TEXT,
            PRIMARY KEY(artist_id, platform)
        );

        -- The names of the "custom" release style. Periods keep plain numbers, so all
        -- that groups them stays the same; these are what the user sees and what the
        -- folders are called. month 0 = the year itself. A year without a row is a real
        -- one ("2025"), a month without one is "03".
        -- The order the custom style's years (month 0) and cards were dragged into. Its
        -- own table: real years and months are in the order too but have no name.
        CREATE TABLE IF NOT EXISTS custom_order (
            id        INTEGER PRIMARY KEY,
            artist_id INTEGER NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
            platform  TEXT NOT NULL,
            year      INTEGER NOT NULL,
            month     INTEGER NOT NULL,
            position  INTEGER NOT NULL,
            UNIQUE(artist_id, platform, year, month)
        );

        CREATE TABLE IF NOT EXISTS custom_names (
            id        INTEGER PRIMARY KEY,
            artist_id INTEGER NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
            platform  TEXT NOT NULL,
            year      INTEGER NOT NULL,
            month     INTEGER NOT NULL,
            name      TEXT NOT NULL,
            UNIQUE(artist_id, platform, year, month)
        );

        -- A reward two creators made together. The files and the `rewards` row stay
        -- exactly where they are (in the owning creator's period); this table only
        -- says "also credit it to artist X". `get_library` uses it to project a
        -- read-only borrowed copy into the partner's tree — nothing is ever
        -- duplicated on disk or in `rewards`, so counts and templates stay honest.
        --
        -- Keyed on rewards.id, which `upsert_reward` preserves across rescans
        -- (ON CONFLICT(folder_path) DO UPDATE), so links survive re-indexing, renames
        -- inside MiColl and moves inside MiColl. A folder renamed OUTSIDE MiColl gets
        -- a new row, and the link is left pointing at the old one — reported as a
        -- broken link by `library_health` rather than silently dropped.
        CREATE TABLE IF NOT EXISTS reward_collabs (
            reward_id  INTEGER NOT NULL REFERENCES rewards(id) ON DELETE CASCADE,
            artist_id  INTEGER NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
            created_at TEXT DEFAULT (datetime('now')),
            PRIMARY KEY (reward_id, artist_id)
        );

        -- A standing MiSD order for one year of one platform: whatever is filed
        -- into it from here on joins the same queue, without the user having to
        -- remember. `mode` mirrors rewards.sd_marked (1 move, 2 backup).
        --
        -- platform/year are NULL-able because periods' are ("Misc", and a platform
        -- still awaiting review), and SQLite counts two NULLs as different values
        -- in a UNIQUE constraint — hence the expression index below rather than a
        -- table-level UNIQUE, so "Misc" can only ever hold one rule.
        CREATE TABLE IF NOT EXISTS sd_year_rules (
            id         INTEGER PRIMARY KEY,
            artist_id  INTEGER NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
            platform   TEXT,
            year       INTEGER,
            mode       INTEGER NOT NULL,
            created_at TEXT DEFAULT (datetime('now'))
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_sd_year_rule
            ON sd_year_rules(artist_id, IFNULL(platform, ''), IFNULL(year, -1));

        CREATE INDEX IF NOT EXISTS idx_periods_artist ON periods(artist_id);
        CREATE INDEX IF NOT EXISTS idx_rewards_period ON rewards(period_id);
        CREATE INDEX IF NOT EXISTS idx_images_reward  ON images(reward_id);
        -- a picture by its path (exact, and in any case for paths from the phone)
        CREATE INDEX IF NOT EXISTS idx_images_path    ON images(file_path);
        CREATE INDEX IF NOT EXISTS idx_images_path_nc ON images(file_path COLLATE NOCASE);
        CREATE INDEX IF NOT EXISTS idx_applied_artist ON applied_templates(artist_id);
        CREATE INDEX IF NOT EXISTS idx_collab_artist  ON reward_collabs(artist_id);
        "#,
    )?;
    // activity history (what was deleted / moved / renamed), see history.rs
    crate::history::ensure_table(conn)?;
    // add columns for old databases (ignore "duplicate column" errors)
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN manual INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN no_dates INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN tag TEXT", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN tags TEXT", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN aliases TEXT", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN tier_list TEXT", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN links TEXT", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN notes TEXT", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN kind TEXT", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN template_source TEXT", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN template_meta TEXT", []);
    let _ = conn.execute(
        "ALTER TABLE artists ADD COLUMN template_verified INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute("ALTER TABLE periods ADD COLUMN preview_image TEXT", []);
    let _ = conn.execute("ALTER TABLE periods ADD COLUMN official_total INTEGER", []);
    let _ = conn.execute("ALTER TABLE periods ADD COLUMN skipped INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE periods ADD COLUMN verified INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE periods ADD COLUMN open_as_cards INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE periods ADD COLUMN tier TEXT", []);
    let _ = conn.execute("ALTER TABLE periods ADD COLUMN access TEXT", []);
    let _ = conn.execute("ALTER TABLE periods ADD COLUMN notes TEXT", []);
    // a month made by hand while it's empty (Create card "01"): it stays while empty, its
    // missing rewards come later
    let _ = conn.execute("ALTER TABLE periods ADD COLUMN kept INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN access TEXT", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN updated_at TEXT", []);
    // the file's size on disk (as stored: an encrypted one with its overhead), so the
    // import check needn't open library files. Filled when indexing, else on first need
    let _ = conn.execute("ALTER TABLE images ADD COLUMN size INTEGER", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN is_root INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN is_extra INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN is_partial INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN tier TEXT", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN notes TEXT", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN card_note TEXT", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN tags TEXT", []);
    // tier lists from before tiers had a platform: give each one its platform
    place_legacy_tiers(conn)?;
    let _ = conn.execute(
        "ALTER TABLE artists ADD COLUMN wallpaper_fav INTEGER NOT NULL DEFAULT 0",
        [],
    );
    // MiSD: sd_volume = disk label, sd_origin = the old folder for "bring back".
    // sd_marked is the queue: 0 = none, 1 = move, 2 = backup.
    // Old queries use sd_marked = 1, so they ignore 2 (safe for older builds).
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN sd_marked INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN sd_volume TEXT", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN sd_origin TEXT", []);
    // MiSD backup: sd_backup = disk label, sd_backup_path = where the copy is
    // (saved, because the local folder can move later), sd_backup_at = date.
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN sd_backup TEXT", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN sd_backup_path TEXT", []);
    // Wallpaper Hub: the places a slideshow isn't shown for ("desktop,lock,saver")
    let _ = conn.execute("ALTER TABLE wall_sets ADD COLUMN hidden_in TEXT NOT NULL DEFAULT ''", []);
    // Wallpaper Hub: when a slideshow last got pictures (the right-click menu's "recent")
    let _ = conn.execute("ALTER TABLE wall_sets ADD COLUMN last_added TEXT", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN sd_backup_at TEXT", []);
    // "new" badge, default 0 so an existing library doesn't light up everything
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN fresh INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN wished INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN graveyard INTEGER NOT NULL DEFAULT 0", []);
    // bundled = the reward keeps its gallery subfolders folded in (rescans must not split
    // it)
    let _ = conn.execute("ALTER TABLE rewards ADD COLUMN bundled INTEGER NOT NULL DEFAULT 0", []);
    // the indexer sets cover_image by itself, this flag marks a real "set as cover"
    let _ = conn.execute(
        "ALTER TABLE rewards ADD COLUMN cover_custom INTEGER NOT NULL DEFAULT 0",
        [],
    );
    // release styles replace the old no_dates flags: monthly, numbered, none.
    // no_dates is kept in sync (= style "none") for older code and rollbacks
    let _ = conn.execute("ALTER TABLE artists ADD COLUMN release_style TEXT", []);
    let _ = conn.execute("ALTER TABLE platform_no_dates ADD COLUMN release_style TEXT", []);
    let _ = conn.execute("ALTER TABLE periods ADD COLUMN number INTEGER", []);
    conn.execute(
        "UPDATE artists SET release_style = CASE WHEN no_dates = 1 THEN 'none' ELSE 'monthly' END
         WHERE release_style IS NULL",
        [],
    )?;
    conn.execute(
        "UPDATE platform_no_dates SET release_style = CASE WHEN no_dates = 1 THEN 'none' ELSE 'monthly' END
         WHERE release_style IS NULL",
        [],
    )?;
    // fingerprints of the pictures something hangs on (fileprint.rs): their things come
    // back after a rename in the Explorer. stay = an undone reattach, not found again.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS file_prints (
             path TEXT PRIMARY KEY,
             size INTEGER NOT NULL,
             hash TEXT NOT NULL,
             stay INTEGER NOT NULL DEFAULT 0
         );",
    )?;
    crate::cards::ensure_tables(conn)?;
    crate::luck::ensure_tables(conn)?;
    crate::press::ensure_tables(conn)?;
    crate::crops::ensure_tables(conn)?;
    // achievements (achievements.rs), last: it counts versions saved before it came
    crate::achievements::ensure_tables(conn)?;
    Ok(())
}

/// Update an artist's "last edited" time.
#[allow(dead_code)]
pub fn touch_artist(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE artists SET updated_at = datetime('now') WHERE id = ?1",
        params![id],
    )?;
    Ok(())
}

/// Same, by name.
pub fn touch_artist_by_name(conn: &Connection, name: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE artists SET updated_at = datetime('now') WHERE name = ?1",
        params![name],
    )?;
    Ok(())
}

/// Marker file in a skipped month folder.
pub const SKIP_MARKER: &str = "_SKIPPED.txt";

/* ---- settings -------------------------------------------------------- */

pub fn get_setting(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| {
        r.get::<_, String>(0)
    })
    .optional()
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/* ---- roots ----------------------------------------------------------- */

pub fn list_roots(conn: &Connection) -> rusqlite::Result<Vec<Root>> {
    let mut stmt =
        conn.prepare("SELECT id, path, label, default_platform FROM roots ORDER BY id")?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Root {
                id: r.get(0)?,
                path: r.get(1)?,
                label: r.get(2)?,
                default_platform: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn add_root(
    conn: &Connection,
    path: &str,
    label: Option<&str>,
    default_platform: Option<&str>,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO roots(path, label, default_platform) VALUES(?1, ?2, ?3)
         ON CONFLICT(path) DO UPDATE SET label = excluded.label,
                                         default_platform = excluded.default_platform",
        params![path, label, default_platform],
    )?;
    let id = conn.query_row("SELECT id FROM roots WHERE path = ?1", params![path], |r| {
        r.get(0)
    })?;
    Ok(id)
}

/// Is there an indexed reward in dir or below it?
/// Checked before deleting an import staging folder (unmanaged imports can
/// leave their rewards inside it).
pub fn any_reward_under(conn: &Connection, dir: &str) -> rusqlite::Result<bool> {
    let mut stmt = conn
        .prepare("SELECT folder_path FROM rewards WHERE substr(folder_path, 1, length(?1)) = ?1")?;
    let rows = stmt.query_map(params![dir], |r| r.get::<_, String>(0))?;
    for f in rows {
        // checks the separator ("...-1" doesn't match "...-12")
        match f?.strip_prefix(dir) {
            Some("") => return Ok(true),
            Some(rest) if rest.starts_with('\\') || rest.starts_with('/') => return Ok(true),
            _ => {}
        }
    }
    Ok(false)
}

pub fn remove_root(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM roots WHERE id = ?1", params![id])?;
    Ok(())
}

/// Remove all source roots (managed mode, content is in the collection now).
pub fn clear_roots(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM roots", [])?;
    Ok(())
}

/* ---- reward status --------------------------------------------------- */

pub fn set_reward_status(conn: &Connection, reward_id: i64, status: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE rewards SET status = ?2 WHERE id = ?1",
        params![reward_id, status],
    )?;
    Ok(())
}

pub fn set_period_platform(conn: &Connection, period_id: i64, platform: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE periods SET platform = ?2, needs_review = 0 WHERE id = ?1",
        params![period_id, platform],
    )?;
    Ok(())
}

pub fn set_artist_preview(conn: &Connection, artist_id: i64, image: &str) -> rusqlite::Result<()> {
    // "" clears the override (back to the first reward cover)
    let val: Option<&str> = if image.is_empty() { None } else { Some(image) };
    // the picked cover it replaces goes into the history (the last 3, Creator details)
    let old: Option<String> = conn
        .query_row("SELECT preview_image FROM artists WHERE id = ?1", params![artist_id], |r| r.get(0))
        .optional()?
        .flatten()
        .filter(|o: &String| !o.is_empty());
    conn.execute(
        "UPDATE artists SET preview_image = ?2 WHERE id = ?1",
        params![artist_id, val],
    )?;
    if let Some(old) = old.filter(|o| Some(o.as_str()) != val) {
        conn.execute(
            "INSERT OR REPLACE INTO artist_cover_history (artist_id, image, at)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(at), 0) + 1 FROM artist_cover_history))",
            params![artist_id, old],
        )?;
    }
    // the cover in use isn't an earlier one, and only the newest 3 stay
    if let Some(v) = val {
        conn.execute(
            "DELETE FROM artist_cover_history WHERE artist_id = ?1 AND image = ?2",
            params![artist_id, v],
        )?;
    }
    conn.execute(
        "DELETE FROM artist_cover_history WHERE artist_id = ?1 AND image NOT IN
           (SELECT image FROM artist_cover_history WHERE artist_id = ?1 ORDER BY at DESC LIMIT 3)",
        params![artist_id],
    )?;
    Ok(())
}

/// A creator's earlier picked covers, newest first (at most 3), the ones still on disk.
pub fn artist_cover_history(conn: &Connection, artist_id: i64) -> rusqlite::Result<Vec<String>> {
    let mut stmt =
        conn.prepare("SELECT image FROM artist_cover_history WHERE artist_id = ?1 ORDER BY at DESC LIMIT 3")?;
    let rows = stmt.query_map(params![artist_id], |r| r.get::<_, String>(0))?;
    Ok(rows.flatten().filter(|p| std::path::Path::new(p).exists()).collect())
}

/// Set (or clear with "") a reward's cover.
pub fn set_reward_cover(conn: &Connection, reward_id: i64, image: &str) -> rusqlite::Result<()> {
    let val: Option<&str> = if image.is_empty() { None } else { Some(image) };
    // remember it was chosen, so "Reset cover" only shows when there's something to reset
    conn.execute(
        "UPDATE rewards SET cover_image = ?2, cover_custom = ?3 WHERE id = ?1",
        params![reward_id, val, val.is_some() as i64],
    )?;
    Ok(())
}

/// Set (or clear with "") a month preview.
pub fn set_period_preview(conn: &Connection, period_id: i64, image: &str) -> rusqlite::Result<()> {
    let val: Option<&str> = if image.is_empty() { None } else { Some(image) };
    conn.execute(
        "UPDATE periods SET preview_image = ?2 WHERE id = ?1",
        params![period_id, val],
    )?;
    Ok(())
}

/// The release styles a creator/platform can use.
pub const RELEASE_STYLES: [&str; 4] = ["monthly", "numbered", "none", "custom"];

fn valid_style(style: &str) -> rusqlite::Result<()> {
    if RELEASE_STYLES.contains(&style) {
        Ok(())
    } else {
        Err(rusqlite::Error::InvalidParameterName(format!(
            "unknown release style '{style}'"
        )))
    }
}

/// Set an artist's release style (by name), keeps no_dates in sync.
pub fn set_artist_release_style(
    conn: &Connection,
    name: &str,
    style: &str,
) -> rusqlite::Result<()> {
    valid_style(style)?;
    conn.execute(
        "UPDATE artists SET release_style = ?2, no_dates = (?2 = 'none') WHERE name = ?1",
        params![name, style],
    )?;
    Ok(())
}

/// Same by id.
pub fn set_artist_release_style_by_id(
    conn: &Connection,
    id: i64,
    style: &str,
) -> rusqlite::Result<()> {
    valid_style(style)?;
    conn.execute(
        "UPDATE artists SET release_style = ?2, no_dates = (?2 = 'none') WHERE id = ?1",
        params![id, style],
    )?;
    Ok(())
}

/// Set a release style override for one platform (keeps no_dates in sync).
pub fn set_platform_release_style(
    conn: &Connection,
    artist_id: i64,
    platform: &str,
    style: &str,
) -> rusqlite::Result<()> {
    valid_style(style)?;
    conn.execute(
        "INSERT INTO platform_no_dates(artist_id, platform, no_dates, release_style)
         VALUES(?1, ?2, (?3 = 'none'), ?3)
         ON CONFLICT(artist_id, platform)
         DO UPDATE SET no_dates = excluded.no_dates, release_style = excluded.release_style",
        params![artist_id, platform, style],
    )?;
    Ok(())
}

/* ---- custom release style ------------------------------------------- */

/// Month numbers 1-12 are real months ("03"), so named ones start above.
const FIRST_NAMED_MONTH: i64 = 13;

/// Where the names of the named cards in Misc are kept: Misc has no year, its cards'
/// names go under year 0 (no real or custom year is ever 0).
pub const MISC_CARD_YEAR: i64 = 0;

/// The year a period's names are kept under: its own, Misc's for none.
pub fn names_year(year: Option<i64>) -> i64 {
    year.unwrap_or(MISC_CARD_YEAR)
}

/// A folder name as the disk sees it: cleaned like every folder MiColl makes, and
/// Windows doesn't tell "Bilder" from "bilder".
pub fn folder_key(name: &str) -> String {
    crate::organize::sanitize(name.trim()).to_lowercase()
}

/// What a folder with this name right in a year (or in Misc) would be read as by a rescan
/// instead of a reward: one of the year's cards ("Videos") or one of its months. Only the
/// folders right in a year or in Misc of a monthly or custom platform can clash, inside a
/// month or a card every folder is a reward. None = the name is free.
pub fn reserved_folder(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: Option<i64>,
    month: Option<i64>,
    number: Option<i64>,
    name: &str,
) -> rusqlite::Result<Option<String>> {
    if month.is_some() || number.is_some() {
        return Ok(None);
    }
    let artist: Option<String> = conn
        .query_row("SELECT name FROM artists WHERE id = ?1", params![artist_id], |r| r.get(0))
        .optional()?;
    let Some(artist) = artist else {
        return Ok(None);
    };
    let style = match artist_style(conn, &artist, platform)? {
        Some((_, s)) if s == "monthly" || s == "custom" => s,
        _ => return Ok(None),
    };
    // a custom Misc is only rewards
    if style == "custom" && year.is_none() {
        return Ok(None);
    }
    let key = folder_key(name);
    // a month's folder ("03") in a year
    if year.is_some() {
        if let Some(m) = real_month(&key) {
            return Ok(Some(format!("{m:02}")));
        }
    }
    // the year's cards (monthly: the named ones from 13 on, custom: every month)
    let first = if style == "monthly" { FIRST_NAMED_MONTH } else { 1 };
    let mut stmt = conn.prepare_cached(
        "SELECT name FROM custom_names
          WHERE artist_id = ?1 AND platform = ?2 AND year = ?3 AND month >= ?4",
    )?;
    let names = stmt
        .query_map(params![artist_id, custom_scope(platform), names_year(year), first], |r| {
            r.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(names.into_iter().find(|n| folder_key(n) == key))
}

/// reserved_folder for the period a folder goes into.
pub fn reserved_in_period(conn: &Connection, period_id: i64, name: &str) -> rusqlite::Result<Option<String>> {
    let row: Option<(i64, Option<String>, Option<i64>, Option<i64>, Option<i64>)> = conn
        .query_row(
            "SELECT artist_id, platform, year, month, number FROM periods WHERE id = ?1",
            params![period_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    match row {
        Some((a, p, y, m, n)) => reserved_folder(conn, a, p.as_deref(), y, m, n, name),
        None => Ok(None),
    }
}

/// The first of "name", "name (2)", "name (3)" … that is free in that year (see
/// reserved_folder). For imports and moves, which shouldn't fail over a name.
#[allow(clippy::too_many_arguments)]
pub fn free_reward_name(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: Option<i64>,
    month: Option<i64>,
    number: Option<i64>,
    name: &str,
) -> rusqlite::Result<String> {
    if reserved_folder(conn, artist_id, platform, year, month, number, name)?.is_none() {
        return Ok(name.to_string());
    }
    let mut i = 2;
    loop {
        let cand = format!("{} ({i})", name.trim());
        if reserved_folder(conn, artist_id, platform, year, month, number, &cand)?.is_none() {
            return Ok(cand);
        }
        i += 1;
    }
}

/// A reward right in this year (or in Misc) whose folder there has this name: its own
/// folder, or its category's. A new card or month of that name would take it over.
pub fn year_reward_named(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: Option<i64>,
    name: &str,
) -> rusqlite::Result<Option<String>> {
    let key = folder_key(name);
    let mut stmt = conn.prepare_cached(
        "SELECT r.title, r.category, r.folder_path FROM rewards r JOIN periods p ON p.id = r.period_id
          WHERE p.artist_id = ?1 AND COALESCE(p.platform, 'Unsorted') = ?2
            AND p.year IS ?3 AND p.month IS NULL AND p.number IS NULL",
    )?;
    let rows = stmt
        .query_map(params![artist_id, custom_scope(platform), year], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (title, category, folder) in rows {
        // what sits right in the year: its category's folder, else its own (a wish or
        // template placeholder has no folder yet, it gets its title)
        let top = match &category {
            Some(c) => folder_key(c),
            None if folder.contains('\u{1}') => folder_key(&title),
            None => std::path::Path::new(&folder)
                .file_name()
                .map(|f| folder_key(&f.to_string_lossy()))
                .unwrap_or_else(|| folder_key(&title)),
        };
        // the title too: Organize would give it a folder of that name
        if top == key || (category.is_none() && folder_key(&title) == key) {
            return Ok(Some(title));
        }
    }
    Ok(None)
}

/// The label of a period without a year: a named card in Misc has its name, the rest
/// is "Misc".
pub fn misc_label(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    month: Option<i64>,
) -> rusqlite::Result<String> {
    Ok(match month.filter(|m| *m >= FIRST_NAMED_MONTH) {
        Some(m) => custom_name(conn, artist_id, platform, MISC_CARD_YEAR, m)?.unwrap_or_else(|| "Misc".into()),
        None => "Misc".into(),
    })
}

fn custom_scope(platform: Option<&str>) -> &str {
    platform.unwrap_or("Unsorted")
}

/// A folder name that is a real year, so it never needs a name.
pub fn real_year(name: &str) -> Option<i64> {
    let t = name.trim();
    (t.len() == 4 && t.bytes().all(|b| b.is_ascii_digit())).then(|| t.parse().ok()).flatten()
}

/// A folder name that is a real month ("03").
pub fn real_month(name: &str) -> Option<i64> {
    let t = name.trim();
    if t.len() != 2 || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse().ok().filter(|m| (1..=12).contains(m))
}

/// The number that has this name in one year (month 0: the years themselves).
/// Compared in Rust: on disk "Ä" and "ä" are one folder, SQLite's NOCASE is ASCII only.
fn custom_number(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: Option<i64>,
    name: &str,
) -> rusqlite::Result<Option<i64>> {
    let want = name.trim().to_lowercase();
    let mut stmt = conn.prepare_cached(
        "SELECT year, month, name FROM custom_names
          WHERE artist_id = ?1 AND platform = ?2 AND (?3 IS NULL AND month = 0 OR year = ?3 AND month <> 0)",
    )?;
    let rows = stmt.query_map(params![artist_id, custom_scope(platform), year], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))
    })?;
    for row in rows {
        let (y, m, n) = row?;
        if n.to_lowercase() == want {
            return Ok(Some(if year.is_some() { m } else { y }));
        }
    }
    Ok(None)
}

fn insert_custom_name(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: i64,
    month: i64,
    name: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO custom_names(artist_id, platform, year, month, name) VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(artist_id, platform, year, month) DO UPDATE SET name = excluded.name",
        params![artist_id, custom_scope(platform), year, month, name],
    )?;
    Ok(())
}

/// The year number of a custom name: a real year stays itself, a word gets the next free
/// number below the real years.
pub fn custom_year(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    name: &str,
) -> rusqlite::Result<i64> {
    if let Some(y) = real_year(name) {
        return Ok(y);
    }
    if let Some(y) = custom_number(conn, artist_id, platform, None, name)? {
        return Ok(y);
    }
    let next: i64 = conn.query_row(
        "SELECT COALESCE(MAX(year), 0) + 1 FROM (
             SELECT year FROM custom_names WHERE artist_id = ?1 AND platform = ?2 AND year < 1000
             UNION ALL
             SELECT year FROM periods WHERE artist_id = ?1 AND COALESCE(platform, 'Unsorted') = ?2 AND year < 1000
         )",
        params![artist_id, custom_scope(platform)],
        |r| r.get(0),
    )?;
    insert_custom_name(conn, artist_id, platform, next, 0, name.trim())?;
    Ok(next)
}

/// The month number of a custom name inside a year (see custom_year).
pub fn custom_month(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: i64,
    name: &str,
) -> rusqlite::Result<i64> {
    if let Some(m) = custom_month_known(conn, artist_id, platform, year, name)? {
        return Ok(m);
    }
    let next: i64 = conn.query_row(
        "SELECT MAX(COALESCE(MAX(month), 0) + 1, ?4) FROM (
             SELECT month FROM custom_names WHERE artist_id = ?1 AND platform = ?2 AND year = ?3
             UNION ALL
             SELECT month FROM periods
              WHERE artist_id = ?1 AND COALESCE(platform, 'Unsorted') = ?2 AND COALESCE(year, 0) = ?3
         )",
        params![artist_id, custom_scope(platform), year, FIRST_NAMED_MONTH],
        |r| r.get(0),
    )?;
    insert_custom_name(conn, artist_id, platform, year, next, name.trim())?;
    Ok(next)
}

/// Is this a month the year already has? Nothing is created.
pub fn custom_month_known(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: i64,
    name: &str,
) -> rusqlite::Result<Option<i64>> {
    match real_month(name) {
        Some(m) => Ok(Some(m)),
        None => custom_number(conn, artist_id, platform, Some(year), name),
    }
}

/// A year's number if that name exists already. Nothing is created.
pub fn custom_year_known(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    name: &str,
) -> rusqlite::Result<Option<i64>> {
    match real_year(name) {
        Some(y) => Ok(Some(y)),
        None => custom_number(conn, artist_id, platform, None, name),
    }
}

/// The name of a year (month 0) or a month, if it has one.
pub fn custom_name(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: i64,
    month: i64,
) -> rusqlite::Result<Option<String>> {
    conn.prepare_cached(
        "SELECT name FROM custom_names WHERE artist_id = ?1 AND platform = ?2 AND year = ?3 AND month = ?4",
    )?
    .query_row(params![artist_id, custom_scope(platform), year, month], |r| r.get(0))
    .optional()
}

/// A period's label with its names. None = it has none, the normal label applies.
pub fn custom_label(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: i64,
    month: Option<i64>,
) -> rusqlite::Result<Option<String>> {
    let year_name = custom_name(conn, artist_id, platform, year, 0)?;
    match month {
        None => Ok(year_name),
        Some(m) => Ok(custom_name(conn, artist_id, platform, year, m)?
            .or_else(|| year_name.map(|_| format!("{m:02}")))),
    }
}

/// A period's label with its names, by id.
pub fn period_custom_label(conn: &Connection, period_id: i64) -> rusqlite::Result<Option<String>> {
    let row: Option<(i64, Option<String>, Option<i64>, Option<i64>)> = conn
        .query_row(
            "SELECT artist_id, platform, year, month FROM periods WHERE id = ?1",
            params![period_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    match row {
        Some((artist_id, platform, Some(year), month)) => {
            custom_label(conn, artist_id, platform.as_deref(), year, month)
        }
        // a named card in Misc
        Some((artist_id, platform, None, Some(m))) if m >= FIRST_NAMED_MONTH => {
            custom_name(conn, artist_id, platform.as_deref(), MISC_CARD_YEAR, m)
        }
        _ => Ok(None),
    }
}

/// The creator's id if this platform uses the custom style.
#[cfg(test)]
pub fn custom_artist(
    conn: &Connection,
    artist: &str,
    platform: Option<&str>,
) -> rusqlite::Result<Option<i64>> {
    Ok(artist_style(conn, artist, platform)?.filter(|(_, style)| style == "custom").map(|(id, _)| id))
}

/// The creator's id if this platform is monthly: its years can have named cards
/// ("Videos") beside the months.
pub fn named_cards_artist(
    conn: &Connection,
    artist: &str,
    platform: Option<&str>,
) -> rusqlite::Result<Option<i64>> {
    Ok(artist_style(conn, artist, platform)?.filter(|(_, style)| style == "monthly").map(|(id, _)| id))
}

/// A creator's id and the release style of one of their platforms.
pub fn artist_style(
    conn: &Connection,
    artist: &str,
    platform: Option<&str>,
) -> rusqlite::Result<Option<(i64, String)>> {
    conn.query_row(
        "SELECT a.id,
                COALESCE(
                    pnd.release_style,
                    CASE WHEN pnd.no_dates = 1 THEN 'none' END,
                    a.release_style,
                    CASE WHEN a.no_dates = 1 THEN 'none' ELSE 'monthly' END
                )
         FROM artists a
         LEFT JOIN platform_no_dates pnd ON pnd.artist_id = a.id AND pnd.platform = ?2
         WHERE a.name = ?1",
        params![artist, custom_scope(platform)],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    )
    .optional()
}

/// Forget a named card's name (the card itself is deleted by the caller).
pub fn remove_custom_name(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: i64,
    month: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM custom_names WHERE artist_id = ?1 AND platform = ?2 AND year = ?3 AND month = ?4",
        params![artist_id, custom_scope(platform), year, month],
    )?;
    Ok(())
}

/// Save a dragged order: the years (year None), or the cards of a year.
pub fn set_custom_order(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: Option<i64>,
    order: &[i64],
) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    for (position, number) in order.iter().enumerate() {
        let (y, m) = match year {
            Some(y) => (y, *number),
            None => (*number, 0),
        };
        tx.execute(
            "INSERT INTO custom_order(artist_id, platform, year, month, position) VALUES(?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(artist_id, platform, year, month) DO UPDATE SET position = excluded.position",
            params![artist_id, custom_scope(platform), y, m, position as i64],
        )?;
    }
    tx.commit()
}

/// All dragged orders: creator, platform, year, month (0 = the year itself), position.
pub fn all_custom_order(conn: &Connection) -> rusqlite::Result<Vec<(String, String, i64, i64, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT a.name, o.platform, o.year, o.month, o.position
           FROM custom_order o
           JOIN artists a ON a.id = o.artist_id",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
    rows.collect()
}

/// Every creator's style (platform None) and every platform's own, for reading folders
/// without asking per folder.
pub fn release_styles(conn: &Connection) -> rusqlite::Result<Vec<(String, Option<String>, String)>> {
    let mut stmt = conn.prepare(
        "SELECT a.name, NULL,
                COALESCE(a.release_style, CASE WHEN a.no_dates = 1 THEN 'none' ELSE 'monthly' END)
           FROM artists a
         UNION ALL
         SELECT a.name, pnd.platform,
                COALESCE(
                    pnd.release_style,
                    CASE WHEN pnd.no_dates = 1 THEN 'none' END,
                    a.release_style,
                    CASE WHEN a.no_dates = 1 THEN 'none' ELSE 'monthly' END
                )
           FROM platform_no_dates pnd
           JOIN artists a ON a.id = pnd.artist_id",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    rows.collect()
}

/// All custom names: creator, platform, year, month (0 = the year itself), name.
pub fn all_custom_names(conn: &Connection) -> rusqlite::Result<Vec<(String, String, i64, i64, String)>> {
    let mut stmt = conn.prepare(
        "SELECT a.name, c.platform, c.year, c.month, c.name
           FROM custom_names c
           JOIN artists a ON a.id = c.artist_id",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
    rows.collect()
}

/// Save a new name and put it on the periods it labels.
pub fn rename_custom(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: i64,
    month: Option<i64>,
    name: &str,
) -> rusqlite::Result<()> {
    insert_custom_name(conn, artist_id, platform, year, month.unwrap_or(0), name)?;
    let mut stmt = conn.prepare(
        "SELECT id, month FROM periods
          WHERE artist_id = ?1 AND COALESCE(platform, 'Unsorted') = ?2 AND COALESCE(year, 0) = ?3
            AND (?4 IS NULL OR month = ?4)",
    )?;
    let periods = stmt
        .query_map(params![artist_id, custom_scope(platform), year, month], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, m) in periods {
        if let Some(label) = custom_label(conn, artist_id, platform, year, m)? {
            conn.execute("UPDATE periods SET label = ?2 WHERE id = ?1", params![id, label])?;
        }
    }
    Ok(())
}

/// Old API: set "no dates" for an artist (by name), uses the style setter.
#[allow(dead_code)]
pub fn set_artist_no_dates(conn: &Connection, name: &str, no_dates: bool) -> rusqlite::Result<()> {
    set_artist_release_style(conn, name, if no_dates { "none" } else { "monthly" })
}

/// Old API: same by id.
pub fn set_artist_no_dates_by_id(conn: &Connection, id: i64, no_dates: bool) -> rusqlite::Result<()> {
    set_artist_release_style_by_id(conn, id, if no_dates { "none" } else { "monthly" })
}

/// Old API: "no dates" override for one platform.
pub fn set_platform_no_dates(
    conn: &Connection,
    artist_id: i64,
    platform: &str,
    no_dates: bool,
) -> rusqlite::Result<()> {
    set_platform_release_style(conn, artist_id, platform, if no_dates { "none" } else { "monthly" })
}

/// Set or clear an artist's class.
pub fn set_artist_tag(conn: &Connection, id: i64, tag: Option<&str>) -> rusqlite::Result<()> {
    conn.execute("UPDATE artists SET tag = ?2 WHERE id = ?1", params![id, tag])?;
    Ok(())
}

/// Set an artist's tags (JSON array).
pub fn set_artist_tags(conn: &Connection, id: i64, tags: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE artists SET tags = ?2 WHERE id = ?1", params![id, tags])?;
    Ok(())
}

/// Set an artist's aliases (JSON array), search finds them too.
pub fn set_artist_aliases(conn: &Connection, id: i64, aliases: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE artists SET aliases = ?2 WHERE id = ?1", params![id, aliases])?;
    Ok(())
}

/// Rename an artist. name is UNIQUE, the caller checks artist_name_taken first.
pub fn rename_artist(conn: &Connection, id: i64, new_name: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE artists SET name = ?2 WHERE id = ?1", params![id, new_name])?;
    Ok(())
}

/// Is name already used by another artist? (case-insensitive)
pub fn artist_name_taken(conn: &Connection, name: &str, except_id: i64) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT COUNT(*) FROM artists WHERE id <> ?1 AND lower(name) = lower(?2)",
        params![except_id, name],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n > 0)
}

/// Set an artist's notes (None clears).
pub fn set_artist_notes(conn: &Connection, id: i64, notes: Option<&str>) -> rusqlite::Result<()> {
    conn.execute("UPDATE artists SET notes = ?2 WHERE id = ?1", params![id, notes])?;
    Ok(())
}

/// Set an artist's links (JSON array).
pub fn set_artist_links(conn: &Connection, id: i64, links: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE artists SET links = ?2 WHERE id = ?1", params![id, links])?;
    Ok(())
}

/// Set or clear an artist's creator type.
pub fn set_artist_kind(conn: &Connection, id: i64, kind: Option<&str>) -> rusqlite::Result<()> {
    conn.execute("UPDATE artists SET kind = ?2 WHERE id = ?1", params![id, kind])?;
    Ok(())
}

/// Turn "Wallpaper favourites" on/off for an artist.
pub fn set_artist_wallpaper_fav(conn: &Connection, id: i64, on: bool) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE artists SET wallpaper_fav = ?2 WHERE id = ?1",
        params![id, on as i64],
    )?;
    Ok(())
}

/// Mark/unmark one image (by path) as favourite wallpaper.
pub fn set_image_wallpaper_fav(conn: &Connection, path: &str, on: bool) -> rusqlite::Result<()> {
    if on {
        conn.execute(
            "INSERT INTO wallpaper_favs(file_path) VALUES(?1) ON CONFLICT(file_path) DO NOTHING",
            params![path],
        )?;
    } else {
        conn.execute("DELETE FROM wallpaper_favs WHERE file_path = ?1", params![path])?;
    }
    Ok(())
}

/* ---- User-made collections ------------------------------------------------ */

/// All collections in the user's order (then by name).
pub fn list_collections(conn: &Connection) -> rusqlite::Result<Vec<CollectionRow>> {
    let mut stmt =
        conn.prepare("SELECT id, name FROM collections ORDER BY sort, name COLLATE NOCASE")?;
    let rows = stmt.query_map([], |r| {
        Ok(CollectionRow { id: r.get(0)?, name: r.get(1)? })
    })?;
    rows.collect()
}

/// Create a collection and return its id (added at the end).
pub fn create_collection(conn: &Connection, name: &str) -> rusqlite::Result<i64> {
    let next: i64 = conn
        .query_row("SELECT COALESCE(MAX(sort), -1) + 1 FROM collections", [], |r| r.get(0))
        .unwrap_or(0);
    conn.execute(
        "INSERT INTO collections(name, sort) VALUES(?1, ?2)",
        params![name, next],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn rename_collection(conn: &Connection, id: i64, name: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE collections SET name = ?2 WHERE id = ?1", params![id, name])?;
    Ok(())
}

/// Delete a collection. Only the grouping, no file is touched.
pub fn delete_collection(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM collection_items WHERE collection_id = ?1", params![id])?;
    conn.execute("DELETE FROM collections WHERE id = ?1", params![id])?;
    Ok(())
}

/// Add/remove one file (by path) to/from a collection.
pub fn set_image_collection(
    conn: &Connection,
    collection_id: i64,
    path: &str,
    on: bool,
) -> rusqlite::Result<()> {
    if on {
        conn.execute(
            "INSERT INTO collection_items(collection_id, file_path) VALUES(?1, ?2) \
             ON CONFLICT(collection_id, file_path) DO NOTHING",
            params![collection_id, path],
        )?;
    } else {
        conn.execute(
            "DELETE FROM collection_items WHERE collection_id = ?1 AND file_path = ?2",
            params![collection_id, path],
        )?;
    }
    Ok(())
}

/// Add/remove one file (by path) to/from Favourites.
pub fn set_image_favorite(conn: &Connection, path: &str, on: bool) -> rusqlite::Result<()> {
    if on {
        conn.execute(
            "INSERT INTO favorites(file_path) VALUES(?1) ON CONFLICT(file_path) DO NOTHING",
            params![path],
        )?;
    } else {
        conn.execute("DELETE FROM favorites WHERE file_path = ?1", params![path])?;
    }
    Ok(())
}

/// One creator's part of Favourites (the heart list on the start page).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteCount {
    pub artist_id: i64,
    pub count: i64,
    /// One of the favourite pictures (not a video), for the list's thumbnail.
    pub preview: Option<String>,
}

/// How many Favourites each creator has. Only the "Favourites" collection: Fav.
/// Wallpaper and the user's own collections don't count. Marks whose file is gone
/// from the library drop out.
pub fn favorite_counts(conn: &Connection) -> rusqlite::Result<Vec<FavoriteCount>> {
    let mut stmt = conn.prepare(
        "SELECT p.artist_id, f.file_path FROM favorites f
         JOIN images i  ON i.file_path = f.file_path
         JOIN rewards r ON r.id = i.reward_id
         JOIN periods p ON p.id = r.period_id
         GROUP BY p.artist_id, f.file_path
         ORDER BY p.artist_id, MIN(i.sort)",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    let mut out: Vec<FavoriteCount> = Vec::new();
    for row in rows {
        let (artist_id, path) = row?;
        if out.last().is_none_or(|c| c.artist_id != artist_id) {
            out.push(FavoriteCount { artist_id, count: 0, preview: None });
        }
        let c = out.last_mut().expect("pushed above");
        c.count += 1;
        if c.preview.is_none() && crate::dup::is_image(&path) {
            c.preview = Some(path);
        }
    }
    Ok(out)
}

/// One file in Favourites, with the reward it belongs to (the gallery over all creators).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteImage {
    pub artist_id: i64,
    pub reward_id: i64,
    pub image: ImageItem,
}

/// Every file in Favourites, over all creators, each once (at its owner's reward, not at
/// collab copies). The page puts them in the creators' own order.
pub fn favorite_images(conn: &Connection) -> rusqlite::Result<Vec<FavoriteImage>> {
    let mut stmt = conn.prepare(
        "SELECT p.artist_id, i.reward_id, i.id, i.file_path, i.rel_name,
                (wf.file_path IS NOT NULL) AS fav_wp,
                COALESCE(v.file_path, i.file_path) AS display_path,
                (SELECT COUNT(*) FROM image_versions ivc WHERE ivc.orig_path = i.file_path) AS version_count,
                (av.version_id IS NULL) AS on_original,
                (SELECT GROUP_CONCAT(ci.collection_id)
                   FROM collection_items ci WHERE ci.file_path = i.file_path) AS colls
         FROM favorites f
         JOIN images  i ON i.file_path = f.file_path
         JOIN rewards r ON r.id = i.reward_id
         JOIN periods p ON p.id = r.period_id
         LEFT JOIN wallpaper_favs wf ON wf.file_path = i.file_path
         LEFT JOIN image_active_version av ON av.orig_path = i.file_path
         LEFT JOIN image_versions       v  ON v.id = av.version_id
         ORDER BY p.artist_id, i.reward_id, i.sort, i.rel_name",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(FavoriteImage {
            artist_id: r.get(0)?,
            reward_id: r.get(1)?,
            image: ImageItem {
                id: r.get(2)?,
                file_path: r.get(3)?,
                display_path: r.get(6)?,
                version_count: r.get::<_, i64>(7)?,
                on_original: r.get::<_, i64>(8)? != 0,
                rel_name: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                fav_wallpaper: r.get::<_, i64>(5)? != 0,
                favorite: true,
                collections: r
                    .get::<_, Option<String>>(9)?
                    .map(|s| s.split(',').filter_map(|p| p.trim().parse::<i64>().ok()).collect())
                    .unwrap_or_default(),
            },
        })
    })?;
    // the same file can sit in two image rows (two rewards): show it once
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for row in rows {
        let f = row?;
        if seen.insert(f.image.file_path.clone()) {
            out.push(f);
        }
    }
    Ok(out)
}

/// Mark an artist as manual (kept even without rewards).
pub fn set_artist_manual(conn: &Connection, id: i64, manual: bool) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE artists SET manual = ?2 WHERE id = ?1",
        params![id, manual as i64],
    )?;
    Ok(())
}

/// Hide or unhide a creator. Nothing else changes.
/// Saved on the artist row, not as a preference.
pub fn set_artist_hidden(conn: &Connection, id: i64, hidden: bool) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE artists SET hidden = ?2 WHERE id = ?1",
        params![id, hidden as i64],
    )?;
    Ok(())
}

/// Move a creator into the graveyard or back. Only a flag.
pub fn set_artist_graveyard(conn: &Connection, id: i64, on: bool) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE artists SET graveyard = ?2 WHERE id = ?1",
        params![id, on as i64],
    )?;
    Ok(())
}

/// Get an artist's name + no_dates.
pub fn artist_info(conn: &Connection, id: i64) -> rusqlite::Result<Option<(String, bool)>> {
    conn.query_row(
        "SELECT name, no_dates FROM artists WHERE id = ?1",
        params![id],
        |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0)),
    )
    .optional()
}

/// All reward folders of an artist (for trashing on delete).
pub fn artist_reward_folders(conn: &Connection, id: i64) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT r.folder_path FROM rewards r
         JOIN periods p ON r.period_id = p.id
         WHERE p.artist_id = ?1",
    )?;
    let rows = stmt
        .query_map(params![id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Delete an artist (cascades periods -> rewards -> images).
pub fn delete_artist(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    let paths = image_paths_for_artist(conn, id)?;
    delete_versions_for_orig_paths(conn, &paths)?;
    conn.execute("DELETE FROM artists WHERE id = ?1", params![id])?;
    Ok(())
}

/// Delete one platform of an artist. "Unsorted" = the NULL platform.
pub fn delete_artist_platform(conn: &Connection, artist_id: i64, platform: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM periods
         WHERE artist_id = ?1 AND (platform = ?2 OR (?2 = 'Unsorted' AND platform IS NULL))",
        params![artist_id, platform],
    )?;
    Ok(())
}

/// Save (or clear) the applied template on an artist.
pub fn set_artist_template(
    conn: &Connection,
    id: i64,
    source: Option<&str>,
    meta: Option<&str>,
    verified: bool,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE artists SET template_source = ?2, template_meta = ?3, template_verified = ?4 WHERE id = ?1",
        params![id, source, meta, verified as i64],
    )?;
    Ok(())
}

/// Get an artist's links JSON.
pub fn artist_links(conn: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT links FROM artists WHERE id = ?1", params![id], |r| {
        r.get::<_, Option<String>>(0)
    })
    .optional()
    .map(Option::flatten)
}

/// Set the official reward count of a period (from a template).
pub fn set_period_official_total(
    conn: &Connection,
    period_id: i64,
    total: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE periods SET official_total = ?2 WHERE id = ?1",
        params![period_id, total],
    )?;
    Ok(())
}

/// Clear a period's template count.
pub fn clear_period_official_total(conn: &Connection, period_id: i64) -> rusqlite::Result<()> {
    conn.execute("UPDATE periods SET official_total = NULL WHERE id = ?1", params![period_id])?;
    Ok(())
}

/// Period id by its key (folder_path), None if it doesn't exist.
pub fn period_id_by_key(conn: &Connection, key: &str) -> rusqlite::Result<Option<i64>> {
    conn.query_row("SELECT id FROM periods WHERE folder_path = ?1", params![key], |r| r.get(0))
        .optional()
}

/// Delete the template "missing" placeholders in a period (owned rewards stay).
pub fn delete_missing_rewards(conn: &Connection, period_id: i64) -> rusqlite::Result<u32> {
    let n = conn.execute(
        "DELETE FROM rewards WHERE period_id = ?1 AND status = 'missing'",
        params![period_id],
    )?;
    Ok(n as u32)
}

/// Artist id by exact name.
pub fn artist_id_by_name(conn: &Connection, name: &str) -> rusqlite::Result<Option<i64>> {
    conn.query_row("SELECT id FROM artists WHERE name = ?1", params![name], |r| r.get(0))
        .optional()
}

/// Set how many months a period covers.
pub fn set_period_span(conn: &Connection, period_id: i64, span: i64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE periods SET span = ?2 WHERE id = ?1",
        params![period_id, span.max(1)],
    )?;
    Ok(())
}

/// Mark/unmark a period as a break.
pub fn set_period_skipped(conn: &Connection, period_id: i64, skipped: bool) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE periods SET skipped = ?2 WHERE id = ?1",
        params![period_id, skipped as i64],
    )?;
    Ok(())
}

/// A month's tier (None or blank removes it): its rewards without their own tier get it.
/// The tier joins the creator's list on the month's platform.
pub fn set_period_tier(conn: &Connection, period_id: i64, tier: Option<&str>) -> rusqlite::Result<()> {
    let tier = clean_tier(tier);
    conn.execute("UPDATE periods SET tier = ?2 WHERE id = ?1", params![period_id, tier])?;
    if let Some(t) = &tier {
        let found: Option<(i64, Option<String>)> = conn
            .query_row("SELECT artist_id, platform FROM periods WHERE id = ?1", params![period_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        if let Some((artist, platform)) = found {
            remember_tier(conn, artist, platform, t)?;
        }
    }
    Ok(())
}

/// "free", "paid" or "leaked" (any case), anything else = none.
pub fn clean_access(access: Option<&str>) -> Option<String> {
    let a = access?.trim().to_lowercase();
    matches!(a.as_str(), "free" | "paid" | "leaked").then_some(a)
}

/// Mark rewards free / paid / leaked (None removes the mark). Returns how many changed.
pub fn set_rewards_access(conn: &Connection, ids: &[i64], access: Option<&str>) -> rusqlite::Result<u32> {
    let access = clean_access(access);
    let mut n = 0u32;
    for id in ids {
        n += conn.execute("UPDATE rewards SET access = ?2 WHERE id = ?1", params![id, access])? as u32;
    }
    Ok(n)
}

/// A month's free / paid / leaked mark: its rewards without their own get it.
pub fn set_period_access(conn: &Connection, period_id: i64, access: Option<&str>) -> rusqlite::Result<()> {
    conn.execute("UPDATE periods SET access = ?2 WHERE id = ?1", params![period_id, clean_access(access)])?;
    Ok(())
}

/// Set if clicking the month opens the reward overview (set at import).
pub fn set_period_open_as_cards(
    conn: &Connection,
    period_id: i64,
    open_as_cards: bool,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE periods SET open_as_cards = ?2 WHERE id = ?1",
        params![period_id, open_as_cards as i64],
    )?;
    Ok(())
}

/// (artist, platform, year, month, number) of a period, to rebuild its folder.
pub fn period_scope(
    conn: &Connection,
    period_id: i64,
) -> rusqlite::Result<Option<(String, Option<String>, Option<i64>, Option<i64>, Option<i64>)>> {
    conn.query_row(
        "SELECT a.name, p.platform, p.year, p.month, p.number
         FROM periods p JOIN artists a ON a.id = p.artist_id
         WHERE p.id = ?1",
        params![period_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )
    .optional()
}

pub fn artist_reward_ids(conn: &Connection, artist_id: i64) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT r.id FROM rewards r JOIN periods p ON p.id = r.period_id WHERE p.artist_id = ?1",
    )?;
    let rows = stmt
        .query_map(params![artist_id], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn period_reward_ids(conn: &Connection, period_id: i64) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = conn.prepare("SELECT id FROM rewards WHERE period_id = ?1")?;
    let rows = stmt
        .query_map(params![period_id], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The rewards of one platform of a creator, the same rows delete_artist_platform
/// removes ("Unsorted" = no platform).
pub fn platform_reward_ids(conn: &Connection, artist_id: i64, platform: &str) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT r.id FROM rewards r JOIN periods p ON p.id = r.period_id
         WHERE p.artist_id = ?1 AND (p.platform = ?2 OR (?2 = 'Unsorted' AND p.platform IS NULL))",
    )?;
    let rows = stmt
        .query_map(params![artist_id, platform], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Reward folders of a period (to find its real month folder).
pub fn period_reward_folders(conn: &Connection, period_id: i64) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT folder_path FROM rewards WHERE period_id = ?1")?;
    let rows = stmt
        .query_map(params![period_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Reward folders that keep their subfolders folded in.
pub fn bundled_reward_folders(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT folder_path FROM rewards WHERE bundled = 1")?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// All reward folder paths.
pub fn all_reward_folders(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT folder_path FROM rewards")?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// A reward's saved title by folder (a rescan keeps the user's name).
pub fn reward_title(conn: &Connection, folder: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT title FROM rewards WHERE folder_path = ?1",
        params![folder],
        |r| r.get::<_, String>(0),
    )
    .optional()
}

/// Mark a reward as bundled.
pub fn set_reward_bundled(conn: &Connection, folder: &str, on: bool) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE rewards SET bundled = ?2 WHERE folder_path = ?1",
        params![folder, on as i64],
    )?;
    Ok(())
}

/// Find or create a break period (same key as the indexer).
pub fn upsert_skipped_period(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: Option<i64>,
    month: Option<i64>,
    label: &str,
    folder_key: &str,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO periods(artist_id, platform, year, month, span, label, folder_path, needs_review, skipped, official_total)
         VALUES(?1, ?2, ?3, ?4, 1, ?5, ?6, 0, 1, 0)
         ON CONFLICT(folder_path) DO UPDATE SET skipped = 1, official_total = 0",
        params![artist_id, platform, year, month, label, folder_key],
    )?;
    conn.query_row(
        "SELECT id FROM periods WHERE folder_path = ?1",
        params![folder_key],
        |r| r.get(0),
    )
}

/// Does a calendar month of a creator's platform already hold rewards? Also when a
/// folder for several months ("03–05") covers it. Such a month can't become a break.
pub fn month_has_rewards(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: i64,
    month: i64,
) -> rusqlite::Result<bool> {
    let at = year * 12 + month;
    conn.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM periods p JOIN rewards r ON r.period_id = p.id
           WHERE p.artist_id = ?1 AND p.platform IS ?2 AND p.number IS NULL
             AND p.year IS NOT NULL AND p.month BETWEEN 1 AND 12
             AND p.year * 12 + p.month <= ?3
             AND p.year * 12 + p.month + MAX(p.span, 1) - 1 >= ?3)",
        params![artist_id, platform, at],
        |r| r.get(0),
    )
}

/* ---- per-period verification (driven by applied templates) ----------- */

/// Clear verified on one period.
pub fn clear_period_verified(conn: &Connection, period_id: i64) -> rusqlite::Result<()> {
    conn.execute("UPDATE periods SET verified = 0 WHERE id = ?1", params![period_id])?;
    Ok(())
}

/// Clear verified on all periods of an artist (before recomputing).
pub fn clear_artist_verified(conn: &Connection, artist_id: i64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE periods SET verified = 0 WHERE artist_id = ?1",
        params![artist_id],
    )?;
    Ok(())
}

/// Mark the matching period verified. platform NULL = no platform, month NULL = whole year.
pub fn set_period_verified_scope(
    conn: &Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: Option<i64>,
    month: Option<i64>,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE periods SET verified = 1
         WHERE artist_id = ?1
           AND (platform = ?2 OR (?2 IS NULL AND platform IS NULL))
           AND (year  = ?3 OR (?3 IS NULL AND year  IS NULL))
           AND (month = ?4 OR (?4 IS NULL AND month IS NULL))",
        params![artist_id, platform, year, month],
    )?;
    Ok(())
}

/* ---- applied templates (multi-template per artist + overlap) ---------- */

/// One applied template (name, verified, coverage JSON).
#[allow(dead_code)]
pub struct AppliedTemplate {
    pub name: String,
    pub verified: bool,
    pub coverage: String,
    pub raw: Option<String>,
}

/// All templates applied to an artist.
pub fn applied_templates(conn: &Connection, artist_id: i64) -> rusqlite::Result<Vec<AppliedTemplate>> {
    let mut stmt = conn.prepare(
        "SELECT name, verified, coverage, raw FROM applied_templates WHERE artist_id = ?1 ORDER BY applied_at",
    )?;
    let rows = stmt
        .query_map(params![artist_id], |r| {
            Ok(AppliedTemplate {
                name: r.get(0)?,
                verified: r.get::<_, i64>(1)? != 0,
                coverage: r.get(2)?,
                raw: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Save (or replace by name) an applied template.
pub fn upsert_applied_template(
    conn: &Connection,
    artist_id: i64,
    name: &str,
    verified: bool,
    coverage: &str,
    raw: Option<&str>,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO applied_templates(artist_id, name, verified, coverage, raw)
         VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(artist_id, name) DO UPDATE SET
            verified = excluded.verified,
            coverage = excluded.coverage,
            raw      = excluded.raw,
            applied_at = datetime('now')",
        params![artist_id, name, verified as i64, coverage, raw],
    )?;
    Ok(())
}

/// Remove one applied template.
#[allow(dead_code)]
pub fn remove_applied_template(conn: &Connection, artist_id: i64, name: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM applied_templates WHERE artist_id = ?1 AND name = ?2",
        params![artist_id, name],
    )?;
    Ok(())
}

/// Rewards of a period as (id, title, status, image_count), to match template rewards.
pub fn period_rewards(
    conn: &Connection,
    period_id: i64,
) -> rusqlite::Result<Vec<(i64, String, String, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, status, image_count FROM rewards WHERE period_id = ?1",
    )?;
    let rows = stmt
        .query_map(params![period_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Insert a "missing" placeholder from a template.
pub fn insert_missing_reward(
    conn: &Connection,
    period_id: i64,
    title: &str,
    category: Option<&str>,
    folder_path: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO rewards(period_id, title, category, folder_path, status, image_count)
         VALUES(?1, ?2, ?3, ?4, 'missing', 0)
         ON CONFLICT(folder_path) DO NOTHING",
        params![period_id, title, category, folder_path],
    )?;
    Ok(())
}

/// All platform names the library uses (the scanner learns them).
pub fn known_platforms(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT platform FROM periods
          WHERE platform IS NOT NULL AND trim(platform) <> ''",
    )?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

/// Mark these folders as new, even if the rows already existed
/// (a drag and drop import is "new" even for known folders).
pub fn mark_rewards_fresh(conn: &Connection, folder_paths: &[String]) -> rusqlite::Result<usize> {
    let mut n = 0;
    for path in folder_paths {
        n += conn.execute(
            "UPDATE rewards SET fresh = 1 WHERE folder_path = ?1",
            params![path],
        )?;
    }
    Ok(n)
}

/// Mark the rewards at these folders as extras (the import review's "Extra" toggle).
pub fn mark_rewards_extra(conn: &Connection, folder_paths: &[String]) -> rusqlite::Result<usize> {
    let mut n = 0;
    for path in folder_paths {
        n += conn.execute(
            "UPDATE rewards SET is_extra = 1 WHERE folder_path = ?1",
            params![path],
        )?;
    }
    Ok(n)
}

/// Mark rewards as partial (only part of the release is there) or complete again.
/// Returns how many changed. A rescan keeps it, like is_extra.
pub fn set_rewards_partial(conn: &Connection, ids: &[i64], partial: bool) -> rusqlite::Result<u32> {
    let mut n = 0u32;
    for id in ids {
        n += conn.execute(
            "UPDATE rewards SET is_partial = ?2 WHERE id = ?1",
            params![id, partial as i64],
        )? as u32;
    }
    Ok(n)
}

/// A tier as it's stored: trimmed, at most 120 characters, None when empty.
pub fn clean_tier(tier: Option<&str>) -> Option<String> {
    let t: String = tier?.trim().chars().take(120).collect();
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// Set the tier of rewards (None removes it). Returns how many changed. The tier also
/// goes into the creator's tier list.
pub fn set_rewards_tier(conn: &Connection, ids: &[i64], tier: Option<&str>) -> rusqlite::Result<u32> {
    let tier = clean_tier(tier);
    let mut n = 0u32;
    for id in ids {
        n += conn.execute("UPDATE rewards SET tier = ?2 WHERE id = ?1", params![id, tier])? as u32;
        if let Some(t) = &tier {
            remember_reward_tier(conn, *id, t)?;
        }
    }
    Ok(n)
}

/// The longest card note (it has to fit on the card under the tier).
pub const CARD_NOTE_MAX: usize = 20;

/// Put a short note on rewards' cards. Blank removes it; longer than CARD_NOTE_MAX is cut.
/// Returns how many changed.
pub fn set_rewards_card_note(conn: &Connection, ids: &[i64], note: Option<&str>) -> rusqlite::Result<u32> {
    let note: Option<String> = note
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().take(CARD_NOTE_MAX).collect::<String>().trim_end().to_string());
    let mut n = 0u32;
    for id in ids {
        n += conn.execute("UPDATE rewards SET card_note = ?2 WHERE id = ?1", params![id, note])? as u32;
    }
    Ok(n)
}

/* ---- Reward tags ------------------------------------------------------ */

/// The longest tag, in characters.
pub const TAG_MAX: usize = 40;
/// The most tags one reward keeps.
pub const TAGS_PER_REWARD: usize = 50;

/// A reward's tags from the rewards.tags column (NULL, broken JSON = none).
pub fn tags_from_json(raw: Option<String>) -> Vec<String> {
    raw.and_then(|j| serde_json::from_str::<Vec<String>>(&j).ok()).unwrap_or_default()
}

/// One tag as stored: spaces trimmed and squeezed, no commas (they split tags in the
/// editor), at most TAG_MAX long. None if nothing is left.
pub fn clean_tag(tag: &str) -> Option<String> {
    let words: Vec<&str> = tag.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
    let t: String = words.join(" ").chars().take(TAG_MAX).collect::<String>().trim_end().to_string();
    (!t.is_empty()).then_some(t)
}

/// Every tag in the library with how many rewards carry it, the most used first.
/// The spelling is the first one met ("bunny" and "Bunny" count as one tag).
pub fn reward_tag_counts(conn: &Connection) -> rusqlite::Result<Vec<(String, u32)>> {
    use std::collections::HashMap;
    let mut stmt = conn.prepare("SELECT tags FROM rewards WHERE tags IS NOT NULL ORDER BY id")?;
    let rows = stmt.query_map([], |r| r.get::<_, Option<String>>(0))?;
    let mut order: Vec<String> = Vec::new();
    let mut counts: HashMap<String, (usize, u32)> = HashMap::new();
    for raw in rows {
        for tag in tags_from_json(raw?) {
            let key = tag.to_lowercase();
            match counts.get_mut(&key) {
                Some((_, n)) => *n += 1,
                None => {
                    counts.insert(key, (order.len(), 1));
                    order.push(tag);
                }
            }
        }
    }
    let mut out: Vec<(String, u32)> = order
        .into_iter()
        .map(|t| {
            let n = counts[&t.to_lowercase()].1;
            (t, n)
        })
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    Ok(out)
}

/// The tags cleaned, without doubles (case ignored), in the library's spelling when the
/// tag is already used elsewhere ("bunny" becomes the "Bunny" other rewards have).
fn tidy_tags(known: &std::collections::HashMap<String, String>, tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tags.iter().filter_map(|t| clean_tag(t)) {
        let t = known.get(&t.to_lowercase()).cloned().unwrap_or(t);
        if !out.iter().any(|o| o.to_lowercase() == t.to_lowercase()) {
            out.push(t);
        }
    }
    out.truncate(TAGS_PER_REWARD);
    out
}

fn known_tag_spellings(conn: &Connection) -> rusqlite::Result<std::collections::HashMap<String, String>> {
    Ok(reward_tag_counts(conn)?.into_iter().map(|(t, _)| (t.to_lowercase(), t)).collect())
}

fn write_reward_tags(conn: &Connection, id: i64, tags: &[String]) -> rusqlite::Result<usize> {
    let json = (!tags.is_empty()).then(|| serde_json::to_string(tags).unwrap_or_default());
    conn.execute(
        "UPDATE rewards SET tags = ?2 WHERE id = ?1 AND coalesce(tags, '') <> coalesce(?2, '')",
        params![id, json],
    )
}

fn read_reward_tags(conn: &Connection, id: i64) -> rusqlite::Result<Option<Vec<String>>> {
    conn.query_row("SELECT tags FROM rewards WHERE id = ?1", params![id], |r| r.get(0))
        .optional()
        .map(|o| o.map(tags_from_json))
}

/// Give rewards exactly these tags (an empty list clears them). Returns how many changed.
pub fn set_rewards_tags(conn: &Connection, ids: &[i64], tags: &[String]) -> rusqlite::Result<u32> {
    let known = known_tag_spellings(conn)?;
    let tags = tidy_tags(&known, tags);
    let mut n = 0u32;
    for id in ids {
        n += write_reward_tags(conn, *id, &tags)? as u32;
    }
    Ok(n)
}

/// Add and remove tags on several rewards, each keeps its other tags (case ignored).
/// Returns how many changed.
pub fn change_rewards_tags(conn: &Connection, ids: &[i64], add: &[String], remove: &[String]) -> rusqlite::Result<u32> {
    let known = known_tag_spellings(conn)?;
    let gone: Vec<String> = remove.iter().filter_map(|t| clean_tag(t)).map(|t| t.to_lowercase()).collect();
    let mut n = 0u32;
    for id in ids {
        let Some(mut tags) = read_reward_tags(conn, *id)? else { continue };
        tags.retain(|t| !gone.contains(&t.to_lowercase()));
        tags.extend(add.iter().cloned());
        n += write_reward_tags(conn, *id, &tidy_tags(&known, &tags))? as u32;
    }
    Ok(n)
}

/// The rewards carrying this tag (case ignored).
pub fn rewards_with_tag(conn: &Connection, tag: &str) -> rusqlite::Result<Vec<i64>> {
    let want = tag.to_lowercase();
    let mut stmt = conn.prepare("SELECT id, tags FROM rewards WHERE tags IS NOT NULL ORDER BY id")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, raw) = row?;
        if tags_from_json(raw).iter().any(|t| t.to_lowercase() == want) {
            out.push(id);
        }
    }
    Ok(out)
}

/// Rename a tag on these rewards, or take it off them (to = None). A new name that's
/// already a tag merges the two, in that tag's spelling, and a reward with both keeps
/// one. Changing only the case ("bunny" to "Bunny") works too. Returns how many changed.
pub fn replace_tag(conn: &Connection, ids: &[i64], tag: &str, to: Option<&str>) -> rusqlite::Result<u32> {
    let old = tag.to_lowercase();
    let to = match to.and_then(clean_tag) {
        Some(new) if new.to_lowercase() != old => {
            Some(known_tag_spellings(conn)?.remove(&new.to_lowercase()).unwrap_or(new))
        }
        same => same,
    };
    let tx = conn.unchecked_transaction()?;
    let mut n = 0u32;
    for id in ids {
        let Some(tags) = read_reward_tags(&tx, *id)? else { continue };
        let mut out: Vec<String> = Vec::new();
        for t in tags {
            let t = if t.to_lowercase() == old { to.clone() } else { Some(t) };
            if let Some(t) = t.filter(|t| !out.iter().any(|o| o.to_lowercase() == t.to_lowercase())) {
                out.push(t);
            }
        }
        n += write_reward_tags(&tx, *id, &out)? as u32;
    }
    tx.commit()?;
    Ok(n)
}

/// Set a month card's notes. Blank clears them.
pub fn set_period_notes(conn: &Connection, id: i64, notes: Option<&str>) -> rusqlite::Result<()> {
    let notes = notes.map(str::trim).filter(|n| !n.is_empty());
    conn.execute("UPDATE periods SET notes = ?2 WHERE id = ?1", params![id, notes])?;
    Ok(())
}

/// Set a reward's notes. Blank clears them.
pub fn set_reward_notes(conn: &Connection, id: i64, notes: Option<&str>) -> rusqlite::Result<()> {
    let notes = notes.map(str::trim).filter(|n| !n.is_empty());
    conn.execute("UPDATE rewards SET notes = ?2 WHERE id = ?1", params![id, notes])?;
    Ok(())
}

/// The tiers typed in the import review, by reward folder (after the commit).
pub fn set_rewards_tier_by_folder(conn: &Connection, items: &[(String, String)]) -> rusqlite::Result<u32> {
    let mut n = 0u32;
    for (folder, tier) in items {
        let tier = clean_tier(Some(tier));
        n += conn.execute("UPDATE rewards SET tier = ?2 WHERE folder_path = ?1", params![folder, tier])? as u32;
        if let Some(t) = &tier {
            let id: Option<i64> = conn
                .query_row("SELECT id FROM rewards WHERE folder_path = ?1", params![folder], |r| r.get(0))
                .optional()?;
            if let Some(id) = id {
                remember_reward_tier(conn, id, t)?;
            }
        }
    }
    Ok(n)
}

/// One tier in a creator's list, in the creator's order (Tier 1 before Tier 2...).
/// `platform` ties it to a platform: Patreon tiers are only offered for Patreon rewards.
/// None = any platform.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TierEntry {
    pub name: String,
    #[serde(default)]
    pub platform: Option<String>,
}

/// A stored entry: { name, platform }, or a plain name (lists from before platforms).
#[derive(Deserialize)]
#[serde(untagged)]
enum StoredTier {
    Name(String),
    Entry(TierEntry),
}

/// Platform names compare trimmed and without case, None and "" are the same.
fn platform_key(p: Option<&str>) -> String {
    p.map(|p| p.trim().to_lowercase()).unwrap_or_default()
}

/// artists.tier_list as entries (old plain names come back without a platform).
pub fn parse_tier_list(raw: Option<&str>) -> Vec<TierEntry> {
    raw.and_then(|s| serde_json::from_str::<Vec<StoredTier>>(s).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|t| match t {
            StoredTier::Name(name) => TierEntry { name, platform: None },
            StoredTier::Entry(e) => e,
        })
        .collect()
}

/// A creator's tier list (JSON array in artists.tier_list), in their order.
pub fn artist_tier_list(conn: &Connection, artist_id: i64) -> rusqlite::Result<Vec<TierEntry>> {
    let raw: Option<String> = conn
        .query_row("SELECT tier_list FROM artists WHERE id = ?1", params![artist_id], |r| r.get(0))
        .optional()?
        .flatten();
    Ok(parse_tier_list(raw.as_deref()))
}

pub fn set_artist_tier_list(conn: &Connection, artist_id: i64, tiers: &[TierEntry]) -> rusqlite::Result<()> {
    // trimmed, no doubles on the same platform (case doesn't count)
    let mut out: Vec<TierEntry> = Vec::new();
    for t in tiers {
        let Some(name) = clean_tier(Some(&t.name)) else { continue };
        let platform = t.platform.as_deref().map(str::trim).filter(|p| !p.is_empty()).map(String::from);
        let dupe = out.iter().any(|o| {
            o.name.to_lowercase() == name.to_lowercase()
                && platform_key(o.platform.as_deref()) == platform_key(platform.as_deref())
        });
        if !dupe {
            out.push(TierEntry { name, platform });
        }
    }
    let json = serde_json::to_string(&out).unwrap_or_else(|_| "[]".into());
    conn.execute("UPDATE artists SET tier_list = ?2 WHERE id = ?1", params![artist_id, json])?;
    Ok(())
}

/// A platform's tiers in a given order (a template's): they go first in the creator's list
/// for that platform, its other tiers there follow. The spelling already in the list wins
/// (case doesn't count). The other platforms' tiers stay where they are.
pub fn order_platform_tiers(conn: &Connection, artist_id: i64, platform: &str, order: &[String]) -> rusqlite::Result<()> {
    let here = platform_key(Some(platform));
    if here.is_empty() {
        return Ok(());
    }
    let list = artist_tier_list(conn, artist_id)?;
    let on_here = |e: &TierEntry| e.platform.is_some() && platform_key(e.platform.as_deref()) == here;
    let at = list.iter().position(on_here).unwrap_or(list.len());
    let existing: Vec<TierEntry> = list.iter().filter(|e| on_here(e)).cloned().collect();
    let mut mine: Vec<TierEntry> = Vec::new();
    for name in order {
        let Some(name) = clean_tier(Some(name)) else { continue };
        if mine.iter().any(|e| e.name.to_lowercase() == name.to_lowercase()) {
            continue;
        }
        let known = existing.iter().find(|e| e.name.to_lowercase() == name.to_lowercase());
        mine.push(known.cloned().unwrap_or(TierEntry { name, platform: Some(platform.trim().to_string()) }));
    }
    for e in existing {
        if !mine.iter().any(|m| m.name.to_lowercase() == e.name.to_lowercase()) {
            mine.push(e);
        }
    }
    let others: Vec<TierEntry> = list.iter().filter(|e| !on_here(e)).cloned().collect();
    // the others before the platform's first tier keep that place
    let before = list[..at].iter().filter(|e| !on_here(e)).count();
    let mut out = others[..before].to_vec();
    out.extend(mine);
    out.extend_from_slice(&others[before..]);
    set_artist_tier_list(conn, artist_id, &out)
}

/// Add a reward's tier to its creator's list, on the reward's platform (when that
/// platform, or any platform, doesn't have it yet).
fn remember_reward_tier(conn: &Connection, reward_id: i64, tier: &str) -> rusqlite::Result<()> {
    let found: Option<(i64, Option<String>)> = conn
        .query_row(
            "SELECT p.artist_id, p.platform FROM rewards r JOIN periods p ON p.id = r.period_id WHERE r.id = ?1",
            params![reward_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((artist, platform)) = found else { return Ok(()) };
    remember_tier(conn, artist, platform, tier)
}

/// Add a tier to a creator's list on a platform, unless it (or an any-platform one) is there.
fn remember_tier(conn: &Connection, artist: i64, platform: Option<String>, tier: &str) -> rusqlite::Result<()> {
    let mut list = artist_tier_list(conn, artist)?;
    let here = platform_key(platform.as_deref());
    let known = list.iter().any(|t| {
        t.name.to_lowercase() == tier.to_lowercase()
            && (t.platform.is_none() || platform_key(t.platform.as_deref()) == here)
    });
    if !known {
        list.push(TierEntry { name: tier.to_string(), platform });
        set_artist_tier_list(conn, artist, &list)?;
    }
    Ok(())
}

/// Delete a tier from a creator: out of the list and off their rewards on that platform
/// (platform None: on every platform that hasn't its own tier of that name). Returns
/// how many rewards had it.
pub fn remove_artist_tier(
    conn: &Connection,
    artist_id: i64,
    tier: &str,
    platform: Option<&str>,
) -> rusqlite::Result<u32> {
    let key = tier.trim().to_lowercase();
    let target = platform_key(platform);
    let list = artist_tier_list(conn, artist_id)?;
    // platforms with their own tier of this name keep theirs when an "any" one goes
    let own: Vec<String> = list
        .iter()
        .filter(|t| t.name.to_lowercase() == key && t.platform.is_some())
        .map(|t| platform_key(t.platform.as_deref()))
        .collect();
    let rewards: Vec<(i64, Option<String>)> = {
        let mut stmt = conn.prepare(
            "SELECT r.id, p.platform FROM rewards r JOIN periods p ON p.id = r.period_id
             WHERE p.artist_id = ?1 AND lower(trim(r.tier)) = ?2",
        )?;
        let rows = stmt.query_map(params![artist_id, key], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut n = 0u32;
    for (id, on) in rewards {
        let on = platform_key(on.as_deref());
        let hit = if platform.is_some() { on == target } else { !own.contains(&on) };
        if hit {
            n += conn.execute("UPDATE rewards SET tier = NULL WHERE id = ?1", params![id])? as u32;
        }
    }
    // months with that tier lose it too (their rewards counted where they show it)
    let months: Vec<(i64, Option<String>)> = {
        let mut stmt = conn.prepare(
            "SELECT id, platform FROM periods WHERE artist_id = ?1 AND lower(trim(tier)) = ?2",
        )?;
        let rows = stmt.query_map(params![artist_id, key], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (id, on) in months {
        let on = platform_key(on.as_deref());
        let hit = if platform.is_some() { on == target } else { !own.contains(&on) };
        if hit {
            conn.execute("UPDATE periods SET tier = NULL WHERE id = ?1", params![id])?;
        }
    }
    let list: Vec<TierEntry> = list
        .into_iter()
        .filter(|t| !(t.name.to_lowercase() == key && platform_key(t.platform.as_deref()) == target))
        .collect();
    set_artist_tier_list(conn, artist_id, &list)?;
    Ok(n)
}

/// Tier lists from before tiers had a platform (plain names): each name goes to the
/// platforms its rewards are on (one entry per platform). A name no reward uses goes to
/// the creator's only platform, or stays on any platform when there are several.
/// Lists already in the new form are left alone, so a tier the user put on "any
/// platform" stays there.
fn place_legacy_tiers(conn: &Connection) -> rusqlite::Result<()> {
    let old: Vec<(i64, String)> = {
        let mut stmt = conn.prepare("SELECT id, tier_list FROM artists WHERE tier_list IS NOT NULL")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        rows.flatten()
            .filter(|(_, raw)| {
                serde_json::from_str::<Vec<serde_json::Value>>(raw).is_ok_and(|v| v.iter().any(|x| x.is_string()))
            })
            .collect()
    };
    for (artist, raw) in old {
        let platforms: Vec<String> = {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT trim(platform) FROM periods
                 WHERE artist_id = ?1 AND trim(coalesce(platform, '')) <> ''",
            )?;
            let rows = stmt.query_map(params![artist], |r| r.get(0))?;
            rows.flatten().collect()
        };
        let mut out: Vec<TierEntry> = Vec::new();
        for t in parse_tier_list(Some(&raw)) {
            if t.platform.is_some() {
                out.push(t);
                continue;
            }
            let used: Vec<Option<String>> = {
                let mut stmt = conn.prepare(
                    "SELECT DISTINCT nullif(trim(coalesce(p.platform, '')), '') FROM rewards r
                     JOIN periods p ON p.id = r.period_id
                     WHERE p.artist_id = ?1 AND lower(trim(r.tier)) = lower(trim(?2))",
                )?;
                let rows = stmt.query_map(params![artist, t.name], |r| r.get(0))?;
                rows.flatten().collect()
            };
            if used.is_empty() {
                let only = (platforms.len() == 1).then(|| platforms[0].clone());
                out.push(TierEntry { name: t.name, platform: only });
            } else {
                for platform in used {
                    out.push(TierEntry { name: t.name.clone(), platform });
                }
            }
        }
        set_artist_tier_list(conn, artist, &out)?;
    }
    Ok(())
}

/// Remove the "new" badge (when the viewer opens it).
pub fn mark_reward_seen(conn: &Connection, reward_id: i64) -> rusqlite::Result<()> {
    conn.execute("UPDATE rewards SET fresh = 0 WHERE id = ?1", params![reward_id])?;
    Ok(())
}

/// Mark rewards as extras (or not). Returns how many changed.
pub fn set_rewards_extra(conn: &Connection, ids: &[i64], extra: bool) -> rusqlite::Result<u32> {
    let mut n = 0u32;
    for id in ids {
        n += conn.execute(
            "UPDATE rewards SET is_extra = ?2 WHERE id = ?1",
            params![id, if extra { 1 } else { 0 }],
        )? as u32;
    }
    Ok(n)
}

/// Put a reward on the wishlist (1 = the wish made this row, 2 = it already existed)
/// or take it off (0).
pub fn set_reward_wished(conn: &Connection, reward_id: i64, wished: i64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE rewards SET wished = ?2 WHERE id = ?1",
        params![reward_id, wished],
    )?;
    Ok(())
}

/// Clear it on all rewards at once.
pub fn mark_all_rewards_seen(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute("UPDATE rewards SET fresh = 0 WHERE fresh <> 0", [])
}

/// "Misc" is the word for rewards without a date, so nobody gets a new platform with that
/// name. A creator who already has it keeps it. artist_id None = a creator not made yet.
pub fn check_new_platform(conn: &Connection, artist_id: Option<i64>, platform: &str) -> Result<(), String> {
    if !platform.trim().eq_ignore_ascii_case("misc") {
        return Ok(());
    }
    let has = match artist_id {
        Some(id) => conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM periods WHERE artist_id = ?1 AND lower(trim(platform)) = 'misc')",
                [id],
                |r| r.get::<_, bool>(0),
            )
            .map_err(|e| e.to_string())?,
        None => false,
    };
    if has {
        Ok(())
    } else {
        Err("“Misc” can’t be a platform.".to_string())
    }
}

/// The creator with this name in any spelling of its case. Compared in Rust: on disk
/// "Ä" and "ä" are one folder, SQLite's NOCASE is ASCII only.
pub fn artist_named(conn: &Connection, name: &str) -> rusqlite::Result<Option<String>> {
    let want = name.trim().to_lowercase();
    let mut stmt = conn.prepare("SELECT name FROM artists")?;
    let names = stmt.query_map([], |r| r.get::<_, String>(0))?;
    for known in names {
        let known = known?;
        if known.trim().to_lowercase() == want {
            return Ok(Some(known));
        }
    }
    Ok(None)
}

/// Create or update a user-made artist (manual = 1 keeps it without rewards).
pub fn create_artist(
    conn: &Connection,
    name: &str,
    preview: Option<&str>,
    no_dates: bool,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO artists(name, preview_image, manual, no_dates) VALUES(?1, ?2, 1, ?3)
         ON CONFLICT(name) DO UPDATE SET
            manual        = 1,
            no_dates      = excluded.no_dates,
            preview_image = COALESCE(excluded.preview_image, artists.preview_image)",
        params![name, preview, no_dates as i64],
    )?;
    conn.query_row("SELECT id FROM artists WHERE name = ?1", params![name], |r| r.get(0))
}

/// Get a reward's (title, folder_path, period_id).
pub fn reward_scope(conn: &Connection, id: i64) -> rusqlite::Result<Option<(String, String, i64)>> {
    conn.query_row(
        "SELECT title, folder_path, period_id FROM rewards WHERE id = ?1",
        params![id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()
}

/// Attach imported files to a reward: set its folder, mark it owned and replace
/// its images. Frees the folder_path from other rows first (UNIQUE).
/* ---- folder order: which subfolder of a reward the viewer shows first ---------- */

/// The subfolder order the user saved for a reward (the viewer's folder menu): its own,
/// else its creator's rule. None = nothing saved. Only names, the folders stay as they are.
pub fn folder_order(conn: &Connection, reward_id: i64) -> rusqlite::Result<Option<Vec<String>>> {
    let parse = |raw: Option<String>| -> Option<Vec<String>> {
        let v: Vec<String> = serde_json::from_str(raw.as_deref()?).ok()?;
        (!v.is_empty()).then_some(v)
    };
    if let Some(v) = parse(get_setting(conn, &format!("folder_order:reward:{reward_id}"))?) {
        return Ok(Some(v));
    }
    let artist: Option<i64> = conn
        .query_row(
            "SELECT p.artist_id FROM rewards r JOIN periods p ON p.id = r.period_id WHERE r.id = ?1",
            params![reward_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match artist {
        Some(a) => parse(get_setting(conn, &format!("folder_order:artist:{a}"))?),
        None => None,
    })
}

/// A folder name as the order compares it (same as folderNameKey in imageSort.ts):
/// letters and digits only, any case, so "Photoshoot 📸" and "Photoshoot 🌸" match.
pub fn folder_name_key(name: &str) -> String {
    let lower = name.to_lowercase();
    let core: String = lower.chars().filter(|c| c.is_alphanumeric()).collect();
    if core.is_empty() {
        lower.trim().to_string()
    } else {
        core
    }
}

/// The automatic cover the viewer's order gives: a picture right in the reward folder,
/// else the first picture of the first subfolder (the saved order first, then A-Z).
pub fn ordered_cover(images: &[(String, String)], order: &[String]) -> Option<String> {
    let want: Vec<String> = order.iter().map(|o| folder_name_key(o)).collect();
    let group = |rel: &str| rel.replace('\\', "/").split_once('/').map(|(g, _)| g.to_string());
    let rank = |rel: &str| match group(rel) {
        None => (0usize, String::new()),
        Some(g) => {
            let i = want.iter().position(|w| *w == folder_name_key(&g)).unwrap_or(want.len());
            (1 + i, g)
        }
    };
    images
        .iter()
        .filter(|(abs, _)| crate::indexer::is_image(std::path::Path::new(abs)))
        .min_by(|a, b| {
            let (ra, ga) = rank(&a.1);
            let (rb, gb) = rank(&b.1);
            ra.cmp(&rb)
                .then_with(|| crate::indexer::viewer_order(&ga, &gb))
                .then_with(|| crate::indexer::viewer_order(&a.1, &b.1))
        })
        .map(|(abs, _)| abs.clone())
}

/// Put the automatic cover where the viewer's order starts. Only a cover that is
/// provably automatic moves: none yet, the plain A-Z pick, or the pick of the order
/// that was saved before (`before`). A picked cover stays, also one picked before covers
/// were flagged as picked.
pub fn refresh_auto_cover(conn: &Connection, reward_id: i64, before: Option<&[String]>) -> rusqlite::Result<()> {
    let order = folder_order(conn, reward_id)?;
    let (custom, current): (i64, Option<String>) = match conn
        .query_row(
            "SELECT COALESCE(cover_custom, 0), cover_image FROM rewards WHERE id = ?1",
            params![reward_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
    {
        Some(v) => v,
        None => return Ok(()),
    };
    if custom != 0 {
        return Ok(());
    }
    let mut stmt = conn.prepare("SELECT file_path, COALESCE(rel_name, '') FROM images WHERE reward_id = ?1")?;
    let images = stmt
        .query_map(params![reward_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let Some(want) = ordered_cover(&images, order.as_deref().unwrap_or(&[])) else { return Ok(()) };
    let automatic = match &current {
        None => true,
        Some(c) => {
            ordered_cover(&images, &[]).as_deref() == Some(c.as_str())
                || before.is_some_and(|b| ordered_cover(&images, b).as_deref() == Some(c.as_str()))
                || order.as_deref().is_some_and(|o| ordered_cover(&images, o).as_deref() == Some(c.as_str()))
        }
    };
    if automatic && current.as_deref() != Some(want.as_str()) {
        conn.execute("UPDATE rewards SET cover_image = ?2 WHERE id = ?1", params![reward_id, want])?;
    }
    Ok(())
}

/// After a (re)index: the cover follows a saved folder order, if there is one.
pub fn follow_folder_order(conn: &Connection, reward_id: i64) -> rusqlite::Result<()> {
    if folder_order(conn, reward_id)?.is_none() {
        return Ok(());
    }
    refresh_auto_cover(conn, reward_id, None)
}

pub fn set_reward_content(
    conn: &Connection,
    reward_id: i64,
    folder_path: &str,
    cover: Option<&str>,
    images: &[(String, String)],
) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM rewards WHERE folder_path = ?1 AND id <> ?2",
        params![folder_path, reward_id],
    )?;
    conn.execute(
        "UPDATE rewards
            SET folder_path = ?2,
                status      = 'owned',
                image_count = ?3,
                cover_image = COALESCE(cover_image, ?4)
          WHERE id = ?1",
        params![reward_id, folder_path, images.len() as i64, cover],
    )?;
    // a file that stays keeps its id: an open viewer still has the old ones, and SQLite
    // gives a free id out again, so it could mean another file then
    let old: Vec<(i64, String)> = conn
        .prepare("SELECT id, file_path FROM images WHERE reward_id = ?1")?
        .query_map(params![reward_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut by_path: std::collections::HashMap<&str, i64> = old.iter().map(|(id, p)| (p.as_str(), *id)).collect();
    let ids: Vec<Option<i64>> = images.iter().map(|(abs, _)| by_path.remove(abs.as_str())).collect();
    let kept: std::collections::HashSet<i64> = ids.iter().flatten().copied().collect();
    let mut gone = conn.prepare("DELETE FROM images WHERE id = ?1")?;
    for (id, _) in old.iter().filter(|(id, _)| !kept.contains(id)) {
        gone.execute(params![id])?;
    }
    let mut stay = conn.prepare("UPDATE images SET rel_name = ?2, sort = ?3 WHERE id = ?1")?;
    let mut add = conn.prepare(
        "INSERT INTO images(reward_id, file_path, rel_name, sort) VALUES(?1, ?2, ?3, ?4)",
    )?;
    for (i, ((abs, rel), id)) in images.iter().zip(ids).enumerate() {
        match id {
            Some(id) => stay.execute(params![id, rel, i as i64])?,
            None => add.execute(params![reward_id, abs, rel, i as i64])?,
        };
    }
    Ok(())
}

/// Create an empty reward row for a new folder ("New folder"). Idempotent.
pub fn insert_empty_reward(
    conn: &Connection,
    period_id: i64,
    title: &str,
    folder: &str,
) -> rusqlite::Result<i64> {
    conn.execute(
        // sd_marked only on INSERT, a year rule is only for new rewards (see
        // sd::rule_mode_sql)
        &format!(
            "INSERT INTO rewards(period_id, title, category, folder_path, cover_image, image_count, status, sd_marked)
             VALUES(?1, ?2, NULL, ?3, NULL, 0, 'owned', {})
             ON CONFLICT(folder_path) DO UPDATE SET period_id = excluded.period_id, title = excluded.title",
            crate::sd::rule_mode_sql("?1")
        ),
        params![period_id, title, folder],
    )?;
    conn.query_row(
        "SELECT id FROM rewards WHERE folder_path = ?1",
        params![folder],
        |r| r.get(0),
    )
}

/// Move a reward to another period + folder, and every path in it (files, cover,
/// versions, favourites, collections, sets, previews). The folder was already moved on disk.
pub fn move_reward(
    conn: &Connection,
    id: i64,
    dest_period_id: i64,
    old_folder: &str,
    new_folder: &str,
) -> rusqlite::Result<()> {
    // free the target path from an old row (UNIQUE)
    conn.execute(
        "DELETE FROM rewards WHERE folder_path = ?1 AND id <> ?2",
        params![new_folder, id],
    )?;
    relink_folder(conn, old_folder, new_folder)?;
    conn.execute(
        "UPDATE rewards SET period_id = ?2, folder_path = ?3 WHERE id = ?1",
        params![id, dest_period_id, new_folder],
    )?;
    Ok(())
}

/// Every column that holds the path of a library file or folder: (table, column, how a
/// clash is handled). "OR REPLACE" where the path is (part of) the row's key, so a file
/// that is a favourite twice stays one once. relink_prefix and relink_exact update all of
/// them: a path that changes anywhere (rename, move, merge, MiSD) keeps its versions,
/// favourites, collections, sets and covers.
///
/// Not here: image_versions.file_path (the version's own file, in the app data),
/// periods.folder_path (a key, not a path), rewards.sd_origin and roots.path (relink_dir
/// takes them, a MiSD transport must not), history (the log of what happened).
pub(crate) const PATH_COLUMNS: &[(&str, &str, &str)] = &[
    ("images", "file_path", ""),
    ("image_versions", "orig_path", ""),
    ("image_active_version", "orig_path", "OR REPLACE"),
    ("favorites", "file_path", "OR REPLACE"),
    ("wallpaper_favs", "file_path", "OR REPLACE"),
    ("collection_items", "file_path", "OR REPLACE"),
    ("wall_set_items", "file_path", "OR REPLACE"),
    ("artist_cover_history", "image", "OR REPLACE"),
    ("artists", "preview_image", ""),
    ("periods", "preview_image", ""),
    ("rewards", "cover_image", ""),
    ("rewards", "folder_path", ""),
    // backup paths on the disk need the new drive letter too
    ("rewards", "sd_backup_path", ""),
    // the fingerprint goes along, so the picture is still known after the next rename
    ("file_prints", "path", "OR REPLACE"),
    ("holo_cards", "file_path", ""),
    ("holo_wishes", "file_path", ""),
    ("holo_twins", "file_path", "OR REPLACE"),
    ("holo_shapes", "file_path", "OR REPLACE"),
    ("cover_crops", "orig_path", ""),
];

/// Re-link a moved folder: replace old_prefix with new_prefix in all saved paths
/// (PATH_COLUMNS). The prefix is taken as it is ("C:\a\Ann" also matches "C:\a\Anna";
/// relink_folder doesn't). Returns how many image rows changed.
pub fn relink_prefix(conn: &Connection, old_prefix: &str, new_prefix: &str) -> rusqlite::Result<u32> {
    let mut images = 0;
    for (table, col, clash) in PATH_COLUMNS {
        let n = conn.execute(
            &format!(
                "UPDATE {clash} {table} SET {col} = ?2 || substr({col}, length(?1)+1) \
                 WHERE substr({col},1,length(?1)) = ?1"
            ),
            params![old_prefix, new_prefix],
        )?;
        if *table == "images" {
            images = n;
        }
    }
    Ok(images as u32)
}

/// One file (or folder) renamed or moved: its path in all PATH_COLUMNS.
pub fn relink_exact(conn: &Connection, old_path: &str, new_path: &str) -> rusqlite::Result<()> {
    if old_path == new_path || old_path.is_empty() {
        return Ok(());
    }
    for (table, col, clash) in PATH_COLUMNS {
        conn.execute(
            &format!("UPDATE {clash} {table} SET {col} = ?2 WHERE {col} = ?1"),
            params![old_path, new_path],
        )?;
    }
    Ok(())
}

/// A folder renamed or moved: the folder itself and everything under it (both
/// separators), never a neighbour whose name only starts the same ("Ann" / "Anna").
/// Returns how many image rows changed.
pub fn relink_folder(conn: &Connection, old_folder: &str, new_folder: &str) -> rusqlite::Result<u32> {
    let bare = |p: &str| {
        let t = p.trim_end_matches(['\\', '/']);
        if t.is_empty() { p.to_string() } else { t.to_string() }
    };
    let (old, new) = (bare(old_folder), bare(new_folder));
    // (an empty one would be the start of every path)
    if old == new || old.is_empty() {
        return Ok(0);
    }
    relink_exact(conn, &old, &new)?;
    let mut images = 0;
    for sep in ["\\", "/"] {
        images += relink_prefix(conn, &format!("{old}{sep}"), &format!("{new}{sep}"))?;
    }
    Ok(images)
}

/// All media files of one creator's OWN rewards (no borrowed collabs, their files
/// belong to the owner, otherwise the size would count twice).
pub fn artist_own_image_paths(conn: &Connection, artist_id: i64) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT i.file_path FROM images i
           JOIN rewards r ON r.id = i.reward_id
           JOIN periods p ON p.id = r.period_id
          WHERE p.artist_id = ?1",
    )?;
    let rows = stmt.query_map(params![artist_id], |r| r.get::<_, String>(0))?;
    rows.collect()
}

/// Same for the whole library as (artist_id, path), one query instead of one per creator.
pub fn all_own_image_paths(conn: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    let mut stmt = conn.prepare(
        "SELECT p.artist_id, i.file_path FROM images i
           JOIN rewards r ON r.id = i.reward_id
           JOIN periods p ON p.id = r.period_id",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    rows.collect()
}

/// Delete image rows by id (health "prune missing").
/// Their favourites, collection and set entries go too. Their edited versions stay: the
/// picture may only have been renamed or moved outside MiColl, and the next rescan finds
/// it again by its fingerprint (fileprint.rs) with the versions on it.
pub fn delete_images_by_ids(conn: &Connection, ids: &[i64]) -> rusqlite::Result<u32> {
    let mut n = 0u32;
    for id in ids {
        // remove favourites first (the versions stay, see above)
        conn.execute(
            "DELETE FROM wallpaper_favs WHERE file_path IN (SELECT file_path FROM images WHERE id = ?1)",
            params![id],
        )?;
        conn.execute(
            "DELETE FROM favorites WHERE file_path IN (SELECT file_path FROM images WHERE id = ?1)",
            params![id],
        )?;
        conn.execute(
            "DELETE FROM collection_items WHERE file_path IN (SELECT file_path FROM images WHERE id = ?1)",
            params![id],
        )?;
        conn.execute(
            "DELETE FROM wall_set_items WHERE file_path IN (SELECT file_path FROM images WHERE id = ?1)",
            params![id],
        )?;
        n += conn.execute("DELETE FROM images WHERE id = ?1", params![id])? as u32;
    }
    Ok(n)
}

/// Fix previews/covers whose file is gone (e.g. moved). Finds the file again by
/// its "<reward-folder>\<file-name>" tail. Returns how many were fixed.
pub fn repair_missing_previews(conn: &Connection) -> rusqlite::Result<u32> {
    repair_missing_previews_in(conn, None)
}

/// A path inside one of the folders (case and slashes don't matter). None: everywhere.
pub fn in_scope(path: &str, scope: Option<&[String]>) -> bool {
    let Some(dirs) = scope else { return true };
    let p = path.replace('/', "\\").to_lowercase();
    dirs.iter().any(|d| {
        let d = d.replace('/', "\\").trim_end_matches('\\').to_lowercase();
        p == d || p.starts_with(&format!("{d}\\"))
    })
}

/// repair_missing_previews for the covers inside these folders only (a month's rescan
/// looks at that month, not at every cover of the library on the disk).
pub fn repair_missing_previews_in(conn: &Connection, scope: Option<&[String]>) -> rusqlite::Result<u32> {
    // all image paths, normalized
    let images: Vec<String> = {
        let mut stmt = conn.prepare("SELECT file_path FROM images")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let norm = |s: &str| s.replace('/', "\\").to_lowercase();
    let normalized: Vec<(String, String)> = images.iter().map(|p| (p.clone(), norm(p))).collect();

    // the "<parent>\<file>" tail
    let tail_of = |p: &str| -> Option<String> {
        let path = std::path::Path::new(p);
        let file = path.file_name()?.to_string_lossy().to_string();
        match path.parent().and_then(|x| x.file_name()) {
            Some(par) => Some(format!("{}\\{}", par.to_string_lossy(), file)),
            None => Some(file),
        }
    };
    // inside(path, folder), both normalized
    let inside = |p: &str, dir: &str| p.starts_with(&format!("{}\\", dir.trim_end_matches('\\')));

    // files on the MiSD disk aren't gone, just unplugged (relocating them once
    // pointed a cover at another creator's file)
    let mut offline: Vec<String> = {
        let mut stmt = conn.prepare("SELECT folder_path FROM rewards WHERE sd_volume IS NOT NULL")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    offline.extend(get_setting(conn, "sd_root")?.filter(|r| !r.trim().is_empty()));
    let offline: Vec<String> = offline.iter().map(|f| norm(f)).collect();

    // an automatic cover is always inside its own reward folder. If not, the old
    // relocation moved it, so reset it to the reward's first file
    let foreign: Vec<(i64, String, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, folder_path, cover_image FROM rewards \
             WHERE cover_custom = 0 AND cover_image IS NOT NULL AND cover_image <> ''",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut fixed = 0u32;
    for (id, folder, cover) in foreign {
        if inside(&norm(&cover), &norm(&folder)) {
            continue;
        }
        let first: Option<String> = conn.query_row(
            "SELECT MIN(file_path) FROM images WHERE reward_id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        if let Some(first) = first {
            conn.execute("UPDATE rewards SET cover_image = ?2 WHERE id = ?1", params![id, first])?;
            fixed += 1;
        }
    }

    // within = the folder a replacement must come from (the reward's own)
    let relocate = |old: &str, within: Option<&str>| -> Option<String> {
        let old_n = norm(old);
        if offline.iter().any(|d| inside(&old_n, d)) {
            return None; // on the unplugged MiSD disk, not gone
        }
        if std::path::Path::new(old).exists() {
            return None; // not stale
        }
        let within = within.map(norm);
        let tail = norm(&tail_of(old)?);
        let mut fallback: Option<String> = None;
        for (orig, low) in &normalized {
            if low.ends_with(&tail) && within.as_deref().is_none_or(|w| inside(low, w)) {
                if std::path::Path::new(orig).exists() {
                    return Some(orig.clone());
                }
                fallback.get_or_insert_with(|| orig.clone());
            }
        }
        fallback
    };

    for (table, col, own) in [
        ("artists", "preview_image", "NULL"),
        ("periods", "preview_image", "NULL"),
        ("rewards", "cover_image", "folder_path"),
    ] {
        let rows: Vec<(i64, String, Option<String>)> = {
            let mut stmt = conn.prepare(&format!(
                "SELECT id, {col}, {own} FROM {table} WHERE {col} IS NOT NULL AND {col} <> ''"
            ))?;
            let it = stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get(2)?)))?;
            it.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (id, path, within) in rows {
            if !in_scope(&path, scope) {
                continue;
            }
            if let Some(np) = relocate(&path, within.as_deref()) {
                if np != path {
                    conn.execute(
                        &format!("UPDATE {table} SET {col} = ?2 WHERE id = ?1"),
                        params![id, np],
                    )?;
                    fixed += 1;
                }
            }
        }
    }
    Ok(fixed)
}

/// Get a reward's title and folder.
pub fn reward_title_folder(conn: &Connection, id: i64) -> rusqlite::Result<Option<(String, String)>> {
    conn.query_row(
        "SELECT title, folder_path FROM rewards WHERE id = ?1",
        params![id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

/// Save a reward rename: title + folder, and every path in it (files, cover, versions,
/// favourites, collections, sets, previews). The folder was already renamed on disk.
pub fn apply_reward_rename(
    conn: &Connection,
    id: i64,
    new_title: &str,
    old_folder: &str,
    new_folder: &str,
) -> rusqlite::Result<()> {
    relink_folder(conn, old_folder, new_folder)?;
    conn.execute(
        "UPDATE rewards SET title = ?2, folder_path = ?3 WHERE id = ?1",
        params![id, new_title, new_folder],
    )?;
    Ok(())
}

/// Get an image's path, name and reward.
pub fn image_row(conn: &Connection, id: i64) -> rusqlite::Result<Option<(String, Option<String>, i64)>> {
    conn.query_row(
        "SELECT file_path, rel_name, reward_id FROM images WHERE id = ?1",
        params![id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()
}

/// Save an image rename (file already renamed): its path everywhere (versions,
/// favourites, collections, sets, covers, previews) and its name.
pub fn apply_image_rename(
    conn: &Connection,
    id: i64,
    old_path: &str,
    new_path: &str,
    new_rel: &str,
) -> rusqlite::Result<()> {
    relink_exact(conn, old_path, new_path)?;
    conn.execute(
        "UPDATE images SET file_path = ?2, rel_name = ?3 WHERE id = ?1",
        params![id, new_path, new_rel],
    )?;
    Ok(())
}

/// An image with its reward + artist (for the duplicate finder).
pub struct DupRow {
    pub id: i64,
    pub file_path: String,
    pub reward: String,
    pub artist: String,
    pub artist_id: i64,
    pub period_id: i64,
    pub reward_id: i64,
    pub platform: Option<String>,
    /// The month's label ("2024 · 03"), for grouping by reward.
    pub period: String,
}

/// All images with reward + artist.
pub fn images_for_dup(conn: &Connection) -> rusqlite::Result<Vec<DupRow>> {
    let mut stmt = conn.prepare(
        "SELECT i.id, i.file_path, r.title, a.name, a.id, p.id, r.id, p.platform, p.label
         FROM images i
         JOIN rewards r ON i.reward_id = r.id
         JOIN periods p ON r.period_id = p.id
         JOIN artists a ON p.artist_id = a.id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(DupRow {
                id: r.get(0)?,
                file_path: r.get(1)?,
                reward: r.get(2)?,
                artist: r.get(3)?,
                artist_id: r.get(4)?,
                period_id: r.get(5)?,
                reward_id: r.get(6)?,
                platform: r.get(7)?,
                period: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// All images as (artist_id, artist_name, file_path) for the storage stats.
pub fn images_with_artist(conn: &Connection) -> rusqlite::Result<Vec<(i64, String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT a.id, a.name, i.file_path
         FROM images i
         JOIN rewards r ON i.reward_id = r.id
         JOIN periods p ON r.period_id = p.id
         JOIN artists a ON p.artist_id = a.id",
    )?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// All image paths (for the disk size).
pub fn all_image_paths(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT file_path FROM images")?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn reward_folder(conn: &Connection, reward_id: i64) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT folder_path FROM rewards WHERE id = ?1",
        params![reward_id],
        |r| r.get::<_, String>(0),
    )
    .optional()
}

/// Remove empty periods. Empty periods of manual artists stay (platform tabs).
/// The creator card itself is NEVER removed here: that used to throw away
/// aliases, links, notes, tags etc. An empty card is fine, deleting a creator
/// is done on purpose from the card.
/// A named card of a monthly platform ("Videos") stays empty too: the user made it
/// and deletes it on purpose.
fn prune(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM periods
         WHERE id NOT IN (SELECT DISTINCT period_id FROM rewards)
           AND skipped = 0
           -- a month with a note stays (the note would go with it)
           AND TRIM(COALESCE(notes, '')) = ''
           -- and one made by hand while empty
           AND kept = 0
           AND artist_id NOT IN (SELECT id FROM artists WHERE manual = 1)
           AND NOT (
               month >= 13 AND (year >= 1000 OR year IS NULL)
               AND EXISTS (SELECT 1 FROM custom_names c
                            WHERE c.artist_id = periods.artist_id
                              AND c.platform = COALESCE(periods.platform, 'Unsorted')
                              AND c.year = COALESCE(periods.year, 0) AND c.month = periods.month)
               AND (SELECT COALESCE(
                        pnd.release_style,
                        CASE WHEN pnd.no_dates = 1 THEN 'none' END,
                        a.release_style,
                        CASE WHEN a.no_dates = 1 THEN 'none' ELSE 'monthly' END)
                      FROM artists a
                      LEFT JOIN platform_no_dates pnd
                             ON pnd.artist_id = a.id AND pnd.platform = COALESCE(periods.platform, 'Unsorted')
                     WHERE a.id = periods.artist_id) = 'monthly'
           )",
        [],
    )?;
    Ok(())
}

/// Delete a period (and its rewards/images), then clean up.
pub fn delete_period(conn: &Connection, period_id: i64) -> rusqlite::Result<()> {
    let paths: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT i.file_path FROM images i JOIN rewards r ON r.id = i.reward_id WHERE r.period_id = ?1",
        )?;
        let rows = stmt.query_map(params![period_id], |r| r.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    delete_versions_for_orig_paths(conn, &paths)?;
    conn.execute("DELETE FROM periods WHERE id = ?1", params![period_id])?;
    prune(conn)
}

/// Delete rewards (and their images), then clean up.
pub fn delete_rewards(conn: &Connection, ids: &[i64]) -> rusqlite::Result<()> {
    let paths = image_paths_for_rewards(conn, ids)?;
    delete_versions_for_orig_paths(conn, &paths)?;
    for id in ids {
        conn.execute("DELETE FROM rewards WHERE id = ?1", params![id])?;
    }
    prune(conn)
}

pub fn image_path(conn: &Connection, image_id: i64) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT file_path FROM images WHERE id = ?1",
        params![image_id],
        |r| r.get::<_, String>(0),
    )
    .optional()
}

/// Add a new file (e.g. an edited copy) to the same reward as an existing image.
/// false if the reference isn't indexed. Idempotent.
pub fn add_image_beside(
    conn: &Connection,
    reference_path: &str,
    new_path: &str,
) -> rusqlite::Result<bool> {
    let reward_id: Option<i64> = conn
        .query_row(
            "SELECT reward_id FROM images WHERE file_path = ?1",
            params![reference_path],
            |r| r.get(0),
        )
        .optional()?;
    let Some(reward_id) = reward_id else {
        return Ok(false);
    };
    let already: Option<i64> = conn
        .query_row(
            "SELECT id FROM images WHERE file_path = ?1",
            params![new_path],
            |r| r.get(0),
        )
        .optional()?;
    if already.is_some() {
        return Ok(true);
    }
    let next_sort: i64 = conn.query_row(
        "SELECT COALESCE(MAX(sort) + 1, 0) FROM images WHERE reward_id = ?1",
        params![reward_id],
        |r| r.get(0),
    )?;
    let rel = std::path::Path::new(new_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(new_path);
    conn.execute(
        "INSERT INTO images(reward_id, file_path, rel_name, sort) VALUES(?1, ?2, ?3, ?4)",
        params![reward_id, new_path, rel, next_sort],
    )?;
    conn.execute(
        "UPDATE rewards
            SET image_count = image_count + 1,
                status = CASE WHEN status = 'missing' THEN 'owned' ELSE status END
          WHERE id = ?1",
        params![reward_id],
    )?;
    Ok(true)
}

/// Delete one image. If it was the last one, delete the reward too,
/// otherwise update the cover and count.
pub fn delete_image(conn: &Connection, image_id: i64) -> rusqlite::Result<()> {
    let reward_id: Option<i64> = conn
        .query_row(
            "SELECT reward_id FROM images WHERE id = ?1",
            params![image_id],
            |r| r.get(0),
        )
        .optional()?;
    // remove favourites of this file
    conn.execute(
        "DELETE FROM wallpaper_favs WHERE file_path IN (SELECT file_path FROM images WHERE id = ?1)",
        params![image_id],
    )?;
    conn.execute(
        "DELETE FROM favorites WHERE file_path IN (SELECT file_path FROM images WHERE id = ?1)",
        params![image_id],
    )?;
    conn.execute(
        "DELETE FROM collection_items WHERE file_path IN (SELECT file_path FROM images WHERE id = ?1)",
        params![image_id],
    )?;
    conn.execute(
        "DELETE FROM wall_set_items WHERE file_path IN (SELECT file_path FROM images WHERE id = ?1)",
        params![image_id],
    )?;
    // remove edit versions of this file
    let gone = image_path(conn, image_id)?;
    if let Some(p) = &gone {
        delete_versions_for_orig_paths(conn, &[p.clone()])?;
    }
    conn.execute("DELETE FROM images WHERE id = ?1", params![image_id])?;
    if let Some(rid) = reward_id {
        let remaining: i64 =
            conn.query_row("SELECT COUNT(*) FROM images WHERE reward_id = ?1", params![rid], |r| {
                r.get(0)
            })?;
        if remaining == 0 {
            conn.execute("DELETE FROM rewards WHERE id = ?1", params![rid])?;
            prune(conn)?;
        } else {
            conn.execute("UPDATE rewards SET image_count = ?1 WHERE id = ?2", params![remaining, rid])?;
            // the cover was this picture (or there's none): the next one where the viewer's
            // order starts (a saved folder order, the reward's or the creator's). Any other
            // cover stays, a picked one too
            let cover: Option<String> = conn
                .query_row("SELECT cover_image FROM rewards WHERE id = ?1", params![rid], |r| r.get(0))
                .optional()?
                .flatten();
            if cover.is_none() || cover == gone {
                conn.execute("UPDATE rewards SET cover_image = NULL, cover_custom = 0 WHERE id = ?1", params![rid])?;
            }
            refresh_auto_cover(conn, rid, None)?;
            // only videos or other files left: the first of them, as before
            conn.execute(
                "UPDATE rewards SET cover_image =
                   (SELECT file_path FROM images WHERE reward_id = ?1 ORDER BY sort, rel_name LIMIT 1)
                 WHERE id = ?1 AND cover_image IS NULL",
                params![rid],
            )?;
        }
    }
    Ok(())
}

/// Delete all indexed content and roots. Settings stay.
pub fn clear_library(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "DELETE FROM images;
         DELETE FROM rewards;
         DELETE FROM periods;
         DELETE FROM artists;
         DELETE FROM roots;
         DELETE FROM wallpaper_favs;
         DELETE FROM favorites;
         -- Memberships go with the files; the collections themselves (the user's own
         -- groupings) survive a library wipe, like their settings do.
         DELETE FROM collection_items;
         DELETE FROM wall_set_items;
         DELETE FROM image_active_version;
         DELETE FROM image_versions;",
    )
}

/* ---- full library load ----------------------------------------------- */

/// "Unsorted" = NULL platform, and platforms can have different case, so compare with this
fn norm_platform(p: Option<&str>) -> String {
    p.map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unsorted")
        .to_lowercase()
}

/// Id for a period that only exists in a collaborator's view. Negative and unique,
/// stable across refreshes (React keys, routes). A command with this id finds nothing.
fn virtual_period_id(partner_artist_id: i64, owner_period_id: i64) -> i64 {
    -(((partner_artist_id & 0x7FFF_FFFF) << 32) | (owner_period_id & 0xFFFF_FFFF))
}

/// One borrowed reward (owned by one creator, credited to another).
struct Borrowed {
    reward: Reward,
    owner_period_id: i64,
    platform: Option<String>,
    year: Option<i64>,
    month: Option<i64>,
    number: Option<i64>,
    span: i64,
    label: String,
    folder_path: String,
}

pub fn get_library(conn: &Connection) -> rusqlite::Result<Vec<Artist>> {
    use std::collections::HashMap;

    // collab links loaded ONCE for the whole library (empty if nobody uses collabs)
    let mut borrowed_by_partner: HashMap<i64, Vec<Borrowed>> = HashMap::new();
    let mut chips: HashMap<i64, Vec<CollabRef>> = HashMap::new();
    {
        // skip self-links (two tiles with the same key)
        let mut stmt = conn.prepare(
            "SELECT c.artist_id,
                    r.id, r.title, r.category, r.folder_path, r.cover_image, r.status,
                    r.is_root, r.image_count, r.sd_marked, r.sd_volume,
                    p.id, p.platform, p.year, p.month, p.number, p.span, p.label, p.folder_path,
                    oa.id, oa.name, r.cover_custom, r.sd_backup, r.sd_backup_at, r.fresh, r.wished,
                    r.is_extra, r.is_partial, coalesce(nullif(trim(r.tier), ''), p.tier), r.notes,
                    nullif(trim(r.tier), '') IS NULL AND p.tier IS NOT NULL,
                    coalesce(r.access, p.access), r.access IS NULL AND p.access IS NOT NULL,
                    r.card_note, r.tags
             FROM reward_collabs c
             JOIN rewards r  ON r.id = c.reward_id
             JOIN periods p  ON p.id = r.period_id
             JOIN artists oa ON oa.id = p.artist_id
             WHERE c.artist_id <> p.artist_id
             ORDER BY p.id, r.category IS NULL DESC, r.title COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |r| {
            let owner = CollabRef {
                artist_id: r.get(19)?,
                artist_name: r.get(20)?,
            };
            Ok((
                r.get::<_, i64>(0)?,
                Borrowed {
                    reward: Reward {
                        id: r.get(1)?,
                        title: r.get(2)?,
                        category: r.get(3)?,
                        folder_path: r.get(4)?,
                        cover_image: r.get(5)?,
                        cover_custom: r.get::<_, i64>(21)? != 0,
                        status: r.get(6)?,
                        is_root: r.get::<_, i64>(7)? != 0,
                        is_extra: r.get::<_, i64>(26)? != 0,
                        is_partial: r.get::<_, i64>(27)? != 0,
                        tier: r.get(28)?,
                        tier_inherited: r.get::<_, i64>(30)? != 0,
                        access: r.get(31)?,
                        access_inherited: r.get::<_, i64>(32)? != 0,
                        notes: r.get(29)?,
                        card_note: r.get(33)?,
                        tags: tags_from_json(r.get(34)?),
                        image_count: r.get(8)?,
                        sd_marked: r.get::<_, i64>(9)? == 1,
                        sd_volume: r.get(10)?,
                        sd_backup_marked: r.get::<_, i64>(9)? == 2,
                        sd_backup: r.get(22)?,
                        sd_backup_at: r.get(23)?,
                        fresh: r.get::<_, i64>(24)? != 0,
                        wished: r.get(25)?,
                        collab_from: Some(owner),
                        collab_with: Vec::new(),
                        images: Vec::new(),
                    },
                    owner_period_id: r.get(11)?,
                    platform: r.get(12)?,
                    year: r.get(13)?,
                    month: r.get(14)?,
                    number: r.get(15)?,
                    span: r.get(16)?,
                    label: r.get(17)?,
                    folder_path: r.get(18)?,
                },
            ))
        })?;
        for row in rows {
            let (partner, b) = row?;
            borrowed_by_partner.entry(partner).or_default().push(b);
        }

        let mut stmt = conn.prepare(
            "SELECT c.reward_id, a.id, a.name
             FROM reward_collabs c JOIN artists a ON a.id = c.artist_id
             ORDER BY a.name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                CollabRef {
                    artist_id: r.get(1)?,
                    artist_name: r.get(2)?,
                },
            ))
        })?;
        for row in rows {
            let (rid, cr) = row?;
            chips.entry(rid).or_default().push(cr);
        }
    }

    // platform style overrides for all artists at once (was one query per artist)
    let mut style_overrides: HashMap<(i64, String), String> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT artist_id, platform,
                    COALESCE(release_style, CASE WHEN no_dates = 1 THEN 'none' ELSE 'monthly' END)
             FROM platform_no_dates",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                (r.get::<_, i64>(0)?, r.get::<_, String>(1)?),
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (k, v) = row?;
            style_overrides.insert(k, v);
        }
    }

    let mut artists: Vec<Artist> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, name, preview_image, no_dates, tag, links, kind, template_source, template_verified, tags,
                    COALESCE(updated_at, created_at), notes, wallpaper_fav, aliases,
                    COALESCE(release_style, CASE WHEN no_dates = 1 THEN 'none' ELSE 'monthly' END),
                    hidden, graveyard, tier_list
             FROM artists ORDER BY name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Artist {
                id: r.get(0)?,
                name: r.get(1)?,
                preview_image: r.get(2)?,
                no_dates: r.get::<_, i64>(3)? != 0,
                no_dates_platforms: Vec::new(),
                release_style: r.get(14)?,
                platform_styles: Vec::new(),
                tag: r.get(4)?,
                links: r.get(5)?,
                kind: r.get(6)?,
                template_source: r.get(7)?,
                template_verified: r.get::<_, i64>(8)? != 0,
                tags: r.get(9)?,
                updated_at: r.get(10)?,
                notes: r.get(11)?,
                wallpaper_fav: r.get::<_, i64>(12)? != 0,
                aliases: r.get(13)?,
                tier_list: r.get(17)?,
                hidden: r.get::<_, i64>(15)? != 0,
                graveyard: r.get::<_, i64>(16)? != 0,
                periods: Vec::new(),
            })
        })?;
        for a in rows {
            artists.push(a?);
        }
    }

    for artist in artists.iter_mut() {
        let mut periods: Vec<Period> = Vec::new();
        {
            let mut stmt = conn.prepare_cached(
                "SELECT id, platform, year, month, span, label, folder_path, needs_review, preview_image, official_total, skipped, verified, open_as_cards, number,
                        tier, access,
                        (SELECT c.name FROM custom_names c
                          WHERE c.artist_id = p.artist_id AND c.platform = COALESCE(p.platform, 'Unsorted')
                            AND c.year = p.year AND c.month = 0),
                        (SELECT o.position FROM custom_order o
                          WHERE o.artist_id = p.artist_id AND o.platform = COALESCE(p.platform, 'Unsorted')
                            AND o.year = p.year AND o.month = 0),
                        (SELECT o.position FROM custom_order o
                          WHERE o.artist_id = p.artist_id AND o.platform = COALESCE(p.platform, 'Unsorted')
                            AND o.year = p.year AND o.month = p.month),
                        notes
                 FROM periods p WHERE artist_id = ?1
                 ORDER BY year DESC, month DESC, number DESC, label DESC",
            )?;
            let rows = stmt.query_map(params![artist.id], |r| {
                Ok(Period {
                    id: r.get(0)?,
                    platform: r.get(1)?,
                    year: r.get(2)?,
                    month: r.get(3)?,
                    number: r.get(13)?,
                    year_name: r.get(16)?,
                    year_pos: r.get(17)?,
                    month_pos: r.get(18)?,
                    span: r.get(4)?,
                    label: r.get(5)?,
                    folder_path: r.get(6)?,
                    needs_review: r.get::<_, i64>(7)? != 0,
                    preview_image: r.get(8)?,
                    official_total: r.get(9)?,
                    skipped: r.get::<_, i64>(10)? != 0,
                    verified: r.get::<_, i64>(11)? != 0,
                    open_as_cards: r.get::<_, i64>(12)? != 0,
                    tier: r.get(14)?,
                    access: r.get(15)?,
                    notes: r.get(19)?,
                    collab_only: false,
                    rewards: Vec::new(),
                })
            })?;
            for p in rows {
                periods.push(p?);
            }
        }

        for period in periods.iter_mut() {
            let mut rewards: Vec<Reward> = Vec::new();
            {
                // light load: only the count, images are loaded per artist with
                // artist_images
                let mut stmt = conn.prepare_cached(
                    "SELECT id, title, category, folder_path, cover_image, status, is_root, image_count,
                            sd_marked, sd_volume, cover_custom, sd_backup, sd_backup_at, fresh, wished,
                            is_extra, is_partial, tier, notes, access, card_note, tags
                     FROM rewards WHERE period_id = ?1
                     ORDER BY category IS NULL DESC, title COLLATE NOCASE",
                )?;
                let rows = stmt.query_map(params![period.id], |r| {
                    Ok(Reward {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        category: r.get(2)?,
                        folder_path: r.get(3)?,
                        cover_image: r.get(4)?,
                        cover_custom: r.get::<_, i64>(10)? != 0,
                        status: r.get(5)?,
                        is_root: r.get::<_, i64>(6)? != 0,
                        is_extra: r.get::<_, i64>(15)? != 0,
                        is_partial: r.get::<_, i64>(16)? != 0,
                        tier: r.get(17)?,
                        tier_inherited: false,
                        access: r.get(19)?,
                        access_inherited: false,
                        notes: r.get(18)?,
                        card_note: r.get(20)?,
                        tags: tags_from_json(r.get(21)?),
                        image_count: r.get(7)?,
                        sd_marked: r.get::<_, i64>(8)? == 1,
                        sd_volume: r.get(9)?,
                        sd_backup_marked: r.get::<_, i64>(8)? == 2,
                        sd_backup: r.get(11)?,
                        sd_backup_at: r.get(12)?,
                        fresh: r.get::<_, i64>(13)? != 0,
                        wished: r.get(14)?,
                        collab_from: None,
                        collab_with: Vec::new(),
                        images: Vec::new(),
                    })
                })?;
                for rw in rows {
                    rewards.push(rw?);
                }
            }
            for rw in rewards.iter_mut() {
                rw.collab_with = chips.get(&rw.id).cloned().unwrap_or_default();
                // no own tier: the month's
                if rw.tier.as_deref().is_none_or(|t| t.trim().is_empty()) && period.tier.is_some() {
                    rw.tier = period.tier.clone();
                    rw.tier_inherited = true;
                }
                if rw.access.is_none() && period.access.is_some() {
                    rw.access = period.access.clone();
                    rw.access_inherited = true;
                }
            }
            period.rewards = rewards;
        }
        artist.periods = periods;

        // add this creator's borrowed rewards to the tree. BEFORE the styles below,
        // because a borrowed reward can add a platform the creator has no periods on
        if let Some(items) = borrowed_by_partner.remove(&artist.id) {
            for b in items {
                let want = norm_platform(b.platform.as_deref());
                let display = b
                    .platform
                    .clone()
                    .unwrap_or_else(|| "Unsorted".to_string());
                let style = style_overrides
                    .get(&(artist.id, display.clone()))
                    .cloned()
                    .unwrap_or_else(|| artist.release_style.clone());
                // only monthly creators have year/month, the others get the unscheduled
                // bucket
                let (want_year, want_month, want_number) = if style == "monthly" {
                    (b.year, b.month, b.number)
                } else {
                    (None, None, None)
                };
                let mut reward = b.reward;
                reward.collab_with = chips.get(&reward.id).cloned().unwrap_or_default();

                // reuse a matching period (also a ghost made earlier in this loop)
                let existing = artist.periods.iter().position(|p| {
                    norm_platform(p.platform.as_deref()) == want
                        && p.year == want_year
                        && p.month == want_month
                        && p.number == want_number
                });
                match existing {
                    Some(i) => artist.periods[i].rewards.push(reward),
                    None => artist.periods.push(Period {
                        id: virtual_period_id(artist.id, b.owner_period_id),
                        platform: b.platform.clone(),
                        year: want_year,
                        month: want_month,
                        number: want_number,
                        year_name: None,
                        year_pos: None,
                        month_pos: None,
                        span: b.span,
                        label: b.label.clone(),
                        folder_path: b.folder_path.clone(),
                        needs_review: false,
                        skipped: false,
                        verified: false,
                        preview_image: None,
                        // no template ratio on a month that only shows someone else's work
                        official_total: None,
                        // never jump straight into the viewer from a ghost month
                        open_as_cards: true,
                        tier: None,
                        access: None,
                        notes: None,
                        collab_only: true,
                        rewards: vec![reward],
                    }),
                }
            }
            // keep the period order (DESC, NULLs last), otherwise ghosts end up at the end
            artist.periods.sort_by(|a, b| {
                b.year
                    .cmp(&a.year)
                    .then(b.month.cmp(&a.month))
                    .then(b.number.cmp(&a.number))
                    .then(b.label.cmp(&a.label))
            });
        }

        // release style per platform: override or the artist default
        // (no_dates_platforms kept for older frontend code)
        {
            let mut seen = std::collections::HashSet::new();
            let mut styles = Vec::new();
            let mut dateless = Vec::new();
            for p in &artist.periods {
                let name = p.platform.clone().unwrap_or_else(|| "Unsorted".to_string());
                if !seen.insert(name.clone()) {
                    continue;
                }
                let style = style_overrides
                    .get(&(artist.id, name.clone()))
                    .cloned()
                    .unwrap_or_else(|| artist.release_style.clone());
                if style == "none" {
                    dateless.push(name.clone());
                }
                styles.push(PlatformStyle { platform: name, style });
            }
            artist.no_dates_platforms = dateless;
            artist.platform_styles = styles;
        }
    }

    Ok(artists)
}

/// All images of one artist, grouped per reward (one query).
pub fn artist_images(conn: &Connection, artist_id: i64) -> rusqlite::Result<Vec<RewardImages>> {
    let mut stmt = conn.prepare(
        "SELECT i.reward_id, i.id, i.file_path, i.rel_name,
                (wf.file_path IS NOT NULL) AS fav_wp,
                (fv.file_path IS NOT NULL) AS fav,
                COALESCE(v.file_path, i.file_path) AS display_path,
                (SELECT COUNT(*) FROM image_versions ivc WHERE ivc.orig_path = i.file_path) AS version_count,
                (av.version_id IS NULL) AS on_original,
                (SELECT GROUP_CONCAT(ci.collection_id)
                   FROM collection_items ci WHERE ci.file_path = i.file_path) AS colls
         FROM images i
         JOIN rewards r ON r.id = i.reward_id
         JOIN periods p ON p.id = r.period_id
         LEFT JOIN wallpaper_favs wf ON wf.file_path = i.file_path
         LEFT JOIN favorites      fv ON fv.file_path = i.file_path
         LEFT JOIN image_active_version av ON av.orig_path = i.file_path
         LEFT JOIN image_versions       v  ON v.id = av.version_id
         WHERE p.artist_id = ?1
            OR EXISTS (SELECT 1 FROM reward_collabs c
                        WHERE c.reward_id = r.id AND c.artist_id = ?1)
         ORDER BY i.reward_id, i.sort, i.rel_name",
    )?;
    let rows = stmt.query_map(params![artist_id], |r| {
        let file_path: String = r.get(2)?;
        let display_path: String = r.get(6)?;
        Ok((
            r.get::<_, i64>(0)?,
            ImageItem {
                id: r.get(1)?,
                file_path,
                display_path,
                version_count: r.get::<_, i64>(7)?,
                on_original: r.get::<_, i64>(8)? != 0,
                rel_name: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                fav_wallpaper: r.get::<_, i64>(4)? != 0,
                favorite: r.get::<_, i64>(5)? != 0,
                // GROUP_CONCAT gives NULL for none, "3,7" otherwise
                collections: r
                    .get::<_, Option<String>>(9)?
                    .map(|s| s.split(',').filter_map(|p| p.trim().parse::<i64>().ok()).collect())
                    .unwrap_or_default(),
            },
        ))
    })?;
    // rows are sorted by reward_id, so append to the last group
    let mut out: Vec<RewardImages> = Vec::new();
    for row in rows {
        let (rid, im) = row?;
        match out.last_mut() {
            Some(last) if last.reward_id == rid => last.images.push(im),
            _ => out.push(RewardImages { reward_id: rid, images: vec![im] }),
        }
    }
    Ok(out)
}

/* ---- Collabs ---------------------------------------------------------- */

/// A collab link whose folder is gone (shown in library health).
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BrokenCollab {
    pub reward_id: i64,
    pub title: String,
    pub owner_name: String,
    pub partner_name: String,
    pub folder_path: String,
}

/// Credit a reward to collab creators (replaces the whole list, empty clears it).
/// The reward doesn't move, partners only show a read-only copy.
pub fn set_reward_collabs(
    conn: &Connection,
    reward_id: i64,
    artist_ids: &[i64],
) -> rusqlite::Result<()> {
    let owner: i64 = conn.query_row(
        "SELECT p.artist_id FROM rewards r JOIN periods p ON p.id = r.period_id
          WHERE r.id = ?1",
        params![reward_id],
        |r| r.get(0),
    )?;
    conn.execute(
        "DELETE FROM reward_collabs WHERE reward_id = ?1",
        params![reward_id],
    )?;
    let mut stmt = conn
        .prepare("INSERT OR IGNORE INTO reward_collabs(reward_id, artist_id) VALUES(?1, ?2)")?;
    for id in artist_ids {
        // never a collab with its own creator
        if *id == owner {
            continue;
        }
        stmt.execute(params![reward_id, id])?;
        // a credited creator must survive prune (it would delete the link)
        conn.execute(
            "UPDATE artists SET manual = 1 WHERE id = ?1",
            params![id],
        )?;
    }
    Ok(())
}

/// The creator who owns a reward.
pub fn reward_owner(conn: &Connection, reward_id: i64) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT p.artist_id FROM rewards r JOIN periods p ON p.id = r.period_id
          WHERE r.id = ?1",
        params![reward_id],
        |r| r.get(0),
    )
    .optional()
}

/// Collab links whose folder is gone (renamed outside MiColl).
pub fn broken_collabs(conn: &Connection) -> rusqlite::Result<Vec<BrokenCollab>> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.title, r.folder_path, oa.name, pa.name
         FROM reward_collabs c
         JOIN rewards r  ON r.id = c.reward_id
         JOIN periods p  ON p.id = r.period_id
         JOIN artists oa ON oa.id = p.artist_id
         JOIN artists pa ON pa.id = c.artist_id
         ORDER BY oa.name COLLATE NOCASE, r.title COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(BrokenCollab {
            reward_id: r.get(0)?,
            title: r.get(1)?,
            folder_path: r.get(2)?,
            owner_name: r.get(3)?,
            partner_name: r.get(4)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        let b = row?;
        if !Path::new(&b.folder_path).exists() {
            out.push(b);
        }
    }
    Ok(out)
}

/// Remove only those links, never the reward rows (that's "Prune missing").
pub fn clear_broken_collabs(conn: &Connection) -> rusqlite::Result<u32> {
    let broken = broken_collabs(conn)?;
    let mut n = 0u32;
    for b in &broken {
        n += conn.execute(
            "DELETE FROM reward_collabs WHERE reward_id = ?1",
            params![b.reward_id],
        )? as u32;
    }
    Ok(n)
}

/* ---- Image versions (non-destructive edit history) -------------------- */

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ImageVersion {
    pub id: i64,
    pub orig_path: String,
    pub file_path: String,
    pub label: Option<String>,
    pub created_at: Option<String>,
}

/// Save a new version for orig_path (the file is already written). Returns its id.
pub fn add_image_version(
    conn: &Connection,
    orig_path: &str,
    file_path: &str,
    label: Option<&str>,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO image_versions(orig_path, file_path, label) VALUES(?1, ?2, ?3)",
        params![orig_path, file_path, label],
    )?;
    Ok(conn.last_insert_rowid())
}

/// All versions of an image + the active one (None = original).
pub fn list_image_versions(
    conn: &Connection,
    orig_path: &str,
) -> rusqlite::Result<(Vec<ImageVersion>, Option<i64>)> {
    let mut stmt = conn.prepare(
        "SELECT id, orig_path, file_path, label, created_at
         FROM image_versions WHERE orig_path = ?1 ORDER BY id",
    )?;
    let versions = stmt
        .query_map(params![orig_path], |r| {
            Ok(ImageVersion {
                id: r.get(0)?,
                orig_path: r.get(1)?,
                file_path: r.get(2)?,
                label: r.get(3)?,
                created_at: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let active: Option<i64> = conn
        .query_row(
            "SELECT version_id FROM image_active_version WHERE orig_path = ?1",
            params![orig_path],
            |r| r.get(0),
        )
        .optional()?;
    Ok((versions, active))
}

/// Pick which version is shown, None = original.
pub fn set_active_version(
    conn: &Connection,
    orig_path: &str,
    version_id: Option<i64>,
) -> rusqlite::Result<()> {
    match version_id {
        Some(v) => {
            conn.execute(
                "INSERT INTO image_active_version(orig_path, version_id) VALUES(?1, ?2)
                 ON CONFLICT(orig_path) DO UPDATE SET version_id = ?2",
                params![orig_path, v],
            )?;
        }
        None => {
            conn.execute(
                "DELETE FROM image_active_version WHERE orig_path = ?1",
                params![orig_path],
            )?;
        }
    }
    Ok(())
}

/// Delete one version, returns its file path so it can be trashed.
/// The active row cascades away.
pub fn delete_image_version(conn: &Connection, version_id: i64) -> rusqlite::Result<Option<String>> {
    let fp: Option<String> = conn
        .query_row(
            "SELECT file_path FROM image_versions WHERE id = ?1",
            params![version_id],
            |r| r.get(0),
        )
        .optional()?;
    conn.execute("DELETE FROM image_versions WHERE id = ?1", params![version_id])?;
    Ok(fp)
}

/// Original paths of some rewards (to clean up versions on delete).
pub fn image_paths_for_rewards(conn: &Connection, reward_ids: &[i64]) -> rusqlite::Result<Vec<String>> {
    let mut out = Vec::new();
    let mut stmt = conn.prepare("SELECT file_path FROM images WHERE reward_id = ?1")?;
    for id in reward_ids {
        let rows = stmt.query_map(params![id], |r| r.get::<_, String>(0))?;
        for p in rows {
            out.push(p?);
        }
    }
    Ok(out)
}

/// Original paths of a whole artist (versions cleanup).
pub fn image_paths_for_artist(conn: &Connection, artist_id: i64) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT i.file_path FROM images i
         JOIN rewards r ON r.id = i.reward_id
         JOIN periods p ON p.id = r.period_id
         WHERE p.artist_id = ?1",
    )?;
    let rows = stmt.query_map(params![artist_id], |r| r.get::<_, String>(0))?;
    rows.collect()
}

/// All version file paths of these originals (for trashing).
pub fn version_files_for_orig_paths(
    conn: &Connection,
    orig_paths: &[String],
) -> rusqlite::Result<Vec<String>> {
    let mut out = Vec::new();
    let mut stmt = conn.prepare("SELECT file_path FROM image_versions WHERE orig_path = ?1")?;
    for p in orig_paths {
        let rows = stmt.query_map(params![p], |r| r.get::<_, String>(0))?;
        for fp in rows {
            out.push(fp?);
        }
    }
    Ok(out)
}

/// Delete all version rows of these originals.
pub fn delete_versions_for_orig_paths(conn: &Connection, orig_paths: &[String]) -> rusqlite::Result<()> {
    for p in orig_paths {
        // also delete the active rows explicitly
        conn.execute("DELETE FROM image_active_version WHERE orig_path = ?1", params![p])?;
        conn.execute("DELETE FROM image_versions WHERE orig_path = ?1", params![p])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A month made by hand while empty stays when the library is cleaned up, another
    /// empty one goes.
    #[test]
    fn a_month_made_empty_by_hand_stays() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO artists(id, name) VALUES(1, 'Nora');
             INSERT INTO periods(id, artist_id, platform, year, month, span, label, folder_path, kept) VALUES
               (1, 1, 'P', 2024, 1, 1, '2024-01', 'k1', 1), (2, 1, 'P', 2024, 2, 1, '2024-02', 'k2', 0);",
        )
        .unwrap();
        prune(&conn).unwrap();
        let left: Vec<i64> = conn.prepare("SELECT id FROM periods").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
        assert_eq!(left, vec![1]);
    }

    /// The cover picture deleted: the next cover comes where the saved folder order
    /// starts (Photoshoot before Backstage), not A-Z. Another picture deleted: the cover
    /// stays, a picked one too.
    #[test]
    fn a_deleted_cover_makes_way_for_the_ordered_one() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO artists(id, name) VALUES(1, 'Nora');
             INSERT INTO periods(id, artist_id, platform, year, month, span, label, folder_path) VALUES(1, 1, 'P', 2026, 3, 1, 'm', 'k');
             INSERT INTO rewards(id, period_id, title, folder_path, image_count) VALUES(1, 1, 'R', 'C:\\R', 4);
             INSERT INTO images(id, reward_id, file_path, rel_name, sort) VALUES
               (1, 1, 'C:\\R\\Backstage\\01.jpg', 'Backstage/01.jpg', 0),
               (2, 1, 'C:\\R\\Backstage\\02.jpg', 'Backstage/02.jpg', 1),
               (3, 1, 'C:\\R\\Photoshoot\\01.jpg', 'Photoshoot/01.jpg', 2),
               (4, 1, 'C:\\R\\Photoshoot\\02.jpg', 'Photoshoot/02.jpg', 3);",
        )
        .unwrap();
        // the creator's order: Photoshoot first
        set_setting(&conn, "folder_order:artist:1", r#"["Photoshoot"]"#).unwrap();
        follow_folder_order(&conn, 1).unwrap();
        let cover = |c: &Connection| c.query_row("SELECT cover_image FROM rewards WHERE id = 1", [], |r| r.get::<_, String>(0)).unwrap();
        assert_eq!(cover(&conn), "C:\\R\\Photoshoot\\01.jpg");
        delete_image(&conn, 3).unwrap();
        assert_eq!(cover(&conn), "C:\\R\\Photoshoot\\02.jpg");
        // another picture goes: the cover stays
        delete_image(&conn, 1).unwrap();
        assert_eq!(cover(&conn), "C:\\R\\Photoshoot\\02.jpg");
        // a picked cover stays when another picture goes
        conn.execute("UPDATE rewards SET cover_image = 'C:\\R\\Backstage\\02.jpg', cover_custom = 1 WHERE id = 1", []).unwrap();
        delete_image(&conn, 4).unwrap();
        assert_eq!(cover(&conn), "C:\\R\\Backstage\\02.jpg");
    }

    /// A card note is trimmed, cut to CARD_NOTE_MAX and blank removes it; a rescan's
    /// reload shows it.
    #[test]
    fn card_notes_are_short_and_kept() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute("INSERT INTO artists(name) VALUES('A')", []).unwrap();
        let aid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO periods(artist_id, platform, year, month, span, label, folder_path) VALUES(?1, 'P', 2026, 3, 1, 'm', 'k')",
            params![aid],
        )
        .unwrap();
        let pid = conn.last_insert_rowid();
        for t in ["One", "Two"] {
            conn.execute(
                "INSERT INTO rewards(period_id, title, folder_path, image_count) VALUES(?1, ?2, ?3, 0)",
                params![pid, t, format!("C:/x/{t}")],
            )
            .unwrap();
        }
        let note = |t: &str| -> Option<String> {
            conn.query_row("SELECT card_note FROM rewards WHERE title = ?1", [t], |r| r.get(0)).unwrap()
        };
        assert_eq!(set_rewards_card_note(&conn, &[1, 2], Some("  Bonus PSD ")).unwrap(), 2);
        assert_eq!(note("One").as_deref(), Some("Bonus PSD"));
        assert_eq!(note("Two").as_deref(), Some("Bonus PSD"));
        set_rewards_card_note(&conn, &[1], Some("a very long note that never fits")).unwrap();
        assert_eq!(note("One").map(|n| n.chars().count()), Some(CARD_NOTE_MAX));
        set_rewards_card_note(&conn, &[2], Some("   ")).unwrap();
        assert_eq!(note("Two"), None);
        let lib = get_library(&conn).unwrap();
        let r = &lib[0].periods[0].rewards;
        assert!(r.iter().any(|x| x.card_note.as_deref() == Some("a very long note tha")));
    }

    fn tag_fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        for name in ["Nora", "Mira"] {
            conn.execute("INSERT INTO artists(name) VALUES(?1)", [name]).unwrap();
            let aid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO periods(artist_id, platform, year, month, span, label, folder_path) VALUES(?1, 'P', 2026, 3, 1, 'm', ?2)",
                params![aid, format!("C:/{name}/m")],
            )
            .unwrap();
            let pid = conn.last_insert_rowid();
            for t in ["One", "Two"] {
                conn.execute(
                    "INSERT INTO rewards(period_id, title, folder_path, image_count) VALUES(?1, ?2, ?3, 0)",
                    params![pid, t, format!("C:/{name}/m/{t}")],
                )
                .unwrap();
            }
        }
        conn
    }

    fn tags_of(conn: &Connection, id: i64) -> Vec<String> {
        read_reward_tags(conn, id).unwrap().unwrap()
    }

    /// Moving a file out re-indexes its reward: the viewer that is still open asks for the
    /// next file by the id it knows.
    #[test]
    fn a_file_that_stays_keeps_its_id() {
        let conn = tag_fixture();
        let img = |n: &str| (format!("C:/Nora/m/One/{n}"), n.to_string());
        let rows = || -> Vec<(i64, String)> {
            let mut st = conn.prepare("SELECT id, rel_name FROM images WHERE reward_id = 1 ORDER BY sort").unwrap();
            let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
            v
        };
        let set = |v: &[&str]| {
            let images: Vec<_> = v.iter().map(|n| img(n)).collect();
            set_reward_content(&conn, 1, "C:/Nora/m/One", None, &images).unwrap();
        };
        set(&["a", "b", "c"]);
        let before = rows();
        // "a" moved away, "d" is new and sorts in between
        set(&["b", "d", "c"]);
        let after = rows();
        assert_eq!(after.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), ["b", "d", "c"]);
        assert_eq!((after[0].0, after[2].0), (before[1].0, before[2].0));
        assert!(!before[1..].iter().any(|r| r.0 == after[1].0));
        set(&[]);
        assert!(rows().is_empty());
    }

    #[test]
    fn tags_are_cleaned_and_never_doubled() {
        assert_eq!(clean_tag("  Bunny   Girl ").as_deref(), Some("Bunny Girl"));
        assert_eq!(clean_tag("a,b").as_deref(), Some("a b"));
        assert_eq!(clean_tag(" , ").as_deref(), None);
        assert_eq!(clean_tag(&"x".repeat(99)).map(|t| t.chars().count()), Some(TAG_MAX));

        let conn = tag_fixture();
        let tags = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(set_rewards_tags(&conn, &[1], &tags(&["Bunny", " bunny", "", "Halloween"])).unwrap(), 1);
        assert_eq!(tags_of(&conn, 1), ["Bunny", "Halloween"]);
        // the same tags again change nothing
        assert_eq!(set_rewards_tags(&conn, &[1], &tags(&["Bunny", "Halloween"])).unwrap(), 0);
        // the library's spelling wins on another reward
        set_rewards_tags(&conn, &[3], &tags(&["BUNNY", "2B"])).unwrap();
        assert_eq!(tags_of(&conn, 3), ["Bunny", "2B"]);
        // the cap per reward
        let many: Vec<String> = (0..80).map(|i| format!("t{i}")).collect();
        set_rewards_tags(&conn, &[2], &many).unwrap();
        assert_eq!(tags_of(&conn, 2).len(), TAGS_PER_REWARD);
        // empty clears, the column goes back to NULL
        set_rewards_tags(&conn, &[2], &[]).unwrap();
        let raw: Option<String> = conn.query_row("SELECT tags FROM rewards WHERE id = 2", [], |r| r.get(0)).unwrap();
        assert_eq!(raw, None);
    }

    #[test]
    fn several_rewards_get_and_lose_tags_but_keep_their_own() {
        let conn = tag_fixture();
        let tags = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        set_rewards_tags(&conn, &[1], &tags(&["Bunny"])).unwrap();
        set_rewards_tags(&conn, &[3], &tags(&["Maid"])).unwrap();
        assert_eq!(change_rewards_tags(&conn, &[1, 3], &tags(&["Halloween"]), &[]).unwrap(), 2);
        assert_eq!(tags_of(&conn, 1), ["Bunny", "Halloween"]);
        assert_eq!(tags_of(&conn, 3), ["Maid", "Halloween"]);
        change_rewards_tags(&conn, &[1, 3], &[], &tags(&["halloween", "maid"])).unwrap();
        assert_eq!(tags_of(&conn, 1), ["Bunny"]);
        assert!(tags_of(&conn, 3).is_empty());
        // an id that isn't there is skipped
        assert_eq!(change_rewards_tags(&conn, &[99], &tags(&["x"]), &[]).unwrap(), 0);
    }

    #[test]
    fn a_tag_is_renamed_merged_and_removed_everywhere() {
        let conn = tag_fixture();
        let tags = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        set_rewards_tags(&conn, &[1], &tags(&["Maid", "Bunny", "2B"])).unwrap();
        set_rewards_tags(&conn, &[2], &tags(&["Bunny Girl", "Bunny"])).unwrap();
        set_rewards_tags(&conn, &[3], &tags(&["Maid"])).unwrap();
        let all = |tag: &str, to: Option<&str>| {
            let ids = rewards_with_tag(&conn, tag).unwrap();
            replace_tag(&conn, &ids, tag, to).unwrap()
        };
        // only the whole tag counts, not one that contains it
        assert_eq!(rewards_with_tag(&conn, "bunny").unwrap(), [1, 2]);
        // only the case changes
        assert_eq!(all("Maid", Some("MAID")), 2);
        assert_eq!(tags_of(&conn, 1), ["MAID", "Bunny", "2B"]);
        // a free name: it stays in its place
        assert_eq!(all("maid", Some("  French  Maid ")), 2);
        assert_eq!(tags_of(&conn, 1), ["French Maid", "Bunny", "2B"]);
        // merged: the other tag's spelling, a reward with both keeps one
        assert_eq!(all("Bunny", Some("bunny girl")), 2);
        assert_eq!(tags_of(&conn, 1), ["French Maid", "Bunny Girl", "2B"]);
        assert_eq!(tags_of(&conn, 2), ["Bunny Girl"]);
        // gone everywhere, the last tag leaves the column NULL
        assert_eq!(all("french maid", None), 2);
        let raw: Option<String> = conn.query_row("SELECT tags FROM rewards WHERE id = 3", [], |r| r.get(0)).unwrap();
        assert_eq!(raw, None);
        assert_eq!(tags_of(&conn, 1), ["Bunny Girl", "2B"]);
        assert_eq!(all("nobody has this", None), 0);
    }

    #[test]
    fn the_library_counts_its_tags_and_loads_them() {
        let conn = tag_fixture();
        let tags = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        set_rewards_tags(&conn, &[1, 3, 4], &tags(&["Bunny"])).unwrap();
        set_rewards_tags(&conn, &[2], &tags(&["Halloween", "2B"])).unwrap();
        conn.execute("UPDATE rewards SET tags = 'not json' WHERE id = 4", []).unwrap();
        assert_eq!(
            reward_tag_counts(&conn).unwrap(),
            [("Bunny".to_string(), 2), ("2B".to_string(), 1), ("Halloween".to_string(), 1)]
        );
        let lib = get_library(&conn).unwrap();
        let all: Vec<(&str, &Vec<String>)> =
            lib.iter().flat_map(|a| &a.periods).flat_map(|p| &p.rewards).map(|r| (r.title.as_str(), &r.tags)).collect();
        assert!(all.contains(&("Two", &tags(&["Halloween", "2B"]))));
        // broken JSON reads as no tags
        assert_eq!(all.iter().filter(|(_, t)| t.is_empty()).count(), 1);
    }

    #[test]
    fn tags_go_along_when_a_reward_moves() {
        let conn = tag_fixture();
        set_rewards_tags(&conn, &[1], &["Bunny".to_string()]).unwrap();
        let other: i64 = conn.query_row("SELECT id FROM periods WHERE folder_path = 'C:/Mira/m'", [], |r| r.get(0)).unwrap();
        move_reward(&conn, 1, other, "C:/Nora/m/One", "C:/Mira/m/One").unwrap();
        assert_eq!(tags_of(&conn, 1), ["Bunny"]);
    }

    /// Replaced picked covers are remembered, the newest 3, without the one in use.
    #[test]
    fn the_last_three_picked_covers_are_kept() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute("INSERT INTO artists(name) VALUES('A')", []).unwrap();
        let id = conn.last_insert_rowid();
        let base = std::env::temp_dir().join(format!("micoll-coverhist-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let pic = |n: u32| {
            let p = base.join(format!("{n}.jpg"));
            std::fs::write(&p, b"x").unwrap();
            p.to_string_lossy().into_owned()
        };
        for n in 1..=5 {
            set_artist_preview(&conn, id, &pic(n)).unwrap();
        }
        // 5 is in use; 4, 3, 2 are the earlier ones, newest first
        assert_eq!(artist_cover_history(&conn, id).unwrap(), vec![pic(4), pic(3), pic(2)]);
        // going back to 3: it leaves the history, 5 goes in
        set_artist_preview(&conn, id, &pic(3)).unwrap();
        assert_eq!(artist_cover_history(&conn, id).unwrap(), vec![pic(5), pic(4), pic(2)]);
        // back to automatic: the picked one is remembered too
        set_artist_preview(&conn, id, "").unwrap();
        assert_eq!(artist_cover_history(&conn, id).unwrap(), vec![pic(3), pic(5), pic(4)]);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A month with rewards (or inside a folder for several months) is taken, an empty
    /// one or another platform's isn't.
    #[test]
    fn a_month_with_rewards_is_taken_for_a_break() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute("INSERT INTO artists(name) VALUES('A')", []).unwrap();
        let aid = conn.last_insert_rowid();
        let period = |platform: Option<&str>, y: i64, m: i64, span: i64, key: &str| -> i64 {
            conn.execute(
                "INSERT INTO periods(artist_id, platform, year, month, span, label, folder_path) VALUES(?1, ?2, ?3, ?4, ?5, 'm', ?6)",
                params![aid, platform, y, m, span, key],
            )
            .unwrap();
            conn.last_insert_rowid()
        };
        let reward = |pid: i64, key: &str| {
            conn.execute(
                "INSERT INTO rewards(period_id, title, folder_path) VALUES(?1, 'r', ?2)",
                params![pid, key],
            )
            .unwrap();
        };
        let march = period(Some("P"), 2021, 3, 1, "a");
        reward(march, "r1");
        period(Some("P"), 2021, 4, 1, "b"); // empty
        let summer = period(Some("P"), 2021, 6, 3, "c"); // 06–08
        reward(summer, "r2");
        let other = period(Some("Q"), 2021, 5, 1, "d");
        reward(other, "r3");
        let taken = |m: i64| month_has_rewards(&conn, aid, Some("P"), 2021, m).unwrap();
        assert!(taken(3));
        assert!(!taken(4));
        assert!(!taken(5));
        assert!(taken(7) && taken(8));
        assert!(!taken(9));
        assert!(!month_has_rewards(&conn, aid, None, 2021, 3).unwrap());
    }

    /// Old tier lists (plain names) get the platforms their rewards are on, once.
    #[test]
    fn old_tier_lists_get_their_platforms() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let n = std::cell::Cell::new(0);
        let reward_on = |artist: &str, platform: &str, tier: Option<&str>| -> i64 {
            n.set(n.get() + 1);
            let aid: i64 = conn
                .query_row("SELECT id FROM artists WHERE name = ?1", [artist], |r| r.get(0))
                .optional()
                .unwrap()
                .unwrap_or_else(|| {
                    conn.execute("INSERT INTO artists(name) VALUES(?1)", [artist]).unwrap();
                    conn.last_insert_rowid()
                });
            conn.execute(
                "INSERT INTO periods(artist_id, platform, label, folder_path) VALUES(?1, ?2, 'm', ?3)",
                params![aid, platform, format!("{artist}/{platform}/{}", n.get())],
            )
            .unwrap();
            let pid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO rewards(period_id, title, folder_path, image_count, tier) VALUES(?1, 'r', ?2, 0, ?3)",
                params![pid, format!("{artist}/{platform}/{}/r", n.get()), tier],
            )
            .unwrap();
            aid
        };
        // one creator on Patreon and Ko-fi, one only on Patreon
        let both = reward_on("Both", "Patreon", Some("1"));
        reward_on("Both", "Ko-fi", Some("1"));
        reward_on("Both", "Ko-fi", Some("Gold"));
        let one = reward_on("One", "Patreon", Some("2"));
        let set = |aid: i64, raw: &str| {
            conn.execute("UPDATE artists SET tier_list = ?2 WHERE id = ?1", params![aid, raw]).unwrap();
        };
        set(both, r#"["1","Gold","Unused"]"#);
        set(one, r#"["Unused","2"]"#);
        migrate(&conn).unwrap();
        let on = |name: &str, platform: Option<&str>| TierEntry { name: name.into(), platform: platform.map(String::from) };
        let mut got = artist_tier_list(&conn, both).unwrap();
        // the platforms of one name come back in any order
        got[..2].sort_by(|a, b| a.platform.cmp(&b.platform));
        assert_eq!(got, [on("1", Some("Ko-fi")), on("1", Some("Patreon")), on("Gold", Some("Ko-fi")), on("Unused", None)]);
        // one platform only: even the unused one goes there, the order stays
        assert_eq!(artist_tier_list(&conn, one).unwrap(), [on("Unused", Some("Patreon")), on("2", Some("Patreon"))]);
        // the new form is left alone: "any platform" picked by hand stays
        set(one, r#"[{"name":"Unused","platform":null}]"#);
        migrate(&conn).unwrap();
        assert_eq!(artist_tier_list(&conn, one).unwrap(), [on("Unused", None)]);
        // removing an "any platform" tier spares platforms with their own of that name
        set(both, r#"[{"name":"1","platform":null},{"name":"1","platform":"Ko-fi"}]"#);
        assert_eq!(remove_artist_tier(&conn, both, "1", None).unwrap(), 1);
        assert_eq!(artist_tier_list(&conn, both).unwrap(), [on("1", Some("Ko-fi"))]);
    }

    /// The heart list counts only Favourites: no Fav. Wallpaper, no own collections, no
    /// marks whose file left the library. Videos count but aren't the thumbnail.
    #[test]
    fn favorite_counts_only_count_favourites() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let mut ids = Vec::new();
        for name in ["A", "B", "C"] {
            conn.execute("INSERT INTO artists(name) VALUES(?1)", [name]).unwrap();
            let aid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO periods(artist_id, label, folder_path) VALUES(?1, 'Misc', ?2)",
                params![aid, name],
            )
            .unwrap();
            let pid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO rewards(period_id, title, folder_path, image_count) VALUES(?1, 'Pack', ?2, 3)",
                params![pid, format!("{name}/Pack")],
            )
            .unwrap();
            let rid = conn.last_insert_rowid();
            for (i, f) in ["a.mp4", "b.jpg", "c.png"].iter().enumerate() {
                conn.execute(
                    "INSERT INTO images(reward_id, file_path, rel_name, sort) VALUES(?1, ?2, ?3, ?4)",
                    params![rid, format!("{name}/Pack/{f}"), f, i as i64],
                )
                .unwrap();
            }
            ids.push(aid);
        }
        // A: a video and a picture, B: only Fav. Wallpaper + a collection, C: nothing
        set_image_favorite(&conn, "A/Pack/a.mp4", true).unwrap();
        set_image_favorite(&conn, "A/Pack/c.png", true).unwrap();
        set_image_favorite(&conn, "gone/elsewhere.jpg", true).unwrap();
        conn.execute("INSERT INTO wallpaper_favs(file_path) VALUES('B/Pack/b.jpg')", []).unwrap();
        conn.execute("INSERT INTO collections(name) VALUES('Mine')", []).unwrap();
        let cid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO collection_items(collection_id, file_path) VALUES(?1, 'B/Pack/c.png')",
            [cid],
        )
        .unwrap();

        let got = favorite_counts(&conn).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].artist_id, ids[0]);
        assert_eq!(got[0].count, 2);
        assert_eq!(got[0].preview.as_deref(), Some("A/Pack/c.png"));

        // the gallery over all creators: the same two files, in folder order
        let all = favorite_images(&conn).unwrap();
        let paths: Vec<&str> = all.iter().map(|f| f.image.file_path.as_str()).collect();
        assert_eq!(paths, ["A/Pack/a.mp4", "A/Pack/c.png"]);
        assert!(all.iter().all(|f| f.artist_id == ids[0] && f.image.favorite));
    }

    /// A command that panics while holding the DB must not lock everyone else out.
    #[test]
    fn conn_survives_a_poisoned_lock() {
        let db: Db = std::sync::Mutex::new(Connection::open_in_memory().unwrap());
        std::thread::scope(|s| {
            let _ = s
                .spawn(|| {
                    let _conn = db.conn();
                    panic!("command blew up while holding the DB");
                })
                .join();
        });
        assert!(db.is_poisoned());
        let one: i64 = db.conn().query_row("SELECT 1", [], |r| r.get(0)).unwrap();
        assert_eq!(one, 1);
    }

    /// Nobody gets a new Misc platform, a creator who has one keeps it.
    #[test]
    fn misc_is_no_new_platform() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let without = create_artist(&conn, "Nora", None, false).unwrap();
        let with = create_artist(&conn, "Mina", None, false).unwrap();
        conn.execute(
            "INSERT INTO periods(artist_id, platform, label, folder_path) VALUES(?1, 'Misc', 'Misc', 'k')",
            [with],
        )
        .unwrap();

        assert!(check_new_platform(&conn, Some(without), "Misc").is_err());
        assert!(check_new_platform(&conn, Some(without), " mISC ").is_err());
        assert!(check_new_platform(&conn, None, "misc").is_err());
        assert!(check_new_platform(&conn, Some(with), "misc").is_ok());
        assert!(check_new_platform(&conn, Some(without), "Unknown").is_ok());
        assert!(check_new_platform(&conn, Some(without), "Miscellaneous").is_ok());
    }

    /// "nora" is Nora: making it would overwrite her or add a second one in one folder.
    #[test]
    fn a_name_is_found_in_any_case() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        create_artist(&conn, "Nora", None, false).unwrap();
        create_artist(&conn, "Ärger", None, false).unwrap();
        assert_eq!(artist_named(&conn, " nora ").unwrap().as_deref(), Some("Nora"));
        assert_eq!(artist_named(&conn, "ÄRGER").unwrap().as_deref(), Some("Ärger"));
        assert_eq!(artist_named(&conn, "Nor").unwrap(), None);
    }

    /// Emptying a creator must not delete the creator (aliases, links, notes... must stay).
    ///
    /// A template's placeholders must never show up on the wishlist
    /// (only the wished flag tells them apart).
    ///
    /// Hiding takes the card off the dashboard and nothing else, and it's a column
    /// so it survives a restart.
    ///
    /// A creator's size only counts their own files (borrowed collabs belong to the owner).
    #[test]
    fn a_borrowed_collab_weighs_nothing_for_the_borrower() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute("INSERT INTO artists(name) VALUES('Owner'), ('Guest')", []).unwrap();
        let owner: i64 =
            conn.query_row("SELECT id FROM artists WHERE name='Owner'", [], |r| r.get(0)).unwrap();
        let guest: i64 =
            conn.query_row("SELECT id FROM artists WHERE name='Guest'", [], |r| r.get(0)).unwrap();
        conn.execute(
            "INSERT INTO periods(artist_id, label, folder_path) VALUES(?1, 'Misc', 'p1')",
            params![owner],
        )
        .unwrap();
        let pid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO rewards(period_id, title, folder_path, image_count) VALUES(?1, 'Pack', 'p1/Pack', 2)",
            params![pid],
        )
        .unwrap();
        let rid = conn.last_insert_rowid();
        for f in ["01.jpg", "02.jpg"] {
            conn.execute(
                "INSERT INTO images(reward_id, file_path, rel_name) VALUES(?1, ?2, ?3)",
                params![rid, format!("p1/Pack/{f}"), f],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO reward_collabs(reward_id, artist_id) VALUES(?1, ?2)",
            params![rid, guest],
        )
        .unwrap();

        assert_eq!(artist_own_image_paths(&conn, owner).unwrap().len(), 2);
        assert!(
            artist_own_image_paths(&conn, guest).unwrap().is_empty(),
            "the guest borrows the reward but holds none of its files"
        );
        // the borrowed reward is still in the guest's gallery
        assert_eq!(artist_images(&conn, guest).unwrap().len(), 1);

        let all = all_own_image_paths(&conn).unwrap();
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|(a, _)| *a == owner), "every file bills to the owner");
    }

    #[test]
    fn hiding_a_creator_keeps_everything_but_the_card() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute("INSERT INTO artists(name, manual) VALUES('Shy', 0)", []).unwrap();
        let artist: i64 =
            conn.query_row("SELECT id FROM artists WHERE name='Shy'", [], |r| r.get(0)).unwrap();
        set_artist_aliases(&conn, artist, r#"["other handle"]"#).unwrap();
        conn.execute(
            "INSERT INTO periods(artist_id, platform, year, month, label, folder_path)
             VALUES(?1, 'Patreon', 2026, 3, '2026-03', '/a/Patreon/2026/03')",
            params![artist],
        )
        .unwrap();
        let period: i64 = conn
            .query_row("SELECT id FROM periods WHERE artist_id=?1", params![artist], |r| r.get(0))
            .unwrap();
        conn.execute(
            "INSERT INTO rewards(period_id, title, folder_path, image_count)
             VALUES(?1, 'March set', '/a/Patreon/2026/03/March set', 4)",
            params![period],
        )
        .unwrap();

        let hidden_of = || -> i64 {
            conn.query_row("SELECT hidden FROM artists WHERE id=?1", params![artist], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(hidden_of(), 0, "creators start visible");

        set_artist_hidden(&conn, artist, true).unwrap();
        assert_eq!(hidden_of(), 1);

        // everything the card had is still there
        let rewards: i64 = conn
            .query_row(
                "SELECT count(*) FROM rewards r JOIN periods p ON p.id = r.period_id
                  WHERE p.artist_id = ?1",
                params![artist],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rewards, 1, "hiding must not touch the content");
        let aliases: Option<String> = conn
            .query_row("SELECT aliases FROM artists WHERE id=?1", params![artist], |r| r.get(0))
            .unwrap();
        assert!(aliases.unwrap().contains("other handle"));

        set_artist_hidden(&conn, artist, false).unwrap();
        assert_eq!(hidden_of(), 0);

        // the graveyard is a separate flag from hidden
        let grave_of = || -> i64 {
            conn.query_row("SELECT graveyard FROM artists WHERE id=?1", params![artist], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(grave_of(), 0, "creators start outside the graveyard");
        set_artist_graveyard(&conn, artist, true).unwrap();
        assert_eq!(grave_of(), 1);
        assert_eq!(hidden_of(), 0, "the graveyard is not hiding");
        let lib = get_library(&conn).unwrap();
        assert!(lib.iter().any(|a| a.id == artist && a.graveyard));
        set_artist_graveyard(&conn, artist, false).unwrap();
        assert_eq!(grave_of(), 0);
    }

    #[test]
    fn a_template_gap_is_not_a_wish() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute("INSERT INTO artists(name, manual) VALUES('Tmpl', 0)", []).unwrap();
        let artist: i64 =
            conn.query_row("SELECT id FROM artists WHERE name='Tmpl'", [], |r| r.get(0)).unwrap();
        conn.execute(
            "INSERT INTO periods(artist_id, platform, year, month, label, folder_path)
             VALUES(?1, 'Patreon', 2026, 3, '2026-03', '/a/Patreon/2026/03')",
            params![artist],
        )
        .unwrap();
        let period: i64 = conn
            .query_row("SELECT id FROM periods WHERE artist_id=?1", params![artist], |r| r.get(0))
            .unwrap();
        let wished_of = |id: i64| -> i64 {
            conn.query_row("SELECT wished FROM rewards WHERE id=?1", params![id], |r| r.get(0))
                .unwrap()
        };

        // what applying a template does
        insert_missing_reward(&conn, period, "Released in March", None, "tmpl-key-march").unwrap();
        let gap: i64 = conn
            .query_row("SELECT id FROM rewards WHERE title='Released in March'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(wished_of(gap), 0, "a template placeholder is not a wish");

        // wishing for that reward puts it on the list, but the row stays the template's (2)
        set_reward_wished(&conn, gap, 2).unwrap();
        assert_eq!(wished_of(gap), 2);

        // an own wish gets its own row, that one can be deleted
        insert_missing_reward(&conn, period, "Something I want", None, "wish-key-want").unwrap();
        let mine: i64 = conn
            .query_row("SELECT id FROM rewards WHERE title='Something I want'", [], |r| r.get(0))
            .unwrap();
        set_reward_wished(&conn, mine, 1).unwrap();
        assert_eq!(wished_of(mine), 1);
    }

    #[test]
    fn emptying_a_creator_keeps_the_card() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        // manual = 0: a creator from a scan (used to be pruned)
        conn.execute("INSERT INTO artists(name, manual) VALUES('Scanned', 0)", []).unwrap();
        let artist: i64 =
            conn.query_row("SELECT id FROM artists WHERE name='Scanned'", [], |r| r.get(0)).unwrap();
        set_artist_aliases(&conn, artist, r#"["alt name"]"#).unwrap();
        conn.execute(
            "INSERT INTO periods(artist_id, platform, year, month, label, folder_path)
             VALUES(?1, 'Patreon', 2026, 3, '2026-03', '/a/Patreon/2026/03')",
            params![artist],
        )
        .unwrap();
        let period: i64 = conn
            .query_row("SELECT id FROM periods WHERE artist_id=?1", params![artist], |r| r.get(0))
            .unwrap();
        conn.execute(
            "INSERT INTO rewards(period_id, title, folder_path, image_count)
             VALUES(?1, 'Only set', '/a/Patreon/2026/03/Only set', 3)",
            params![period],
        )
        .unwrap();
        let reward: i64 = conn
            .query_row("SELECT id FROM rewards WHERE period_id=?1", params![period], |r| r.get(0))
            .unwrap();

        delete_rewards(&conn, &[reward]).unwrap();

        let artists: i64 =
            conn.query_row("SELECT count(*) FROM artists WHERE id=?1", params![artist], |r| r.get(0))
                .unwrap();
        assert_eq!(artists, 1, "the card survives losing its last reward");
        let aliases: Option<String> = conn
            .query_row("SELECT aliases FROM artists WHERE id=?1", params![artist], |r| r.get(0))
            .unwrap();
        assert_eq!(aliases.as_deref(), Some(r#"["alt name"]"#), "and so does its curation");
        // the empty period still goes
        let periods: i64 =
            conn.query_row("SELECT count(*) FROM periods WHERE id=?1", params![period], |r| r.get(0))
                .unwrap();
        assert_eq!(periods, 0, "an empty period is still tidied away");
    }

    /// release style migration: old no_dates flags fill the new column,
    /// the setters keep both in sync
    #[test]
    fn release_style_backfills_and_stays_in_sync() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();

        // fake an old database: only no_dates set
        conn.execute("INSERT INTO artists(name, no_dates) VALUES('Old Dateless', 1)", []).unwrap();
        conn.execute("INSERT INTO artists(name, no_dates) VALUES('Old Monthly', 0)", []).unwrap();
        let dateless_id: i64 = conn
            .query_row("SELECT id FROM artists WHERE name='Old Dateless'", [], |r| r.get(0))
            .unwrap();
        conn.execute(
            "INSERT INTO platform_no_dates(artist_id, platform, no_dates) VALUES(?1, 'Patreon', 1)",
            params![dateless_id],
        )
        .unwrap();
        conn.execute(
            "UPDATE artists SET release_style = NULL; ",
            [],
        )
        .unwrap();
        conn.execute("UPDATE platform_no_dates SET release_style = NULL", []).unwrap();

        // migrate() runs on every open and fills the styles
        migrate(&conn).unwrap();
        let style = |name: &str| -> String {
            conn.query_row("SELECT release_style FROM artists WHERE name=?1", params![name], |r| {
                r.get(0)
            })
            .unwrap()
        };
        assert_eq!(style("Old Dateless"), "none");
        assert_eq!(style("Old Monthly"), "monthly");
        let pstyle: String = conn
            .query_row(
                "SELECT release_style FROM platform_no_dates WHERE artist_id=?1",
                params![dateless_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(pstyle, "none");

        // setters keep both columns in sync
        set_artist_release_style(&conn, "Old Dateless", "numbered").unwrap();
        let (s, nd): (String, i64) = conn
            .query_row(
                "SELECT release_style, no_dates FROM artists WHERE name='Old Dateless'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((s.as_str(), nd), ("numbered", 0));
        set_artist_no_dates(&conn, "Old Dateless", true).unwrap(); // legacy API
        let (s, nd): (String, i64) = conn
            .query_row(
                "SELECT release_style, no_dates FROM artists WHERE name='Old Dateless'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((s.as_str(), nd), ("none", 1));
        set_platform_release_style(&conn, dateless_id, "Patreon", "numbered").unwrap();
        let (s, nd): (String, i64) = conn
            .query_row(
                "SELECT release_style, no_dates FROM platform_no_dates WHERE artist_id=?1",
                params![dateless_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((s.as_str(), nd), ("numbered", 0));

        // invalid styles are rejected
        assert!(set_artist_release_style(&conn, "Old Dateless", "weekly").is_err());
    }

    /// A picture is found by its path without going through the whole table (an import
    /// looks up hundreds), also in a database from before the indexes.
    #[test]
    fn pictures_are_looked_up_by_path_with_an_index() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute_batch("DROP INDEX idx_images_path; DROP INDEX idx_images_path_nc;").unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO images(reward_id, file_path) VALUES(1, 'C:/Lib/A/01.png');",
        )
        .unwrap();
        migrate(&conn).unwrap();
        for sql in [
            "UPDATE images SET size = 1 WHERE file_path = ?1",
            "SELECT reward_id FROM images WHERE file_path = ?1",
            "SELECT reward_id FROM images WHERE file_path = ?1 COLLATE NOCASE",
        ] {
            let plan: String =
                conn.query_row(&format!("EXPLAIN QUERY PLAN {sql}"), ["x"], |r| r.get(3)).unwrap();
            assert!(plan.contains("SEARCH") && plan.contains("idx_images_path"), "{sql}: {plan}");
        }
        let found = |sql: &str, p: &str| conn.query_row(sql, [p], |r| r.get::<_, i64>(0)).optional().unwrap();
        let exact = "SELECT reward_id FROM images WHERE file_path = ?1";
        let any = "SELECT reward_id FROM images WHERE file_path = ?1 COLLATE NOCASE";
        assert_eq!(found(exact, "C:/Lib/A/01.png"), Some(1));
        assert_eq!(found(exact, "c:/lib/a/01.PNG"), None);
        assert_eq!(found(any, "c:/lib/a/01.PNG"), Some(1));
    }

    /// versions are keyed by path, so they survive a re-index. set/list/revert/delete.
    #[test]
    fn image_versions_survive_reindex_and_roundtrip() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let orig = "C:/lib/Artist/Patreon/2025/01/Reward/01.jpg";

        // no versions at first
        let (v, active) = list_image_versions(&conn, orig).unwrap();
        assert!(v.is_empty() && active.is_none());

        // add two versions, the second is active
        let id1 = add_image_version(&conn, orig, "C:/appdata/versions/1.png", Some("Edited")).unwrap();
        let id2 = add_image_version(&conn, orig, "C:/appdata/versions/2.png", None).unwrap();
        set_active_version(&conn, orig, Some(id2)).unwrap();
        let (v, active) = list_image_versions(&conn, orig).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(active, Some(id2));

        // fake a re-index: image rows deleted and recreated, versions must stay
        let (v, active) = list_image_versions(&conn, orig).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(active, Some(id2));

        // back to the original
        set_active_version(&conn, orig, None).unwrap();
        assert_eq!(list_image_versions(&conn, orig).unwrap().1, None);

        // deleting a version returns its file, the active row is gone
        set_active_version(&conn, orig, Some(id1)).unwrap();
        let fp = delete_image_version(&conn, id1).unwrap();
        assert_eq!(fp.as_deref(), Some("C:/appdata/versions/1.png"));
        let (v, active) = list_image_versions(&conn, orig).unwrap();
        assert_eq!(v.len(), 1);
        assert!(active.is_none(), "deleting the active version reverts to original");

        // prefix remap keeps versions after a move
        relink_prefix(&conn, "C:/lib/Artist", "D:/moved/Artist").unwrap();
        let moved = "D:/moved/Artist/Patreon/2025/01/Reward/01.jpg";
        assert_eq!(list_image_versions(&conn, moved).unwrap().0.len(), 1);

        // full cleanup removes the rows
        delete_versions_for_orig_paths(&conn, &[moved.to_string()]).unwrap();
        assert!(list_image_versions(&conn, moved).unwrap().0.is_empty());
    }

    /// daily backup goes into backups/, same day doesn't duplicate, only BACKUP_KEEP are
    /// kept
    #[test]
    fn backup_snapshots_daily_and_rotates() {
        let data = std::env::temp_dir().join(format!("micoll_bak_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();

        // no db yet -> nothing happens
        backup_rotate(&data).unwrap();

        // a real db with changes still in its WAL (like after a crash)
        let wal_bytes = {
            let conn = open(&data.join("micoll.db")).unwrap();
            conn.execute("INSERT INTO settings(key, value) VALUES('k','v')", []).unwrap();
            std::fs::read(data.join("micoll.db-wal")).unwrap()
        };
        std::fs::write(data.join("micoll.db-wal"), wal_bytes).unwrap();
        backup_rotate(&data).unwrap();

        let dir = data.join("backups");
        let snaps: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        assert_eq!(snaps.iter().filter(|n| n.ends_with(".db")).count(), 1);
        assert_eq!(snaps.iter().filter(|n| n.ends_with(".db-wal")).count(), 1);

        // same day again -> still one backup
        backup_rotate(&data).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);

        // 20 old fake backups -> trimmed to BACKUP_KEEP
        for i in 0..20 {
            std::fs::write(dir.join(format!("micoll-2025{:04}.db", i)), b"old").unwrap();
            std::fs::write(dir.join(format!("micoll-2025{:04}.db-wal", i)), b"old").unwrap();
        }
        backup_rotate(&data).unwrap();
        let dbs: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".db"))
            .collect();
        assert_eq!(dbs.len(), BACKUP_KEEP, "kept: {dbs:?}");
        // today's backup must survive
        assert!(dbs.iter().any(|n| !n.starts_with("micoll-2025")));

        // a before-restore copy doesn't count as a daily one
        std::fs::write(dir.join(format!("{BEFORE_RESTORE_PREFIX}123.db")), b"x").unwrap();
        backup_rotate(&data).unwrap();
        assert!(dir.join(format!("{BEFORE_RESTORE_PREFIX}123.db")).is_file());

        let _ = std::fs::remove_dir_all(&data);
    }

    /// a damaged db is neither backed up nor allowed to push the good backups out
    #[test]
    fn a_damaged_db_keeps_the_old_backups() {
        let data = std::env::temp_dir().join(format!("micoll_bak_bad_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let dir = data.join("backups");
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..BACKUP_KEEP {
            std::fs::write(dir.join(format!("micoll-2025010{i}.db")), b"old").unwrap();
        }
        std::fs::write(data.join("micoll.db"), vec![7u8; 8192]).unwrap();

        assert!(backup_rotate(&data).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), BACKUP_KEEP, "nothing added or removed");

        let _ = std::fs::remove_dir_all(&data);
    }

    fn setting_in(conn: &Connection) -> Option<String> {
        conn.query_row("SELECT value FROM settings WHERE key = 'who'", [], |r| r.get(0))
            .ok()
    }

    /// a restore keeps a copy of the live db, takes the backup's WAL along and leaves no
    /// temp files; a damaged backup changes nothing
    #[test]
    fn restore_keeps_a_copy_and_refuses_a_damaged_backup() {
        let data = std::env::temp_dir().join(format!("micoll_restore_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let keep_dir = data.join("backups");
        std::fs::create_dir_all(&keep_dir).unwrap();
        let path = data.join("micoll.db");

        // the backup: a daily copy with its last change only in the WAL
        let src = keep_dir.join("micoll-20260101.db");
        let src_wal = keep_dir.join("micoll-20260101.db-wal");
        let wal_bytes = {
            let conn = open(&src).unwrap();
            conn.execute("INSERT INTO settings(key, value) VALUES('who', 'backup')", []).unwrap();
            std::fs::read(&src_wal).unwrap()
        };
        std::fs::write(&src_wal, wal_bytes).unwrap();

        let mut live = open(&path).unwrap();
        live.execute("INSERT INTO settings(key, value) VALUES('who', 'live')", []).unwrap();

        // damaged backup -> error, live db untouched and still in use
        let bad = data.join("bad.db");
        std::fs::write(&bad, vec![7u8; 8192]).unwrap();
        assert!(restore_into(&mut live, &path, &bad, None, &keep_dir).is_err());
        assert_eq!(setting_in(&live).as_deref(), Some("live"));
        assert!(!data.join("micoll.db.restoring").exists());

        let kept = restore_into(&mut live, &path, &src, Some(&src_wal), &keep_dir).unwrap();
        assert_eq!(setting_in(&live).as_deref(), Some("backup"), "the WAL came along");
        let old = Connection::open(&kept).unwrap();
        assert_eq!(setting_in(&old).as_deref(), Some("live"), "the copy has the old library");
        drop(old);
        assert!(!data.join("micoll.db.restoring").exists());
        assert!(src_wal.is_file(), "the backup itself isn't changed");

        // only the newest few before-restore copies stay
        for i in 0..5 {
            std::fs::write(keep_dir.join(format!("{BEFORE_RESTORE_PREFIX}{i}.db")), b"x").unwrap();
        }
        restore_into(&mut live, &path, &src, Some(&src_wal), &keep_dir).unwrap();
        let copies = std::fs::read_dir(&keep_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(BEFORE_RESTORE_PREFIX))
            .filter(|e| e.file_name().to_string_lossy().ends_with(".db"))
            .count();
        assert_eq!(copies, BEFORE_RESTORE_KEEP);

        drop(live);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// opening a db folds the WAL into the main file
    #[test]
    fn open_checkpoints_and_truncates_wal() {
        let data = std::env::temp_dir().join(format!("micoll_ckpt_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        let db = data.join("micoll.db");

        // session 1: write something and drop it (the WAL may keep frames)
        {
            let conn = open(&db).unwrap();
            conn.execute("INSERT INTO settings(key, value) VALUES('k','v')", []).unwrap();
        }
        // session 2: open() must checkpoint, the data is in the main file after
        {
            let conn = open(&db).unwrap();
            let v: String = conn
                .query_row("SELECT value FROM settings WHERE key='k'", [], |r| r.get(0))
                .unwrap();
            assert_eq!(v, "v");
            let wal_len = std::fs::metadata(data.join("micoll.db-wal")).map(|m| m.len()).unwrap_or(0);
            assert!(wal_len <= 32, "wal not truncated: {wal_len} bytes");
        }

        let _ = std::fs::remove_dir_all(&data);
    }

    /* ---- collabs ------------------------------------------------------ */

    /// Two creators: Owner with a Patreon 2026-03 reward, Partner (with a Ko-Fi period
    /// unless partner_bare). Returns (owner, partner, reward).
    fn two_creators(conn: &Connection, partner_bare: bool) -> (i64, i64, i64) {
        conn.execute("INSERT INTO artists(name, release_style) VALUES('Owner','monthly')", [])
            .unwrap();
        conn.execute("INSERT INTO artists(name, release_style) VALUES('Partner','monthly')", [])
            .unwrap();
        let owner: i64 = conn
            .query_row("SELECT id FROM artists WHERE name='Owner'", [], |r| r.get(0))
            .unwrap();
        let partner: i64 = conn
            .query_row("SELECT id FROM artists WHERE name='Partner'", [], |r| r.get(0))
            .unwrap();
        conn.execute(
            "INSERT INTO periods(artist_id, platform, year, month, label, folder_path)
             VALUES(?1, 'Patreon', 2026, 3, '2026-03', '/o/Patreon/2026/03')",
            params![owner],
        )
        .unwrap();
        let period: i64 = conn
            .query_row("SELECT id FROM periods WHERE artist_id=?1", params![owner], |r| r.get(0))
            .unwrap();
        conn.execute(
            "INSERT INTO rewards(period_id, title, folder_path, image_count)
             VALUES(?1, 'Beach set', '/o/Patreon/2026/03/Beach set', 4)",
            params![period],
        )
        .unwrap();
        let reward: i64 = conn
            .query_row("SELECT id FROM rewards WHERE period_id=?1", params![period], |r| r.get(0))
            .unwrap();
        if !partner_bare {
            conn.execute(
                "INSERT INTO periods(artist_id, platform, year, month, label, folder_path)
                 VALUES(?1, 'Ko-Fi', 2026, 5, '2026-05', '/p/Ko-Fi/2026/05')",
                params![partner],
            )
            .unwrap();
        }
        (owner, partner, reward)
    }

    fn find<'a>(lib: &'a [Artist], name: &str) -> &'a Artist {
        lib.iter().find(|a| a.name == name).unwrap()
    }

    /// the partner shows the reward, but nothing counts it twice
    #[test]
    fn collab_reward_shows_in_partner_and_is_counted_by_nobody_else() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (_, partner, reward) = two_creators(&conn, true);

        set_reward_collabs(&conn, reward, &[partner]).unwrap();
        let lib = get_library(&conn).unwrap();

        let p = find(&lib, "Partner");
        assert_eq!(p.periods.len(), 1, "partner gets exactly one (ghost) period");
        assert!(p.periods[0].collab_only);
        assert_eq!(p.periods[0].rewards.len(), 1);
        let ghost = &p.periods[0].rewards[0];
        assert_eq!(ghost.id, reward, "the ghost carries the owner's real reward id");
        assert_eq!(ghost.collab_from.as_ref().unwrap().artist_name, "Owner");

        // the owner's tile only gets the chip
        let o = find(&lib, "Owner");
        let real = &o.periods[0].rewards[0];
        assert!(real.collab_from.is_none());
        assert_eq!(real.collab_with.len(), 1);
        assert_eq!(real.collab_with[0].artist_name, "Partner");

        // nothing duplicated in the DB
        let rewards: i64 = conn.query_row("SELECT COUNT(*) FROM rewards", [], |r| r.get(0)).unwrap();
        let periods: i64 = conn.query_row("SELECT COUNT(*) FROM periods", [], |r| r.get(0)).unwrap();
        assert_eq!((rewards, periods), (1, 1));
    }

    /// if the partner has the same month, the borrowed reward goes into it
    #[test]
    fn collab_lands_in_the_partners_matching_period() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (_, partner, reward) = two_creators(&conn, true);
        conn.execute(
            "INSERT INTO periods(artist_id, platform, year, month, label, folder_path)
             VALUES(?1, 'Patreon', 2026, 3, '2026-03', '/p/Patreon/2026/03')",
            params![partner],
        )
        .unwrap();
        let pp: i64 = conn
            .query_row(
                "SELECT id FROM periods WHERE artist_id=?1 AND platform='Patreon'",
                params![partner],
                |r| r.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO rewards(period_id, title, folder_path, image_count)
             VALUES(?1, 'Own set', '/p/Patreon/2026/03/Own set', 2)",
            params![pp],
        )
        .unwrap();

        set_reward_collabs(&conn, reward, &[partner]).unwrap();
        let lib = get_library(&conn).unwrap();
        let p = find(&lib, "Partner");
        assert_eq!(p.periods.len(), 1, "no extra month card");
        assert!(!p.periods[0].collab_only, "it is the partner's own period");
        assert!(p.periods[0].id > 0);
        assert_eq!(p.periods[0].rewards.len(), 2);
        assert_eq!(p.periods[0].rewards.iter().filter(|r| r.collab_from.is_some()).count(), 1);
    }

    /// a fake period id must never hit a real row
    #[test]
    fn collab_period_id_is_negative_and_matches_no_row() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (_, partner, reward) = two_creators(&conn, true);
        set_reward_collabs(&conn, reward, &[partner]).unwrap();

        let lib = get_library(&conn).unwrap();
        assert!(find(&lib, "Partner").periods[0].id < 0);
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM periods WHERE id < 0", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "and no such row exists");
    }

    /// two collabs from one owner month share one ghost month
    #[test]
    fn collabs_from_one_owner_period_share_one_ghost_period() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (_, partner, reward) = two_creators(&conn, true);
        let period: i64 = conn
            .query_row("SELECT period_id FROM rewards WHERE id=?1", params![reward], |r| r.get(0))
            .unwrap();
        conn.execute(
            "INSERT INTO rewards(period_id, title, folder_path, image_count)
             VALUES(?1, 'Second set', '/o/Patreon/2026/03/Second set', 3)",
            params![period],
        )
        .unwrap();
        let second: i64 = conn
            .query_row(
                "SELECT id FROM rewards WHERE folder_path='/o/Patreon/2026/03/Second set'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        set_reward_collabs(&conn, reward, &[partner]).unwrap();
        set_reward_collabs(&conn, second, &[partner]).unwrap();

        let lib = get_library(&conn).unwrap();
        let p = find(&lib, "Partner");
        assert_eq!(p.periods.len(), 1);
        assert_eq!(p.periods[0].rewards.len(), 2);
    }

    /// a borrowed platform must show up as a tab
    #[test]
    fn collab_creates_the_platform_tab_for_the_partner() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (_, partner, reward) = two_creators(&conn, false); // partner has only Ko-Fi
        set_reward_collabs(&conn, reward, &[partner]).unwrap();

        let lib = get_library(&conn).unwrap();
        let p = find(&lib, "Partner");
        let names: Vec<&str> = p.platform_styles.iter().map(|s| s.platform.as_str()).collect();
        assert!(names.contains(&"Patreon"), "got {names:?}");
        assert!(names.contains(&"Ko-Fi"), "got {names:?}");
    }

    /// a creator without months gets it in the unscheduled bucket
    #[test]
    fn dateless_partner_gets_the_collab_in_their_unscheduled_bucket() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (_, partner, reward) = two_creators(&conn, true);
        conn.execute(
            "UPDATE artists SET release_style='none', no_dates=1 WHERE id=?1",
            params![partner],
        )
        .unwrap();
        set_reward_collabs(&conn, reward, &[partner]).unwrap();

        let lib = get_library(&conn).unwrap();
        let ghost = &find(&lib, "Partner").periods[0];
        assert_eq!((ghost.year, ghost.month, ghost.number), (None, None, None));
    }

    /// never a collab with its own creator
    #[test]
    fn self_collab_is_rejected() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (owner, _, reward) = two_creators(&conn, true);
        set_reward_collabs(&conn, reward, &[owner]).unwrap();

        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM reward_collabs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
        let lib = get_library(&conn).unwrap();
        assert_eq!(
            find(&lib, "Owner").periods.iter().map(|p| p.rewards.len()).sum::<usize>(),
            1
        );
    }

    /// deleting the reward removes the link (proves foreign keys are on)
    #[test]
    fn deleting_the_owner_reward_drops_the_link() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (_, partner, reward) = two_creators(&conn, true);
        set_reward_collabs(&conn, reward, &[partner]).unwrap();

        delete_rewards(&conn, &[reward]).unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM reward_collabs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }

    /// deleting the partner removes the link, the owner's reward stays
    #[test]
    fn deleting_the_partner_artist_drops_the_link_only() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (_, partner, reward) = two_creators(&conn, true);
        set_reward_collabs(&conn, reward, &[partner]).unwrap();

        conn.execute("DELETE FROM artists WHERE id=?1", params![partner]).unwrap();
        let links: i64 = conn
            .query_row("SELECT COUNT(*) FROM reward_collabs", [], |r| r.get(0))
            .unwrap();
        let still: i64 = conn
            .query_row("SELECT COUNT(*) FROM rewards WHERE id=?1", params![reward], |r| r.get(0))
            .unwrap();
        assert_eq!((links, still), (0, 1));
    }

    /// the partner's gallery must load too
    #[test]
    fn artist_images_includes_borrowed_rewards() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (_, partner, reward) = two_creators(&conn, true);
        conn.execute(
            "INSERT INTO images(reward_id, file_path, rel_name, sort)
             VALUES(?1, '/o/Patreon/2026/03/Beach set/1.jpg', '1.jpg', 0)",
            params![reward],
        )
        .unwrap();
        set_reward_collabs(&conn, reward, &[partner]).unwrap();

        let imgs = artist_images(&conn, partner).unwrap();
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].reward_id, reward);
        assert_eq!(imgs[0].images.len(), 1);
    }

    /// a collection is a path mark like a favourite: follows renames/moves,
    /// shows in the creator page, deleting the group removes nothing else
    #[test]
    fn the_automatic_cover_follows_the_folder_order() {
        let imgs = |v: &[&str]| v.iter().map(|r| (format!("C:\\R\\{r}"), r.to_string())).collect::<Vec<_>>();
        let pics = imgs(&["Backstage/01.jpg", "Photoshoot/01.jpg", "Photoshoot/00.mp4"]);
        assert_eq!(ordered_cover(&pics, &[]).as_deref(), Some("C:\\R\\Backstage/01.jpg"));
        assert_eq!(
            ordered_cover(&pics, &["photoshoot".into()]).as_deref(),
            Some("C:\\R\\Photoshoot/01.jpg"),
            "any case"
        );
        // the same folder with another emoji at the end
        let emoji = imgs(&["Backstage 🎬/01.jpg", "Photoshoot 🌸/01.jpg"]);
        assert_eq!(
            ordered_cover(&emoji, &["Photoshoot 📸".into()]).as_deref(),
            Some("C:\\R\\Photoshoot 🌸/01.jpg")
        );
        // a picture right in the reward folder stays first
        let with_root = imgs(&["Backstage/01.jpg", "Photoshoot/01.jpg", "cover.png"]);
        assert_eq!(ordered_cover(&with_root, &["Photoshoot".into()]).as_deref(), Some("C:\\R\\cover.png"));
    }

    #[test]
    fn collection_membership_follows_the_file_and_deletes_cleanly() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (owner, _, reward) = two_creators(&conn, true);
        let path = "/o/Patreon/2026/03/Beach set/1.jpg";
        conn.execute(
            "INSERT INTO images(reward_id, file_path, rel_name, sort) VALUES(?1, ?2, '1.jpg', 0)",
            params![reward, path],
        )
        .unwrap();
        let image: i64 = conn
            .query_row("SELECT id FROM images WHERE file_path = ?1", params![path], |r| r.get(0))
            .unwrap();

        let cid = create_collection(&conn, "Cosplay").unwrap();
        assert_eq!(list_collections(&conn).unwrap().len(), 1);
        set_image_collection(&conn, cid, path, true).unwrap();

        // on the image row the creator page uses
        let member = |artist: i64| -> Vec<i64> {
            artist_images(&conn, artist).unwrap()[0].images[0].collections.clone()
        };
        assert_eq!(member(owner), vec![cid]);

        // a rename updates the mark
        let renamed = "/o/Patreon/2026/03/Beach set/cover.jpg";
        apply_image_rename(&conn, image, path, renamed, "cover.jpg").unwrap();
        assert_eq!(member(owner), vec![cid]);

        // same for a folder move
        relink_prefix(&conn, "/o/Patreon/2026/03/Beach set", "/o/Patreon/2026/04/Beach set").unwrap();
        assert_eq!(member(owner), vec![cid]);
        let moved: String = conn
            .query_row("SELECT file_path FROM collection_items WHERE collection_id = ?1", params![cid], |r| r.get(0))
            .unwrap();
        assert_eq!(moved, "/o/Patreon/2026/04/Beach set/cover.jpg");

        // deleting the group keeps the image row
        delete_collection(&conn, cid).unwrap();
        assert!(list_collections(&conn).unwrap().is_empty());
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM collection_items", [], |r| r.get::<_, i64>(0)).unwrap(),
            0
        );
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM images", [], |r| r.get::<_, i64>(0)).unwrap(),
            1
        );
        assert!(member(owner).is_empty());
    }

    /// a folder renamed outside MiColl: the link is reported, clearing removes ONLY the
    /// link
    #[test]
    fn broken_collab_is_reported_and_clearable() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let (_, partner, reward) = two_creators(&conn, true);
        set_reward_collabs(&conn, reward, &[partner]).unwrap();

        // the folder from two_creators() doesn't exist on disk
        let broken = broken_collabs(&conn).unwrap();
        assert_eq!(broken.len(), 1);
        assert_eq!(broken[0].title, "Beach set");
        assert_eq!(broken[0].owner_name, "Owner");
        assert_eq!(broken[0].partner_name, "Partner");

        assert_eq!(clear_broken_collabs(&conn).unwrap(), 1);
        let links: i64 = conn
            .query_row("SELECT COUNT(*) FROM reward_collabs", [], |r| r.get(0))
            .unwrap();
        let rewards: i64 = conn.query_row("SELECT COUNT(*) FROM rewards", [], |r| r.get(0)).unwrap();
        assert_eq!((links, rewards), (0, 1), "the reward itself must survive");
    }
}

/// Paths that change (rename, move) must change everywhere they're saved, or versions,
/// favourites, collections, sets and covers come off their pictures.
#[cfg(test)]
mod relink_tests {
    use super::*;

    /// Columns that look like a path but aren't relinked here, and why.
    const NOT_RELINKED: &[(&str, &str)] = &[
        ("image_versions", "file_path"), // the version's own file, in the app data
        ("periods", "folder_path"),      // a key, not a path
        ("rewards", "sd_origin"),        // relink_dir; a MiSD transport must not touch it
        ("roots", "path"),               // relink_dir
    ];

    fn looks_like_path(col: &str) -> bool {
        col.ends_with("path") || col.ends_with("image") || col.ends_with("origin")
    }

    /// Every column of the schema that looks like a path is relinked, or said why not. A new
    /// table with a path makes this fail until it's in PATH_COLUMNS (or NOT_RELINKED).
    #[test]
    fn every_path_column_is_relinked() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .flatten()
            .collect();
        let mut missing = Vec::new();
        for t in &tables {
            let cols: Vec<String> = conn
                .prepare(&format!("PRAGMA table_info('{t}')"))
                .unwrap()
                .query_map([], |r| r.get(1))
                .unwrap()
                .flatten()
                .collect();
            for c in cols.iter().filter(|c| looks_like_path(c)) {
                let known = PATH_COLUMNS.iter().any(|(pt, pc, _)| pt == t && pc == c)
                    || NOT_RELINKED.iter().any(|(nt, nc)| nt == t && nc == c);
                if !known {
                    missing.push(format!("{t}.{c}"));
                }
            }
        }
        assert!(missing.is_empty(), "path columns not relinked: {missing:?}");
        // and every listed column exists
        for (t, c, _) in PATH_COLUMNS {
            conn.prepare(&format!("SELECT {c} FROM {t} LIMIT 0")).unwrap_or_else(|e| panic!("{t}.{c}: {e}"));
        }
    }

    const BASE: &str = r"C:\Lib\Nora\Patreon\2026\03";

    /// A reward "Beach" with one picture that is in every place a path can be, and a
    /// neighbour "Beach set" whose name only starts the same. Returns (reward, image) ids.
    fn library(conn: &Connection) -> (i64, i64) {
        let folder = format!(r"{BASE}\Beach");
        let pic = format!(r"{folder}\a.jpg");
        let other = format!(r"{BASE}\Beach set");
        let other_pic = format!(r"{other}\b.jpg");
        conn.execute("INSERT INTO artists(id, name, preview_image) VALUES(1, 'Nora', ?1)", params![pic]).unwrap();
        conn.execute(
            "INSERT INTO periods(id, artist_id, label, folder_path, preview_image) VALUES(1, 1, '2026-03', 'key', ?1)",
            params![pic],
        )
        .unwrap();
        for (id, title, f, p) in [(1, "Beach", &folder, &pic), (2, "Beach set", &other, &other_pic)] {
            conn.execute(
                "INSERT INTO rewards(id, period_id, title, folder_path, cover_image, sd_backup_path) VALUES(?1, 1, ?2, ?3, ?4, ?5)",
                params![id, title, f, p, format!(r"{f}\backup")],
            )
            .unwrap();
            conn.execute("INSERT INTO images(id, reward_id, file_path) VALUES(?1, ?1, ?2)", params![id, p]).unwrap();
            conn.execute(
                "INSERT INTO image_versions(id, orig_path, file_path, label) VALUES(?1, ?2, ?3, 'Watermark removed')",
                params![id, p, format!(r"C:\AppData\versions\{id}.jpg")],
            )
            .unwrap();
            conn.execute("INSERT INTO image_active_version(orig_path, version_id) VALUES(?1, ?2)", params![p, id]).unwrap();
            conn.execute("INSERT INTO favorites(file_path) VALUES(?1)", params![p]).unwrap();
            conn.execute("INSERT INTO wallpaper_favs(file_path) VALUES(?1)", params![p]).unwrap();
        }
        conn.execute("INSERT INTO collections(id, name) VALUES(1, 'Best')", []).unwrap();
        conn.execute("INSERT INTO collection_items(collection_id, file_path) VALUES(1, ?1)", params![pic]).unwrap();
        conn.execute("INSERT INTO wall_sets(id, name) VALUES(1, 'Desk')", []).unwrap();
        conn.execute("INSERT INTO wall_set_items(set_id, file_path) VALUES(1, ?1)", params![pic]).unwrap();
        conn.execute("INSERT INTO artist_cover_history(artist_id, image) VALUES(1, ?1)", params![pic]).unwrap();
        conn.execute("INSERT INTO file_prints(path, size, hash) VALUES(?1, 1, 'h')", params![pic]).unwrap();
        conn.execute(
            "INSERT INTO holo_cards(id, file_path, size, hash, foil, foils, pack, pos) VALUES('c', ?1, 1, 'h', 'prism', 'prism', 1, 0)",
            params![pic],
        )
        .unwrap();
        conn.execute("INSERT INTO holo_wishes(slot, file_path, size, hash) VALUES(0, ?1, 1, 'h')", params![pic]).unwrap();
        conn.execute("INSERT INTO holo_twins(file_path, disk, size, hash) VALUES(?1, 1, 1, 'h')", params![pic]).unwrap();
        conn.execute("INSERT INTO holo_shapes(file_path, disk, wide) VALUES(?1, 1, 0)", params![pic]).unwrap();
        conn.execute("INSERT INTO cover_crops(name, orig_path) VALUES('cover_1.jpg', ?1)", params![pic]).unwrap();
        (1, 1)
    }

    /// How many saved paths are `path` or under it, per column.
    fn left(conn: &Connection, path: &str) -> Vec<(String, i64)> {
        PATH_COLUMNS
            .iter()
            .map(|(t, c, _)| {
                let n: i64 = conn
                    .query_row(
                        &format!(
                            "SELECT COUNT(*) FROM {t} WHERE {c} = ?1 OR substr({c},1,length(?1)+1) = ?1 || '\\'"
                        ),
                        params![path],
                        |r| r.get(0),
                    )
                    .unwrap();
                (format!("{t}.{c}"), n)
            })
            .collect()
    }

    fn fresh() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn
    }

    #[test]
    fn a_renamed_reward_takes_everything_along_but_not_its_neighbour() {
        let conn = fresh();
        let (reward, _) = library(&conn);
        let (old, new) = (format!(r"{BASE}\Beach"), format!(r"{BASE}\Shore"));
        // the picture is in every column (else this test misses one)
        for (col, n) in left(&conn, &old) {
            assert!(n > 0, "the test library has nothing in {col}");
        }
        let neighbour = left(&conn, &format!(r"{BASE}\Beach set"));
        apply_reward_rename(&conn, reward, "Shore", &old, &new).unwrap();
        for (col, n) in left(&conn, &old) {
            assert_eq!(n, 0, "{col} still has the old path");
        }
        assert_eq!(left(&conn, &format!(r"{BASE}\Beach set")), neighbour, "the neighbour changed");
        let (_, active) = list_image_versions(&conn, &format!(r"{new}\a.jpg")).unwrap();
        assert_eq!(active, Some(1), "the version is on the renamed picture");
    }

    #[test]
    fn a_renamed_picture_takes_everything_along() {
        let conn = fresh();
        let (_, image) = library(&conn);
        let (old, new) = (format!(r"{BASE}\Beach\a.jpg"), format!(r"{BASE}\Beach\c.jpg"));
        let before: i64 = left(&conn, &old).iter().map(|x| x.1).sum();
        apply_image_rename(&conn, image, &old, &new, "c.jpg").unwrap();
        for (col, n) in left(&conn, &old) {
            assert_eq!(n, 0, "{col} still has the old path");
        }
        let after: i64 = left(&conn, &new).iter().map(|x| x.1).sum();
        assert_eq!(after, before, "every saved path moved along");
        let (versions, active) = list_image_versions(&conn, &new).unwrap();
        assert_eq!((versions.len(), active), (1, Some(1)));
    }

    /// A picture moved into another reward, of another month and platform.
    #[test]
    fn a_moved_picture_takes_everything_along() {
        let conn = fresh();
        library(&conn);
        let old = format!(r"{BASE}\Beach\a.jpg");
        let new = r"C:\Lib\Nora\Fansly\2025\11\Night\a.jpg".to_string();
        let before: i64 = left(&conn, &old).iter().map(|x| x.1).sum();
        relink_exact(&conn, &old, &new).unwrap();
        for (col, n) in left(&conn, &old) {
            assert_eq!(n, 0, "{col} still has the old path");
        }
        assert_eq!(left(&conn, &new).iter().map(|x| x.1).sum::<i64>(), before);
    }

    /// A reward moved into another month (and back, as undo does).
    #[test]
    fn a_moved_reward_takes_everything_along_and_back() {
        let conn = fresh();
        let (reward, _) = library(&conn);
        conn.execute("INSERT INTO periods(id, artist_id, label, folder_path) VALUES(2, 1, '2026-04', 'key2')", []).unwrap();
        let old = format!(r"{BASE}\Beach");
        let new = r"C:\Lib\Nora\Patreon\2026\04\Beach".to_string();
        let neighbour = left(&conn, &format!(r"{BASE}\Beach set"));
        move_reward(&conn, reward, 2, &old, &new).unwrap();
        for (col, n) in left(&conn, &old) {
            assert_eq!(n, 0, "{col} still has the old path");
        }
        assert_eq!(left(&conn, &format!(r"{BASE}\Beach set")), neighbour, "the neighbour changed");
        move_reward(&conn, reward, 1, &new, &old).unwrap();
        for (col, n) in left(&conn, &old) {
            assert!(n > 0, "{col} didn't come back");
        }
    }
}
