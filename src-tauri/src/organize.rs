//! Optional "managed library" mode (off by default).
//! When on, "Organize now" MOVES each reward folder into a clean structure:
//!     <collection>/<Artist>/<Platform>/<Period>/[<Category>/]<Reward>/<files>
//! Works across disks. The DB is updated in place so ids and status stay.
//! Empty old folders are left behind. This is the only feature that writes into content
//! folders.

use crate::indexer;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OrganizeSummary {
    pub moved: i64,
    pub skipped: i64,
    pub failed: i64,
    pub errors: Vec<String>,
}

/// How a move ended (when it worked well enough).
#[derive(PartialEq, Debug)]
enum Moved {
    /// The folder is at the destination and nowhere else.
    Clean,
    /// All files arrived, but the source folder couldn't be removed (a file was open),
    /// and why. Nothing is missing, there's just a duplicate to clean up.
    LeftBehind(String),
    /// Copied, but the source changed while it was copied (a file added or edited), so
    /// it was left completely alone. The new or changed files may not be in the copy.
    Changed,
}

/// Send a source folder whose every file arrived to the Recycle Bin (not a hard delete:
/// if anything ever goes wrong it can still come back from there). Tests delete
/// directly, they mustn't fill the real Recycle Bin.
/// The same Recycle Bin path as every delete (crate::recycle): a file Explorer's COM
/// Surrogate (dllhost.exe) still holds is freed first, any other program is named.
/// Some(why) when it didn't go.
fn bin_source(src: &Path) -> Option<String> {
    #[cfg(not(test))]
    return crate::recycle(src).err();
    #[cfg(test)]
    return std::fs::remove_dir_all(src).err().map(|e| e.to_string());
}

/// Files Windows (or a Mac) leaves in a folder by itself. A folder with only these in it
/// counts as empty.
const JUNK: &[&str] = &["thumbs.db", "ehthumbs.db", "desktop.ini", ".ds_store"];

/// What an import from a dropped folder leaves behind once its rewards are filed into
/// the collection: folders that are empty now, or hold only Windows' own files. Those go
/// (empty ones removed, the others to the Recycle Bin), from the bottom up. Anything with
/// a real file in it stays: something that wasn't imported. True if `dir` itself is gone.
pub fn clear_left_over(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    let mut junk_only = true;
    for e in entries.flatten() {
        let p = e.path();
        let Ok(ft) = e.file_type() else {
            junk_only = false;
            continue;
        };
        if ft.is_dir() {
            if !clear_left_over(&p) {
                junk_only = false;
            }
        } else {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !JUNK.contains(&name.as_str()) {
                junk_only = false;
            }
        }
    }
    if !junk_only {
        return false;
    }
    if std::fs::remove_dir(dir).is_err() {
        let _ = bin_source(dir);
    }
    !dir.exists()
}

/// The longest name a folder or file gets (chars): Windows paths stay short enough.
pub const NAME_MAX: usize = 150;

/// Device names Windows keeps for itself, also with an ending ("nul.txt").
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1",
    "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn is_reserved(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or("").trim_end();
    RESERVED.iter().any(|r| r.eq_ignore_ascii_case(base))
}

/// A safe name for a folder or file made from any text (a title, a platform, a name
/// from a template, an import or the phone): the characters Windows doesn't allow and
/// control characters become "_", dots and spaces at the ends go (so "." and ".." can't
/// point out of the folder), a device name (CON, nul.txt …) gets "_" in front, an empty
/// one becomes "_", and it's at most NAME_MAX long. Joined to a folder it's always
/// right in that folder (see child).
pub fn sanitize(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || (c as u32) < 32 { '_' } else { c })
        .collect();
    let trim = |t: &str| t.trim_matches(|c: char| c == ' ' || c == '.').to_string();
    let mut out = trim(&cleaned);
    if out.chars().count() > NAME_MAX {
        out = trim(&out.chars().take(NAME_MAX).collect::<String>());
    }
    if out.is_empty() {
        return "_".to_string();
    }
    if is_reserved(&out) {
        out.insert(0, '_');
    }
    out
}

/// True when a name read from somewhere (a path part from the phone) is already a plain
/// name: nothing sanitize would change but its length. No "..", no "a:b" (a hidden
/// stream), no device name.
pub fn is_plain_name(s: &str) -> bool {
    !s.is_empty()
        && !s.chars().any(|c| "<>:\"/\\|?*".contains(c) || (c as u32) < 32)
        && !s.ends_with(['.', ' '])
        && !s.starts_with(' ')
        && s != "."
        && !is_reserved(s)
}

/// parent/name with name made safe (sanitize), checked to be right in parent.
pub fn child(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let joined = parent.join(sanitize(name));
    if joined.parent() != Some(parent) {
        return Err(format!("“{name}” isn't a folder name that fits in {}", parent.display()));
    }
    Ok(joined)
}

/// Lowercase, normalized key for a path. Windows is case-insensitive ("misc" and
/// "Misc" are the same folder), but Path == is not. Without this copy_dir could copy
/// into the folder it creates (the misc/misc/misc... bug that froze imports).
fn ci_key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// True if inner is base or inside it (case-insensitive, see ci_key).
fn is_same_or_under(inner: &Path, base: &Path) -> bool {
    let a = ci_key(inner);
    let b = ci_key(base);
    a == b || a.starts_with(&format!("{b}\\"))
}

/// Move a folder, copy + delete across disks.
/// If the copy worked but the source can't be deleted, it's still a successful move
/// (returns Moved), otherwise the DB would keep pointing at the old copy.
fn move_dir(src: &Path, dst: &Path) -> std::io::Result<Moved> {
    // destination = source (maybe only different case), nothing to move
    // (it would copy onto itself forever)
    if ci_key(src) == ci_key(dst) {
        return Ok(Moved::Clean);
    }
    // never move a folder into itself
    if is_same_or_under(dst, src) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "destination is nested inside the source folder",
        ));
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::rename(src, dst).is_ok() {
        return Ok(Moved::Clean);
    }
    // rename failed (other disk, or a file is open). The copy checks every file and
    // fails on any problem (taking back what it made), so after this line every file is
    // at the destination. dst inside src is left out, otherwise it would copy forever
    let keep_out = |p: &Path| is_same_or_under(p, dst);
    let copied = crate::transfer::copy_tree_checked(src, dst, &keep_out)
        .map_err(std::io::Error::other)?;
    // something was added or changed meanwhile: the source stays whole
    if crate::transfer::all_arrived(src, &copied.arrived, &keep_out).is_err() {
        return Ok(Moved::Changed);
    }
    let why = bin_source(src);
    // ask the filesystem if anything is still there (a removal can stop half way)
    Ok(if src.exists() {
        Moved::LeftBehind(why.unwrap_or_else(|| "a file in it was still open".into()))
    } else {
        Moved::Clean
    })
}

struct Row {
    reward_id: i64,
    folder: String,
    title: String,
    category: Option<String>,
    cover: Option<String>,
    year: Option<i64>,
    month: Option<i64>,
    number: Option<i64>,
    platform: Option<String>,
    artist: String,
    /// Release style of this reward's platform: "monthly" | "numbered" | "none" | "custom".
    style: String,
    /// The custom style's names of the year and the month.
    year_name: Option<String>,
    month_name: Option<String>,
    is_root: bool,
    /// The creator is in the graveyard -> filed under MiColl\🪦 Graveyard.
    graveyard: bool,
}

