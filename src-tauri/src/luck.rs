//! A booster pack in an import: every imported reward can hold one, the more new pictures
//! it brings the likelier.
//!
//! Only pictures that were never in the library count, so deleting and importing again,
//! moving and rescans bring nothing. For that the library remembers its pictures, also the
//! ones that are gone (holo_known): imported ones by their fingerprint, all others only by
//! their size, so nothing has to be read for them. (A new picture that has exactly the
//! size of one of those doesn't count then, that's rare.)
//!
//! An import only notes its rewards (holo_imports). They are drawn once it's all done, the
//! files moved and encrypted, or after the next start if MiColl was closed before that.

use crate::cards::is_card_picture;
use crate::fileprint::{of_file, Print};
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

/// Told to the window with the number of packs found.
pub const EVENT: &str = "cards-found";

/// An encrypted file is so much bigger than its picture.
const OVER: i64 = crate::crypto::OVERHEAD as i64;

pub fn ensure_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "-- every picture that is or was in the library. hash = '': only the size of the file
        -- is known, encrypted or not; else the fingerprint of the picture (fileprint.rs)
        CREATE TABLE IF NOT EXISTS holo_known (
            size INTEGER NOT NULL,
            hash TEXT NOT NULL,
            PRIMARY KEY (size, hash)
        ) WITHOUT ROWID;
        -- imported rewards that weren't drawn yet
        CREATE TABLE IF NOT EXISTS holo_imports (
            reward_id INTEGER PRIMARY KEY,
            -- unix seconds
            at        INTEGER NOT NULL
        );",
    )
}

/// Unix seconds.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Remember the pictures of the library whose size is known (not the ones of an import
/// that wasn't drawn yet).
fn note_library(conn: &Connection) -> rusqlite::Result<()> {
    let sizes: HashSet<i64> = {
        let mut stmt = conn.prepare(
            "SELECT file_path, size FROM images i
              WHERE size > 0 AND reward_id NOT IN (SELECT reward_id FROM holo_imports)
                AND NOT EXISTS (SELECT 1 FROM holo_known k WHERE k.size = i.size)
                AND NOT EXISTS (SELECT 1 FROM holo_known k WHERE k.size = i.size - ?1 AND k.hash <> '')",
        )?;
        let rows = stmt.query_map([OVER], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().filter(|(p, _)| is_card_picture(p)).map(|(_, s)| s).collect()
    };
    if sizes.is_empty() {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    {
        let mut add = tx.prepare("INSERT OR IGNORE INTO holo_known(size, hash) VALUES(?1, '')")?;
        for size in sizes {
            add.execute([size])?;
        }
    }
    tx.commit()
}

/// Pictures without a size yet, of these reward folders or of the whole library.
fn without_size(conn: &Connection, folders: Option<&[String]>) -> rusqlite::Result<Vec<String>> {
    let read = |r: &rusqlite::Row| r.get::<_, String>(0);
    let mut out: Vec<String> = Vec::new();
    match folders {
        None => {
            let mut stmt = conn.prepare("SELECT file_path FROM images WHERE size IS NULL")?;
            out.extend(stmt.query_map([], read)?.flatten());
        }
        Some(folders) => {
            let mut stmt = conn.prepare(
                "SELECT i.file_path FROM images i JOIN rewards r ON r.id = i.reward_id WHERE i.size IS NULL AND r.folder_path = ?1",
            )?;
            for f in folders {
                out.extend(stmt.query_map([f], read)?.flatten());
            }
        }
    }
    out.retain(|p| is_card_picture(p));
    Ok(out)
}

fn ask_disk(paths: Vec<String>) -> Vec<(String, i64)> {
    let mut drives = crate::cards::Drives::default();
    let size = |p: &String| std::fs::metadata(p).ok().map(|m| m.len() as i64);
    paths.into_iter().filter(|p| drives.there(p)).filter_map(|p| size(&p).map(|s| (p, s))).collect()
}

fn store_sizes(conn: &Connection, sizes: &[(String, i64)]) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    {
        let mut set = tx.prepare("UPDATE images SET size = ?2 WHERE file_path = ?1 AND size IS NULL")?;
        for (path, size) in sizes {
            set.execute(params![path, size])?;
        }
    }
    tx.commit()
}

/// Before an import is written: what's in the library now isn't new, also in the rewards
/// that are imported once more.
pub fn before_import(conn: &Connection, folders: &[String]) -> rusqlite::Result<()> {
    let sizes = ask_disk(without_size(conn, Some(folders))?);
    store_sizes(conn, &sizes)?;
    note_library(conn)
}

/// An import was written: its rewards are drawn once it's done.
pub fn imported(conn: &Connection, folders: &[String], at: i64) -> rusqlite::Result<()> {
    let mut add = conn.prepare(
        "INSERT OR REPLACE INTO holo_imports(reward_id, at) SELECT id, ?2 FROM rewards WHERE folder_path = ?1",
    )?;
    for f in folders {
        add.execute(params![f, at])?;
    }
    Ok(())
}

/// The chance of a reward with so many new pictures, of 50 000: 2 in 1000 for every 100
/// pictures, at least 1 in 1000.
fn chance(pictures: usize) -> u32 {
    match pictures {
        0 => 0,
        n => (n as u32).clamp(50, 50_000),
    }
}

/// One throw for a reward with so many new pictures.
fn lucky(new: usize, rng: &mut impl Rng) -> bool {
    rng.gen_range(0..50_000) < chance(new)
}

fn is_known(conn: &Connection, print: &Print) -> rusqlite::Result<bool> {
    conn.prepare_cached("SELECT 1 FROM holo_known WHERE (size = ?1 AND hash IN ('', ?2)) OR (size = ?1 + ?3 AND hash = '')")?
        .exists(params![print.0, print.1, OVER])
}

/// The imported rewards noted before `until`, with their pictures.
fn waiting(conn: &Connection, until: i64) -> rusqlite::Result<Vec<(i64, Vec<String>)>> {
    let mut stmt = conn.prepare(
        "SELECT h.reward_id, i.file_path FROM holo_imports h LEFT JOIN images i ON i.reward_id = h.reward_id
          WHERE h.at < ?1 ORDER BY h.reward_id, i.id",
    )?;
    let mut out: Vec<(i64, Vec<String>)> = Vec::new();
    for row in stmt.query_map([until], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)))? {
        let (reward, path) = row?;
        if out.last().is_none_or(|l| l.0 != reward) {
            out.push((reward, Vec::new()));
        }
        if let (Some(p), Some(last)) = (path.filter(|p| is_card_picture(p)), out.last_mut()) {
            last.1.push(p);
        }
    }
    Ok(out)
}

