//! Fingerprints of the pictures something hangs on (versions, favourites, collections,
//! sets, cropped covers), so a picture renamed or moved outside MiColl (in the Explorer) gets its things
//! back on the next rescan.
//!
//! A fingerprint is the picture's size and a hash of its first and last 64 KB, of the
//! plain file (the same whether it's encrypted or not). It's noted in the background for
//! every picture something hangs on, and goes along with every rename and move in MiColl
//! (file_prints is in db::PATH_COLUMNS).
//!
//! After a rescan, what hangs on a path that's gone is moved to the picture with the same
//! fingerprint, and only when it is sure:
//! - nothing is ever deleted, only paths change;
//! - only paths that are gone are looked at: not on the disk while their drive is there
//!   (an unplugged drive isn't "gone"), never on MiSD;
//! - only onto a picture nothing hangs on yet;
//! - only with exactly one match on each side (the same file twice: nothing happens);
//! - it's in the history and can be undone (then it isn't found again).

use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;

/// How much of the start and of the end of a file goes into its fingerprint.
const PART: u64 = 64 * 1024;
/// An encrypted file is decrypted whole for its fingerprint: bigger ones (videos) get none.
const MAX_ENCRYPTED: u64 = 256 * 1024 * 1024;
/// The background reads at most this many files a minute (the first time there may be
/// thousands), and at most this much of encrypted ones.
const PER_ROUND: usize = 300;
const BYTES_PER_ROUND: u64 = 512 * 1024 * 1024;

/// The paths something hangs on (SQL, one column "p").
const HELD: &str = "SELECT orig_path AS p FROM image_versions
                    UNION SELECT orig_path FROM image_active_version
                    UNION SELECT file_path FROM favorites
                    UNION SELECT file_path FROM wallpaper_favs
                    UNION SELECT file_path FROM collection_items
                    UNION SELECT file_path FROM wall_set_items
                    UNION SELECT orig_path FROM cover_crops WHERE orig_path IS NOT NULL";

/// A file's fingerprint: (plain size, hash).
pub type Print = (i64, String);

fn hash(head: &[u8], tail: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(head);
    h.update(tail);
    h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// The fingerprint of a file's content in memory.
pub fn of_bytes(b: &[u8]) -> Print {
    let len = b.len() as u64;
    let head = &b[..PART.min(len) as usize];
    let tail = if len > PART { &b[PART.max(len - PART) as usize..] } else { &[][..] };
    (len as i64, hash(head, tail))
}

/// The fingerprint of a file: only its start and end are read. An encrypted one is read
/// whole and decrypted (None while MiColl is locked, or when it's bigger than
/// MAX_ENCRYPTED). None when it can't be read.
pub fn of_file(path: &Path, key: Option<[u8; 32]>) -> Option<Print> {
    use std::io::{Read, Seek, SeekFrom};
    if crate::crypto::file_is_encrypted(path) {
        if std::fs::metadata(path).ok()?.len() > MAX_ENCRYPTED {
            return None;
        }
        let dek = crate::crypto::Dek::from_bytes(key?);
        return crate::crypto::read_plaintext(&dek, path).ok().map(|b| of_bytes(&b));
    }
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut head = vec![0u8; PART.min(len) as usize];
    f.read_exact(&mut head).ok()?;
    let mut tail = Vec::new();
    if len > PART {
        let start = PART.max(len - PART);
        f.seek(SeekFrom::Start(start)).ok()?;
        tail = vec![0u8; (len - start) as usize];
        f.read_exact(&mut tail).ok()?;
    }
    Some((len as i64, hash(&head, &tail)))
}

/// The paths something hangs on that have no fingerprint yet and are pictures of the
/// library (and prints of paths nothing hangs on anymore are dropped).
fn unprinted(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    conn.execute(&format!("DELETE FROM file_prints WHERE path NOT IN ({HELD})"), [])?;
    let mut stmt = conn.prepare(&format!(
        "SELECT h.p FROM ({HELD}) h
          WHERE h.p IN (SELECT file_path FROM images)
            AND h.p NOT IN (SELECT path FROM file_prints)"
    ))?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

fn save(conn: &Connection, path: &str, (size, hash): &Print) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO file_prints(path, size, hash) VALUES(?1, ?2, ?3)",
        params![path, size, hash],
    )?;
    Ok(())
}