/// Remove empty folders going up from start, stops at stop (never removed).
/// remove_dir only removes empty folders, errors just stop the walk.
fn prune_empty_up(start: &Path, stop: &Path) {
    let mut cur = start.to_path_buf();
    while cur.starts_with(stop) && cur != stop {
        if std::fs::remove_dir(&cur).is_err() {
            break;
        }
        match cur.parent() {
            Some(p) => cur = p.to_path_buf(),
            None => break,
        }
    }
}

/// Where a reward belongs in the collection:
/// <collectionRoot>/MiColl/Artist/Platform/[Year/MM/ | Misc/ | #NN/][Category/]Reward
/// style "none" = no period folder, numbered = "#51" folder (rewards without a number go
/// directly under the platform), custom = like monthly with the names as folders
fn target_dir(row: &Row, managed_root: &Path) -> PathBuf {
    let platform = row.platform.as_deref().unwrap_or("Unsorted");
    // graveyard creators stay in the graveyard
    let shelf = if row.graveyard {
        managed_root.join(indexer::GRAVEYARD_DIR)
    } else {
        managed_root.to_path_buf()
    };
    let mut period_dir = shelf.join(sanitize(&row.artist)).join(sanitize(platform));
    if let Some(n) = row.number {
        period_dir = period_dir.join(indexer::fmt_number_label(n));
    } else if row.style == "monthly" || row.style == "custom" {
        // monthly: only its named cards ("Videos") have names, the years are numbers
        let named = |name: &Option<String>, custom_only: bool| {
            name.as_deref().filter(|_| row.style == "custom" || !custom_only).map(sanitize)
        };
        period_dir = match row.year {
            Some(y) => period_dir.join(named(&row.year_name, true).unwrap_or_else(|| y.to_string())),
            None => period_dir.join("Misc"),
        };
        if let Some(m) = row.month {
            period_dir = period_dir.join(named(&row.month_name, false).unwrap_or_else(|| format!("{:02}", m)));
        }
    }
    // a root reward has no subfolder, its files are in the month folder
    let mut reward_dir = period_dir;
    if !row.is_root {
        if let Some(cat) = &row.category {
            reward_dir = reward_dir.join(sanitize(cat));
        }
        reward_dir = reward_dir.join(sanitize(&row.title));
    }
    reward_dir
}