/// Draw the rewards (each once) and give the packs that were found, all or nothing.
/// `on` = the setting "Holo cards": without it the pictures only become known. `hit` says
/// if so many new pictures hold a pack (`lucky`).
fn draw(
    conn: &Connection,
    rewards: &[(i64, Vec<Print>)],
    on: bool,
    mut hit: impl FnMut(usize) -> bool,
) -> rusqlite::Result<i64> {
    let tx = conn.unchecked_transaction()?;
    let mut packs = 0;
    for (reward, prints) in rewards {
        if tx.execute("DELETE FROM holo_imports WHERE reward_id = ?1", [reward])? == 0 {
            continue;
        }
        let mut new = 0;
        for print in prints {
            if !is_known(&tx, print)? {
                new += tx.execute("INSERT OR IGNORE INTO holo_known(size, hash) VALUES(?1, ?2)", params![print.0, print.1])?;
            }
        }
        if on && new > 0 && hit(new) {
            packs += 1;
        }
    }
    crate::cards::give_packs(&tx, packs)?;
    tx.commit()?;
    Ok(packs)
}

/// The setting "Holo cards" as the window stores it.
pub fn cards_on(conn: &Connection) -> rusqlite::Result<bool> {
    let prefs: Option<String> =
        conn.query_row("SELECT value FROM settings WHERE key = 'ui_prefs'", [], |r| r.get(0)).optional()?.flatten();
    let prefs = prefs.and_then(|p| serde_json::from_str::<serde_json::Value>(&p).ok());
    Ok(prefs.is_none_or(|p| p.get("micoll.holoCards").and_then(|v| v.as_str()) != Some("false")))
}

/// Bring what's known up to date and draw the imports noted before `until`. The files are
/// read without holding the DB. Returns the packs found.
fn catch_up(db: &crate::db::Db, key: Option<[u8; 32]>, until: i64) -> rusqlite::Result<i64> {
    use crate::db::DbLock;
    // one at a time (the window asks after an import, the upkeep on its own)
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    // the library first: what was there isn't new
    let unsized_ones = without_size(&db.conn(), None)?;
    for some in unsized_ones.chunks(1000) {
        let sizes = ask_disk(some.to_vec());
        if !sizes.is_empty() {
            store_sizes(&db.conn(), &sizes)?;
        }
    }
    note_library(&db.conn())?;
    let rewards = waiting(&db.conn(), until)?;
    if rewards.is_empty() {
        return Ok(0);
    }
    let prints: Vec<(i64, Vec<Print>)> = rewards
        .into_iter()
        .map(|(id, paths)| (id, paths.iter().filter_map(|p| of_file(Path::new(p), key)).collect()))
        .collect();
    let conn = db.conn();
    let on = cards_on(&conn)?;
    draw(&conn, &prints, on, |new| lucky(new, &mut rand::thread_rng()))
}