/// Note the fingerprints that are missing. The files are read without holding the DB.
/// Returns how many were noted.
pub fn remember(db: &crate::db::Db, key: Option<[u8; 32]>) -> usize {
    use crate::db::DbLock;
    let paths = match unprinted(&db.conn()) {
        Ok(p) => p,
        Err(_) => return 0,
    };
    let mut prints: Vec<(String, Print)> = Vec::new();
    let mut read = 0u64;
    for p in paths.into_iter().take(PER_ROUND) {
        let path = Path::new(&p);
        // (an encrypted one is read whole)
        read += if crate::crypto::file_is_encrypted(path) {
            std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
        } else {
            2 * PART
        };
        if let Some(f) = of_file(path, key) {
            prints.push((p, f));
        }
        if read > BYTES_PER_ROUND {
            break;
        }
    }
    let conn = db.conn();
    prints.iter().filter(|(p, f)| save(&conn, p, f).is_ok()).count()
}

/// Note missing fingerprints in the background: soon after the start, then every minute
/// (a version saved or a favourite set gets its print before it's likely renamed).
pub fn start(app: tauri::AppHandle) {
    use tauri::Manager;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(20));
        loop {
            let key = crate::session_key(&app.state::<crate::DekState>());
            remember(&app.state::<crate::db::Db>(), key);
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    });
}

/// remember() on a held connection, all at once (for the tests).
#[cfg(test)]
fn remember_held(conn: &Connection, key: Option<[u8; 32]>) -> rusqlite::Result<()> {
    for p in unprinted(conn)? {
        if let Some(f) = of_file(Path::new(&p), key) {
            save(conn, &p, &f)?;
        }
    }
    Ok(())
}

/// After a rescan: what hangs on pictures that are gone goes to the picture with the same
/// fingerprint (see the rules at the top). Returns the moves as (old path, new path); they
/// are done already and in the history.
/// reattach over the whole library (the tests; the app passes a scope or the full
/// rescan's None with its Stop).
#[cfg(test)]
pub fn reattach(conn: &Connection, key: Option<[u8; 32]>) -> rusqlite::Result<Vec<(String, String)>> {
    reattach_in(conn, key, None, &|| false)
}

/// reattach inside these folders only: the pictures gone there and the pictures there
/// they may have become (a month's rescan doesn't read the whole library's files). stop:
/// asked between the files, what was found by then is kept.
pub fn reattach_in(
    conn: &Connection,
    key: Option<[u8; 32]>,
    scope: Option<&[String]>,
    stop: &dyn Fn() -> bool,
) -> rusqlite::Result<Vec<(String, String)>> {
    let inside = |p: &str| crate::db::in_scope(p, scope);
    // (the prints are noted in the background, not here: the rescan holds the DB, and the
    // first time there may be thousands of files to read)
    // gone: something hangs on it, it isn't on the disk but its drive is, and it's not
    // on MiSD. (A rescan leaves the rows of a vanished folder, Health removes them, so
    // being in the library says nothing.)
    let gone: Vec<(String, i64, String)> = {
        let mut stmt = conn.prepare(&format!(
            "SELECT path, size, hash FROM file_prints
              WHERE stay = 0
                AND path IN ({HELD})
                AND path NOT IN (SELECT i.file_path FROM images i JOIN rewards r ON r.id = i.reward_id
                                  WHERE r.sd_volume IS NOT NULL)"
        ))?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let gone: Vec<(String, i64, String)> =
        gone.into_iter().filter(|(p, _, _)| inside(p) && is_gone(Path::new(p))).collect();
    if gone.is_empty() {
        return Ok(Vec::new());
    }
    // the same fingerprint gone twice: not sure which is which
    let mut twice: HashMap<(i64, &str), usize> = HashMap::new();
    for (_, size, hash) in &gone {
        *twice.entry((*size, hash.as_str())).or_default() += 1;
    }
    // the pictures nothing hangs on, by their size on the disk (read once)
    let mut free: HashMap<Option<i64>, Vec<String>> = HashMap::new();
    {
        let mut stmt = conn.prepare(&format!("SELECT file_path, size FROM images WHERE file_path NOT IN ({HELD})"))?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)))?;
        for row in rows {
            let (p, size) = row?;
            if inside(&p) {
                free.entry(size).or_default().push(p);
            }
        }
    }
    // an unknown size is asked of the disk once (the plain size, like the prints)
    if let Some(unknown) = free.remove(&None) {
        for p in unknown {
            if stop() {
                return Ok(Vec::new());
            }
            if let Some(len) = crate::crypto::plain_len(Path::new(&p)) {
                free.entry(Some(len as i64)).or_default().push(p);
            }
        }
    }
    let mut prints: HashMap<String, Option<Print>> = HashMap::new();
    let overhead = crate::crypto::OVERHEAD as i64;
    let mut moves = Vec::new();
    for (old, size, hash) in &gone {
        if stop() {
            break;
        }
        if twice[&(*size, hash.as_str())] > 1 {
            continue;
        }
        // that size (an encrypted one is a little bigger on the disk)
        let near: Vec<&String> =
            [Some(*size), Some(size + overhead)].iter().flat_map(|k| free.get(k).into_iter().flatten()).collect();
        let mut same: Vec<&String> = Vec::new();
        for p in near {
            let print = prints.entry(p.clone()).or_insert_with(|| {
                let path = Path::new(p.as_str());
                crate::crypto::plain_len(path).filter(|l| *l as i64 == *size).and_then(|_| of_file(path, key))
            });
            if print.as_ref().is_some_and(|f| f.0 == *size && &f.1 == hash) {
                same.push(p);
            }
        }
        if let [new] = same.as_slice() {
            moves.push((old.clone(), (*new).clone()));
        }
    }
    // two gone pictures onto the same one can't happen (their prints differ), but be sure
    let mut onto: HashMap<&str, usize> = HashMap::new();
    for (_, new) in &moves {
        *onto.entry(new.as_str()).or_default() += 1;
    }
    let moves: Vec<(String, String)> = moves.iter().filter(|(_, n)| onto[n.as_str()] == 1).cloned().collect();
    for (old, new) in &moves {
        carry(conn, old, new)?;
    }
    Ok(moves)
}