/// Every reward with files on disk (not the ones on the MiSD disk).
fn rows(conn: &Connection) -> Result<Vec<Row>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT r.id, r.folder_path, r.title, r.category, r.cover_image,
                    p.year, p.month, p.number, p.platform, a.name,
                    COALESCE(
                        pnd.release_style,
                        CASE WHEN pnd.no_dates = 1 THEN 'none' END,
                        a.release_style,
                        CASE WHEN a.no_dates = 1 THEN 'none' ELSE 'monthly' END
                    ) AS style,
                    r.is_root, a.graveyard,
                    (SELECT c.name FROM custom_names c
                      WHERE c.artist_id = a.id AND c.platform = COALESCE(p.platform, 'Unsorted')
                        AND c.year = p.year AND c.month = 0),
                    (SELECT c.name FROM custom_names c
                      WHERE c.artist_id = a.id AND c.platform = COALESCE(p.platform, 'Unsorted')
                        AND c.year = COALESCE(p.year, 0) AND c.month = p.month)
             FROM rewards r
             JOIN periods p ON r.period_id = p.id
             JOIN artists a ON p.artist_id = a.id
             LEFT JOIN platform_no_dates pnd
                    ON pnd.artist_id = a.id
                   AND pnd.platform = COALESCE(p.platform, 'Unsorted')
             WHERE r.image_count > 0 AND r.sd_volume IS NULL",
        )
        .map_err(|e| e.to_string())?;
    let mapped = stmt
        .query_map([], |r| {
            Ok(Row {
                reward_id: r.get(0)?,
                folder: r.get(1)?,
                title: r.get(2)?,
                category: r.get(3)?,
                cover: r.get(4)?,
                year: r.get(5)?,
                month: r.get(6)?,
                number: r.get(7)?,
                platform: r.get(8)?,
                artist: r.get(9)?,
                style: r.get(10)?,
                year_name: r.get(13)?,
                month_name: r.get(14)?,
                is_root: r.get::<_, i64>(11)? != 0,
                graveyard: r.get::<_, i64>(12)? != 0,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in mapped {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// Already in the right place (case-insensitive), or the target is inside the current
/// folder (would copy forever): nothing to move.
fn stays(old: &Path, dest: &Path) -> bool {
    ci_key(old) == ci_key(dest) || is_same_or_under(dest, old)
}

/// What Organize is going to write, with `more` folders that aren't in the library yet
/// (an import).
pub fn plan(conn: &Connection, collection_root: &str, more: &[String]) -> Result<crate::space::Plan, String> {
    let managed_root = Path::new(collection_root).join("MiColl");
    let mut list: Vec<(PathBuf, PathBuf)> = rows(conn)?
        .iter()
        .map(|r| (PathBuf::from(&r.folder), target_dir(r, &managed_root)))
        .filter(|(old, dest)| old.is_dir() && !stays(old, dest))
        .collect();
    for f in more {
        let old = PathBuf::from(f);
        // where exactly doesn't matter here, a name that isn't there yet
        let dest = managed_root.join(".new").join(old.file_name().unwrap_or_default());
        if old.is_dir() && !is_same_or_under(&old, &managed_root) {
            list.push((old, dest));
        }
    }
    list.sort_by_key(|(old, _)| old.as_os_str().len());
    let mut p = crate::space::Plan::default();
    for (old, dest) in list {
        p.rename(&old, &dest);
    }
    Ok(p)
}

/// Move every reward (with files on disk) into the managed collection and update the DB.
/// Reports (done, total, reward title) while it moves; total counts only the rewards
/// that really move, the ones already in place don't.
pub fn organize_collection(
    conn: &Connection,
    collection_root: &str,
    progress: impl Fn(u32, u32, &str),
) -> Result<OrganizeSummary, String> {
    let root = Path::new(collection_root);
    std::fs::create_dir_all(root).map_err(|e| format!("create collection root: {e}"))?;

    // another drive that's too full says so before the first one moves (an import asked
    // already, with more to spare)
    plan(conn, collection_root, &[])?.fits(crate::space::KEEP_FREE / 2)?;
    // read the rows first (so the statement is done before we change things)
    let rows = rows(conn)?;

    let mut sum = OrganizeSummary::default();

    let managed_root = root.join("MiColl");

    let todo = rows
        .iter()
        .filter(|r| {
            let old = Path::new(&r.folder);
            old.is_dir() && !stays(old, &target_dir(r, &managed_root))
        })
        .count() as u32;
    let mut done = 0u32;
    progress(0, todo, "");

    for row in rows {
        let old = PathBuf::from(&row.folder);
        if !old.is_dir() {
            sum.skipped += 1;
            continue;
        }
        let reward_dir = target_dir(&row, &managed_root);
        if stays(&old, &reward_dir) {
            sum.skipped += 1;
            continue;
        }
        progress(done.min(todo), todo, &row.title);
        done += 1;
        // right in a year with the name of one of its cards or months: moving would put
        // it into that card's folder and the next rescan would mix them
        if row.month.is_none() && row.number.is_none() && !row.is_root {
            let top = row.category.as_deref().unwrap_or(&row.title);
            let artist_id = crate::db::artist_id_by_name(conn, &row.artist).map_err(|e| e.to_string())?;
            let clash = match artist_id {
                Some(id) => crate::db::reserved_folder(conn, id, row.platform.as_deref(), row.year, None, None, top)
                    .map_err(|e| e.to_string())?,
                None => None,
            };
            if let Some(what) = clash {
                sum.skipped += 1;
                if sum.errors.len() < 10 {
                    sum.errors.push(format!(
                        "{}: “{top}” is also the card or month “{what}” of its year, they would share                          one folder. Rename it and re-run Organize",
                        row.title
                    ));
                }
                continue;
            }
        }
        // another reward already has that folder (same name in the same month).
        // moving would merge the files and then fail the UNIQUE index, so skip it
        let taken: Option<i64> = conn
            .query_row(
                "SELECT id FROM rewards WHERE folder_path = ?1 COLLATE NOCASE AND id <> ?2",
                params![reward_dir.to_string_lossy(), row.reward_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if taken.is_some() {
            sum.skipped += 1;
            if sum.errors.len() < 10 {
                sum.errors.push(format!(
                    "{}: another reward already uses that folder — renamed one of them and \
                     re-run Organize",
                    row.title
                ));
            }
            continue;
        }

        // remember the old parent to clean up empty folders later
        let vacated_parent = if old.starts_with(&managed_root) {
            old.parent().map(|p| p.to_path_buf())
        } else {
            None
        };

        let outcome = match move_dir(&old, &reward_dir) {
            Ok(m) => m,
            Err(e) => {
                sum.failed += 1;
                if sum.errors.len() < 10 {
                    sum.errors.push(format!("{}: {}", row.title, e));
                }
                continue;
            }
        };
        // files left behind isn't a failure, the DB points at the new files.
        // the user gets the folder name to delete it themselves
        if let Moved::LeftBehind(why) = &outcome {
            if sum.errors.len() < 10 {
                sum.errors.push(format!(
                    "{}: every file arrived in the collection and was checked. Only the rest of \
                     the original folder at {} couldn't be moved to the Recycle Bin ({why}). \
                     Please delete that folder yourself — everything in it is already in the \
                     collection.",
                    row.title,
                    old.display()
                ));
            }
        }
        if outcome == Moved::Changed && sum.errors.len() < 10 {
            sum.errors.push(format!(
                "{}: filed into the collection, but the original folder at {} changed while \
                 it was copied, so it was left as it is. Compare the two and delete the \
                 original yourself once you're sure nothing is missing.",
                row.title,
                old.display()
            ));
        }

        // reward folder + cover
        let new_cover = row.cover.as_ref().and_then(|c| {
            Path::new(c)
                .strip_prefix(&old)
                .ok()
                .map(|rel| reward_dir.join(rel).to_string_lossy().to_string())
        });
        conn.execute(
            "UPDATE rewards SET folder_path = ?1, cover_image = ?2 WHERE id = ?3",
            params![reward_dir.to_string_lossy(), new_cover, row.reward_id],
        )
        .map_err(|e| e.to_string())?;

        // images: rebuild each path under the new folder
        let imgs: Vec<(i64, String)> = {
            let mut stmt = conn
                .prepare("SELECT id, rel_name FROM images WHERE reward_id = ?1")
                .map_err(|e| e.to_string())?;
            let mapped = stmt
                .query_map(params![row.reward_id], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default()))
                })
                .map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            for m in mapped {
                out.push(m.map_err(|e| e.to_string())?);
            }
            out
        };
        for (img_id, rel) in imgs {
            let np = reward_dir.join(&rel);
            conn.execute(
                "UPDATE images SET file_path = ?1 WHERE id = ?2",
                params![np.to_string_lossy(), img_id],
            )
            .map_err(|e| e.to_string())?;
        }

        // clean up empty old folders inside the collection
        if let Some(parent) = vacated_parent {
            prune_empty_up(&parent, &managed_root);
        }

        sum.moved += 1;
    }
    progress(todo, todo, "");

    Ok(sum)
}

#[cfg(test)]
mod tests {
    /// Any text becomes a name right in its folder: no "." / "..", no device names,
    /// never empty, not too long.
    #[test]
    fn names_stay_in_their_folder() {
        let parent = std::path::Path::new("C:/lib/Nora/Patreon");
        for (raw, want) in [
            ("..", "_"),
            (".", "_"),
            (" .. ", "_"),
            ("", "_"),
            ("   ", "_"),
            ("a/../b", "a_.._b"),
            ("CON", "_CON"),
            ("nul.txt", "_nul.txt"),
            ("Com1", "_Com1"),
            ("name.", "name"),
            ("Behind the scenes", "Behind the scenes"),
            ("back\\slash", "back_slash"),
            ("tab\there", "tab_here"),
            ("x:y", "x_y"),
        ] {
            assert_eq!(sanitize(raw), want, "{raw:?}");
            let c = child(parent, raw).unwrap();
            assert_eq!(c.parent(), Some(parent), "{raw:?}");
        }
        // a control character
        assert_eq!(sanitize("a\u{7}b"), "a_b");
        // not a device name: only the part before the first dot counts
        assert_eq!(sanitize("console"), "console");
        assert_eq!(sanitize("Backstage.CON"), "Backstage.CON");
        // long names are cut (and lose a dot or space the cut leaves at the end)
        let long = "x".repeat(400);
        assert_eq!(sanitize(&long).chars().count(), NAME_MAX);
        assert!(!sanitize(&format!("{} .y", "a".repeat(NAME_MAX - 1))).ends_with([' ', '.']));
    }

    #[test]
    fn plain_names_from_the_phone() {
        for ok in ["Photoshoot", "a.jpg", "pic (2).png", "Backstage 📸"] {
            assert!(is_plain_name(ok), "{ok}");
        }
        for bad in ["", ".", "..", "a.jpg:x", "nul.txt", "CON", "name.", "name ", " x", "a/b", "a\\b", "a\u{1}b"] {
            assert!(!is_plain_name(bad), "{bad:?}");
        }
    }

    use super::*;
    use crate::{db, indexer};

    fn touch(p: &Path) {
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, b"not-a-real-image").unwrap();
    }

    #[test]
    fn case_only_difference_is_treated_as_same_folder() {
        // ".../misc" and ".../Misc" are the same folder on Windows, the guards must see
        // that
        let a = Path::new(r"E:\Coll\MiColl\somecreator\OnlyFans\misc");
        let b = Path::new(r"E:\Coll\MiColl\somecreator\OnlyFans\Misc");
        assert_eq!(ci_key(a), ci_key(b));
        assert!(is_same_or_under(b, a)); // "same" counts as same-or-under
        // case-only difference = no-op, not a self copy
        assert!(move_dir(a, b).is_ok());
        // a real child is still detected as nested
        let child = Path::new(r"E:\Coll\MiColl\somecreator\OnlyFans\misc\sub");
        assert!(is_same_or_under(child, a));
        // a sibling is neither
        let sib = Path::new(r"E:\Coll\MiColl\somecreator\OnlyFans\other");
        assert!(!is_same_or_under(sib, a));
    }

    /// The collection on another drive that's too full: said before anything moves.
    #[test]
    fn a_full_collection_drive_moves_nothing() {
        let base = std::env::temp_dir().join(format!("micoll_org_full_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src");
        let coll = base.join("collection");
        std::fs::create_dir_all(&coll).unwrap();
        let month = src.join("ArtistX_2025-01").join("2025-01");
        touch(&month.join("RewardA").join("01.jpg"));
        touch(&month.join("RewardB").join("01.jpg"));
        let conn = db::open(&base.join("t.db")).unwrap();
        let root = db::Root {
            id: 1,
            path: src.to_string_lossy().to_string(),
            label: None,
            default_platform: Some("Patreon".into()),
        };
        indexer::scan_root(&conn, &root).unwrap();
        let one = b"not-a-real-image".len() as u64;
        let free = |n: u64| crate::space::FAKE.with(|f| *f.borrow_mut() = Some((coll.clone(), n)));
        let keep = crate::space::KEEP_FREE / 2;
        let coll_s = coll.to_string_lossy().to_string();

        free(keep + 2 * one - 1);
        let err = organize_collection(&conn, &coll_s, |_, _, _| {}).err().unwrap();
        assert!(err.starts_with("Not enough space on "), "{err}");
        assert!(month.join("RewardA/01.jpg").exists() && month.join("RewardB/01.jpg").exists());
        assert!(!coll.join("MiColl").exists());

        // an import brings its own folders on top (one inside another counts once, one
        // that's in the collection already doesn't)
        let new = base.join("drop").join("New");
        touch(&new.join("01.jpg"));
        touch(&new.join("sub").join("02.jpg"));
        let more = [new.join("sub"), new.clone(), coll.join("MiColl").join("Old")]
            .map(|p| p.to_string_lossy().to_string());
        let fits = |n: u64| {
            free(n);
            plan(&conn, &coll_s, &more).unwrap().fits(0).is_ok()
        };
        assert!(fits(4 * one) && !fits(4 * one - 1));

        free(keep + 2 * one);
        let sum = organize_collection(&conn, &coll_s, |_, _, _| {}).unwrap();
        assert_eq!((sum.moved, sum.failed), (2, 0), "{:?}", sum.errors);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn organizes_into_managed_hierarchy() {
        let base = std::env::temp_dir().join(format!("micoll_org_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src");
        let coll = base.join("collection");

        // ArtistX_2025-01 / 2025-01 / RewardA(2 imgs), Extra/RewardB(1 img)
        let month = src.join("ArtistX_2025-01").join("2025-01");
        touch(&month.join("RewardA").join("01.jpg"));
        touch(&month.join("RewardA").join("02.jpg"));
        touch(&month.join("Extra").join("RewardB").join("01.jpg"));

        let dbfile = base.join("t.db");
        let conn = db::open(&dbfile).unwrap();
        let root = db::Root {
            id: 1,
            path: src.to_string_lossy().to_string(),
            label: None,
            default_platform: Some("Patreon".into()),
        };
        indexer::scan_root(&conn, &root).unwrap();

        // the progress counts the two rewards that move: 0/2, 1/2 and 2/2
        let seen = std::cell::RefCell::new(Vec::new());
        let summary = organize_collection(&conn, &coll.to_string_lossy(), |d, t, _| {
            seen.borrow_mut().push((d, t))
        })
        .unwrap();
        assert_eq!(summary.moved, 2, "errors: {:?}", summary.errors);
        assert_eq!(seen.borrow().first(), Some(&(0, 2)));
        assert_eq!(seen.borrow().last(), Some(&(2, 2)));
        assert_eq!(seen.borrow().len(), 4);

        // files are now under MiColl/Artist/Platform/Year/MM/[Category]/Reward ...
        assert!(coll
            .join("MiColl/ArtistX/Patreon/2025/01/RewardA/01.jpg")
            .exists());
        assert!(coll
            .join("MiColl/ArtistX/Patreon/2025/01/Extra/RewardB/01.jpg")
            .exists());
        // ...and the originals are gone
        assert!(!month.join("RewardA").exists());

        // DB points at the new places
        let lib = db::get_library(&conn).unwrap();
        let a = lib.iter().find(|a| a.name == "ArtistX").unwrap();
        let rew = &a.periods[0].rewards;
        assert!(rew.iter().all(|r| r.folder_path.contains("collection")));
        assert!(rew
            .iter()
            .flat_map(|r| &r.images)
            .all(|im| im.file_path.contains("collection")));

        let _ = std::fs::remove_dir_all(&base);
    }

    /// a copy that fully arrived used to count as a failed move, so the DB kept the old
    /// path.
    /// Windows only: a file is held open without DELETE sharing (like Explorer's preview
    /// does)
    #[cfg(windows)]
    #[test]
    fn a_source_that_wont_delete_is_still_a_move() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x0000_0001;

        let base = std::env::temp_dir().join(format!("micoll_left_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);

        // a normal move first
        let src = base.join("clean");
        touch(&src.join("01.jpg"));
        assert_eq!(move_dir(&src, &base.join("filed")).unwrap(), Moved::Clean);
        assert!(!src.exists(), "the source is gone");

        // now one that can't be deleted, into an existing non-empty folder (forces the copy
        // path)
        let src = base.join("stuck");
        let dst = base.join("filed2");
        touch(&src.join("01.jpg"));
        touch(&dst.join("something else.txt"));
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(src.join("01.jpg"))
            .unwrap();

        let outcome = move_dir(&src, &dst).unwrap();
        assert!(matches!(outcome, Moved::LeftBehind(_)), "reported, not swallowed");
        assert!(dst.join("01.jpg").is_file(), "but the file DID arrive");
        assert!(src.join("01.jpg").is_file(), "and the original is still there");

        drop(held);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn only_empty_left_overs_are_cleared() {
        let base = std::env::temp_dir().join(format!("micoll_leftover_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        // the rewards moved out: empty folders and Windows' files are left
        std::fs::create_dir_all(base.join("2025-06").join("Beach Set")).unwrap();
        std::fs::write(base.join("2025-06").join("Thumbs.db"), b"x").unwrap();
        std::fs::write(base.join("desktop.ini"), b"x").unwrap();
        assert!(clear_left_over(&base));
        assert!(!base.exists());

        // something that wasn't imported stays, with the folders it's in
        std::fs::create_dir_all(base.join("Empty")).unwrap();
        touch(&base.join("Skipped").join("keep.png"));
        assert!(!clear_left_over(&base));
        assert!(base.join("Skipped").join("keep.png").exists());
        assert!(!base.join("Empty").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn move_dir_refuses_nested_destination() {
        // moving a folder into itself must fail fast, not copy forever. Files stay.
        let base = std::env::temp_dir().join(format!("micoll_nest_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("Misc");
        touch(&src.join("01.jpg"));
        touch(&src.join("02.jpg"));

        let dst = src.join("Misc"); // destination nested inside the source
        let err = move_dir(&src, &dst);
        assert!(err.is_err(), "expected nested-destination move to be refused");
        // no runaway: the source still has its two files
        assert!(src.join("01.jpg").exists());
        assert!(!dst.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_taken_destination_folder_is_skipped_not_merged() {
        // a reward with a name that already exists in the month used to stop the whole
        // organize.
        // Now it's skipped with a reason and both folders stay untouched.
        let base = std::env::temp_dir().join(format!("micoll_taken_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src");
        let coll = base.join("collection");

        // one creator, one month, two rewards + a second "Wallpaper" from somewhere else
        let month = src.join("ArtistX").join("Patreon").join("2026-03");
        touch(&month.join("Wallpaper").join("01.jpg"));
        touch(&month.join("Sketches").join("01.jpg"));

        let conn = db::open(&base.join("t.db")).unwrap();
        let root = db::Root {
            id: 1,
            path: src.to_string_lossy().to_string(),
            label: None,
            default_platform: Some("Patreon".into()),
        };
        indexer::scan_root(&conn, &root).unwrap();
        organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        let settled = coll.join("MiColl/ArtistX/Patreon/2026/03/Wallpaper");
        assert!(settled.join("01.jpg").exists());

        // the second "Wallpaper" wants the same place
        let incoming = base.join("incoming").join("Wallpaper");
        touch(&incoming.join("99.jpg"));
        let period_id = conn
            .query_row("SELECT id FROM periods LIMIT 1", [], |r| r.get::<_, i64>(0))
            .unwrap();
        conn.execute(
            "INSERT INTO rewards(period_id, title, folder_path, image_count)
             VALUES(?1, 'Wallpaper', ?2, 1)",
            params![period_id, incoming.to_string_lossy()],
        )
        .unwrap();

        let s = organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        // the run finished, the clash was skipped
        assert_eq!(s.failed, 0, "errors: {:?}", s.errors);
        assert!(
            s.errors.iter().any(|e| e.contains("another reward already uses that folder")),
            "the skip must say why: {:?}",
            s.errors
        );
        // neither side was touched
        assert!(!settled.join("99.jpg").exists());
        assert!(incoming.join("99.jpg").exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn no_dates_artist_skips_misc() {
        let base = std::env::temp_dir().join(format!("micoll_nodates_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src");
        let coll = base.join("collection");

        // Nora posts without dates: rewards directly under the platform
        touch(&src.join("Nora").join("Patreon").join("HD Pack 12").join("01.jpg"));

        let conn = db::open(&base.join("t.db")).unwrap();
        let root = db::Root {
            id: 1,
            path: src.to_string_lossy().to_string(),
            label: None,
            default_platform: Some("Patreon".into()),
        };
        indexer::scan_root(&conn, &root).unwrap();
        db::set_artist_no_dates(&conn, "Nora", true).unwrap();

        let s = organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        assert_eq!(s.moved, 1, "errors: {:?}", s.errors);
        // directly under the platform, no "Misc"
        assert!(coll.join("MiColl/Nora/Patreon/HD Pack 12/01.jpg").exists());
        assert!(!coll.join("MiColl/Nora/Patreon/Misc").exists());

        // organizing again does nothing
        let s2 = organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        assert_eq!(s2.moved, 0);
        assert_eq!(s2.skipped, 1);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn numbered_artist_gets_drop_folders_and_rescan_roundtrips() {
        let base = std::env::temp_dir().join(format!("micoll_numbered_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src");
        let coll = base.join("collection");

        // Nora releases numbered drops: 86 has a named reward, 87 is loose files
        touch(&src.join("Nora").join("Patreon").join("86").join("HD Pack").join("01.jpg"));
        touch(&src.join("Nora").join("Patreon").join("87").join("01.jpg"));

        let conn = db::open(&base.join("t.db")).unwrap();
        let root = db::Root {
            id: 1,
            path: src.to_string_lossy().to_string(),
            label: None,
            default_platform: Some("Patreon".into()),
        };
        indexer::scan_root(&conn, &root).unwrap();
        db::set_artist_release_style(&conn, "Nora", "numbered").unwrap();

        // both drops are periods "#86"/"#87"
        let periods_of = |conn: &Connection| {
            let lib = db::get_library(conn).unwrap();
            let a = lib.into_iter().find(|a| a.name == "Nora").unwrap();
            let mut ps: Vec<(String, Option<i64>, String)> = a
                .periods
                .iter()
                .map(|p| (p.label.clone(), p.number, p.folder_path.clone()))
                .collect();
            ps.sort();
            ps
        };
        let before = periods_of(&conn);
        assert_eq!(before.len(), 2, "periods: {before:?}");
        assert!(before.iter().any(|(l, n, _)| l == "#86" && *n == Some(86)));
        assert!(before.iter().any(|(l, n, _)| l == "#87" && *n == Some(87)));

        // organize writes the "#NN" folders
        let s = organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        assert_eq!(s.moved, 2, "errors: {:?}", s.errors);
        assert!(coll.join("MiColl/Nora/Patreon/#86/HD Pack/01.jpg").exists());
        assert!(coll.join("MiColl/Nora/Patreon/#87/01.jpg").exists());
        assert!(!coll.join("MiColl/Nora/Patreon/Misc").exists());

        // organizing again does nothing
        let s2 = organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        assert_eq!(s2.moved, 0);

        // rescanning the managed tree (F5) must give the exact same periods, no duplicates
        let managed_root = db::Root {
            id: 2,
            path: coll.join("MiColl").to_string_lossy().to_string(),
            label: None,
            default_platform: None,
        };
        indexer::scan_root(&conn, &managed_root).unwrap();
        let after = periods_of(&conn);
        assert_eq!(before, after, "rescan must not duplicate or relabel drop periods");

        let _ = std::fs::remove_dir_all(&base);
    }

    /// custom names are only folders on disk, a rescan has to find the same periods again
    #[test]
    fn custom_names_survive_organize_and_a_rescan() {
        let base = std::env::temp_dir().join(format!("micoll_custom_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src");
        let coll = base.join("coll");
        for f in ["Set/01.jpg", "Gallery/02.jpg", "Loose/03.jpg", "Undated/04.jpg", "Dated/05.jpg", "Cat/Deep/06.jpg"] {
            touch(&src.join(f));
        }
        let conn = db::open(&base.join("t.db")).unwrap();
        let row = |folder: &str, title: &str, year: Option<&str>, month: Option<&str>, root: bool, cat: Option<&str>| {
            indexer::ResolvedReward {
                artist: "Nora".into(),
                platform: Some("Patreon".into()),
                year: None,
                month: None,
                number: None,
                category: cat.map(String::from),
                title: title.into(),
                folder: src.join(folder).to_string_lossy().to_string(),
                root,
                extra: false,
                tier: None,
                custom_year: year.map(String::from),
                custom_month: month.map(String::from),
            }
        };
        let rows = vec![
            row("Set", "Set", Some("Sommer"), Some("Teil 1"), false, None),
            row("Gallery", "Gallery", Some("sommer"), Some("Teil 2"), true, None),
            row("Loose", "Loose", Some("Sommer"), None, false, None),
            row("Undated", "Undated", None, None, false, None),
            row("Dated", "Dated", Some("2025"), Some("03"), false, None),
            row("Cat/Deep", "Deep", Some("Sommer"), Some("Teil 1"), false, Some("Cat")),
        ];
        indexer::commit(&conn, &rows, None).unwrap();
        db::set_artist_release_style(&conn, "Nora", "custom").unwrap();

        let periods_of = |conn: &Connection| {
            let mut stmt = conn
                .prepare(
                    "SELECT p.label, p.year, p.month, COUNT(r.id) FROM periods p
                     JOIN rewards r ON r.period_id = p.id GROUP BY p.id",
                )
                .unwrap();
            let mut out: Vec<(String, Option<i64>, Option<i64>, i64)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            out.sort();
            out
        };
        let before = periods_of(&conn);
        // one year for both spellings, words stay clear of the real years and months
        assert_eq!(
            before,
            [
                ("2025-03".to_string(), Some(2025), Some(3), 1),
                ("Misc".to_string(), None, None, 1),
                ("Sommer".to_string(), Some(1), None, 1),
                ("Teil 1".to_string(), Some(1), Some(13), 2),
                ("Teil 2".to_string(), Some(1), Some(14), 1),
            ]
        );

        let s = organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        assert_eq!(s.moved, 6, "errors: {:?}", s.errors);
        let nora = coll.join("MiColl/Nora/Patreon");
        assert!(nora.join("Sommer/Teil 1/Set/01.jpg").exists());
        assert!(nora.join("Sommer/Teil 1/Cat/Deep/06.jpg").exists());
        assert!(nora.join("Sommer/Teil 2/02.jpg").exists());
        assert!(nora.join("Sommer/Loose/03.jpg").exists());
        assert!(nora.join("Misc/Undated/04.jpg").exists());
        assert!(nora.join("2025/03/Dated/05.jpg").exists());

        let managed_root = db::Root {
            id: 2,
            path: coll.join("MiColl").to_string_lossy().to_string(),
            label: None,
            default_platform: None,
        };
        indexer::scan_root(&conn, &managed_root).unwrap();
        assert_eq!(periods_of(&conn), before, "a rescan must find the same periods");
        // and nothing wants to move again
        let s = organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        assert_eq!(s.moved, 0, "errors: {:?}", s.errors);

        // a new word folder made by hand is a new month, its name comes from the disk
        touch(&nora.join("Sommer/Teil 3/New/07.jpg"));
        indexer::scan_root(&conn, &managed_root).unwrap();
        assert!(periods_of(&conn).iter().any(|p| p.0 == "Teil 3" && p.1 == Some(1) && p.2 == Some(15)));

        // a break card stays one: its folder only has the marker, no rewards
        let id = db::artist_id_by_name(&conn, "Nora").unwrap().unwrap();
        let pause = db::custom_month(&conn, id, Some("Patreon"), 1, "Pause").unwrap();
        let key = indexer::period_key("Nora", Some("Patreon"), Some(1), Some(pause), None);
        db::upsert_skipped_period(&conn, id, Some("Patreon"), Some(1), Some(pause), "Pause", &key).unwrap();
        touch(&nora.join("Sommer/Pause").join(db::SKIP_MARKER));
        indexer::scan_root(&conn, &managed_root).unwrap();
        let skipped = |conn: &Connection| -> Vec<String> {
            let mut stmt = conn.prepare("SELECT label FROM periods WHERE skipped = 1").unwrap();
            stmt.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
        };
        assert_eq!(skipped(&conn), ["Pause"]);
        db::rename_custom(&conn, id, Some("Patreon"), 1, Some(pause), "Urlaub").unwrap();
        assert_eq!(skipped(&conn), ["Urlaub"]);

        // the dragged order is on the periods, a card nobody dragged has none
        db::set_custom_order(&conn, id, Some("Patreon"), None, &[2025, 1]).unwrap();
        db::set_custom_order(&conn, id, Some("Patreon"), Some(1), &[14, 13]).unwrap();
        let order: Vec<(Option<i64>, Option<i64>, Option<i64>, Option<i64>)> = db::get_library(&conn)
            .unwrap()
            .into_iter()
            .flat_map(|a| a.periods)
            .filter(|p| p.platform.as_deref() == Some("Patreon"))
            .map(|p| (p.year, p.month, p.year_pos, p.month_pos))
            .collect();
        assert!(order.contains(&(Some(1), Some(14), Some(1), Some(0))));
        assert!(order.contains(&(Some(1), Some(13), Some(1), Some(1))));
        assert!(order.contains(&(Some(1), Some(15), Some(1), None)));
        assert!(order.contains(&(Some(2025), Some(3), Some(0), None)));

        // a year made with a new creator is an empty folder, a rescan keeps it
        let herbst = db::custom_year(&conn, id, Some("Patreon"), "Herbst").unwrap();
        crate::seed_period(&conn, id, "Nora", "Patreon", Some(herbst), None).unwrap();
        std::fs::create_dir_all(nora.join("Herbst")).unwrap();
        indexer::scan_root(&conn, &managed_root).unwrap();
        let label: String = conn
            .query_row("SELECT label FROM periods WHERE year = ?1 AND month IS NULL", [herbst], |r| r.get(0))
            .unwrap();
        assert_eq!(label, "Herbst");

        // renaming puts the new name on the periods and the year's cards keep theirs
        db::rename_custom(&conn, id, Some("Patreon"), 1, None, "Winter").unwrap();
        db::rename_custom(&conn, id, Some("Patreon"), 1, Some(13), "Erster").unwrap();
        db::rename_custom(&conn, id, Some("Patreon"), 2025, Some(3), "Maerz").unwrap();
        let labels: Vec<String> = periods_of(&conn).into_iter().map(|p| p.0).collect();
        assert_eq!(labels, ["Erster", "Maerz", "Misc", "Teil 2", "Teil 3", "Winter"]);
        assert_eq!(db::custom_year_known(&conn, id, Some("Patreon"), "winter").unwrap(), Some(1));
        assert_eq!(db::custom_month_known(&conn, id, Some("Patreon"), 1, "ERSTER").unwrap(), Some(13));

        let _ = std::fs::remove_dir_all(&base);
    }

    /// a monthly platform's year can have named cards beside its months: the folder with
    /// the name is the card, the folders in it its rewards
    #[test]
    fn named_cards_in_a_monthly_year() {
        let base = std::env::temp_dir().join(format!("micoll_named_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let coll = base.join("coll");
        let nora = coll.join("MiColl/Nora/Patreon");
        for f in [
            "2026/03/Set/01.jpg",
            "2026/Loose/02.jpg",
            "2026/Clips/One/03.jpg",
            "2026/Clips/Two/04.jpg",
            "2026/Clips/Cat/Deep/05.jpg",
        ] {
            touch(&nora.join(f));
        }
        let conn = db::open(&base.join("t.db")).unwrap();
        let managed_root = db::Root {
            id: 1,
            path: coll.join("MiColl").to_string_lossy().to_string(),
            label: None,
            default_platform: None,
        };
        let periods_of = |conn: &Connection| {
            let mut stmt = conn
                .prepare(
                    "SELECT p.label, p.year, p.month, COUNT(r.id) FROM periods p
                     LEFT JOIN rewards r ON r.period_id = p.id GROUP BY p.id",
                )
                .unwrap();
            let mut out: Vec<(String, Option<i64>, Option<i64>, i64)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            out.sort();
            out
        };
        indexer::scan_root(&conn, &managed_root).unwrap();
        let before = periods_of(&conn);
        // without a card of that name the word folder is what it was before
        assert!(!before.iter().any(|p| p.2.is_some_and(|m| m >= 13)), "{before:?}");

        let id = db::artist_id_by_name(&conn, "Nora").unwrap().unwrap();
        assert_eq!(db::named_cards_artist(&conn, "Nora", Some("Patreon")).unwrap(), Some(id));
        let clips = db::custom_month(&conn, id, Some("Patreon"), 2026, "Clips").unwrap();
        assert_eq!(clips, 13);
        indexer::scan_root(&conn, &managed_root).unwrap();
        let after = periods_of(&conn);
        assert_eq!(
            after,
            [
                ("2026".to_string(), Some(2026), None, 1),
                ("2026-03".to_string(), Some(2026), Some(3), 1),
                ("Clips".to_string(), Some(2026), Some(13), 3),
            ]
        );
        let cat: Option<String> =
            conn.query_row("SELECT category FROM rewards WHERE title = 'Deep'", [], |r| r.get(0)).unwrap();
        assert_eq!(cat.as_deref(), Some("Cat"));

        // nothing wants to move, the card's folder is its name
        let s = organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        assert_eq!(s.moved, 0, "errors: {:?}", s.errors);

        // a reward put in the card moves into its folder
        let card: i64 = conn
            .query_row("SELECT id FROM periods WHERE year = 2026 AND month = ?1", [clips], |r| r.get(0))
            .unwrap();
        conn.execute("UPDATE rewards SET period_id = ?1 WHERE title = 'Loose'", [card]).unwrap();
        let s = organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        assert_eq!(s.moved, 1, "errors: {:?}", s.errors);
        assert!(nora.join("2026/Clips/Loose/02.jpg").exists());
        indexer::scan_root(&conn, &managed_root).unwrap();
        assert!(periods_of(&conn).contains(&("Clips".to_string(), Some(2026), Some(13), 4)));

        // an empty named card stays (the user deletes it), an empty month doesn't
        let extra = db::custom_month(&conn, id, Some("Patreon"), 2026, "Extras").unwrap();
        assert_eq!(extra, 14);
        let key = indexer::period_key("Nora", Some("Patreon"), Some(2026), Some(extra), None);
        indexer::upsert_period(&conn, id, Some("Patreon"), Some(2026), Some(extra), None, "Extras", &key, false).unwrap();
        let key = indexer::period_key("Nora", Some("Patreon"), Some(2026), Some(7), None);
        indexer::upsert_period(&conn, id, Some("Patreon"), Some(2026), Some(7), None, "2026-07", &key, false).unwrap();
        db::delete_rewards(&conn, &[]).unwrap(); // cleans up the empty ones
        let now = periods_of(&conn);
        assert!(now.contains(&("Extras".to_string(), Some(2026), Some(14), 0)), "{now:?}");
        assert!(!now.iter().any(|p| p.2 == Some(7)), "{now:?}");
        // an empty month with a note stays too (the note would go with it)
        let key = indexer::period_key("Nora", Some("Patreon"), Some(2026), Some(8), None);
        let aug = indexer::upsert_period(&conn, id, Some("Patreon"), Some(2026), Some(8), None, "2026-08", &key, false).unwrap();
        db::set_period_notes(&conn, aug, Some("  bonus comes later ")).unwrap();
        db::delete_rewards(&conn, &[]).unwrap();
        assert!(periods_of(&conn).iter().any(|p| p.2 == Some(8)));
        db::set_period_notes(&conn, aug, Some("   ")).unwrap();
        db::delete_rewards(&conn, &[]).unwrap();
        assert!(!periods_of(&conn).iter().any(|p| p.2 == Some(8)));

        // the same names on a custom platform don't stay empty
        db::set_artist_release_style(&conn, "Nora", "custom").unwrap();
        assert_eq!(db::named_cards_artist(&conn, "Nora", Some("Patreon")).unwrap(), None);
        db::delete_rewards(&conn, &[]).unwrap();
        assert!(!periods_of(&conn).iter().any(|p| p.0 == "Extras"));

        let _ = std::fs::remove_dir_all(&base);
    }

    /// Misc of a monthly platform can have named cards too: "Misc\Clips" is the card once
    /// it's made in MiColl, before that (and any other folder there) a reward of Misc
    #[test]
    fn named_cards_in_misc() {
        let base = std::env::temp_dir().join(format!("micoll_named_misc_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let coll = base.join("coll");
        let nora = coll.join("MiColl/Nora/Patreon");
        for f in [
            "2026/03/Set/01.jpg",
            "Misc/Loose/02.jpg",
            "Misc/Clips/One/03.jpg",
            "Misc/Clips/Two/04.jpg",
            "Misc/03/05.jpg",
        ] {
            touch(&nora.join(f));
        }
        let conn = db::open(&base.join("t.db")).unwrap();
        let managed_root = db::Root {
            id: 1,
            path: coll.join("MiColl").to_string_lossy().to_string(),
            label: None,
            default_platform: None,
        };
        let periods_of = |conn: &Connection| {
            let mut stmt = conn
                .prepare(
                    "SELECT p.label, p.year, p.month, COUNT(r.id) FROM periods p
                     LEFT JOIN rewards r ON r.period_id = p.id GROUP BY p.id",
                )
                .unwrap();
            let mut out: Vec<(String, Option<i64>, Option<i64>, i64)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            out.sort();
            out
        };
        indexer::scan_root(&conn, &managed_root).unwrap();
        let before = periods_of(&conn);
        // no card yet: everything in Misc is Misc's
        assert!(!before.iter().any(|p| p.2.is_some_and(|m| m >= 13)), "{before:?}");
        let misc_before = before.iter().find(|p| p.1.is_none() && p.2.is_none()).map(|p| p.3);

        let id = db::artist_id_by_name(&conn, "Nora").unwrap().unwrap();
        let clips = db::custom_month(&conn, id, Some("Patreon"), db::MISC_CARD_YEAR, "Clips").unwrap();
        assert_eq!(clips, 13);
        // a month's name in Misc is no card
        assert_eq!(
            db::custom_month_known(&conn, id, Some("Patreon"), db::MISC_CARD_YEAR, "03").unwrap(),
            Some(3)
        );
        indexer::scan_root(&conn, &managed_root).unwrap();
        let after = periods_of(&conn);
        assert!(after.contains(&("Clips".to_string(), None, Some(13), 2)), "{after:?}");
        assert!(after.contains(&("2026-03".to_string(), Some(2026), Some(3), 1)), "{after:?}");
        // Loose and 03 stay Misc's rewards
        let misc = after.iter().find(|p| p.1.is_none() && p.2.is_none()).cloned();
        assert_eq!(misc, Some(("Misc".to_string(), None, None, 2)), "{after:?} (before {misc_before:?})");
        assert!(!after.iter().any(|p| p.1.is_none() && p.2 == Some(3)), "{after:?}");

        // the names of a year's cards don't count in Misc, nor Misc's in a year
        assert_eq!(db::custom_month_known(&conn, id, Some("Patreon"), 2026, "Clips").unwrap(), None);

        // nothing wants to move, the card's folder is Misc\<name>
        let s = organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        assert_eq!(s.moved, 0, "errors: {:?}", s.errors);

        // a reward put in the card moves into its folder
        let card: i64 = conn
            .query_row("SELECT id FROM periods WHERE year IS NULL AND month = ?1", [clips], |r| r.get(0))
            .unwrap();
        assert_eq!(db::period_custom_label(&conn, card).unwrap().as_deref(), Some("Clips"));
        conn.execute("UPDATE rewards SET period_id = ?1 WHERE title = 'Loose'", [card]).unwrap();
        let s = organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        assert_eq!(s.moved, 1, "errors: {:?}", s.errors);
        assert!(nora.join("Misc/Clips/Loose/02.jpg").exists());
        indexer::scan_root(&conn, &managed_root).unwrap();
        assert!(periods_of(&conn).contains(&("Clips".to_string(), None, Some(13), 3)));

        // renaming: the name goes on the card
        db::rename_custom(&conn, id, Some("Patreon"), db::MISC_CARD_YEAR, Some(clips), "Videos").unwrap();
        assert!(periods_of(&conn).contains(&("Videos".to_string(), None, Some(13), 3)));

        // an empty card in Misc stays (the user deletes it)
        let extra = db::custom_month(&conn, id, Some("Patreon"), db::MISC_CARD_YEAR, "Extras").unwrap();
        assert_eq!(extra, 14);
        let key = indexer::period_key("Nora", Some("Patreon"), None, Some(extra), None);
        indexer::upsert_period(&conn, id, Some("Patreon"), None, Some(extra), None, "Extras", &key, false).unwrap();
        db::delete_rewards(&conn, &[]).unwrap();
        assert!(periods_of(&conn).contains(&("Extras".to_string(), None, Some(14), 0)));

        let _ = std::fs::remove_dir_all(&base);
    }

    /// a reward right in a year can't take the folder of one of the year's cards or
    /// months: the names are refused (or numbered on import) and Organize never merges
    /// the two
    #[test]
    fn rewards_and_cards_never_share_a_folder() {
        let base = std::env::temp_dir().join(format!("micoll_clash_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let coll = base.join("coll");
        let nora = coll.join("MiColl/Nora/Patreon");
        for f in ["2026/03/Set/01.jpg", "2026/Loose/02.jpg", "Misc/Undated/03.jpg"] {
            touch(&nora.join(f));
        }
        // the import that would clash, still outside the collection
        touch(&base.join("in/Pictures/04.jpg"));
        let conn = db::open(&base.join("t.db")).unwrap();
        let managed_root = db::Root {
            id: 1,
            path: coll.join("MiColl").to_string_lossy().to_string(),
            label: None,
            default_platform: None,
        };
        indexer::scan_root(&conn, &managed_root).unwrap();
        let id = db::artist_id_by_name(&conn, "Nora").unwrap().unwrap();
        let p = Some("Patreon");
        db::custom_month(&conn, id, p, 2026, "Pictures").unwrap();
        db::custom_month(&conn, id, p, 2026, "Pictures (2)").unwrap();
        db::custom_month(&conn, id, p, db::MISC_CARD_YEAR, "Clips").unwrap();

        // right in the year: the cards (any case, as the disk sees it) and the months
        let r = |y: Option<i64>, m: Option<i64>, n: &str| db::reserved_folder(&conn, id, p, y, m, None, n).unwrap();
        assert_eq!(r(Some(2026), None, "pictures").as_deref(), Some("Pictures"));
        assert_eq!(r(Some(2026), None, " Pictures. ").as_deref(), Some("Pictures"));
        assert_eq!(r(Some(2026), None, "03").as_deref(), Some("03"));
        assert_eq!(r(Some(2026), None, "Holiday"), None);
        // a year's card is free in another year, inside a month every name is free
        assert_eq!(r(Some(2025), None, "Pictures"), None);
        assert_eq!(r(Some(2026), Some(3), "Pictures"), None);
        // Misc: its own cards, a month's number is no month there
        assert_eq!(r(None, None, "clips").as_deref(), Some("Clips"));
        assert_eq!(r(None, None, "03"), None);
        assert_eq!(r(None, None, "Pictures"), None);
        // numbered on import: past every taken name
        assert_eq!(db::free_reward_name(&conn, id, p, Some(2026), None, None, "Pictures").unwrap(), "Pictures (3)");
        assert_eq!(db::free_reward_name(&conn, id, p, Some(2026), None, None, "Holiday").unwrap(), "Holiday");

        // the other way round: a reward of that name right in the year
        assert_eq!(db::year_reward_named(&conn, id, p, Some(2026), "LOOSE").unwrap().as_deref(), Some("Loose"));
        assert_eq!(db::year_reward_named(&conn, id, p, None, "Undated").unwrap().as_deref(), Some("Undated"));
        assert_eq!(db::year_reward_named(&conn, id, p, Some(2026), "Set"), Ok(None)); // that one is in 03

        // a custom platform: every month of a year is taken, its Misc is free
        db::set_artist_release_style(&conn, "Nora", "custom").unwrap();
        let spring = db::custom_year(&conn, id, p, "Spring").unwrap();
        db::custom_month(&conn, id, p, spring, "Beach").unwrap();
        assert_eq!(db::reserved_folder(&conn, id, p, Some(spring), None, None, "beach").unwrap().as_deref(), Some("Beach"));
        assert_eq!(db::reserved_folder(&conn, id, p, None, None, None, "Beach").unwrap(), None);
        db::set_artist_release_style(&conn, "Nora", "monthly").unwrap();

        // a reward that got the card's name anyway (an old library): Organize leaves it
        // where it is instead of pouring it into the card's folder
        let rows = vec![indexer::ResolvedReward {
            artist: "Nora".into(),
            platform: Some("Patreon".into()),
            year: Some(2026),
            month: None,
            number: None,
            category: None,
            title: "Pictures".into(),
            folder: base.join("in/Pictures").to_string_lossy().to_string(),
            root: false,
            extra: false,
            tier: None,
            custom_year: None,
            custom_month: None,
        }];
        indexer::commit(&conn, &rows, None).unwrap();
        std::fs::create_dir_all(nora.join("2026/Pictures")).unwrap(); // the card's folder
        let s = organize_collection(&conn, &coll.to_string_lossy(), |_, _, _| {}).unwrap();
        assert!(s.errors.iter().any(|e| e.contains("Pictures")), "{:?}", s.errors);
        assert!(base.join("in/Pictures/04.jpg").exists());
        assert!(std::fs::read_dir(nora.join("2026/Pictures")).unwrap().next().is_none());

        let _ = std::fs::remove_dir_all(&base);
    }
}