/// The same in the background, and the window is told about a find. Not while MiColl is
/// locked: the encrypted files can't be read then, it's done later.
pub fn run(app: &tauri::AppHandle, until: i64) {
    use crate::db::DbLock;
    use tauri::{Emitter, Manager};
    let db = app.state::<crate::db::Db>();
    let key = crate::session_key(&app.state::<crate::DekState>());
    if key.is_none() && crate::enc_enabled(&db.conn()) {
        return;
    }
    match catch_up(&db, key, until) {
        Ok(0) => {}
        Ok(packs) => {
            let _ = app.emit(EVENT, packs);
            let _ = app.emit(crate::cards::EVENT, ());
        }
        Err(e) => crate::elog!("micoll: looking for packs in the import skipped: {e}"),
    }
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
        fn new(name: &str) -> Lib {
            let dir = std::env::temp_dir().join(format!("micoll_luck_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let conn = Connection::open_in_memory().unwrap();
            crate::db::migrate(&conn).unwrap();
            conn.execute_batch(
                "INSERT INTO artists(id, name, tags) VALUES(1, 'Nora', '[]');
                 INSERT INTO periods(id, artist_id, label, folder_path) VALUES(1, 1, 'p', 'k');",
            )
            .unwrap();
            Lib { conn, dir }
        }

        fn folder(&self, reward: &str) -> String {
            self.dir.join(reward).to_string_lossy().into_owned()
        }

        /// Puts a reward with these pictures into the library, like a rescan does.
        fn put(&self, reward: &str, pictures: &[&str], sizes: bool) {
            let folder = self.folder(reward);
            std::fs::create_dir_all(&folder).unwrap();
            self.conn
                .execute("INSERT OR IGNORE INTO rewards(period_id, title, folder_path) VALUES(1, 't', ?1)", [&folder])
                .unwrap();
            for p in pictures {
                let path = self.dir.join(reward).join(format!("{}.jpg", p.replace(' ', "_"))).to_string_lossy().into_owned();
                std::fs::write(&path, p.as_bytes()).unwrap();
                self.conn
                    .execute(
                        "INSERT INTO images(reward_id, file_path, size) SELECT id, ?2, ?3 FROM rewards WHERE folder_path = ?1",
                        params![folder, path, sizes.then_some(p.len() as i64)],
                    )
                    .unwrap();
            }
        }

        fn import(&self, reward: &str, pictures: &[&str]) {
            let folders = [self.folder(reward)];
            before_import(&self.conn, &folders).unwrap();
            self.put(reward, pictures, true);
            imported(&self.conn, &folders, 5).unwrap();
        }

        fn delete(&self, reward: &str) {
            let folder = self.folder(reward);
            self.conn.execute("DELETE FROM images WHERE reward_id IN (SELECT id FROM rewards WHERE folder_path = ?1)", [&folder]).unwrap();
            self.conn.execute("DELETE FROM rewards WHERE folder_path = ?1", [&folder]).unwrap();
        }

        /// Draws what waits, every throw finds a pack: how many there were.
        fn throws(&self) -> i64 {
            note_library(&self.conn).unwrap();
            let rewards: Vec<(i64, Vec<Print>)> = waiting(&self.conn, i64::MAX)
                .unwrap()
                .into_iter()
                .map(|(id, paths)| (id, paths.iter().filter_map(|p| of_file(Path::new(p), None)).collect()))
                .collect();
            let before = self.packs();
            let n = draw(&self.conn, &rewards, true, |_| true).unwrap();
            assert_eq!(self.packs() - before, n);
            // the same once more gives nothing
            assert_eq!(draw(&self.conn, &rewards, true, |_| true).unwrap(), 0);
            n
        }

        fn packs(&self) -> i64 {
            self.conn.query_row("SELECT extra FROM holo_state", [], |r| r.get(0)).unwrap()
        }
    }

    #[test]
    fn the_chance_grows_with_the_pictures() {
        // of 50 000: 50 = 1 in 1000
        let of = [(0, 0), (1, 50), (20, 50), (50, 50), (60, 60), (150, 150), (500, 500), (90_000, 50_000)];
        for (pictures, of_50000) in of {
            assert_eq!(chance(pictures), of_50000, "{pictures}");
        }
        // thrown really: 500 pictures = 10 in 1000
        let lib = Lib::new("chance");
        let mut rng = StdRng::seed_from_u64(3);
        lib.conn.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA synchronous = OFF;").unwrap();
        let (rewards, mut hash) = (4000, 0);
        let all: Vec<(i64, Vec<Print>)> = (0..rewards)
            .map(|r| {
                lib.conn.execute("INSERT INTO holo_imports VALUES(?1, 0)", [r]).unwrap();
                (r, (0..500).map(|_| { hash += 1; (hash, String::from("h")) }).collect())
            })
            .collect();
        let found = draw(&lib.conn, &all, true, |new| lucky(new, &mut rng)).unwrap();
        assert!((20..60).contains(&found), "about 40 of {rewards}: {found}");
    }

    #[test]
    fn only_new_pictures_bring_a_throw() {
        let lib = Lib::new("new");
        lib.import("a", &["one", "two two"]);
        lib.import("b", &["three three"]);
        assert_eq!(lib.throws(), 2, "one for each reward");
        assert_eq!(lib.throws(), 0);
        // imported once more, with nothing new and then with one more
        lib.import("a", &[]);
        assert_eq!(lib.throws(), 0);
        lib.import("a", &["four four four"]);
        assert_eq!(lib.throws(), 1);
        // deleted and imported again, also under another name and in another reward
        lib.delete("a");
        assert_eq!(lib.throws(), 0);
        lib.import("a", &["one", "two two"]);
        lib.import("c", &["four four four", "three three"]);
        assert_eq!(lib.throws(), 0);
        // the same new picture in two rewards counts for the first
        lib.import("d", &["a brand new picture"]);
        lib.import("e", &["a brand new picture"]);
        assert_eq!(lib.throws(), 1);
        // no pictures, no throw
        lib.import("f", &[]);
        assert_eq!(lib.throws(), 0);
        // the same size but another picture is a new one
        lib.import("g", &["ONE"]);
        assert_eq!(lib.throws(), 1);
    }

    #[test]
    fn what_was_there_before_is_known() {
        let lib = Lib::new("there");
        // from before the update or through a rescan, with and without a noted size
        lib.put("old", &["an old picture"], true);
        lib.put("older", &["a still older picture"], false);
        lib.import("again", &["an old picture"]);
        assert_eq!(lib.throws(), 0);
        // the second one's size is asked before its own folder is imported once more
        lib.import("older", &[]);
        assert_eq!(lib.throws(), 0);
        for r in ["old", "older", "again"] {
            lib.delete(r);
        }
        lib.import("x", &["an old picture", "a still older picture"]);
        assert_eq!(lib.throws(), 0);
        // it was encrypted then: a bit bigger on the disk
        lib.conn.execute("INSERT INTO holo_known VALUES(?1, '')", ["lies here encrypted".len() as i64 + OVER]).unwrap();
        lib.import("y", &["lies here encrypted"]);
        assert_eq!(lib.throws(), 0);
    }

    #[test]
    fn an_import_is_drawn_after_a_restart_too() {
        let lib = Lib::new("restart");
        lib.import("a", &["one"]);
        assert!(waiting(&lib.conn, 5).unwrap().is_empty(), "noted at 5, not before it");
        assert_eq!(waiting(&lib.conn, 6).unwrap().len(), 1);
        // its pictures don't become known on the way
        note_library(&lib.conn).unwrap();
        assert_eq!(lib.throws(), 1);
    }

    #[test]
    fn with_the_cards_off_the_pictures_only_become_known() {
        let lib = Lib::new("off");
        assert!(cards_on(&lib.conn).unwrap());
        for (prefs, on) in [(r#"{"micoll.holoCards":"false"}"#, false), (r#"{"micoll.holoCards":"true"}"#, true), ("{}", true)] {
            lib.conn.execute("INSERT OR REPLACE INTO settings(key, value) VALUES('ui_prefs', ?1)", [prefs]).unwrap();
            assert_eq!(cards_on(&lib.conn).unwrap(), on);
        }
        lib.import("a", &["one"]);
        let print = of_file(&lib.dir.join("a").join("one.jpg"), None).unwrap();
        let id = waiting(&lib.conn, 9).unwrap()[0].0;
        assert_eq!(draw(&lib.conn, &[(id, vec![print])], false, |_| true).unwrap(), 0);
        lib.delete("a");
        lib.import("b", &["one"]);
        assert_eq!(lib.throws(), 0);
    }
}