/// Not on the disk, while its drive is (an unplugged one isn't "gone").
fn is_gone(path: &Path) -> bool {
    let drive: std::path::PathBuf = path.components().take(2).collect();
    !path.exists() && drive.exists()
}

/// What hangs on old goes to new: every saved path but the library's own rows (the old
/// picture's row stays until Health removes it, the new one is there already).
fn carry(conn: &Connection, old: &str, new: &str) -> rusqlite::Result<()> {
    for (table, col, clash) in crate::db::PATH_COLUMNS {
        if *table == "images" || *table == "rewards" {
            continue;
        }
        conn.execute(&format!("UPDATE {clash} {table} SET {col} = ?2 WHERE {col} = ?1"), params![old, new])?;
    }
    Ok(())
}

/// Undoing a reattach: the paths go back, and stay there (not found again).
pub fn undo(conn: &Connection, moves: &[(String, String)]) -> rusqlite::Result<()> {
    for (old, new) in moves {
        carry(conn, new, old)?;
        conn.execute("UPDATE file_prints SET stay = 1 WHERE path = ?1", params![old])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&conn).unwrap();
        conn.execute("INSERT INTO artists(id, name) VALUES(1, 'Nora')", []).unwrap();
        conn.execute("INSERT INTO periods(id, artist_id, label, folder_path) VALUES(1, 1, 'x', 'key')", []).unwrap();
        conn
    }

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("micoll-print-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A picture of `len` bytes, its content from seed.
    fn picture(path: &Path, len: usize, seed: u8) {
        let b: Vec<u8> = (0..len).map(|i| (i as u32).wrapping_mul(31).wrapping_add(seed as u32) as u8).collect();
        std::fs::write(path, b).unwrap();
    }

    /// The library as a rescan leaves it: these files, each in reward 1.
    fn index(conn: &Connection, files: &[&Path]) {
        conn.execute("DELETE FROM images", []).unwrap();
        conn.execute("INSERT OR IGNORE INTO rewards(id, period_id, title, folder_path) VALUES(1, 1, 'Set', 'f')", [])
            .unwrap();
        for f in files {
            let size = std::fs::metadata(f).ok().map(|m| m.len() as i64);
            conn.execute(
                "INSERT INTO images(reward_id, file_path, size) VALUES(1, ?1, ?2)",
                params![f.to_string_lossy(), size],
            )
            .unwrap();
        }
    }

    /// A version, a favourite and a collection on a picture.
    fn hang_on(conn: &Connection, path: &Path) {
        let p = path.to_string_lossy();
        let vid = crate::db::add_image_version(conn, &p, r"C:\AppData\versions\1.jpg", Some("Watermark removed")).unwrap();
        crate::db::set_active_version(conn, &p, Some(vid)).unwrap();
        conn.execute("INSERT INTO favorites(file_path) VALUES(?1)", params![p]).unwrap();
        conn.execute("INSERT OR IGNORE INTO collections(id, name) VALUES(1, 'Best')", []).unwrap();
        conn.execute("INSERT INTO collection_items(collection_id, file_path) VALUES(1, ?1)", params![p]).unwrap();
    }

    fn held(conn: &Connection, path: &Path) -> (usize, Option<i64>, i64, i64) {
        let p = path.to_string_lossy();
        let (v, a) = crate::db::list_image_versions(conn, &p).unwrap();
        let fav: i64 = conn.query_row("SELECT COUNT(*) FROM favorites WHERE file_path = ?1", params![p], |r| r.get(0)).unwrap();
        let col: i64 =
            conn.query_row("SELECT COUNT(*) FROM collection_items WHERE file_path = ?1", params![p], |r| r.get(0)).unwrap();
        (v.len(), a, fav, col)
    }

    #[test]
    fn the_same_file_has_the_same_print_read_or_in_memory() {
        let d = dir("same");
        for len in [10, 64 * 1024, 64 * 1024 + 7, 200_000] {
            let p = d.join(format!("{len}.jpg"));
            picture(&p, len, 3);
            assert_eq!(of_file(&p, None), Some(of_bytes(&std::fs::read(&p).unwrap())), "{len}");
        }
        // only the middle differs: the size and both ends are the same, a different file
        // would need the same bytes there
        let (a, b) = (d.join("a.jpg"), d.join("b.jpg"));
        picture(&a, 300_000, 1);
        picture(&b, 300_000, 2);
        assert_ne!(of_file(&a, None), of_file(&b, None));
    }

    #[test]
    fn an_encrypted_picture_has_the_print_of_its_plain_file() {
        let d = dir("enc");
        let p = d.join("a.jpg");
        picture(&p, 150_000, 4);
        let plain = of_file(&p, None).unwrap();
        let dek = crate::crypto::generate_dek();
        crate::crypto::encrypt_file_in_place(&dek, &p).unwrap();
        assert_eq!(of_file(&p, None), None, "locked: no print");
        assert_eq!(of_file(&p, Some(dek.raw())), Some(plain));
    }

    /// A month's rescan only looks inside its folders: a picture moved within them gets
    /// its things back, one gone elsewhere waits for a scan of its place; Stop stops.
    #[test]
    fn a_rescan_only_looks_where_it_scanned() {
        let conn = fresh();
        let d = dir("scoped");
        let month = d.join("03");
        let reward = month.join("Backstage");
        let z1 = reward.join("Z1");
        std::fs::create_dir_all(&z1).unwrap();
        let a = z1.join("a.jpg");
        picture(&a, 120_000, 1);
        index(&conn, &[&a]);
        hang_on(&conn, &a);
        let db: crate::db::Db = std::sync::Mutex::new(conn);
        assert_eq!(remember(&db, None), 1);
        let conn = db.into_inner().unwrap();
        // in the Explorer: out of Z1 into the reward's folder, Z1 deleted
        let b = reward.join("a.jpg");
        std::fs::rename(&a, &b).unwrap();
        std::fs::remove_dir(&z1).unwrap();
        index(&conn, &[&a, &b]);
        let other_month = vec![d.join("04").to_string_lossy().into_owned()];
        assert!(reattach_in(&conn, None, Some(&other_month), &|| false).unwrap().is_empty(), "another month's scan");
        assert!(reattach_in(&conn, None, Some(&[month.to_string_lossy().into_owned()]), &|| true).unwrap().is_empty(), "stopped");
        let moves = reattach_in(&conn, None, Some(&[month.to_string_lossy().into_owned()]), &|| false).unwrap();
        assert_eq!(moves, vec![(a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned())]);
    }

    /// Renamed and moved in the Explorer, then a rescan: everything is back on it.
    #[test]
    fn a_picture_renamed_outside_gets_its_things_back() {
        let conn = fresh();
        let d = dir("renamed");
        let (a, other) = (d.join("a.jpg"), d.join("other.jpg"));
        picture(&a, 120_000, 1);
        picture(&other, 120_000, 2);
        index(&conn, &[&a, &other]);
        hang_on(&conn, &a);
        // in the Explorer: renamed into another folder
        let moved_dir = d.join("Shore");
        std::fs::create_dir_all(&moved_dir).unwrap();
        // the print is noted before (in the background)
        let db: crate::db::Db = std::sync::Mutex::new(conn);
        assert_eq!(remember(&db, None), 1);
        let conn = db.into_inner().unwrap();
        let b = moved_dir.join("b.jpg");
        std::fs::rename(&a, &b).unwrap();
        // (a rescan keeps the vanished picture's row, until Health removes it)
        index(&conn, &[&a, &b, &other]);
        assert_eq!(held(&conn, &b), (0, None, 0, 0));
        let moves = reattach(&conn, None).unwrap();
        assert_eq!(moves, vec![(a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned())]);
        let (n, active, fav, col) = held(&conn, &b);
        assert_eq!((n, active.is_some(), fav, col), (1, true, 1, 1));
        assert_eq!(held(&conn, &other), (0, None, 0, 0), "the other picture got nothing");
        // a second rescan changes nothing
        assert!(reattach(&conn, None).unwrap().is_empty());
        // undone: back on the old path, and not found again
        undo(&conn, &moves).unwrap();
        assert_eq!(held(&conn, &b), (0, None, 0, 0));
        assert!(reattach(&conn, None).unwrap().is_empty());
        assert_eq!(held(&conn, &a).0, 1, "nothing was deleted");
    }

    /// Renamed outside, then Health removes the missing picture before any rescan: the
    /// versions stay, and the rescan after puts them on the renamed picture.
    #[test]
    fn versions_outlive_removing_the_missing_picture() {
        let conn = fresh();
        let d = dir("pruned");
        let a = d.join("a.jpg");
        picture(&a, 80_000, 7);
        index(&conn, &[&a]);
        hang_on(&conn, &a);
        remember_held(&conn, None).unwrap();
        let b = d.join("b.jpg");
        std::fs::rename(&a, &b).unwrap();
        // Health: "Prune missing" removes the row of a.jpg
        let id: i64 = conn
            .query_row("SELECT id FROM images WHERE file_path = ?1", params![a.to_string_lossy()], |r| r.get(0))
            .unwrap();
        crate::db::delete_images_by_ids(&conn, &[id]).unwrap();
        assert_eq!(held(&conn, &a).0, 1, "the version is still there");
        // then a rescan finds b.jpg
        index(&conn, &[&b]);
        assert_eq!(reattach(&conn, None).unwrap().len(), 1);
        let (n, active, _, _) = held(&conn, &b);
        assert_eq!((n, active.is_some()), (1, true));
    }

    /// The same file twice in the library: not sure which, so nothing happens.
    #[test]
    fn the_same_file_twice_is_left_alone() {
        let conn = fresh();
        let d = dir("twice");
        let a = d.join("a.jpg");
        picture(&a, 90_000, 5);
        index(&conn, &[&a]);
        hang_on(&conn, &a);
        remember_held(&conn, None).unwrap();
        let (b, c) = (d.join("b.jpg"), d.join("c.jpg"));
        std::fs::rename(&a, &b).unwrap();
        std::fs::copy(&b, &c).unwrap();
        index(&conn, &[&b, &c]);
        assert!(reattach(&conn, None).unwrap().is_empty());
        assert_eq!(held(&conn, &a).0, 1, "still there, on the old path");
    }

    /// Never onto a picture that has its own things, and never while the old file is
    /// still there (only unplugged or not rescanned yet).
    #[test]
    fn only_from_gone_pictures_onto_free_ones() {
        let conn = fresh();
        let d = dir("free");
        let a = d.join("a.jpg");
        picture(&a, 70_000, 6);
        index(&conn, &[&a]);
        hang_on(&conn, &a);
        remember_held(&conn, None).unwrap();
        // a copy elsewhere, the original still there but not in the library (yet)
        let b = d.join("b.jpg");
        std::fs::copy(&a, &b).unwrap();
        index(&conn, &[&b]);
        assert!(reattach(&conn, None).unwrap().is_empty(), "the old file is still on the disk");
        // gone now, but the copy has a favourite of its own
        std::fs::remove_file(&a).unwrap();
        conn.execute("INSERT INTO favorites(file_path) VALUES(?1)", params![b.to_string_lossy()]).unwrap();
        assert!(reattach(&conn, None).unwrap().is_empty(), "the copy has its own things");
        assert_eq!(held(&conn, &a).0, 1);
    }
}
