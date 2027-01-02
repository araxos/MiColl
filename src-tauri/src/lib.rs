mod achievements;
mod ai;
mod alts;
mod applog;
mod audio;
mod awake;
mod bridge;
mod busy;
mod cards;
mod crops;
mod crypto;
mod db;
mod dup;
mod edit;
mod expand_phone;
mod indexer;
mod organize;
mod panic_key;
mod portable_update;
mod prints;
mod fileprint;
mod props;
mod diffusion;
mod screensaver;
mod sd;
mod signing;
mod single_instance;
mod snapshot;
mod space;
mod template;
mod thumbs;
mod transfer;
mod unlock;
mod wallsets;
mod watermark;
mod wm_layer;
mod wm_motif;
mod wm_phone;
mod wm_shared;
mod wm_single;
mod history;
mod inbox;
mod lockscreen;
mod luck;
mod press;
mod notes;
mod shape;
mod siteicon;
mod winstate;
mod wshare;

use db::{Artist, Db, DbLock, Root};
use indexer::{ImportPlan, ResolvedReward, ScanSummary};
use organize::OrganizeSummary;
use template::TemplatePreview;
use tauri::{AppHandle, Emitter, Manager, State};

/// In-memory data key, only while unlocked. Wiped on lock.
pub type DekState = std::sync::Mutex<Option<crypto::Dek>>;

/// State of the "Share to phone" LAN server: the port (started when needed) and the
/// share tokens (token -> file + expiry). The token map is an Arc so the server
/// thread can read it.
#[derive(Default)]
pub struct ShareInner {
    pub port: Option<u16>,
    pub tokens: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, ShareEntry>>>,
}
pub struct ShareEntry {
    pub path: std::path::PathBuf,
    pub expires: std::time::Instant,
    /// True if path is a temp file (e.g. a zipped reward), deleted when the token is
    /// removed.
    pub cleanup: bool,
}
pub type ShareState = std::sync::Mutex<ShareInner>;

fn map_err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/* ---- where MiColl keeps its own files ----
   Normally in %APPDATA%\<identifier> and %LOCALAPPDATA%.
   With a micoll-portable.txt next to micoll.exe everything goes into data\ and cache\
   next to the exe, so the whole app can be copied as one folder.
   It's an explicit marker on purpose (a dev build runs from target\release and
   would otherwise move the real library into the source folder).
   Only MiColl's own files move, the reward files stay where they are and their
   paths are absolute. */

/// Marker file for portable mode.
const PORTABLE_MARKER: &str = "micoll-portable.txt";

/// The folder next to the exe in portable mode (if writable), None for a normal install.
/// Decided once per process: checking on every call raced between threads
/// and sometimes fell back to the installed data folder.
fn portable_root() -> Option<std::path::PathBuf> {
    static ROOT: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    ROOT.get_or_init(detect_portable_root).clone()
}

fn detect_portable_root() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    if !dir.join(PORTABLE_MARKER).is_file() {
        return None;
    }
    // a stick can be write-protected, falling back beats failing to start
    let probe = dir.join(".micoll-write-test");
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            Some(dir)
        }
        Err(e) => {
            crate::elog!("micoll: portable marker found but {} is not writable: {e}", dir.display());
            None
        }
    }
}

/// Where the database, templates and image versions are.
fn app_data<R: tauri::Runtime, M: Manager<R>>(app: &M) -> Result<std::path::PathBuf, String> {
    match portable_root() {
        Some(root) => Ok(root.join("data")),
        None => app.path().app_data_dir().map_err(map_err),
    }
}

/// Where the thumbnail cache and other rebuildable files are.
fn app_cache<R: tauri::Runtime, M: Manager<R>>(app: &M) -> Result<std::path::PathBuf, String> {
    match portable_root() {
        Some(root) => Ok(root.join("cache")),
        None => app.path().app_cache_dir().map_err(map_err),
    }
}

/* ---- the webview's own folder ----
   WebView2 keeps its profile (localStorage with the theme, unlock and view settings,
   caches) in %LOCALAPPDATA%\<identifier>\EBWebView by default. A portable copy shared
   that with the installed MiColl and the dev build, and so their browser and GPU
   processes too: one of them restarting or crashing could leave the portable's window
   black. Portable gets its own in data\webview. Every window has to use it (the popout
   reads its data from the shared localStorage), so windows are made in Rust only. */

/// The portable copy's webview folder, None for a normal install (Tauri's default).
fn webview_dir() -> Option<std::path::PathBuf> {
    portable_root().map(|root| root.join("data").join("webview"))
}

/// Give a window the portable webview folder (no-op for a normal install), and hide it
/// from screen sharing from the first frame on when that's turned on.
fn own_webview<'a, R: tauri::Runtime, M: Manager<R>>(
    builder: tauri::WebviewWindowBuilder<'a, R, M>,
) -> tauri::WebviewWindowBuilder<'a, R, M> {
    let builder = builder.content_protected(HIDE_FROM_CAPTURE.load(std::sync::atomic::Ordering::SeqCst));
    match webview_dir() {
        Some(dir) => builder.data_directory(dir),
        None => builder,
    }
}

/// First start with the own folder: take the localStorage along from the shared one, so
/// the theme, unlock and settings stay. Copied into a temp folder and renamed at the
/// end, a failed copy is tried again next start.
fn prepare_webview_dir<R: tauri::Runtime, M: Manager<R>>(app: &M) {
    let Some(dir) = webview_dir() else { return };
    if dir.exists() {
        return;
    }
    const STORAGE: [&str; 3] = ["EBWebView", "Default", "Local Storage"];
    let Ok(shared) = app.path().app_local_data_dir() else { return };
    let from = STORAGE.iter().fold(shared, |p, s| p.join(s));
    let tmp = dir.with_file_name("webview.tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    if from.is_dir() {
        let to = STORAGE.iter().fold(tmp.clone(), |p, s| p.join(s));
        if let Err(e) = copy_tree_unlocked(&from, &to) {
            crate::elog!("micoll: could not take the settings to the own webview folder: {e}");
            let _ = std::fs::remove_dir_all(&tmp);
            return;
        }
    } else if let Err(e) = std::fs::create_dir_all(&tmp) {
        crate::elog!("micoll: could not make {}: {e}", tmp.display());
        return;
    }
    if let Err(e) = std::fs::rename(&tmp, &dir) {
        crate::elog!("micoll: could not make {}: {e}", dir.display());
    }
}

/// copy_tree without LevelDB's LOCK files (held open by a running MiColl, made anew).
fn copy_tree_unlocked(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let src = entry.path();
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree_unlocked(&src, &dest)?;
        } else if entry.file_name() != "LOCK" {
            std::fs::copy(&src, &dest)?;
        }
    }
    Ok(())
}

/// Everything in a data folder EXCEPT the database (templates, versions, models).
/// Used when a portable copy takes over the installed library. backups stays behind.
fn copy_data_extras(from: &std::path::Path, to: &std::path::Path) {
    let entries = match std::fs::read_dir(from) {
        Ok(e) => e,
        Err(e) => {
            crate::elog!("micoll: could not read {}: {e}", from.display());
            return;
        }
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let n = name.to_string_lossy();
        if n.starts_with("micoll.db") || n == "backups" {
            continue;
        }
        let dest = to.join(&name);
        let res = match entry.file_type() {
            Ok(t) if t.is_dir() => copy_tree(&entry.path(), &dest),
            Ok(_) => std::fs::copy(entry.path(), &dest).map(|_| ()),
            Err(e) => Err(e),
        };
        // one unreadable extra isn't worth failing for, the library is already in place
        if let Err(e) = res {
            crate::elog!("micoll: could not copy {}: {e}", entry.path().display());
        }
    }
}

/// Copy a folder recursively.
fn copy_tree(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let src = entry.path();
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&src, &dest)?;
        } else {
            std::fs::copy(&src, &dest)?;
        }
    }
    Ok(())
}

/* ---- portable first run ------------------------------------------------- */

/// What a portable copy found next door on its first start.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PortableOffer {
    /// The installed library's data folder (shown to the user).
    path: String,
    artists: i64,
    rewards: i64,
}

/// Should this start ask "take it over or start fresh?" and what is there to take.
/// Only when: portable, an installed library exists, our library is still empty
/// and no answer was saved. A crash before answering just asks again.
#[tauri::command]
fn portable_first_run(app: AppHandle, db: State<Db>) -> Result<Option<PortableOffer>, String> {
    if portable_root().is_none() {
        return Ok(None);
    }
    {
        let conn = db.conn();
        if db::get_setting(&conn, "portable_choice").map_err(map_err)?.is_some() {
            return Ok(None);
        }
        let mine: i64 = conn
            .query_row("SELECT count(*) FROM artists", [], |r| r.get(0))
            .map_err(map_err)?;
        if mine > 0 {
            return Ok(None);
        }
    }
    let installed = app.path().app_data_dir().map_err(map_err)?;
    let src = installed.join("micoll.db");
    if !src.is_file() {
        return Ok(None);
    }
    // read-only so we never disturb a library open in another copy
    let probe = rusqlite::Connection::open_with_flags(
        &src,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(map_err)?;
    let artists: i64 = probe.query_row("SELECT count(*) FROM artists", [], |r| r.get(0)).unwrap_or(0);
    let rewards: i64 = probe.query_row("SELECT count(*) FROM rewards", [], |r| r.get(0)).unwrap_or(0);
    Ok(Some(PortableOffer {
        path: installed.to_string_lossy().into_owned(),
        artists,
        rewards,
    }))
}

/// Take over the installed library into this portable copy.
/// The DB is swapped like a backup restore (close, drop WAL files, reopen),
/// templates/versions/models come along, backups stay behind.
#[tauri::command]
fn portable_adopt(app: AppHandle, db: State<Db>, dek_state: State<DekState>) -> Result<(), String> {
    let root = portable_root().ok_or("This copy isn't running portable.")?;
    let data = root.join("data");
    let installed = app.path().app_data_dir().map_err(map_err)?;
    let src_db = installed.join("micoll.db");
    if !src_db.is_file() {
        return Err("There is no installed library to take over.".into());
    }

    let path = data.join("micoll.db");
    {
        let mut guard = db.conn();
        let placeholder = rusqlite::Connection::open_in_memory().map_err(map_err)?;
        drop(std::mem::replace(&mut *guard, placeholder));
        let wal = std::path::PathBuf::from(format!("{}-wal", path.to_string_lossy()));
        let shm = std::path::PathBuf::from(format!("{}-shm", path.to_string_lossy()));
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(&shm);
        std::fs::copy(&src_db, &path).map_err(map_err)?;
        *guard = db::open(&path).map_err(map_err)?;
        db::set_setting(&guard, "portable_choice", "adopted").map_err(map_err)?;
    }

    copy_data_extras(&installed, &data);

    // the adopted library may have a password or encryption we don't know yet
    if let Ok(mut d) = dek_state.lock() {
        *d = None;
    }
    Ok(())
}

/// Has this library never been set up? (nothing indexed, no folders, questions never
/// answered)
/// The empty check keeps the questions away from older libraries.
#[tauri::command]
fn first_run_pending(db: State<Db>) -> Result<bool, String> {
    let conn = db.conn();
    if db::get_setting(&conn, "first_run_done").map_err(map_err)?.is_some() {
        return Ok(false);
    }
    let artists: i64 = conn
        .query_row("SELECT count(*) FROM artists", [], |r| r.get(0))
        .map_err(map_err)?;
    let roots: i64 = conn
        .query_row("SELECT count(*) FROM roots", [], |r| r.get(0))
        .map_err(map_err)?;
    Ok(artists == 0 && roots == 0)
}

/// Keep this copy's own empty library under the user's name.
#[tauri::command]
fn portable_start_fresh(db: State<Db>, name: String) -> Result<(), String> {
    let conn = db.conn();
    let label = name.trim();
    if !label.is_empty() {
        db::set_setting(&conn, "library_name", label).map_err(map_err)?;
    }
    db::set_setting(&conn, "portable_choice", "fresh").map_err(map_err)?;
    Ok(())
}

/// Where this install keeps its files (Settings -> Version).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DataLocations {
    portable: bool,
    data: String,
    cache: String,
}

#[tauri::command]
fn data_locations(app: AppHandle) -> Result<DataLocations, String> {
    Ok(DataLocations {
        portable: portable_root().is_some(),
        data: app_data(&app)?.to_string_lossy().into_owned(),
        cache: app_cache(&app)?.to_string_lossy().into_owned(),
    })
}

/// Let the asset protocol serve files under a folder (for convertFileSrc).
///
/// Run one startup step and log it if it was slow.
/// These run before the window shows, so they're timed. Measured they're cheap
/// (a few ms), so they stay here but get logged once a library makes them slow.
fn startup_step(name: &str, run: impl FnOnce()) {
    let t = std::time::Instant::now();
    run();
    let ms = t.elapsed().as_millis();
    if ms >= 25 {
        eprintln!("micoll: startup {name} took {ms} ms");
    }
}

/// Is this EXACTLY a name save_cover_crop used to write into reward folders:
/// _cover_<digits>.png or _cover_<digits>_<digits>.png?
/// As narrow as possible, because everything that matches gets moved out of a folder.
fn is_legacy_cover_crop(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("_cover_") else { return false };
    let Some(stem) = rest
        .strip_suffix(".png")
        .or_else(|| rest.strip_suffix(".PNG"))
    else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match stem.split_once('_') {
        Some((ts, n)) => digits(ts) && digits(n),
        None => digits(stem),
    }
}

fn norm_str(p: &str) -> String {
    p.replace('/', "\\").to_lowercase()
}

#[derive(serde::Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CoverMigration {
    /// in use: re-encoded into the covers folder, pointed there, original binned
    pub moved: u32,
    /// crops nothing uses: binned
    pub binned: u32,
    /// left for later: encrypted while locked, or on an unplugged disk
    pub deferred: u32,
    pub errors: Vec<String>,
}

/// The migration itself (without Tauri, so a test can run it).
/// A file must have a crop name AND be in a content folder (collection, root, MiSD).
/// A used crop is re-encoded into covers, all references are updated, then the
/// old file goes. Unused ones go right away. "Goes" = recycle bin.
/// The DB lock is taken per step, the walk can take a while.
fn migrate_cover_crops_in(
    db: &Db,
    bases: &[std::path::PathBuf],
    covers: &std::path::Path,
    key: Option<[u8; 32]>,
    encrypted_library: bool,
    remove: &dyn Fn(&std::path::Path) -> Result<(), String>,
) -> Result<CoverMigration, String> {
    let mut out = CoverMigration::default();

    // all cover references that name a crop: (table, id, path)
    let refs: Vec<(&'static str, i64, String)> = {
        let conn = db.conn();
        let mut v = Vec::new();
        for (table, col) in [
            ("rewards", "cover_image"),
            ("periods", "preview_image"),
            ("artists", "preview_image"),
        ] {
            let sql = format!("SELECT id, {col} FROM {table} WHERE {col} IS NOT NULL");
            let mut stmt = conn.prepare(&sql).map_err(map_err)?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .map_err(map_err)?;
            for (id, p) in rows.flatten() {
                let name = std::path::Path::new(&p)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("");
                if is_legacy_cover_crop(name) {
                    v.push((table, id, p));
                }
            }
        }
        v
    };
    let referenced: std::collections::HashSet<String> =
        refs.iter().map(|(_, _, p)| norm_str(p)).collect();

    // all crops on disk in content folders
    let mut found: Vec<std::path::PathBuf> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for base in bases.iter().filter(|b| b.is_dir()) {
        for entry in walkdir::WalkDir::new(base).follow_links(false).into_iter().flatten() {
            let p = entry.path();
            let crop = entry.file_type().is_file()
                && p.file_name().and_then(|n| n.to_str()).is_some_and(is_legacy_cover_crop);
            if crop && seen.insert(norm_str(&p.to_string_lossy())) {
                found.push(p.to_path_buf());
            }
        }
    }
    // a used crop that can't be found is on an unplugged disk, wait for the next run
    let reachable: std::collections::HashSet<String> =
        found.iter().map(|p| norm_str(&p.to_string_lossy())).collect();
    out.deferred += referenced.iter().filter(|r| !reachable.contains(*r)).count() as u32;

    for path in found {
        let key_s = norm_str(&path.to_string_lossy());
        if !referenced.contains(&key_s) {
            match remove(&path) {
                Ok(()) => out.binned += 1,
                Err(e) => out.errors.push(format!("{}: {e}", path.display())),
            }
            continue;
        }
        let raw = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                out.errors.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        let plain = if crypto::is_encrypted(&raw) {
            match key {
                Some(k) => match crypto::Dek::from_bytes(k).decrypt_bytes(&raw) {
                    Ok(b) => b,
                    Err(e) => {
                        out.errors.push(format!("{}: {e}", path.display()));
                        continue;
                    }
                },
                None => {
                    out.deferred += 1;
                    continue;
                }
            }
        } else {
            raw
        };
        let img = match image::load_from_memory(&plain) {
            Ok(i) => i.to_rgba8(),
            Err(e) => {
                out.errors.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        let (bytes, ext) = encode_cover(img)?;
        std::fs::create_dir_all(covers).map_err(map_err)?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("_cover_0");
        let mut dest = covers.join(format!("cover{}.{ext}", &stem["_cover".len()..]));
        let mut n = 2;
        while dest.exists() {
            dest = covers.join(format!("cover{}_{n}.{ext}", &stem["_cover".len()..]));
            n += 1;
        }
        // encrypted stays encrypted
        let to_write = match key {
            Some(k) if encrypted_library => crypto::Dek::from_bytes(k).encrypt_bytes(&bytes),
            _ => bytes,
        };
        crypto::atomic_write(&dest, &to_write)?;
        let new_s = dest.to_string_lossy().to_string();
        {
            let conn = db.conn();
            for (table, id, stored) in refs.iter().filter(|(_, _, p)| norm_str(p) == key_s) {
                let col = if *table == "rewards" { "cover_image" } else { "preview_image" };
                conn.execute(
                    &format!("UPDATE {table} SET {col} = ?1 WHERE id = ?2 AND {col} = ?3"),
                    rusqlite::params![new_s, id, stored],
                )
                .map_err(map_err)?;
            }
        }
        // only now, with all references on the new file, delete the old one
        match remove(&path) {
            Ok(()) => out.moved += 1,
            Err(e) => {
                out.moved += 1;
                out.errors.push(format!(
                    "{}: moved, but the old file could not be binned ({e})",
                    path.display()
                ));
            }
        }
    }
    Ok(out)
}

/// Setting that says the one-time crop migration is done.
const COVER_MIGRATION_KEY: &str = "cover_crops_migrated";

/// Move old cover crops from reward folders into the covers folder, once.
/// Runs after unlock (so encrypted libraries have the key). Anything it can't reach
/// yet is left for the next start, the done flag is only set when nothing is left.
#[tauri::command]
async fn migrate_cover_crops(app: AppHandle) -> Result<CoverMigration, String> {
    let covers = covers_dir(&app)?;
    let key = session_key(&app.state::<DekState>());
    let (bases, encrypted) = {
        let db = app.state::<Db>();
        let conn = db.conn();
        if db::get_setting(&conn, COVER_MIGRATION_KEY).ok().flatten().as_deref() == Some("1") {
            return Ok(CoverMigration::default());
        }
        let encrypted = enc_enabled(&conn);
        if encrypted && key.is_none() {
            return Ok(CoverMigration::default());
        }
        let mut bases: Vec<std::path::PathBuf> = Vec::new();
        if let Some(root) = db::get_setting(&conn, "collection_root")
            .ok()
            .flatten()
            .filter(|s| !s.trim().is_empty())
        {
            bases.push(std::path::Path::new(&root).join("MiColl"));
        }
        if let Ok(roots) = db::list_roots(&conn) {
            bases.extend(roots.into_iter().map(|r| std::path::PathBuf::from(r.path)));
        }
        if let Ok(dirs) = sd::encrypted_sd_dirs(&conn) {
            bases.extend(dirs.into_iter().map(std::path::PathBuf::from));
        }
        (bases, encrypted)
    };
    let app2 = app.clone();
    let out = tauri::async_runtime::spawn_blocking(move || {
        let db = app2.state::<Db>();
        migrate_cover_crops_in(&db, &bases, &covers, key, encrypted, &|p| {
            trash::delete(p).map_err(|e| e.to_string())
        })
    })
    .await
    .map_err(map_err)??;
    if out.deferred == 0 && out.errors.is_empty() {
        let db = app.state::<Db>();
        let conn = db.conn();
        db::set_setting(&conn, COVER_MIGRATION_KEY, "1").map_err(map_err)?;
        db::checkpoint(&conn);
    }
    Ok(out)
}

/// Columns that can hold a cover crop path.
const COVER_COLUMNS: &[(&str, &str)] = &[
    ("rewards", "cover_image"),
    ("periods", "preview_image"),
    ("artists", "preview_image"),
];

/// Point stored paths back into this app data folder.
/// Versions and cover crops are saved with absolute paths. After the app folder moved
/// (old identifier, portable copy with its own data folder) they still point at the old
/// place. A path outside `dir` is rewritten when it was in a folder of the same name
/// (versions, covers) and `dir` has a file with the same name. The folder check keeps
/// a missing reward image like "25.png" from being taken for a version.
/// Returns how many were fixed. Errors skip the column, it runs again next start.
fn heal_moved_paths(
    conn: &rusqlite::Connection,
    dir: &std::path::Path,
    columns: &[(&str, &str)],
) -> usize {
    let norm = |p: &str| p.replace('/', "\\").to_lowercase();
    let dir_key = format!("{}\\", norm(&dir.to_string_lossy()).trim_end_matches('\\'));
    let Some(dir_name) = dir.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
        return 0;
    };
    let mut fixed = 0;
    for (table, col) in columns {
        let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT DISTINCT {col} FROM {table} WHERE {col} IS NOT NULL AND {col} <> ''"
        )) else {
            continue;
        };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else { continue };
        let paths: Vec<String> = rows.flatten().collect();
        for old in paths {
            if norm(&old).starts_with(&dir_key) {
                continue;
            }
            let old_path = old.replace('/', "\\");
            let old_path = std::path::Path::new(&old_path);
            let Some(name) = old_path.file_name() else { continue };
            let same_folder = old_path
                .parent()
                .and_then(|p| p.file_name())
                .is_some_and(|p| p.to_string_lossy().to_lowercase() == dir_name);
            if !same_folder {
                continue;
            }
            let new = dir.join(name);
            if !new.is_file() {
                continue;
            }
            if let Ok(n) = conn.execute(
                &format!("UPDATE {table} SET {col} = ?2 WHERE {col} = ?1"),
                rusqlite::params![old, new.to_string_lossy()],
            ) {
                fixed += n;
            }
        }
    }
    fixed
}

/// Is the file really gone? False when its drive isn't there (unplugged MiSD disk,
/// network path): the cover is only offline then and must stay.
fn cover_file_gone(path: &str) -> bool {
    let p = std::path::Path::new(path);
    if p.exists() {
        return false;
    }
    let b = path.as_bytes();
    let drive_letter = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':';
    drive_letter && std::path::Path::new(&path[..3]).exists()
}

/// Covers (creator, month, reward) whose file is gone go back to the automatic image,
/// like "Reset cover" on each one. Returns how many were reset.
fn clear_missing_covers(conn: &rusqlite::Connection) -> usize {
    let mut reset = 0;
    for (table, col) in COVER_COLUMNS {
        let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT DISTINCT {col} FROM {table} WHERE {col} IS NOT NULL AND {col} <> ''"
        )) else {
            continue;
        };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else { continue };
        let gone: Vec<String> = rows.flatten().filter(|p| cover_file_gone(p)).collect();
        // a reward also drops its "chosen by hand" mark, like setting ""
        let extra = if *table == "rewards" { ", cover_custom = 0" } else { "" };
        for p in gone {
            if let Ok(n) = conn.execute(
                &format!("UPDATE {table} SET {col} = NULL{extra} WHERE {col} = ?1"),
                [&p],
            ) {
                reset += n;
            }
        }
    }
    reset
}

/// Remove cover crops nothing uses anymore (replaced, reset or deleted).
/// Only cover_* files directly in the covers folder. If a query fails nothing is removed.
fn sweep_orphan_covers(conn: &rusqlite::Connection, dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut used = std::collections::HashSet::new();
    for (table, col) in COVER_COLUMNS {
        let sql = format!("SELECT {col} FROM {table} WHERE {col} IS NOT NULL");
        let Ok(mut stmt) = conn.prepare(&sql) else { return };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else { return };
        for p in rows.flatten() {
            used.insert(p.replace('/', "\\").to_lowercase());
        }
    }
    for e in entries.flatten() {
        let path = e.path();
        let is_ours = path.is_file()
            && e.file_name().to_str().is_some_and(|n| n.starts_with("cover_"));
        if is_ours && !used.contains(&path.to_string_lossy().replace('/', "\\").to_lowercase()) {
            if std::fs::remove_file(&path).is_ok() {
                crops::forget(conn, &e.file_name().to_string_lossy());
            }
        }
    }
}

/// Prefix of the temp folders stage_files_for_import makes.
const STAGING_PREFIX: &str = "micoll-import-";

/// How old a leftover staging folder must be before a later start deletes it
/// (so a review left open overnight isn't pulled away).
const STAGING_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// The staging folder path belongs to, None unless it's really ours.
/// Guard in front of a recursive delete: must be named micoll-import-... AND sit
/// directly in the system temp folder. Never returns a parent of it.
fn staging_dir_of(path: &str) -> Option<std::path::PathBuf> {
    let temp = std::env::temp_dir();
    let key = |p: &std::path::Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    let temp_key = key(&temp);
    for dir in std::path::Path::new(path).ancestors() {
        let Some(name) = dir.file_name().and_then(|n| n.to_str()) else { continue };
        if !name.starts_with(STAGING_PREFIX) {
            continue;
        }
        let Some(parent) = dir.parent() else { continue };
        if key(parent) == temp_key {
            return Some(dir.to_path_buf());
        }
    }
    None
}

/// Delete leftover staging folders from earlier sessions and their roots rows.
/// A crash between staging and committing used to leave them forever.
/// All errors are ignored, it runs again next time.
fn sweep_import_staging(conn: &rusqlite::Connection) {
    sweep_staging_folders(conn, &std::env::temp_dir(), STAGING_MAX_AGE);
    // old roots pointing at a folder that's gone
    if let Ok(roots) = db::list_roots(conn) {
        for r in roots {
            if staging_dir_of(&r.path).is_some() && !std::path::Path::new(&r.path).exists() {
                let _ = db::remove_root(conn, r.id);
            }
        }
    }
}

/// Archive unpack folders (<cache>/extracted/<run>) that hold no file anymore: what's
/// left once the files were filed into the collection. Strict on purpose:
/// - a run with even one file in it stays (it could be the only copy), so does one that
///   can't be read completely, one a reward still points into, or one younger than
///   max_age (an unpack could be running);
/// - it only ever calls remove_dir, which refuses a folder that isn't empty, so no file
///   can be deleted here even by mistake.
///
/// Returns how many runs were removed.
fn sweep_empty_unpacked(
    conn: &rusqlite::Connection,
    root: &std::path::Path,
    max_age: std::time::Duration,
) -> u32 {
    let now = std::time::SystemTime::now();
    let mut removed = 0;
    let Ok(entries) = std::fs::read_dir(root) else { return 0 };
    for e in entries.flatten() {
        let run = e.path();
        if !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age >= max_age);
        if !old {
            continue;
        }
        // folders only, deepest first. Anything that isn't a folder (a file, a link) or
        // can't be read keeps the whole run
        let mut dirs = Vec::new();
        let mut only_dirs = true;
        for entry in walkdir::WalkDir::new(&run) {
            match entry {
                Ok(d) if d.file_type().is_dir() => dirs.push((d.depth(), d.into_path())),
                _ => {
                    only_dirs = false;
                    break;
                }
            }
        }
        if !only_dirs || db::any_reward_under(conn, &run.to_string_lossy()).unwrap_or(true) {
            continue;
        }
        dirs.sort_by_key(|d| std::cmp::Reverse(d.0));
        for (_, d) in &dirs {
            let _ = std::fs::remove_dir(d);
        }
        if !run.exists() {
            removed += 1;
        }
    }
    removed
}

/// The folder part of the sweep, with the folder and age passed in (so tests can use a
/// fixture).
fn sweep_staging_folders(
    conn: &rusqlite::Connection,
    root: &std::path::Path,
    max_age: std::time::Duration,
) {
    let now = std::time::SystemTime::now();
    if let Ok(entries) = std::fs::read_dir(root) {
        for e in entries.flatten() {
            let Some(name) = e.file_name().to_str().map(str::to_owned) else { continue };
            if !name.starts_with(STAGING_PREFIX) {
                continue;
            }
            let path = e.path();
            if !path.is_dir() {
                continue;
            }
            let stale = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age >= max_age);
            if !stale {
                continue;
            }
            // an unmanaged import may have left its rewards in there, if unsure the folder
            // stays
            if db::any_reward_under(conn, &path.to_string_lossy()).unwrap_or(true) {
                continue;
            }
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// Undo an import's staging (after the files were moved out, or when the review was
/// cancelled).
/// Two kinds qualify: ours in %TEMP% (deleted), or one this session made in the user's
/// library (put back: files go back to the folder above, an unpacked archive folder is
/// removed).
/// The DB is the last check: a finished unmanaged import is refused.
/// Returns true if something was undone.
#[tauri::command]
fn discard_staging(db: State<Db>, path: String) -> Result<bool, String> {
    let temp = staging_dir_of(&path);
    let here = staged_here(std::path::Path::new(&path));
    let Some(dir) = temp.clone().or_else(|| here.clone().map(|(d, _)| d)) else {
        return Ok(false);
    };
    {
        let conn = db.conn();
        if db::any_reward_under(&conn, &dir.to_string_lossy()).map_err(map_err)? {
            return Ok(false);
        }
    }
    match here {
        Some((d, kind)) if temp.is_none() => {
            undo_staged(&d, kind);
            forget_staged(&d);
        }
        _ => {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
    Ok(true)
}

fn allow_asset_dir(app: &AppHandle, path: &str) {
    let _ = app
        .asset_protocol_scope()
        .allow_directory(path, true);
}

/* ---- commands -------------------------------------------------------- */

#[tauri::command]
fn list_roots(db: State<Db>) -> Result<Vec<Root>, String> {
    let conn = db.conn();
    db::list_roots(&conn).map_err(map_err)
}

#[tauri::command]
fn add_root(
    app: AppHandle,
    db: State<Db>,
    path: String,
    label: Option<String>,
    platform: Option<String>,
) -> Result<ScanSummary, String> {
    let conn = db.conn();
    let id = db::add_root(&conn, &path, label.as_deref(), platform.as_deref()).map_err(map_err)?;
    allow_asset_dir(&app, &path);
    let root = Root {
        id,
        path: path.clone(),
        label,
        default_platform: platform,
    };
    indexer::scan_root(&conn, &root).map_err(map_err)
}

#[tauri::command]
fn remove_root(db: State<Db>, id: i64) -> Result<(), String> {
    let conn = db.conn();
    db::remove_root(&conn, id).map_err(map_err)
}

#[tauri::command]
fn clear_library(db: State<Db>) -> Result<(), String> {
    let conn = db.conn();
    db::clear_library(&conn).map_err(map_err)
}

#[tauri::command]
fn clear_roots(db: State<Db>) -> Result<(), String> {
    let conn = db.conn();
    db::clear_roots(&conn).map_err(map_err)
}

/// Emits scan-progress for the rescan overlay.
fn scan_progress(app: &AppHandle) -> impl Fn(u32, u32, &str) + '_ {
    progress_events(app, "scan-progress")
}

/// A progress reporter that emits { done, total, item } as `event`. Max one event per
/// 60 ms (first and last always go through).
fn progress_events<'a>(app: &'a AppHandle, event: &'static str) -> impl Fn(u32, u32, &str) + 'a {
    let last = std::cell::Cell::new(None::<std::time::Instant>);
    move |done, total, item| {
        let now = std::time::Instant::now();
        let edge = done == 0 || done == total;
        if !edge {
            if let Some(prev) = last.get() {
                if now.duration_since(prev).as_millis() < 60 {
                    return;
                }
            }
        }
        last.set(Some(now));
        busy::progress(event, done.into(), total.into());
        let _ = app.emit(event, serde_json::json!({ "done": done, "total": total, "item": item }));
    }
}

/// async so the scan runs on a worker thread (sync commands run on the main thread
/// and froze the window)
#[tauri::command]
async fn rescan(app: AppHandle, db: State<'_, Db>) -> Result<ScanSummary, String> {
    let _work = busy::hold("scanning the library");
    indexer::reset_scan_cancel();
    let conn = db.conn();
    let roots = db::list_roots(&conn).map_err(map_err)?;
    let progress = scan_progress(&app);
    // discover all roots first so the bar has the real total
    progress(0, 0, "");
    let mut plans = Vec::with_capacity(roots.len());
    for root in &roots {
        allow_asset_dir(&app, &root.path);
        plans.push(indexer::plan_root(&conn, root).map_err(map_err)?);
    }
    let planned: u32 = plans.iter().map(|p| p.len() as u32).sum();

    let mut total = ScanSummary::default();
    let mut done = 0u32;
    for plan in &plans {
        let base = done;
        let s = indexer::commit_cancellable(&conn, plan, &|d, _t, item| progress(base + d, planned, item))
            .map_err(map_err)?;
        done += plan.len() as u32;
        total.artists += s.artists;
        total.periods += s.periods;
        total.rewards += s.rewards;
        total.images += s.images;
        total.needs_review += s.needs_review;
        if s.cancelled {
            total.cancelled = true;
            break;
        }
    }
    progress(planned, planned, "");
    // fix user thumbnails whose file was moved/renamed
    let _ = db::repair_missing_previews(&conn);
    reattach_moved(&app, &conn, None);
    Ok(total)
}

/// Managed mode: re-index every artist in <collection_root>\MiColl.
/// Useful after changing folders on disk. Keeps ownership/covers/templates.
#[tauri::command]
async fn rescan_collection(app: AppHandle, db: State<'_, Db>) -> Result<ScanSummary, String> {
    let _work = busy::hold("scanning the library");
    indexer::reset_scan_cancel();
    let conn = db.conn();
    let root = db::get_setting(&conn, "collection_root")
        .map_err(map_err)?
        .filter(|s| !s.trim().is_empty())
        .ok_or("No managed collection folder is set.")?;
    let base = std::path::Path::new(&root).join("MiColl");
    if !base.exists() {
        return Err(format!("Collection folder not found: {}", base.display()));
    }
    let base_s = base.to_string_lossy().to_string();
    // remove old per-artist roots, the collection is the only source
    db::clear_roots(&conn).map_err(map_err)?;
    allow_asset_dir(&app, &base_s);
    // scan the whole collection without saving a root
    let root_obj = Root {
        id: 0,
        path: base_s,
        label: Some("MiColl Collection".into()),
        default_platform: None,
    };
    let progress = scan_progress(&app);
    progress(0, 0, "");
    let plan = indexer::plan_root(&conn, &root_obj).map_err(map_err)?;
    let summary = indexer::commit_cancellable(&conn, &plan, &progress).map_err(map_err)?;
    // fix user thumbnails whose file was moved/renamed
    let _ = db::repair_missing_previews(&conn);
    reattach_moved(&app, &conn, None);
    // a creator dragged into/out of the graveyard folder in Explorer: follow the disk
    // (not after a stop: the creators that weren't read yet would look empty)
    if !summary.cancelled {
        let _ = sync_graveyard_from_disk(&conn, &base);
    }
    Ok(summary)
}

/// Set each creator's graveyard flag from where their files are in the collection.
/// Creators without files in MiColl are left alone.
fn sync_graveyard_from_disk(
    conn: &rusqlite::Connection,
    shelf: &std::path::Path,
) -> rusqlite::Result<()> {
    let shelf_n = format!("{}\\", norm_path(shelf));
    let grave_n = format!("{}\\", norm_path(&shelf.join(indexer::GRAVEYARD_DIR)));
    let mut stmt = conn.prepare(
        "SELECT p.artist_id, r.folder_path FROM rewards r JOIN periods p ON p.id = r.period_id",
    )?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // artist -> in the graveyard? (the first of their folders decides)
    let mut seen: std::collections::HashMap<i64, bool> = std::collections::HashMap::new();
    for (aid, folder) in rows {
        let n = format!("{}\\", norm_path(std::path::Path::new(&folder)));
        if n.starts_with(&shelf_n) {
            seen.entry(aid).or_insert_with(|| n.starts_with(&grave_n));
        }
    }
    for (aid, grave) in seen {
        db::set_artist_graveyard(conn, aid, grave)?;
    }
    Ok(())
}

/// Re-index ONE creator (what F5 does on a creator page), or with `period_id` only that
/// month (F5 on a month page). Their own folder if we can find it, otherwise the root
/// that holds them.
#[tauri::command]
async fn rescan_artist(
    app: AppHandle,
    db: State<'_, Db>,
    artist_id: i64,
    period_id: Option<i64>,
    year_of: Option<i64>,
) -> Result<ScanSummary, String> {
    let _work = busy::hold("scanning the library");
    indexer::reset_scan_cancel();
    let conn = db.conn();
    let name: String = conn
        .query_row("SELECT name FROM artists WHERE id = ?1", [artist_id], |r| r.get(0))
        .map_err(map_err)?;
    // the month's key (periods.folder_path is the indexer's period_key)
    let period_key: Option<String> = match period_id {
        Some(pid) => Some(
            conn.query_row("SELECT folder_path FROM periods WHERE id = ?1 AND artist_id = ?2", [pid, artist_id], |r| r.get(0))
                .map_err(map_err)?,
        ),
        None => None,
    };
    // one year: the year of this period, on its platform
    let year_scope = match year_of {
        Some(pid) => match db::period_scope(&conn, pid).map_err(map_err)? {
            Some((_, platform, Some(year), _, _)) => Some((platform, year)),
            _ => return Err("This year wasn't found.".into()),
        },
        None => None,
    };
    let found = indexer::artist_scan_dir(&conn, artist_id).map_err(map_err)?;
    let Some((dir, platform, own_folder)) = found else {
        return Err(format!(
            "Could not locate {name}'s folder on disk — use a full rescan instead."
        ));
    };
    allow_asset_dir(&app, &dir);
    let scan_dir = dir.clone();
    let progress = scan_progress(&app);
    progress(0, 0, "");
    let mut plan = if own_folder {
        indexer::plan_artist_dir(&conn, &dir, platform.as_deref(), &name).map_err(map_err)?
    } else {
        // a shared root: plan it normally so the other creators keep their names
        let root_obj = Root { id: 0, path: dir, label: None, default_platform: platform };
        indexer::plan_root(&conn, &root_obj).map_err(map_err)?
    };
    // one month: finding the folders is quick, reading their files is what takes long
    if let Some(key) = &period_key {
        plan.retain(|r| &indexer::period_key(&r.artist, r.platform.as_deref(), r.year, r.month, r.number) == key);
    }
    if let Some((platform, year)) = &year_scope {
        let same = |p: Option<&str>| p.map(str::to_lowercase) == platform.as_deref().map(str::to_lowercase);
        plan.retain(|r| r.artist.eq_ignore_ascii_case(&name) && r.year == Some(*year) && same(r.platform.as_deref()));
    }
    if indexer::scan_cancelled() {
        return Ok(ScanSummary { cancelled: true, ..ScanSummary::default() });
    }
    let summary = indexer::commit_cancellable(&conn, &plan, &progress).map_err(map_err)?;
    // only where this scan looked: the months' folders (their rewards' parents), else the
    // creator's. The whole library is the full rescan's (a month's F5 read every cover and
    // every file of the library on the disk, holding the DB, minutes on a big one)
    let scope: Vec<String> = if period_key.is_some() || year_scope.is_some() {
        let mut dirs: Vec<String> = plan
            .iter()
            .filter_map(|r| std::path::Path::new(&r.folder).parent().map(|p| p.to_string_lossy().into_owned()))
            .collect();
        dirs.sort();
        dirs.dedup();
        dirs
    } else {
        vec![scan_dir]
    };
    let _ = db::repair_missing_previews_in(&conn, Some(&scope));
    reattach_moved(&app, &conn, Some(&scope));
    Ok(summary)
}

/// After a rescan: the versions, favourites, collections and sets of pictures renamed or
/// moved outside MiColl go back onto them (fileprint.rs: only when sure, nothing is
/// deleted). In the history, so it can be undone.
fn reattach_moved(app: &AppHandle, conn: &rusqlite::Connection, scope: Option<&[String]>) {
    let key = session_key(&app.state::<DekState>());
    // runs to the end (Stop stops the reading of the folders, not this): it only looks
    // where the scan looked, so it's quick
    match fileprint::reattach_in(conn, key, scope, &|| false) {
        Ok(moves) => {
            // (a history row keeps 300 items: more are several rows, each undone whole)
            for part in moves.chunks(300) {
                let items = part
                    .iter()
                    .map(|(old, new)| history::Item::moved(file_name_of(new), old.clone(), new.clone()))
                    .collect();
                history::log(
                    conn,
                    history::Entry { action: "relink", kind: "image", artist: None, place: None, files: history::Files::None, items },
                );
            }
        }
        Err(e) => crate::elog!("micoll: reattaching moved pictures skipped: {e}"),
    }
}

/// Re-read one reward's folder (its "Reload"): files, cover and count.
#[tauri::command]
fn rescan_reward(db: State<Db>, reward_id: i64) -> Result<(), String> {
    let conn = db.conn();
    reindex_rewards(&conn, &[reward_id])?;
    let _ = db::repair_missing_previews(&conn);
    Ok(())
}

/// How many files a rescan reads (from the counts saved last time): one reward, one
/// month or one creator. The window warns above a few hundred.
#[tauri::command]
fn scan_file_count(
    db: State<Db>,
    artist_id: Option<i64>,
    period_id: Option<i64>,
    reward_id: Option<i64>,
    year_of: Option<i64>,
) -> Result<i64, String> {
    let conn = db.conn();
    // a year: every period of the same creator, platform and year as this one
    if let Some(p) = year_of {
        return conn
            .query_row(
                "SELECT COALESCE(SUM(r.image_count), 0) FROM rewards r
                   JOIN periods p ON p.id = r.period_id
                   JOIN periods o ON o.id = ?1
                  WHERE p.artist_id = o.artist_id AND p.year = o.year
                    AND COALESCE(p.platform, '') = COALESCE(o.platform, '')",
                [p],
                |r| r.get(0),
            )
            .map_err(map_err);
    }
    let (sql, id) = match (reward_id, period_id, artist_id) {
        (Some(r), _, _) => ("SELECT COALESCE(SUM(image_count), 0) FROM rewards WHERE id = ?1", r),
        (_, Some(p), _) => ("SELECT COALESCE(SUM(image_count), 0) FROM rewards WHERE period_id = ?1", p),
        (_, _, Some(a)) => (
            "SELECT COALESCE(SUM(r.image_count), 0) FROM rewards r JOIN periods p ON p.id = r.period_id WHERE p.artist_id = ?1",
            a,
        ),
        _ => return Ok(0),
    };
    conn.query_row(sql, [id], |r| r.get(0)).map_err(map_err)
}

/// "Stop" on a running rescan. No State<Db>: the scan holds the lock.
#[tauri::command]
fn scan_cancel() {
    indexer::request_scan_cancel();
}

#[tauri::command]
fn get_library(app: AppHandle, db: State<Db>) -> Result<Vec<Artist>, String> {
    let conn = db.conn();
    // make every root's files servable
    if let Ok(roots) = db::list_roots(&conn) {
        for r in roots {
            allow_asset_dir(&app, &r.path);
        }
    }
    db::get_library(&conn).map_err(map_err)
}

/// Images of one artist per reward (the light get_library has no image rows).
#[tauri::command]
fn artist_images(app: AppHandle, db: State<Db>, artist_id: i64) -> Result<Vec<db::RewardImages>, String> {
    let conn = db.conn();
    // make the roots servable so the URLs load
    if let Ok(roots) = db::list_roots(&conn) {
        for r in roots {
            allow_asset_dir(&app, &r.path);
        }
    }
    db::artist_images(&conn, artist_id).map_err(map_err)
}

#[tauri::command]
fn set_reward_status(db: State<Db>, reward_id: i64, status: String) -> Result<(), String> {
    let conn = db.conn();
    logged_marks(&conn, "reward", "status", &[reward_id], || db::set_reward_status(&conn, reward_id, &status))
}

/// Credit a reward to collab creators (replaces the list, empty clears it).
/// Nothing moves, partners show a read-only copy.
#[tauri::command]
fn set_reward_collabs(db: State<Db>, reward_id: i64, artist_ids: Vec<i64>) -> Result<(), String> {
    let conn = db.conn();
    if let Some(owner) = db::reward_owner(&conn, reward_id).map_err(map_err)? {
        if artist_ids.contains(&owner) {
            return Err("A reward can't be a collab with its own creator.".into());
        }
    }
    db::set_reward_collabs(&conn, reward_id, &artist_ids).map_err(map_err)
}

/// Remove collab links whose folder is gone (only the links).
#[tauri::command]
fn clear_broken_collabs(db: State<Db>) -> Result<u32, String> {
    let conn = db.conn();
    db::clear_broken_collabs(&conn).map_err(map_err)
}

#[tauri::command]
fn set_period_platform(db: State<Db>, period_id: i64, platform: String) -> Result<(), String> {
    let conn = db.conn();
    let artist_id = conn
        .query_row("SELECT artist_id FROM periods WHERE id = ?1", [period_id], |r| r.get(0))
        .map_err(map_err)?;
    db::check_new_platform(&conn, Some(artist_id), &platform)?;
    db::set_period_platform(&conn, period_id, &platform).map_err(map_err)
}

/// Settings -> "Reset missing covers". Returns how many were reset.
#[tauri::command]
fn reset_missing_covers(db: State<Db>) -> Result<usize, String> {
    let conn = db.conn();
    Ok(clear_missing_covers(&conn))
}

/// A creator's last 3 replaced covers, newest first (Creator details).
#[tauri::command]
fn artist_cover_history(db: State<Db>, artist_id: i64) -> Result<Vec<String>, String> {
    db::artist_cover_history(&db.conn(), artist_id).map_err(map_err)
}

#[tauri::command]
fn set_artist_preview(db: State<Db>, artist_id: i64, image: String) -> Result<(), String> {
    let conn = db.conn();
    logged_marks(&conn, "artist", "cover", &[artist_id], || db::set_artist_preview(&conn, artist_id, &image))
}

#[tauri::command]
fn set_reward_cover(
    app: AppHandle,
    db: State<Db>,
    dek: State<DekState>,
    reward_id: i64,
    image: String,
) -> Result<(), String> {
    let conn = db.conn();
    logged_marks(&conn, "reward", "cover", &[reward_id], || db::set_reward_cover(&conn, reward_id, &image))?;
    // a reward on the MiSD disk: save the new cover's offline preview now (disk is
    // connected)
    let offloaded = conn
        .query_row("SELECT sd_volume IS NOT NULL FROM rewards WHERE id = ?1", [reward_id], |r| {
            r.get::<_, bool>(0)
        })
        .unwrap_or(false);
    if offloaded {
        fill_sd_previews(&app, &conn, session_key(&dek), Some(reward_id));
    }
    Ok(())
}

/// Save missing MiSD previews (see sd::fill_previews). Skipped while locked with
/// encryption on (it would have to be written unencrypted).
fn fill_sd_previews(
    app: &AppHandle,
    conn: &rusqlite::Connection,
    key: Option<[u8; 32]>,
    only: Option<i64>,
) {
    if key.is_none() && enc_enabled(conn) {
        return;
    }
    let Ok(cache) = app_cache(app) else { return };
    match sd::fill_previews(conn, &cache.join("thumbs"), key, only) {
        Ok(n) if n > 0 => eprintln!("micoll: stored {n} missing MiSD preview(s)"),
        Err(e) => crate::elog!("micoll: MiSD preview fill skipped: {e}"),
        _ => {}
    }
}

#[tauri::command]
fn set_period_preview(db: State<Db>, period_id: i64, image: String) -> Result<(), String> {
    let conn = db.conn();
    logged_marks(&conn, "period", "cover", &[period_id], || db::set_period_preview(&conn, period_id, &image))
}

/// Set how many months a period covers.
#[tauri::command]
fn set_period_span(db: State<Db>, period_id: i64, span: i64) -> Result<(), String> {
    let conn = db.conn();
    db::set_period_span(&conn, period_id, span).map_err(map_err)
}

/// Rebuild a month's folder path in the managed collection.
fn managed_month_dir(
    conn: &rusqlite::Connection,
    artist: &str,
    platform: Option<&str>,
    year: Option<i64>,
    month: Option<i64>,
    number: Option<i64>,
) -> Option<std::path::PathBuf> {
    let base = db::get_setting(conn, "collection_root")
        .ok()
        .flatten()
        .filter(|s| !s.trim().is_empty())?;
    let mut p = managed_artist_dir(conn, &base, artist);
    if let Some(pl) = platform {
        p = p.join(sanitize_name(pl));
    }
    if let Some(n) = number {
        // numbered drop: "#51" (same as organize writes)
        p = p.join(indexer::fmt_number_label(n));
    } else if let Some(y) = year {
        // the custom style's folders have its names, a monthly one's named cards too
        let style = db::artist_style(conn, artist, platform).ok().flatten();
        let named = |m: i64| {
            let id = style
                .as_ref()
                .filter(|(_, s)| s == "custom" || s == "monthly" && m != 0)
                .map(|(id, _)| *id);
            let name = id.and_then(|id| db::custom_name(conn, id, platform, y, m).ok().flatten());
            name.map(|n| organize::sanitize(&n))
        };
        p = p.join(named(0).unwrap_or_else(|| y.to_string()));
        if let Some(m) = month {
            p = p.join(named(m).unwrap_or_else(|| format!("{:02}", m)));
        }
    } else if let Some(m) = month.filter(|m| *m >= 13) {
        // a named card in Misc: Misc\<name>
        let id = db::named_cards_artist(conn, artist, platform).ok().flatten();
        if let Some(name) = id.and_then(|id| db::custom_name(conn, id, platform, db::MISC_CARD_YEAR, m).ok().flatten()) {
            p = p.join("Misc").join(organize::sanitize(&name));
        }
    }
    Some(p)
}

/// The real month folder: a reward's parent if there is one, else rebuilt.
fn period_month_dir(conn: &rusqlite::Connection, period_id: i64) -> Option<std::path::PathBuf> {
    if let Ok(folders) = db::period_reward_folders(conn, period_id) {
        for f in folders {
            if f.contains('\u{1}') {
                continue; // synthetic (template placeholder) key — not a real path
            }
            if let Some(parent) = std::path::Path::new(&f).parent() {
                if parent.exists() {
                    return Some(parent.to_path_buf());
                }
            }
        }
    }
    let (artist, platform, year, month, number) = db::period_scope(conn, period_id).ok().flatten()?;
    // an empty named card: its folder next to the year's others
    if let Some(dir) = named_card_dir(conn, &artist, platform.as_deref(), year, month) {
        return Some(dir);
    }
    managed_month_dir(conn, &artist, platform.as_deref(), year, month, number)
}

/// Where a named card of a monthly platform ("Videos") has its folder:
/// <creator>\<platform>\<year or Misc>\<name>, wherever the creator's files are.
fn named_card_dir(
    conn: &rusqlite::Connection,
    artist: &str,
    platform: Option<&str>,
    year: Option<i64>,
    month: Option<i64>,
) -> Option<std::path::PathBuf> {
    let m = month.filter(|m| year.is_some() || *m >= 13)?;
    let id = db::named_cards_artist(conn, artist, platform).ok().flatten()?;
    let name = db::custom_name(conn, id, platform, db::names_year(year), m).ok().flatten()?;
    let dir = artist_dir_on_disk(conn, id, artist)?;
    Some(
        dir.join(organize::sanitize(platform.unwrap_or("Unsorted")))
            .join(year.map(|y| y.to_string()).unwrap_or_else(|| "Misc".into()))
            .join(organize::sanitize(&name)),
    )
}

/// The longest name a named card can have (it has to fit on the card).
const NAMED_CARD_MAX: usize = 15;

fn check_card_name(word: &str) -> Result<(), String> {
    if word.chars().count() > NAMED_CARD_MAX {
        return Err(format!("A card name can be at most {NAMED_CARD_MAX} characters."));
    }
    Ok(())
}

/// Make a named card in a year of a monthly platform ("Videos" beside the months).
/// It works like a month: rewards are moved into it, its folder is the name.
#[tauri::command]
fn add_named_card(
    app: AppHandle,
    db: State<Db>,
    artist_id: i64,
    platform: Option<String>,
    year: Option<i64>,
    name: String,
) -> Result<i64, String> {
    let conn = db.conn();
    let plat = platform.as_deref();
    let Some(word) = indexer::custom_word(Some(&name)) else {
        return Err("Enter a name (not “Misc”).".into());
    };
    // "01" / "1" … "12" in a real year: a real month, made empty (its missing rewards are
    // added there); not a named card
    let as_month = Some(word.trim())
        .filter(|w| w.len() <= 2 && w.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|w| w.parse::<i64>().ok())
        .filter(|m| (1..=12).contains(m));
    if let (Some(m), Some(y)) = (as_month, year.filter(|y| db::real_year(&y.to_string()).is_some())) {
        let (artist, _) = db::artist_info(&conn, artist_id).map_err(map_err)?.ok_or("Creator not found.")?;
        if db::named_cards_artist(&conn, &artist, plat).map_err(map_err)?.is_none() {
            return Err("Month cards are for monthly platforms.".into());
        }
        let key = indexer::period_key(&artist, plat, Some(y), Some(m), None);
        if db::period_id_by_key(&conn, &key).map_err(map_err)?.is_some() {
            return Err(format!("{m:02} is already there."));
        }
        let id = ensure_period_in(&conn, artist_id, plat, Some(y), Some(m), None)?;
        conn.execute("UPDATE periods SET kept = 1 WHERE id = ?1", [id]).map_err(map_err)?;
        // its folder next to the year's other months
        if let Some(dir) = artist_dir_on_disk(&conn, artist_id, &artist) {
            let dir = dir.join(organize::sanitize(plat.unwrap_or("Unsorted"))).join(y.to_string()).join(format!("{m:02}"));
            if std::fs::create_dir_all(&dir).is_ok() {
                allow_asset_dir(&app, &dir.to_string_lossy());
            }
        }
        db::checkpoint(&conn);
        return Ok(id);
    }
    // a rescan would read these as a month or a year
    if db::real_month(&word).is_some() || db::real_year(&word).is_some() {
        return Err(format!("“{word}” looks like a date, pick another name."));
    }
    check_card_name(&word)?;
    // a real year, or none = Misc
    if year.is_some_and(|y| db::real_year(&y.to_string()).is_none()) {
        return Err("Named cards go in a real year or in Misc.".into());
    }
    let names_year = db::names_year(year);
    let (artist, _) = db::artist_info(&conn, artist_id).map_err(map_err)?.ok_or("Creator not found.")?;
    if db::named_cards_artist(&conn, &artist, plat).map_err(map_err)?.is_none() {
        return Err("Named cards are for monthly platforms.".into());
    }
    // a name without its card (left from before) is simply used again
    let left_over = db::custom_month_known(&conn, artist_id, plat, names_year, &word).map_err(map_err)?;
    if let Some(m) = left_over {
        let key = indexer::period_key(&artist, plat, year, Some(m), None);
        if db::period_id_by_key(&conn, &key).map_err(map_err)?.is_some() {
            return Err(format!("“{word}” already exists."));
        }
    }
    // a reward of that name right in the year would end up inside the card
    check_card_free(&conn, artist_id, plat, year, &word)?;
    // and so would a folder there MiColl doesn't know (a card's own left-over folder is
    // simply used again)
    if left_over.is_none() {
        if let Some(dir) = artist_dir_on_disk(&conn, artist_id, &artist) {
            let place = dir
                .join(organize::sanitize(plat.unwrap_or("Unsorted")))
                .join(year.map(|y| y.to_string()).unwrap_or_else(|| "Misc".into()))
                .join(organize::sanitize(&word));
            let in_use = std::fs::read_dir(&place).map(|mut d| d.next().is_some()).unwrap_or(false);
            if in_use {
                return Err(format!(
                    "There is already a folder “{word}” with files in it here. Rename it first or pick another name."
                ));
            }
        }
    }
    let m = db::custom_month(&conn, artist_id, plat, names_year, &word).map_err(map_err)?;
    let id = ensure_period_in(&conn, artist_id, plat, year, Some(m), None)?;
    if let Some(dir) = named_card_dir(&conn, &artist, plat, year, Some(m)) {
        if std::fs::create_dir_all(&dir).is_ok() {
            allow_asset_dir(&app, &dir.to_string_lossy());
        }
    }
    db::checkpoint(&conn);
    Ok(id)
}

/// A named card of a monthly platform: its creator, platform, year, number and folder.
type NamedCard = (i64, Option<String>, i64, i64, Option<std::path::PathBuf>);

/// The named card behind a period, if it is one.
fn named_card_of(conn: &rusqlite::Connection, period_id: i64) -> Option<NamedCard> {
    let (artist, platform, year, month, _) = db::period_scope(conn, period_id).ok().flatten()?;
    // y: the year its name is kept under (Misc's cards: db::MISC_CARD_YEAR)
    let (y, m) = (db::names_year(year), month.filter(|m| *m >= 13)?);
    let id = db::named_cards_artist(conn, &artist, platform.as_deref()).ok().flatten()?;
    db::custom_name(conn, id, platform.as_deref(), y, m).ok().flatten()?;
    let dir = named_card_dir(conn, &artist, platform.as_deref(), year, month);
    Some((id, platform, y, m, dir))
}

const SKIP_NOTE: &str = "This month was skipped by the artist (a break — no release).\n";

/// Mark/unmark a month as a break (writes/removes the marker file).
#[tauri::command]
fn set_period_skipped(
    app: AppHandle,
    db: State<Db>,
    period_id: i64,
    skipped: bool,
) -> Result<(), String> {
    let conn = db.conn();
    db::set_period_skipped(&conn, period_id, skipped).map_err(map_err)?;
    if let Some(dir) = period_month_dir(&conn, period_id) {
        if skipped {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(db::SKIP_MARKER), SKIP_NOTE);
            allow_asset_dir(&app, &dir.to_string_lossy());
        } else {
            let _ = std::fs::remove_file(dir.join(db::SKIP_MARKER));
        }
    }
    Ok(())
}

/// Create a new break month (folder + marker + DB period).
#[tauri::command]
fn add_skipped_period(
    app: AppHandle,
    db: State<Db>,
    artist_id: i64,
    platform: Option<String>,
    year: Option<i64>,
    month: Option<i64>,
) -> Result<(), String> {
    add_break(&app, &db.conn(), artist_id, platform.as_deref(), year, month)
}

/// Create a new break card of the custom style, by its names.
#[tauri::command]
fn add_custom_break(
    app: AppHandle,
    db: State<Db>,
    artist_id: i64,
    platform: Option<String>,
    year_name: String,
    month_name: String,
) -> Result<(), String> {
    let conn = db.conn();
    let plat = platform.as_deref();
    let (Some(year), Some(month)) = (
        indexer::custom_word(Some(&year_name)),
        indexer::custom_word(Some(&month_name)),
    ) else {
        return Err("A break needs a year name and a month name.".into());
    };
    let y = db::custom_year(&conn, artist_id, plat, &year).map_err(map_err)?;
    // a new month: no reward right in the year may have that folder already
    if db::custom_month_known(&conn, artist_id, plat, y, &month).map_err(map_err)?.is_none() {
        check_card_free(&conn, artist_id, plat, Some(y), &month)?;
    }
    let m = db::custom_month(&conn, artist_id, plat, y, &month).map_err(map_err)?;
    add_break(&app, &conn, artist_id, plat, Some(y), Some(m))
}

/// What a break over several months did: how many months became a break, and the
/// months left out because rewards are already in them.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct BreakRange {
    added: u32,
    taken: Vec<String>,
}

/// The longest break made in one go (10 years), so a typo in a year can't make hundreds.
const MAX_BREAK_MONTHS: i64 = 120;

/// Make every month from one to another (both included) a break, like add_skipped_period
/// for each. A month that already has rewards stays as it is and is named in `taken`.
#[tauri::command]
fn add_break_range(
    app: AppHandle,
    db: State<Db>,
    artist_id: i64,
    platform: Option<String>,
    from_year: i64,
    from_month: i64,
    to_year: i64,
    to_month: i64,
) -> Result<BreakRange, String> {
    let valid = |y: i64, m: i64| (1000..=9999).contains(&y) && (1..=12).contains(&m);
    if !valid(from_year, from_month) || !valid(to_year, to_month) {
        return Err("Pick a year and a month for the start and the end.".into());
    }
    let (from, to) = (from_year * 12 + from_month - 1, to_year * 12 + to_month - 1);
    if to < from {
        return Err("The end of the break is before its start.".into());
    }
    if to - from + 1 > MAX_BREAK_MONTHS {
        return Err(format!("A break can be at most {MAX_BREAK_MONTHS} months long."));
    }
    let conn = db.conn();
    let plat = platform.as_deref();
    let mut out = BreakRange { added: 0, taken: Vec::new() };
    for at in from..=to {
        let (y, m) = (at / 12, at % 12 + 1);
        if db::month_has_rewards(&conn, artist_id, plat, y, m).map_err(map_err)? {
            out.taken.push(indexer::fmt_label(y, Some(m)));
            continue;
        }
        add_break(&app, &conn, artist_id, plat, Some(y), Some(m))?;
        out.added += 1;
    }
    Ok(out)
}

fn add_break(
    app: &AppHandle,
    conn: &rusqlite::Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: Option<i64>,
    month: Option<i64>,
) -> Result<(), String> {
    let (artist_name, _) = db::artist_info(conn, artist_id)
        .map_err(map_err)?
        .ok_or_else(|| "Artist not found".to_string())?;
    let label = match (year, month) {
        (Some(y), m) => db::custom_label(conn, artist_id, platform, y, m)
            .map_err(map_err)?
            .unwrap_or_else(|| indexer::fmt_label(y, m)),
        (None, m) => db::misc_label(conn, artist_id, platform, m).map_err(map_err)?,
    };
    let key = indexer::period_key(&artist_name, platform, year, month, None);
    db::upsert_skipped_period(conn, artist_id, platform, year, month, &label, &key).map_err(map_err)?;
    if let Some(dir) = managed_month_dir(conn, &artist_name, platform, year, month, None) {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join(db::SKIP_MARKER), SKIP_NOTE);
        allow_asset_dir(app, &dir.to_string_lossy());
    }
    Ok(())
}

/* ---- trash journal: which paths a delete sent to the Recycle Bin ----------- */

thread_local! {
    static TRASH_JOURNAL: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// Recycle a path and, while a delete runs (TrashJournal), note it: undoing the delete
/// fetches exactly these back.
/// A file still held by a COM Surrogate (dllhost.exe, Explorer's thumbnails) is freed
/// and the delete tried again. Any other program that holds a file is named.
fn recycle(p: &std::path::Path) -> Result<(), String> {
    recycle_why(p).map_err(|e| match e {
        Unrecycled::OpenIn(names) => format!("a file in it is open in {}", names.join(", ")),
        Unrecycled::Other(e) => e,
    })
}

/// Why a path didn't go to the Recycle Bin.
enum Unrecycled {
    /// other programs hold a file (their names)
    OpenIn(Vec<String>),
    Other(String),
}

/// recycle, telling an open file apart from other failures.
fn recycle_why(p: &std::path::Path) -> Result<(), Unrecycled> {
    if let Err(first) = trash::delete(p) {
        match unlock::free(p) {
            unlock::Freed::Surrogates(n) => {
                applog::write(
                    "info",
                    "delete",
                    &format!("ended {n} COM Surrogate (dllhost.exe) holding {}", p.display()),
                );
                trash::delete(p).map_err(|e| Unrecycled::Other(e.to_string()))?;
            }
            unlock::Freed::Others(names) => return Err(Unrecycled::OpenIn(names)),
            unlock::Freed::Nobody => return Err(Unrecycled::Other(first.to_string())),
        }
    }
    TRASH_JOURNAL.with(|j| {
        if let Some(v) = j.borrow_mut().as_mut() {
            v.push(p.to_string_lossy().to_string());
        }
    });
    Ok(())
}

/// Notes the recycled paths of one delete command (same thread, they run without
/// awaiting). Dropping it stops the noting.
struct TrashJournal;

impl TrashJournal {
    fn start() -> Self {
        TRASH_JOURNAL.with(|j| *j.borrow_mut() = Some(Vec::new()));
        TrashJournal
    }
    fn take(&self) -> Vec<String> {
        TRASH_JOURNAL.with(|j| j.borrow_mut().replace(Vec::new()).unwrap_or_default())
    }
}

impl Drop for TrashJournal {
    fn drop(&mut self) {
        TRASH_JOURNAL.with(|j| *j.borrow_mut() = None);
    }
}

fn ids_sql(ids: &[i64]) -> String {
    let s = ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    if s.is_empty() { "NULL".into() } else { s }
}

/// What deleting these rewards removes: the rewards, their period (it can be pruned),
/// images, collabs, versions, favourites and collection memberships of their files.
fn snap_rewards(conn: &rusqlite::Connection, snap: &mut history::Snapshot, rewards_sql: &str) {
    let files = format!("SELECT file_path FROM images WHERE reward_id IN ({rewards_sql})");
    snap.add(conn, "periods", &format!("id IN (SELECT period_id FROM rewards WHERE id IN ({rewards_sql}))"), &[]);
    snap.add(conn, "rewards", &format!("id IN ({rewards_sql})"), &[]);
    snap.add(conn, "images", &format!("reward_id IN ({rewards_sql})"), &[]);
    snap.add(conn, "reward_collabs", &format!("reward_id IN ({rewards_sql})"), &[]);
    snap.add(conn, "image_versions", &format!("orig_path IN ({files})"), &[]);
    snap.add(conn, "image_active_version", &format!("orig_path IN ({files})"), &[]);
    for t in ["favorites", "wallpaper_favs", "collection_items", "wall_set_items"] {
        snap.add(conn, t, &format!("file_path IN ({files})"), &[]);
    }
}

/// A whole creator: its row, everything below it and what hangs on it.
fn snap_artist(conn: &rusqlite::Connection, artist_id: i64) -> history::Snapshot {
    let mut snap = history::Snapshot::default();
    snap.add(conn, "artists", &format!("id = {artist_id}"), &[]);
    snap.add(conn, "periods", &format!("artist_id = {artist_id}"), &[]);
    snap_rewards(
        conn,
        &mut snap,
        &format!("SELECT r.id FROM rewards r JOIN periods p ON p.id = r.period_id WHERE p.artist_id = {artist_id}"),
    );
    snap.add(conn, "reward_collabs", &format!("artist_id = {artist_id}"), &[]);
    for t in ["platform_no_dates", "applied_templates", "sd_year_rules", "custom_names", "custom_order"] {
        snap.add(conn, t, &format!("artist_id = {artist_id}"), &[]);
    }
    snap.add(conn, "roots", &format!("label = (SELECT name FROM artists WHERE id = {artist_id})"), &[]);
    snap
}

/* ---- history helpers ---------------------------------------------------- */

/// A folder path for the history, None for a placeholder (template / missing reward).
fn real_path(p: &str) -> Option<String> {
    (!p.contains('\u{1}')).then(|| p.to_string())
}

/// The creator and a short place of a period for the history ("Patreon › 2025-08").
fn period_place(conn: &rusqlite::Connection, period_id: i64) -> (Option<String>, Option<String>) {
    match db::period_scope(conn, period_id).ok().flatten() {
        Some((artist, platform, year, month, number)) => {
            let named = db::period_custom_label(conn, period_id).ok().flatten();
            let when = named.unwrap_or_else(|| match (number, year, month) {
                (Some(n), _, _) => indexer::fmt_number_label(n),
                (None, Some(y), Some(m)) => format!("{y}-{m:02}"),
                (None, Some(y), None) => y.to_string(),
                _ => "Misc".to_string(),
            });
            let platform = platform.unwrap_or_else(|| "Unsorted".to_string());
            (Some(artist), Some(format!("{platform} › {when}")))
        }
        None => (None, None),
    }
}

/// Creator + place of a reward, the place ending with the reward's title.
fn reward_place(conn: &rusqlite::Connection, reward_id: i64) -> (Option<String>, Option<String>) {
    match db::reward_scope(conn, reward_id).ok().flatten() {
        Some((title, _, period_id)) => {
            let (artist, place) = period_place(conn, period_id);
            (artist, Some(place.map(|p| format!("{p} › {title}")).unwrap_or(title)))
        }
        None => (None, None),
    }
}

/// Run a change of a mark (tier, extra, partial, status, notes, cover) and log each
/// thing's value before and after, so Ctrl+Z takes back exactly that. Things it didn't
/// change aren't logged. kind: "reward" | "period" | "artist" (see history::mark_value).
fn logged_marks<T>(
    conn: &rusqlite::Connection,
    kind: &'static str,
    field: &str,
    ids: &[i64],
    change: impl FnOnce() -> rusqlite::Result<T>,
) -> Result<T, String> {
    let before: Vec<(i64, String, String)> = ids
        .iter()
        .filter_map(|id| history::mark_value(conn, kind, *id, field).ok().flatten().map(|(n, v)| (*id, n, v)))
        .collect();
    let done = change().map_err(map_err)?;
    let items: Vec<history::Item> = before
        .into_iter()
        .filter_map(|(id, name, was)| {
            let now = history::mark_value(conn, kind, id, field).ok().flatten()?.1;
            (now != was).then(|| history::Item {
                name,
                id: Some(id),
                field: Some(field.to_string()),
                before: Some(was),
                after: Some(now),
                ..Default::default()
            })
        })
        .collect();
    if let Some(first) = items.first().and_then(|i| i.id) {
        let (artist, place) = match kind {
            "reward" => reward_place(conn, first),
            "period" => period_place(conn, first),
            _ => (items.first().map(|i| i.name.clone()), None),
        };
        // the place only for one thing, several may be all over
        let place = if items.len() == 1 { place } else { None };
        history::log(conn, history::Entry { action: "mark", kind, artist, place, files: history::Files::None, items });
    }
    Ok(done)
}

/// The rewards as history items (title + folder), read before they go.
fn reward_items(conn: &rusqlite::Connection, ids: &[i64]) -> Vec<history::Item> {
    ids.iter()
        .filter_map(|id| db::reward_scope(conn, *id).ok().flatten())
        .map(|(title, folder, _)| history::Item { name: title, from: real_path(&folder), ..Default::default() })
        .collect()
}

/// A file's name for the history.
fn file_name_of(p: &str) -> String {
    std::path::Path::new(p)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| p.to_string())
}

/// Move one file: rename, or a checked copy (same size) before the original is deleted.
/// A failed copy is taken back, the original stays.
fn move_file_checked(src: &std::path::Path, dest: &std::path::Path) -> bool {
    if std::fs::rename(src, dest).is_ok() {
        return true;
    }
    if transfer::copy_file_checked(src, dest).is_err() {
        return false;
    }
    if std::fs::remove_file(src).is_err() {
        // the original stays where it was (the caller keeps pointing at it)
        let _ = std::fs::remove_file(dest);
        return false;
    }
    true
}

/// A free file path in dir for name (no overwriting).
fn unique_dest(dir: &std::path::Path, name: &std::ffi::OsStr) -> std::path::PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let p = std::path::Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = p.extension().and_then(|s| s.to_str());
    let mut i = 2;
    loop {
        let fname = match ext {
            Some(e) => format!("{stem} ({i}).{e}"),
            None => format!("{stem} ({i})"),
        };
        let cand = dir.join(fname);
        if !cand.exists() {
            return cand;
        }
        i += 1;
    }
}

/// A free folder path in dir for name (adds " (2)" etc).
/// A reward named like a card or month of the year it goes into: its folder would be
/// that card's (a rescan mixes them), so it's refused.
fn name_taken_by_card(name: &str, what: &str) -> String {
    if db::real_month(what).is_some() {
        format!("“{name}” is the folder of the month {what} in this year. Pick another name.")
    } else {
        format!("“{name}” is the name of the card “{what}” here, they would share one folder. Pick another name.")
    }
}

/// Refuse a name that a reward right in a year (or Misc) can't have (see db::reserved_folder).
fn check_reward_name(conn: &rusqlite::Connection, period_id: i64, name: &str) -> Result<(), String> {
    match db::reserved_in_period(conn, period_id, name).map_err(map_err)? {
        Some(what) => Err(name_taken_by_card(name, &what)),
        None => Ok(()),
    }
}

/// A card or month about to be made or renamed: no reward right in that year may have its
/// folder there already (the rescan would pull it into the card).
fn check_card_free(
    conn: &rusqlite::Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: Option<i64>,
    name: &str,
) -> Result<(), String> {
    match db::year_reward_named(conn, artist_id, platform, year, name).map_err(map_err)? {
        Some(title) => Err(format!(
            "There is already a reward “{title}” with that folder name here. Rename it first or pick another name."
        )),
        None => Ok(()),
    }
}

fn unique_dir(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let mut i = 2;
    loop {
        let cand = dir.join(format!("{name} ({i})"));
        if !cand.exists() {
            return cand;
        }
        i += 1;
    }
}

/// What's needed to undo a folder this session made in the user's library.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Staged {
    /// files moved from the folder above, they go back and then the folder goes
    MovedFiles,
    /// an archive unpacked into a new folder, the folder just goes
    Unpacked,
}

/// Only these folders may ever be undone.
/// By path alone a folder we just made looks like one the user dropped, and "put
/// the files back" on the user's folder would empty it. So we only undo folders
/// we have on record.
static STAGED_HERE: std::sync::Mutex<Vec<(std::path::PathBuf, Staged)>> =
    std::sync::Mutex::new(Vec::new());

fn remember_staged(dir: &std::path::Path, kind: Staged) {
    if let Ok(mut v) = STAGED_HERE.lock() {
        v.push((dir.to_path_buf(), kind));
    }
}

/// The registered folder path is or is inside (an archive can be one level below).
fn staged_here(path: &std::path::Path) -> Option<(std::path::PathBuf, Staged)> {
    let v = STAGED_HERE.lock().ok()?;
    path.ancestors()
        .find_map(|a| v.iter().find(|(d, _)| d == a).cloned())
}

/// Remove the record once the folder is committed or undone.
fn forget_staged(path: &std::path::Path) {
    if let Ok(mut v) = STAGED_HERE.lock() {
        v.retain(|(d, _)| !path.starts_with(d) && !d.starts_with(path));
    }
}

/// Put one back.
fn undo_staged(dir: &std::path::Path, kind: Staged) {
    if kind == Staged::Unpacked {
        // the folder didn't exist before, the archive next to it was never touched
        let _ = std::fs::remove_dir_all(dir);
        return;
    }
    let Some(parent) = dir.parent() else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        // only files were moved in, anything else isn't ours
        if !p.is_file() {
            continue;
        }
        let Some(name) = p.file_name() else { continue };
        let _ = std::fs::rename(&p, unique_dest(parent, name));
    }
    // remove_dir so a folder that still has something stays
    let _ = std::fs::remove_dir(dir);
}

/// Is the managed collection in use? (the switch can be on without a folder)
///
/// Is the creator with this name in the graveyard?
fn artist_in_graveyard(conn: &rusqlite::Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT graveyard FROM artists WHERE name = ?1",
        rusqlite::params![name],
        |r| r.get::<_, i64>(0),
    )
    .map(|v| v != 0)
    .unwrap_or(false)
}

/// A creator's folder in the collection: <root>\MiColl\<name>, or
/// <root>\MiColl\🪦 Graveyard\<name> in the graveyard.
fn managed_artist_dir(
    conn: &rusqlite::Connection,
    collection_root: &str,
    name: &str,
) -> std::path::PathBuf {
    let mut dir = std::path::Path::new(collection_root).join("MiColl");
    if artist_in_graveyard(conn, name) {
        dir = dir.join(indexer::GRAVEYARD_DIR);
    }
    dir.join(sanitize_name(name))
}

/// Update all saved paths under old to new after a move (db::relink_folder: "Aurora"
/// doesn't also match "Aurora Vale"). sd_origin and the root rows aren't covered by it,
/// so they're here.
fn relink_dir(conn: &rusqlite::Connection, old: &str, new: &str) -> rusqlite::Result<()> {
    db::relink_folder(conn, old, new)?;
    for sep in ["\\", "/"] {
        let (o, n) = (format!("{old}{sep}"), format!("{new}{sep}"));
        conn.execute(
            "UPDATE rewards SET sd_origin = ?2 || substr(sd_origin, length(?1)+1) \
             WHERE substr(sd_origin,1,length(?1)) = ?1",
            rusqlite::params![o, n],
        )?;
        conn.execute(
            "UPDATE OR IGNORE roots SET path = ?2 || substr(path, length(?1)+1) \
             WHERE substr(path,1,length(?1)) = ?1",
            rusqlite::params![o, n],
        )?;
    }
    // the folder itself where it's saved as its own path
    conn.execute("UPDATE OR IGNORE roots SET path = ?2 WHERE path = ?1", rusqlite::params![old, new])?;
    Ok(())
}

fn managed_collection(conn: &rusqlite::Connection) -> bool {
    db::get_setting(conn, "managed_enabled").ok().flatten().as_deref() == Some("true")
        && db::get_setting(conn, "collection_root")
            .ok()
            .flatten()
            .is_some_and(|r| !r.trim().is_empty())
}

/// The one folder all dropped files came from, None if several.
fn common_parent(files: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    let mut it = files.iter().map(|f| f.parent());
    let first = it.next().flatten()?;
    it.all(|p| p == Some(first)).then(|| first.to_path_buf())
}

/// Put the dropped files into a new reward folder in the folder they came from.
/// All or nothing: if a file won't move, the moved ones go back and the folder is
/// removed (then the caller uses temp staging). None = didn't work, never half.
fn stage_beside_source(
    parent: &std::path::Path,
    reward: &str,
    files: &[std::path::PathBuf],
) -> Option<std::path::PathBuf> {
    let dir = unique_dir(parent, reward);
    std::fs::create_dir(&dir).ok()?;
    let mut moved: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
    for f in files {
        let Some(name) = f.file_name() else { continue };
        let dest = unique_dest(&dir, name);
        if std::fs::rename(f, &dest).is_err() {
            for (from, to) in moved.iter().rev() {
                let _ = std::fs::rename(to, from);
            }
            let _ = std::fs::remove_dir_all(&dir);
            return None;
        }
        moved.push((f.clone(), dest));
    }
    remember_staged(&dir, Staged::MovedFiles);
    Some(dir)
}

/// Move a folder, copy + delete across disks.
fn move_tree(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    // never move a folder into itself (the copy would recurse forever)
    if dst.starts_with(src) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "destination is the source folder or nested inside it",
        ));
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            // copy, check every file, and only then delete the source. Anything wrong
            // (a failed or short copy, a file added meanwhile) takes the copy back and
            // leaves the source as it is
            let copied =
                transfer::copy_tree_checked(src, dst, &|_| false).map_err(std::io::Error::other)?;
            if let Err(e) = transfer::all_arrived(src, &copied.arrived, &|_| false) {
                copied.undo();
                return Err(std::io::Error::other(e));
            }
            std::fs::remove_dir_all(src)
        }
    }
}

/// File size (bytes) + last modified (ms) for the viewer sort.
#[derive(serde::Serialize)]
struct MediaStat {
    path: String,
    size: u64,
    modified: i64,
}

/// Images, videos, other files and the size of what an import brings in (the line at the
/// bottom of the import review). One walk per folder, off the command thread.
#[tauri::command]
async fn import_stats(folders: Vec<String>) -> Result<indexer::ImportStats, String> {
    tauri::async_runtime::spawn_blocking(move || indexer::import_stats(&folders))
        .await
        .map_err(|e| e.to_string())
}

/// The review's preview of one reward folder: its pictures and videos (not the ones in
/// `skip`, subfolders that are rewards of their own), at most `limit`, and the total.
#[tauri::command]
async fn preview_media(folder: String, skip: Vec<String>, limit: usize) -> Result<(Vec<String>, usize), String> {
    tauri::async_runtime::spawn_blocking(move || indexer::preview_media(&folder, &skip, limit))
        .await
        .map_err(|e| e.to_string())
}

/// Stat files for the viewer's size/date sort. Missing files give zeros.
/// Only metadata, no decrypting (encrypted size keeps the order).
#[tauri::command]
fn media_stats(paths: Vec<String>) -> Vec<MediaStat> {
    paths
        .into_iter()
        .map(|p| {
            let md = std::fs::metadata(&p).ok();
            let size = md.as_ref().map(|m| m.len()).unwrap_or(0);
            let modified = md
                .as_ref()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            MediaStat { path: p, size, modified }
        })
        .collect()
}

/// One creator's size and last change. Done in the backend because a creator can
/// have thousands of files. Missing files (deleted or MiSD unplugged) are counted
/// as absent, not an error.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ArtistSize {
    bytes: u64,
    /// Files that were measured.
    files: u64,
    /// Files in the DB that couldn't be read right now.
    missing: u64,
    /// Newest modified time (epoch ms, 0 = nothing readable).
    modified: i64,
}

#[tauri::command]
async fn artist_size(db: State<'_, Db>, artist_id: i64) -> Result<ArtistSize, String> {
    let paths: Vec<String> = {
        let conn = db.conn();
        // only the creator's own rewards (see db::artist_own_image_paths)
        db::artist_own_image_paths(&conn, artist_id).map_err(map_err)?
    };
    // off the UI thread, one stat per file
    tauri::async_runtime::spawn_blocking(move || {
        let mut out = ArtistSize { bytes: 0, files: 0, missing: 0, modified: 0 };
        for p in paths {
            match std::fs::metadata(&p) {
                Ok(md) => {
                    out.bytes += md.len();
                    out.files += 1;
                    if let Some(t) = md
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64)
                    {
                        out.modified = out.modified.max(t);
                    }
                }
                Err(_) => out.missing += 1,
            }
        }
        out
    })
    .await
    .map_err(|e| e.to_string())
}

/// Every creator's size in one sweep (the "Size" sort). Same source as artist_size
/// so the sort and the details window agree. One stat per file, so only while
/// that sort is on.
///
/// One creator's size in the sweep.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ArtistBytes {
    artist_id: i64,
    bytes: u64,
    files: u64,
}

#[tauri::command]
async fn library_sizes(db: State<'_, Db>) -> Result<Vec<ArtistBytes>, String> {
    let paths: Vec<(i64, String)> = {
        let conn = db.conn();
        db::all_own_image_paths(&conn).map_err(map_err)?
    };
    tauri::async_runtime::spawn_blocking(move || {
        let mut by_artist: std::collections::HashMap<i64, ArtistBytes> =
            std::collections::HashMap::new();
        for (artist_id, p) in paths {
            let e = by_artist.entry(artist_id).or_insert(ArtistBytes {
                artist_id,
                bytes: 0,
                files: 0,
            });
            // unreadable files count as 0 (the creator stays in the sort)
            if let Ok(md) = std::fs::metadata(&p) {
                e.bytes += md.len();
                e.files += 1;
            }
        }
        by_artist.into_values().collect()
    })
    .await
    .map_err(|e| e.to_string())
}

/// Read the Windows file properties. Encrypted files have none.
#[tauri::command]
async fn read_file_props(path: String) -> Result<props::FileProps, String> {
    if crypto::file_is_encrypted(std::path::Path::new(&path)) {
        return Err("This file is encrypted — turn off encryption to view or edit its properties.".into());
    }
    tauri::async_runtime::spawn_blocking(move || props::read(&path))
        .await
        .map_err(|e| e.to_string())?
}

/// Write the Windows file properties into the file. Not for encrypted files.
#[tauri::command]
async fn write_file_props(path: String, data: props::FileProps) -> Result<(), String> {
    if crypto::file_is_encrypted(std::path::Path::new(&path)) {
        return Err("This file is encrypted — turn off encryption to edit its properties.".into());
    }
    tauri::async_runtime::spawn_blocking(move || props::write(&path, &data))
        .await
        .map_err(|e| e.to_string())?
}

/// One field across the selected files: how many have it and a sample value
/// (or "(multiple values)").
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FieldSummary {
    key: String,
    present: u32,
    sample: String,
}
/// Per file: which fields it has, unusual = notable metadata (camera/location/author).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FileMeta {
    path: String,
    name: String,
    unusual: bool,
    present: Vec<String>,
}
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MetaSummary {
    total: u32,
    encrypted: u32,
    fields: Vec<FieldSummary>,
    files: Vec<FileMeta>,
}

/// Read the metadata of many files for the "delete metadata" preview.
/// Files with notable metadata first.
#[tauri::command]
async fn summarize_file_props(paths: Vec<String>) -> Result<MetaSummary, String> {
    use std::collections::BTreeSet;
    tauri::async_runtime::spawn_blocking(move || {
        // fixed field order, the bool = notable
        let order: [(&str, bool); 10] = [
            ("title", false), ("subject", false), ("rating", false), ("tags", false),
            ("comments", false), ("authors", true), ("copyright", true), ("camera", true),
            ("dateTaken", true), ("gps", true),
        ];
        let mut counts = [0u32; 10];
        let mut value_sets: Vec<BTreeSet<String>> = (0..10).map(|_| BTreeSet::new()).collect();
        let mut files: Vec<FileMeta> = Vec::new();
        let mut encrypted = 0u32;
        let total = paths.len() as u32;
        for p in &paths {
            let path = std::path::Path::new(p);
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
            if crypto::file_is_encrypted(path) {
                encrypted += 1;
                continue;
            }
            let Ok(m) = props::read_all(p) else { continue };
            let camera = format!("{} {}", m.camera_maker, m.camera_model).trim().to_string();
            let vals: [String; 10] = [
                m.title,
                m.subject,
                if m.rating > 0 { format!("{}\u{2605}", m.rating) } else { String::new() },
                m.tags.join(", "),
                m.comments,
                m.authors,
                m.copyright,
                camera,
                m.date_taken,
                m.gps,
            ];
            let mut present: Vec<String> = Vec::new();
            let mut unusual = false;
            for i in 0..10 {
                if !vals[i].is_empty() {
                    counts[i] += 1;
                    value_sets[i].insert(vals[i].clone());
                    present.push(order[i].0.to_string());
                    if order[i].1 {
                        unusual = true;
                    }
                }
            }
            files.push(FileMeta { path: p.clone(), name, unusual, present });
        }
        let fields: Vec<FieldSummary> = (0..10)
            .map(|i| FieldSummary {
                key: order[i].0.to_string(),
                present: counts[i],
                sample: match value_sets[i].len() {
                    0 => String::new(),
                    1 => value_sets[i].iter().next().cloned().unwrap_or_default(),
                    _ => "(multiple values)".to_string(),
                },
            })
            .collect();
        // notable first, then most fields, then name
        files.sort_by(|a, b| {
            b.unusual
                .cmp(&a.unusual)
                .then(b.present.len().cmp(&a.present.len()))
                .then(a.name.cmp(&b.name))
        });
        MetaSummary { total, encrypted, fields, files }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Delete the chosen metadata fields from many files. Encrypted files are skipped.
/// Returns how many were cleared.
#[tauri::command]
async fn clear_file_props(paths: Vec<String>, fields: props::PropFields) -> Result<u32, String> {
    let _work = busy::hold("clearing file properties");
    tauri::async_runtime::spawn_blocking(move || {
        let mut cleared = 0u32;
        for p in &paths {
            if crypto::file_is_encrypted(std::path::Path::new(p)) {
                continue;
            }
            if props::clear(p, &fields).is_ok() {
                cleared += 1;
            }
        }
        cleared
    })
    .await
    .map_err(|e| e.to_string())
}

/// ---- library health / re-linking ----

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthArtist {
    id: String,
    name: String,
    missing: u32,
}
/// A folder that's gone (the top missing folder of broken paths). count = files under it.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct BrokenRoot {
    path: String,
    count: u32,
}
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthReport {
    checked: u32,
    missing: u32,
    /// Files of MiSD rewards that can't be reached (disk unplugged, not lost).
    sd_offline: u32,
    artists: Vec<HealthArtist>,
    broken_roots: Vec<BrokenRoot>,
    /// Collab links whose folder is gone (renamed outside MiColl).
    broken_collabs: Vec<db::BrokenCollab>,
    /// MiSD backup folders nothing points to anymore. Only listed, never removed.
    orphan_backups: Vec<String>,
    /// Rewards whose folder isn't a folder of their own (a month's, a year's or a
    /// creator's folder, or a path with "." / ".."): deleting or moving one would take
    /// more with it. Only listed, never changed.
    misplaced: Vec<MisplacedReward>,
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct MisplacedReward {
    id: String,
    title: String,
    artist: String,
    folder_path: String,
}

/// The rewards whose folder isn't their own (see HealthReport::misplaced):
/// - a "." or ".." in the path;
/// - it holds rewards of other months (it's a year's, a platform's or a creator's folder);
/// - it's the month's own folder, rebuilt from the collection (not a reward made of the
///   loose files right in the month folder, those are is_root).
fn misplaced_rewards(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<MisplacedReward>> {
    let key = |p: &str| p.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let mut stmt = conn.prepare(
        "SELECT r.id, r.title, r.folder_path, r.period_id, r.is_root, a.name
         FROM rewards r JOIN periods p ON p.id = r.period_id JOIN artists a ON a.id = p.artist_id",
    )?;
    let rows: Vec<(i64, String, String, i64, bool, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, i64>(4)? != 0, r.get(5)?)))?
        .collect::<rusqlite::Result<_>>()?;
    // the real folders only (a template placeholder isn't one), by key
    let real = |f: &str| !f.contains('\u{1}') && !f.is_empty();
    let keys: std::collections::BTreeMap<String, i64> =
        rows.iter().filter(|r| real(&r.2)).map(|r| (key(&r.2), r.3)).collect();
    let mut out = Vec::new();
    for (id, title, folder, period, is_root, artist) in &rows {
        if !real(folder) {
            continue;
        }
        let k = key(folder);
        let dots = std::path::Path::new(folder)
            .components()
            .any(|c| matches!(c, std::path::Component::CurDir | std::path::Component::ParentDir));
        let below = format!("{k}\\");
        let holds_others = keys.range(below.clone()..).take_while(|(o, _)| o.starts_with(&below)).any(|(_, p)| p != period);
        let is_month = !is_root
            && db::period_scope(conn, *period).ok().flatten().is_some_and(|(a, pl, y, m, n)| {
                y.is_some() && managed_month_dir(conn, &a, pl.as_deref(), y, m, n).is_some_and(|d| key(&d.to_string_lossy()) == k)
            });
        if dots || holds_others || is_month {
            out.push(MisplacedReward { id: id.to_string(), title: title.clone(), artist: artist.clone(), folder_path: folder.clone() });
        }
    }
    Ok(out)
}

/// The top missing FOLDER of path (the folder or drive that's gone).
/// None if all folders exist and only the file is gone (that's for Prune).
fn broken_root(path: &str) -> Option<std::path::PathBuf> {
    // parent folders without the file, from the root down
    let mut anc: Vec<&std::path::Path> = std::path::Path::new(path).ancestors().skip(1).collect();
    anc.reverse();
    anc.into_iter().find(|a| !a.exists()).map(|a| a.to_path_buf())
}

/// Check every image for a missing file: totals, per artist, and the broken root folders.
#[tauri::command]
async fn library_health(db: State<'_, Db>) -> Result<HealthReport, String> {
    let _work = busy::hold("checking the library");
    let (rows, sd_paths, broken_collabs, orphan_backups, misplaced) = {
        let conn = db.conn();
        (
            db::images_with_artist(&conn).map_err(map_err)?,
            sd::sd_image_paths(&conn).map_err(map_err)?,
            db::broken_collabs(&conn).map_err(map_err)?,
            sd::orphan_backups(&conn).unwrap_or_default(),
            misplaced_rewards(&conn).map_err(map_err)?,
        )
    };
    tauri::async_runtime::spawn_blocking(move || {
        use std::collections::HashMap;
        let checked = rows.len() as u32;
        let mut missing = 0u32;
        let mut sd_offline = 0u32;
        let mut per_artist: HashMap<i64, (String, u32)> = HashMap::new();
        let mut roots: HashMap<String, u32> = HashMap::new();
        for (aid, name, path) in &rows {
            if std::path::Path::new(path).exists() {
                continue;
            }
            // an unreachable MiSD file = unplugged, not damage
            if sd_paths.contains(path) {
                sd_offline += 1;
                continue;
            }
            missing += 1;
            let e = per_artist.entry(*aid).or_insert((name.clone(), 0));
            e.1 += 1;
            if let Some(root) = broken_root(path) {
                *roots.entry(root.to_string_lossy().into_owned()).or_insert(0) += 1;
            }
        }
        let mut artists: Vec<HealthArtist> = per_artist
            .into_iter()
            .map(|(id, (name, missing))| HealthArtist { id: id.to_string(), name, missing })
            .collect();
        artists.sort_by(|a, b| b.missing.cmp(&a.missing).then(a.name.cmp(&b.name)));
        let mut broken_roots: Vec<BrokenRoot> =
            roots.into_iter().map(|(path, count)| BrokenRoot { path, count }).collect();
        broken_roots.sort_by(|a, b| b.count.cmp(&a.count).then(a.path.cmp(&b.path)));
        HealthReport {
            checked,
            missing,
            sd_offline,
            artists,
            broken_roots,
            broken_collabs,
            orphan_backups,
            misplaced,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Re-link a moved folder: replace oldPrefix with newPrefix in all paths and allow
/// the new location. Returns how many images changed.
#[tauri::command]
fn relink_library(
    app: AppHandle,
    db: State<Db>,
    old_prefix: String,
    new_prefix: String,
) -> Result<u32, String> {
    let conn = db.conn();
    let n = db::relink_prefix(&conn, &old_prefix, &new_prefix).map_err(map_err)?;
    let _ = db::add_root(&conn, &new_prefix, None, None);
    allow_asset_dir(&app, &new_prefix);
    Ok(n)
}

/// Remove image rows whose file is really gone (after the user confirmed).
/// Rewards and artists stay. MiSD rewards are always excluded.
#[tauri::command]
async fn prune_missing(db: State<'_, Db>) -> Result<u32, String> {
    let rows = {
        let conn = db.conn();
        sd::image_id_paths_excluding_sd(&conn).map_err(map_err)?
    };
    let missing_ids: Vec<i64> = tauri::async_runtime::spawn_blocking(move || {
        rows.into_iter()
            .filter(|(_, p)| !std::path::Path::new(p).exists())
            .map(|(id, _)| id)
            .collect()
    })
    .await
    .map_err(|e| e.to_string())?;
    let conn = db.conn();
    db::delete_images_by_ids(&conn, &missing_ids).map_err(map_err)
}

/// Result of a fill: copied, skipped (user chose skip) and failed files.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FillReport {
    added: u32,
    skipped: u32,
    failed: u32,
    /// Only for move_sources: sources that stayed (the recycle bin refused, or something
    /// in them wasn't copied). The copy worked, it's a leftover, but the user should know.
    kept_sources: Vec<String>,
    /// Every file arrived and was checked (nothing skipped, failed or unreadable). Only
    /// then may a source go, also the archive the frontend unpacked.
    all_arrived: bool,
    /// Cancelled by the user: the copies were taken back, nothing was indexed or removed.
    cancelled: bool,
}

/// An incoming file that would overwrite an existing one. rel = path inside the
/// reward folder (forward slashes, the key for the answer), name = file name.
#[derive(serde::Serialize)]
struct FillConflict {
    rel: String,
    name: String,
}

/// Folders of other rewards inside this one's (the loose files of a month are a reward
/// with the month folder, its neighbours are in there too).
fn nested_rewards(conn: &rusqlite::Connection, reward_id: i64, dir: &std::path::Path) -> Result<Vec<String>, String> {
    let mut q = conn.prepare("SELECT folder_path FROM rewards WHERE id <> ?1").map_err(map_err)?;
    let rows = q.query_map([reward_id], |r| r.get::<_, String>(0)).map_err(map_err)?;
    Ok(rows
        .flatten()
        .filter(|f| {
            let p = std::path::Path::new(f);
            p != dir && p.starts_with(dir)
        })
        .collect())
}

/// Dry run result: which files clash. Empty = no prompt needed.
#[derive(serde::Serialize)]
struct FillPlan {
    conflicts: Vec<FillConflict>,
}

/// Turn the picked sources into (source file, destination path in the reward) pairs.
/// Files -> their name, folders keep their sub-paths. A folder listed in keep also keeps
/// its own name (it lands as a subfolder of the reward, like a copy in Explorer), any
/// other folder only brings its contents. Same layout as fill_reward writes.
/// Also returns how many entries couldn't be read (a folder without access, a missing
/// path, a link): they count as failed, so their source is never deleted.
fn collect_fill_items(
    paths: &[String],
    keep: &[String],
) -> (Vec<(std::path::PathBuf, std::path::PathBuf)>, u32) {
    let mut out = Vec::new();
    let mut unreadable = 0u32;
    for p in paths {
        let src = std::path::Path::new(p);
        if src.is_file() {
            match src.file_name() {
                Some(name) => out.push((src.to_path_buf(), std::path::PathBuf::from(name))),
                None => unreadable += 1,
            }
        } else if src.is_dir() {
            let prefix = keep
                .iter()
                .any(|k| k == p)
                .then(|| src.file_name().map(std::path::PathBuf::from))
                .flatten()
                .unwrap_or_default();
            for entry in walkdir::WalkDir::new(src) {
                let Ok(entry) = entry else {
                    unreadable += 1;
                    continue;
                };
                if entry.file_type().is_dir() {
                    continue;
                }
                match entry.path().strip_prefix(src) {
                    Ok(rel) if entry.file_type().is_file() => {
                        out.push((entry.path().to_path_buf(), prefix.join(rel)))
                    }
                    _ => unreadable += 1,
                }
            }
        } else {
            unreadable += 1;
        }
    }
    (out, unreadable)
}

/// Stable key for a relative path (forward slashes).
fn rel_key(rel: &std::path::Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// The real folder a fill writes into (existing, or the managed month/title path).
/// Doesn't create anything.
fn fill_target(conn: &rusqlite::Connection, reward_id: i64) -> Result<std::path::PathBuf, String> {
    let (title, folder_path, period_id) = db::reward_scope(conn, reward_id)
        .map_err(map_err)?
        .ok_or_else(|| "Reward not found".to_string())?;
    let existing = std::path::Path::new(&folder_path);
    if !folder_path.contains('\u{1}') && existing.is_dir() {
        return Ok(existing.to_path_buf());
    }
    let (artist, platform, year, month, number) = db::period_scope(conn, period_id)
        .map_err(map_err)?
        .ok_or_else(|| "Period not found".to_string())?;
    let month_dir = managed_month_dir(conn, &artist, platform.as_deref(), year, month, number)
        .ok_or_else(|| {
            "No managed collection is set — choose one in Settings to add content.".to_string()
        })?;
    Ok(month_dir.join(sanitize_name(&title)))
}

/// Where in the reward the files go: `into` is the full path of one of its folders (a drop
/// on that folder in the viewer), None = the reward itself. Returns the path inside the
/// reward; anything that isn't an existing folder in it is refused.
fn fill_subfolder(target: &std::path::Path, into: Option<&str>) -> Result<std::path::PathBuf, String> {
    let Some(into) = into else { return Ok(std::path::PathBuf::new()) };
    let into = std::path::Path::new(into);
    let gone = || format!("This folder isn't in the reward anymore: {}", into.display());
    let mut rest = into.components();
    for t in target.components() {
        // Windows paths: upper and lower case are the same folder
        let same = rest
            .next()
            .is_some_and(|c| c.as_os_str().to_string_lossy().to_lowercase() == t.as_os_str().to_string_lossy().to_lowercase());
        if !same {
            return Err(gone());
        }
    }
    let sub = rest.as_path().to_path_buf();
    if !sub.components().all(|c| matches!(c, std::path::Component::Normal(_))) || !target.join(&sub).is_dir() {
        return Err(gone());
    }
    Ok(sub)
}

/// Dry run: which files would overwrite existing ones, so the UI can ask.
#[tauri::command]
fn fill_reward_plan(
    db: State<Db>,
    reward_id: i64,
    paths: Vec<String>,
    keep_folders: Option<Vec<String>>,
    into: Option<String>,
) -> Result<FillPlan, String> {
    let target = {
        let conn = db.conn();
        fill_target(&conn, reward_id)?
    };
    let sub = fill_subfolder(&target, into.as_deref())?;
    let mut conflicts = Vec::new();
    for (_src, rel) in collect_fill_items(&paths, &keep_folders.unwrap_or_default()).0 {
        let rel = sub.join(rel);
        if target.join(&rel).exists() {
            conflicts.push(FillConflict {
                rel: rel_key(&rel),
                name: rel
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| rel_key(&rel)),
            });
        }
    }
    Ok(FillPlan { conflicts })
}

/// Fill jobs the user cancelled (job ids). The copy loop checks it before every file.
static FILL_CANCELS: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

fn fill_cancelled(job: Option<u64>) -> bool {
    job.is_some_and(|j| FILL_CANCELS.lock().map(|c| c.contains(&j)).unwrap_or(false))
}

/// The files a cancelled fill made (deepest folders after them), and its folder when the
/// fill made that too.
fn take_back_fill(created: &[std::path::PathBuf], target: &std::path::Path, made_target: bool) {
    for f in created.iter().rev() {
        let _ = std::fs::remove_file(f);
    }
    // folders this run made, deepest first; remove_dir keeps any with a file
    let mut dirs: Vec<std::path::PathBuf> = created.iter().filter_map(|f| f.parent().map(|p| p.to_path_buf())).collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    dirs.dedup();
    for d in dirs {
        if d != target && d.starts_with(target) {
            let _ = std::fs::remove_dir(&d);
        }
    }
    if made_target {
        let _ = std::fs::remove_dir(target);
    }
}

/// How often a copy says how far it is.
const COPY_TICK: std::time::Duration = std::time::Duration::from_millis(120);

/// Stop a running fill_reward (the X on its progress toast). What it copied so far is
/// taken back, the sources aren't touched.
#[tauri::command]
fn cancel_fill(job: u64) {
    if let Ok(mut c) = FILL_CANCELS.lock() {
        if !c.contains(&job) {
            c.push(job);
        }
    }
}

/// Fill a (missing) reward: copy the files into its month folder, index them -> owned.
#[tauri::command]
async fn fill_reward(
    app: AppHandle,
    db: State<'_, Db>,
    dek: State<'_, DekState>,
    reward_id: i64,
    paths: Vec<String>,
    // choice per clash by rel: "replace", "rename" or "skip". Not listed = copied,
    // an unknown clash defaults to "rename"
    resolutions: Option<std::collections::HashMap<String, String>>,
    // move the sources to the recycle bin after everything arrived (import merge answer)
    move_sources: Option<bool>,
    // tags the "fill-progress" events so the UI's progress toast knows they're its own
    job: Option<u64>,
    // dropped folders that land as a subfolder (with their name), see collect_fill_items
    keep_folders: Option<Vec<String>>,
    // a folder of the reward the files go into (full path), None = the reward itself
    into: Option<String>,
) -> Result<FillReport, String> {
    let _work = busy::hold("adding files");
    let key = session_key(&dek);
    // the real target folder
    let target: std::path::PathBuf = {
        let conn = db.conn();
        fill_target(&conn, reward_id)?
    };
    let sub = fill_subfolder(&target, into.as_deref())?;

    // copy off the main thread, count ok/failed
    let target2 = target.clone();
    let resolutions = resolutions.unwrap_or_default();
    let consume = move_sources == Some(true);
    let sources = paths.clone();
    // phase "copy" counts bytes, "encrypt" files, "index" has no count
    let progress = {
        let app = app.clone();
        move |phase: &str, done: u64, total: u64| {
            busy::progress("fill-progress", done, total);
            let _ = app.emit(
                "fill-progress",
                serde_json::json!({ "job": job, "phase": phase, "done": done, "total": total }),
            );
        }
    };
    let (added, skipped, failed, arrived, cancelled) = tauri::async_runtime::spawn_blocking(
        move || -> Result<(u32, u32, u32, transfer::Arrived, bool), String> {
            let (mut items, unreadable) = collect_fill_items(&paths, &keep_folders.unwrap_or_default());
            for (_, rel) in &mut items {
                *rel = sub.join(&*rel);
            }
            // the drive has room for it (a replaced file is there twice until it's whole)
            let mut plan = space::Plan::default();
            plan.write(
                &target2,
                items
                    .iter()
                    .filter(|(_, rel)| resolutions.get(&rel_key(rel)).map(String::as_str) != Some("skip"))
                    .map(|(src, _)| std::fs::metadata(src).map(|m| m.len()).unwrap_or(0)),
            );
            if key.is_some() {
                plan.encrypted();
            }
            plan.fits(space::KEEP_FREE)?;
            // the folder may be new (a missing reward): a cancel removes it again if empty
            let made_target = !target2.exists();
            std::fs::create_dir_all(&target2).map_err(map_err)?;
            let mut added = 0u32;
            let mut skipped = 0u32;
            let mut failed = unreadable;
            // every source file that was copied and checked at the destination
            let mut arrived = transfer::Arrived::new();
            // what this run wrote: two sources with the same name never replace each other
            let mut written = std::collections::HashSet::new();
            let sizes: Vec<u64> = items
                .iter()
                .map(|(src, _)| std::fs::metadata(src).map(|m| m.len()).unwrap_or(0))
                .collect();
            let total: u64 = sizes.iter().sum();
            let mut done = 0u64;
            progress("copy", 0, total);
            // new files this run made (a cancel removes exactly these)
            let mut created: Vec<std::path::PathBuf> = Vec::new();
            for ((src, rel), size) in items.into_iter().zip(sizes) {
                if fill_cancelled(job) {
                    take_back_fill(&created, &target2, made_target);
                    return Ok((0, 0, 0, transfer::Arrived::new(), true));
                }
                progress("copy", done, total);
                // the bar moves inside a big file too; the X stops it in the middle
                let base = done;
                let mut said = std::time::Instant::now();
                let mut tick = |n: u64| {
                    if said.elapsed() >= COPY_TICK {
                        said = std::time::Instant::now();
                        progress("copy", base + n, total);
                    }
                    !fill_cancelled(job)
                };
                // counted when the file is through, whatever happened to it
                done += size;
                let dest = target2.join(&rel);
                let parent = dest.parent().unwrap_or(&target2).to_path_buf();
                let _ = std::fs::create_dir_all(&parent);
                let choice = if written.contains(&dest) {
                    "rename"
                } else if dest.exists() {
                    // "rename" (or unknown): never overwrite
                    resolutions.get(&rel_key(&rel)).map(String::as_str).unwrap_or("rename")
                } else {
                    "new"
                };
                // each copy is checked (same size as the source) or taken back
                let res = match choice {
                    "skip" => {
                        skipped += 1;
                        continue;
                    }
                    "new" => transfer::copy_file_checked_with(&src, &dest, &mut tick).map(|n| (n, dest.clone())),
                    "replace" => transfer::replace_file_checked_with(&src, &dest, &mut tick).map(|n| (n, dest.clone())),
                    _ => {
                        let name = dest.file_name().unwrap_or(rel.as_os_str());
                        let uniq = unique_dest(&parent, name);
                        transfer::copy_file_checked_with(&src, &uniq, &mut tick).map(|n| (n, uniq))
                    }
                };
                match res {
                    Ok((n, at)) => {
                        added += 1;
                        arrived.insert(src, n);
                        // a replaced file isn't ours to remove on cancel, a new one is
                        if choice != "replace" {
                            created.push(at.clone());
                        }
                        written.insert(at);
                    }
                    Err(e) if e == transfer::CANCELLED => {
                        take_back_fill(&created, &target2, made_target);
                        return Ok((0, 0, 0, transfer::Arrived::new(), true));
                    }
                    Err(_) => failed += 1,
                }
            }
            progress("copy", total, total);
            // encrypt the new files if encryption is on and unlocked
            if let Some(k) = key {
                let dek = crypto::Dek::from_bytes(k);
                let files: Vec<std::path::PathBuf> = walkdir::WalkDir::new(&target2)
                    .into_iter()
                    .flatten()
                    .filter(|e| e.file_type().is_file())
                    .map(|e| e.into_path())
                    .collect();
                let n = files.len() as u64;
                for (i, p) in files.iter().enumerate() {
                    progress("encrypt", i as u64, n);
                    let _ = crypto::encrypt_file_in_place(&dek, p);
                }
            }
            progress("index", 0, 0);
            Ok((added, skipped, failed, arrived, false))
        },
    )
    .await
    .map_err(|e| e.to_string())??;
    if let (Some(j), Ok(mut c)) = (job, FILL_CANCELS.lock()) {
        c.retain(|x| *x != j);
    }
    if cancelled {
        return Ok(FillReport {
            added: 0,
            skipped: 0,
            failed: 0,
            kept_sources: Vec::new(),
            all_arrived: false,
            cancelled: true,
        });
    }

    // index the folder and attach it to the reward
    let (mut images, mut cover) = indexer::collect_reward_images(&target);
    if images.is_empty() {
        return Err("No images or videos were found in the chosen files.".to_string());
    }
    let conn = db.conn();
    // the loose files of a month: the rewards in that folder keep their own files
    let nested = nested_rewards(&conn, reward_id, &target)?;
    if !nested.is_empty() {
        let own = |abs: &str| !nested.iter().any(|n| std::path::Path::new(abs).starts_with(n));
        images.retain(|(abs, _)| own(abs));
        cover = cover.filter(|c| own(c));
    }
    db::set_reward_content(&conn, reward_id, &target.to_string_lossy(), cover.as_deref(), &images)
        .map_err(map_err)?;
    if let Ok(Some((_, _, period_id))) = db::reward_scope(&conn, reward_id) {
        if let Ok(Some((artist, _, _, _, _))) = db::period_scope(&conn, period_id) {
            let _ = db::touch_artist_by_name(&conn, &artist);
        }
    }
    drop(conn);

    // delete the sources last, only if every file arrived and is indexed. A skip, a
    // failure or an unreadable file means the source still has something, so it stays
    let all_arrived = skipped == 0 && failed == 0;
    let mut kept_sources = Vec::new();
    // sources that went to the Recycle Bin, for the history
    let mut trashed: Vec<history::Item> = Vec::new();
    if consume && all_arrived {
        // an archive's unpack folder is a temp copy, the frontend deletes it
        let unpacked = app_cache(&app).ok().map(|c| c.join("extracted"));
        for p in &sources {
            let src = std::path::Path::new(p);
            if !src.exists() || unpacked.as_ref().is_some_and(|u| src.starts_with(u)) {
                continue;
            }
            // look once more: everything in it must be a file that arrived, unchanged
            // (one added while copying keeps the whole source)
            let check = if src.is_file() {
                match arrived.get(src) {
                    Some(&n) if std::fs::metadata(src).map(|m| m.len()).ok() == Some(n) => Ok(()),
                    _ => Err(format!("{} changed while it was copied", src.display())),
                }
            } else {
                transfer::all_arrived(src, &arrived, &|_| false)
            };
            if let Err(e) = check {
                kept_sources.push(e);
                continue;
            }
            match trash_dir(src) {
                Some(msg) => kept_sources.push(msg),
                None => trashed.push(history::Item::at(file_name_of(p), p.clone())),
            }
        }
    }
    if !trashed.is_empty() {
        let conn = db.conn();
        let (artist, place) = reward_place(&conn, reward_id);
        history::log(
            &conn,
            history::Entry { action: "trash", kind: "source", artist, place, files: history::Files::Trash, items: trashed },
        );
    }

    allow_asset_dir(&app, &target.to_string_lossy());
    Ok(FillReport { added, skipped, failed, kept_sources, all_arrived, cancelled: false })
}

/// Create an empty reward folder in a period ("New folder"). Returns the reward id.
#[tauri::command]
fn create_reward(app: AppHandle, db: State<Db>, period_id: i64, name: String) -> Result<i64, String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Please enter a folder name.".to_string());
    }
    let conn = db.conn();
    check_reward_name(&conn, period_id, &name)?;
    let dir = period_month_dir(&conn, period_id).ok_or_else(|| {
        "Couldn't locate this month's folder — set a managed collection in Settings.".to_string()
    })?;
    let folder = unique_dir(&dir, &sanitize_name(&name));
    std::fs::create_dir_all(&folder).map_err(map_err)?;
    let id = db::insert_empty_reward(&conn, period_id, &name, &folder.to_string_lossy())
        .map_err(map_err)?;
    drop(conn);
    allow_asset_dir(&app, &folder.to_string_lossy());
    Ok(id)
}

/// Add a "missing" placeholder card (no folder on disk, a fake key like templates use).
/// It becomes a real folder when files are added. Returns the reward id.
#[tauri::command]
fn create_missing_reward(db: State<Db>, period_id: i64, name: String) -> Result<i64, String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Please enter a name.".to_string());
    }
    let conn = db.conn();
    // its files get a folder of that name later
    check_reward_name(&conn, period_id, &name)?;
    let (artist, platform, year, month, number) = db::period_scope(&conn, period_id)
        .map_err(map_err)?
        .ok_or_else(|| "Period not found".to_string())?;
    let key = indexer::period_key(&artist, platform.as_deref(), year, month, number);
    let folder_path = format!("{key}\u{1}{}", indexer::norm_title(&name));
    db::insert_missing_reward(&conn, period_id, &name, None, &folder_path).map_err(map_err)?;
    let id: i64 = conn
        .query_row(
            "SELECT id FROM rewards WHERE folder_path = ?1",
            rusqlite::params![folder_path],
            |r| r.get(0),
        )
        .map_err(map_err)?;
    Ok(id)
}

/// Find or create the period for platform/year/month (or drop) and return its id.
/// Lets "Move to..." target a period that doesn't exist yet. The folder is made by the
/// move.
#[tauri::command]
fn ensure_period(
    db: State<Db>,
    artist_id: i64,
    platform: Option<String>,
    year: Option<i64>,
    month: Option<i64>,
    number: Option<i64>,
) -> Result<i64, String> {
    let conn = db.conn();
    ensure_period_in(&conn, artist_id, platform.as_deref(), year, month, number)
}

/// ensure_period on a held connection.
fn ensure_period_in(
    conn: &rusqlite::Connection,
    artist_id: i64,
    platform: Option<&str>,
    year: Option<i64>,
    month: Option<i64>,
    number: Option<i64>,
) -> Result<i64, String> {
    let (artist, _no_dates) = db::artist_info(conn, artist_id)
        .map_err(map_err)?
        .ok_or_else(|| "Artist not found.".to_string())?;
    if let Some(p) = platform {
        db::check_new_platform(conn, Some(artist_id), p)?;
    }
    let key = indexer::period_key(&artist, platform, year, month, number);
    if let Some(id) = db::period_id_by_key(conn, &key).map_err(map_err)? {
        return Ok(id); // already exists — reuse it
    }
    // drop number -> "#N", no year -> "Misc"
    let label = match (number, year) {
        (Some(n), _) => indexer::fmt_number_label(n),
        (None, Some(y)) => db::custom_label(conn, artist_id, platform, y, month)
            .map_err(map_err)?
            .unwrap_or_else(|| indexer::fmt_label(y, month)),
        (None, None) => db::misc_label(conn, artist_id, platform, month).map_err(map_err)?,
    };
    indexer::upsert_period(conn, artist_id, platform, year, month, number, &label, &key, platform.is_none())
        .map_err(map_err)
}

/// ensure_period with the custom style's names. No year = the "Misc" bucket.
#[tauri::command]
fn ensure_custom_period(
    db: State<Db>,
    artist_id: i64,
    platform: Option<String>,
    year_name: Option<String>,
    month_name: Option<String>,
) -> Result<i64, String> {
    let conn = db.conn();
    let plat = platform.as_deref();
    if let Some(p) = plat {
        db::check_new_platform(&conn, Some(artist_id), p)?;
    }
    let year = indexer::custom_word(year_name.as_deref())
        .map(|n| db::custom_year(&conn, artist_id, plat, &n))
        .transpose()
        .map_err(map_err)?;
    let month = match (year, indexer::custom_word(month_name.as_deref())) {
        (Some(y), Some(n)) => {
            // a new month: no reward right in the year may have that folder already
            if db::custom_month_known(&conn, artist_id, plat, y, &n).map_err(map_err)?.is_none() {
                check_card_free(&conn, artist_id, plat, Some(y), &n)?;
            }
            Some(db::custom_month(&conn, artist_id, plat, y, &n).map_err(map_err)?)
        }
        _ => None,
    };
    ensure_period_in(&conn, artist_id, plat, year, month, None)
}

/// Save the order custom years (year None) or a year's cards were dragged into.
#[tauri::command]
fn reorder_custom(
    db: State<Db>,
    artist_id: i64,
    platform: Option<String>,
    year: Option<i64>,
    order: Vec<i64>,
) -> Result<(), String> {
    let conn = db.conn();
    db::set_custom_order(&conn, artist_id, platform.as_deref(), year, &order).map_err(map_err)?;
    let _ = db::checkpoint(&conn);
    Ok(())
}

/// Rename a custom year, or with month one of its cards. The folder follows.
#[tauri::command]
fn rename_custom_period(
    app: AppHandle,
    db: State<Db>,
    artist_id: i64,
    platform: Option<String>,
    year: i64,
    month: Option<i64>,
    name: String,
) -> Result<(), String> {
    let conn = db.conn();
    let plat = platform.as_deref();
    let Some(new) = indexer::custom_word(Some(&name)) else {
        return Err("Enter a name (not “Misc”).".into());
    };
    // the next scan would read these as a real year or month
    let date_like = match month {
        Some(_) => db::real_month(&new).is_some(),
        None => db::real_year(&new).is_some(),
    };
    if date_like {
        return Err(format!("“{new}” looks like a date, pick another name."));
    }
    let (artist, _) = db::artist_info(&conn, artist_id).map_err(map_err)?.ok_or("Creator not found.")?;
    // a monthly platform's named card has to fit on the card
    if month.is_some() && db::named_cards_artist(&conn, &artist, plat).map_err(map_err)?.is_some() {
        check_card_name(&new)?;
    }
    // a card in Misc: its names are under db::MISC_CARD_YEAR, its folder in "Misc"
    if year == db::MISC_CARD_YEAR && month.is_none() {
        return Err("Misc can’t be renamed.".into());
    }
    let year_dir = if year == db::MISC_CARD_YEAR {
        "Misc".to_string()
    } else {
        db::custom_name(&conn, artist_id, plat, year, 0)
            .map_err(map_err)?
            .unwrap_or_else(|| year.to_string())
    };
    let old = match month {
        None => year_dir.clone(),
        Some(m) => db::custom_name(&conn, artist_id, plat, year, m)
            .map_err(map_err)?
            .unwrap_or_else(|| format!("{m:02}")),
    };
    if old == new {
        return Ok(());
    }
    let taken = match month {
        None => db::custom_year_known(&conn, artist_id, plat, &new),
        Some(_) => db::custom_month_known(&conn, artist_id, plat, year, &new),
    }
    .map_err(map_err)?;
    if taken.is_some_and(|n| n != month.unwrap_or(year)) {
        return Err(format!("“{new}” already exists."));
    }
    // a card's new name: no reward right in its year (or Misc) may have that folder
    if month.is_some() && db::folder_key(&new) != db::folder_key(&old) {
        let in_year = (year != db::MISC_CARD_YEAR).then_some(year);
        check_card_free(&conn, artist_id, plat, in_year, &new)?;
    }

    // the folder first, a failed move leaves the name as it was
    if let Some(dir) = artist_dir_on_disk(&conn, artist_id, &artist) {
        let mut old_dir = dir.join(organize::sanitize(plat.unwrap_or("Unsorted"))).join(organize::sanitize(&year_dir));
        if month.is_some() {
            old_dir = old_dir.join(organize::sanitize(&old));
        }
        if old_dir.is_dir() {
            let new_dir = old_dir.with_file_name(&new);
            let old_s = old_dir.to_string_lossy().to_string();
            let new_s = new_dir.to_string_lossy().to_string();
            // case-only rename is the same folder on Windows, that's fine
            let case_only = old_s.to_lowercase() == new_s.to_lowercase();
            if !case_only && new_dir.exists() {
                return Err(format!(
                    "A folder already exists at {}. Rename or remove it first.",
                    new_dir.display()
                ));
            }
            move_tree(&old_dir, &new_dir).map_err(map_err)?;
            relink_dir(&conn, &old_s, &new_s).map_err(map_err)?;
            allow_asset_dir(&app, &new_s);
        }
    }
    db::rename_custom(&conn, artist_id, plat, year, month, &new).map_err(map_err)?;
    db::checkpoint(&conn);
    Ok(())
}

/// Add a wish: a "missing" reward for something the user wants.
/// One command because it may have to create the creator first.
/// Nothing on disk. It gets a template-like key, so it fills itself:
///   · files dropped on the card -> db::add_image flips it to owned
///   · files in their own folder -> indexed as a real reward, and
///     dedupe_template_placeholders removes the empty placeholder
/// Either way it leaves the wishlist when the files arrive.
#[tauri::command]
fn add_wish(
    db: State<Db>,
    creator: String,
    title: String,
    platform: Option<String>,
    year: Option<i64>,
    month: Option<i64>,
) -> Result<i64, String> {
    let creator = creator.trim().to_string();
    let title = title.trim().to_string();
    if creator.is_empty() {
        return Err("Please name the creator.".to_string());
    }
    if title.is_empty() {
        return Err("Please name the reward you're after.".to_string());
    }
    let platform = platform.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    let conn = db.conn();
    if let Some(p) = platform.as_deref() {
        let known = db::artist_id_by_name(&conn, &creator).map_err(map_err)?;
        db::check_new_platform(&conn, known, p)?;
    }

    // look up the creator first, create_artist would also change no_dates
    let artist_id = match db::artist_id_by_name(&conn, &creator).map_err(map_err)? {
        Some(id) => id,
        None => db::create_artist(&conn, &creator, None, false).map_err(map_err)?,
    };

    // find or create the period (like ensure_period)
    let key = indexer::period_key(&creator, platform.as_deref(), year, month, None);
    let period_id = match db::period_id_by_key(&conn, &key).map_err(map_err)? {
        Some(id) => id,
        None => {
            let label = match year {
                Some(y) => indexer::fmt_label(y, month),
                None => "Misc".to_string(),
            };
            indexer::upsert_period(
                &conn,
                artist_id,
                platform.as_deref(),
                year,
                month,
                None,
                &label,
                &key,
                platform.is_none(),
            )
            .map_err(map_err)?
        }
    };

    // its files get a folder of that name later
    check_reward_name(&conn, period_id, &title)?;
    let folder_path = format!("{key}\u{1}{}", indexer::norm_title(&title));
    // if the row already existed (a template lists it) it's a wish but not ours to delete
    let existing: Option<i64> = conn
        .query_row(
            "SELECT id FROM rewards WHERE folder_path = ?1",
            rusqlite::params![folder_path],
            |r| r.get(0),
        )
        .ok();
    let id = match existing {
        Some(id) => {
            db::set_reward_wished(&conn, id, 2).map_err(map_err)?;
            id
        }
        None => {
            db::insert_missing_reward(&conn, period_id, &title, None, &folder_path)
                .map_err(map_err)?;
            let id: i64 = conn
                .query_row(
                    "SELECT id FROM rewards WHERE folder_path = ?1",
                    rusqlite::params![folder_path],
                    |r| r.get(0),
                )
                .map_err(map_err)?;
            db::set_reward_wished(&conn, id, 1).map_err(map_err)?;
            id
        }
    };
    Ok(id)
}

/// Take a reward off the wishlist without deleting it.
#[tauri::command]
fn set_wished(db: State<Db>, reward_id: i64, wished: i64) -> Result<(), String> {
    let conn = db.conn();
    db::set_reward_wished(&conn, reward_id, wished).map_err(map_err)
}

/// Move reward folders into another period. Returns how many moved.
/// Template placeholders (no folder) are skipped.
#[tauri::command]
async fn move_rewards(
    app: AppHandle,
    db: State<'_, Db>,
    reward_ids: Vec<i64>,
    dest_period_id: i64,
    job: Option<String>,
) -> Result<u32, String> {
    let _work = busy::hold("moving rewards");
    // how far it is, for the UI's toast ("move-progress", tagged with job): the folders
    // first, then the library's rows
    let report = {
        let app = app.clone();
        move |phase: &str, done: usize, total: usize, item: &str| {
            if let Some(job) = &job {
                let _ = app.emit(
                    "move-progress",
                    serde_json::json!({ "job": job, "phase": phase, "done": done, "total": total, "item": item }),
                );
            }
        }
    };
    let dest_dir = {
        let conn = db.conn();
        // a reward that would land on a card's or month's folder: nothing moves
        for id in &reward_ids {
            if let Some((title, _, _)) = db::reward_scope(&conn, *id).map_err(map_err)? {
                check_reward_name(&conn, dest_period_id, &title)?;
            }
        }
        period_month_dir(&conn, dest_period_id)
            .ok_or_else(|| "Couldn't locate the destination folder.".to_string())?
    };
    // (id, title, old_folder) of every movable reward, and its period (for undo)
    let mut back_period: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
    let sources: Vec<(i64, String, String)> = {
        let conn = db.conn();
        let mut out = Vec::new();
        for id in &reward_ids {
            if let Some((title, folder, _)) = db::reward_scope(&conn, *id).map_err(map_err)? {
                if !folder.contains('\u{1}') {
                    out.push((*id, title, folder));
                }
                if let Some((_, _, pid)) = db::reward_scope(&conn, *id).map_err(map_err)? {
                    back_period.insert(*id, pid);
                }
            }
        }
        out
    };

    let dest_dir2 = dest_dir.clone();
    let report2 = report.clone();
    let moved: Vec<(i64, String, String)> =
        tauri::async_runtime::spawn_blocking(move || -> Vec<(i64, String, String)> {
            let _ = std::fs::create_dir_all(&dest_dir2);
            let mut moved = Vec::new();
            let total = sources.len();
            for (i, (id, title, old)) in sources.into_iter().enumerate() {
                report2("files", i, total, &title);
                let old_path = std::path::Path::new(&old);
                if !old_path.is_dir() || old_path.parent() == Some(dest_dir2.as_path()) {
                    continue; // missing, or already living in the destination
                }
                let target = unique_dir(&dest_dir2, &sanitize_name(&title));
                if move_tree(old_path, &target).is_ok() {
                    moved.push((id, old, target.to_string_lossy().to_string()));
                }
            }
            report2("files", total, total, "");
            moved
        })
        .await
        .map_err(|e| e.to_string())?;

    let count = moved.len() as u32;
    {
        let conn = db.conn();
        for (i, (id, old, new)) in moved.iter().enumerate() {
            report("library", i, moved.len(), &file_name_of(new));
            db::move_reward(&conn, *id, dest_period_id, old, new).map_err(map_err)?;
        }
        report("library", moved.len(), moved.len(), "");
        let (artist, place) = period_place(&conn, dest_period_id);
        let items = moved
            .iter()
            .map(|(id, old, new)| {
                let title = db::reward_scope(&conn, *id).ok().flatten().map(|(t, _, _)| t);
                history::Item {
                    id: Some(*id),
                    back: back_period.get(id).copied(),
                    ..history::Item::moved(title.unwrap_or_else(|| file_name_of(new)), old.clone(), new.clone())
                }
            })
            .collect();
        history::log(
            &conn,
            history::Entry { action: "move", kind: "reward", artist, place, files: history::Files::None, items },
        );
    }
    allow_asset_dir(&app, &dest_dir.to_string_lossy());
    Ok(count)
}

/// Drop the image rows of these rewards, keeping their versions: their files were moved
/// and are indexed again where they are now (db::delete_rewards would delete the versions
/// of what it still finds in them).
fn forget_image_rows(conn: &rusqlite::Connection, reward_ids: &[i64]) -> rusqlite::Result<()> {
    for id in reward_ids {
        conn.execute("DELETE FROM images WHERE reward_id = ?1", rusqlite::params![id])?;
    }
    Ok(())
}

/// Move media files into another reward's folder and re-index the affected rewards.
/// Returns how many moved.
#[tauri::command]
async fn move_images(
    app: AppHandle,
    db: State<'_, Db>,
    image_ids: Vec<i64>,
    dest_reward_id: i64,
) -> Result<u32, String> {
    let _work = busy::hold("moving pictures");
    // the target reward's real folder
    let dest_dir = {
        let conn = db.conn();
        let (title, folder, period_id) = db::reward_scope(&conn, dest_reward_id)
            .map_err(map_err)?
            .ok_or_else(|| "Destination reward not found".to_string())?;
        if !folder.contains('\u{1}') {
            std::path::PathBuf::from(folder)
        } else {
            period_month_dir(&conn, period_id)
                .map(|d| d.join(sanitize_name(&title)))
                .ok_or_else(|| "Couldn't locate the destination folder.".to_string())?
        }
    };
    // (path, source reward id) per image
    let srcs: Vec<(String, i64)> = {
        let conn = db.conn();
        let mut out = Vec::new();
        for id in &image_ids {
            if let Some((path, _rel, rid)) = db::image_row(&conn, *id).map_err(map_err)? {
                out.push((path, rid));
            }
        }
        out
    };

    let dest_dir2 = dest_dir.clone();
    let paths: Vec<String> = srcs.iter().map(|(p, _)| p.clone()).collect();
    // moved files as (old, new) to update previews
    let moved: Vec<(String, String)> =
        tauri::async_runtime::spawn_blocking(move || -> Vec<(String, String)> {
            let _ = std::fs::create_dir_all(&dest_dir2);
            let mut moved = Vec::new();
            for p in &paths {
                let src = std::path::Path::new(p);
                if src.parent() == Some(dest_dir2.as_path()) {
                    continue; // already there
                }
                if let Some(name) = src.file_name() {
                    let dest = unique_dest(&dest_dir2, name);
                    let ok = move_file_checked(src, &dest);
                    if ok {
                        moved.push((p.clone(), dest.to_string_lossy().to_string()));
                    }
                }
            }
            moved
        })
        .await
        .map_err(|e| e.to_string())?;
    let count = moved.len() as u32;

    // every path of a moved file (versions, favourites, covers …), then re-index the rewards
    {
        let conn = db.conn();
        for (old, new) in &moved {
            db::relink_exact(&conn, old, new).map_err(map_err)?;
        }
        let mut affected: Vec<i64> = srcs.iter().map(|(_, rid)| *rid).collect();
        affected.push(dest_reward_id);
        affected.sort_unstable();
        affected.dedup();
        for rid in affected {
            if let Some((title, folder, period_id)) = db::reward_scope(&conn, rid).map_err(map_err)? {
                let dir = if folder.contains('\u{1}') {
                    period_month_dir(&conn, period_id).map(|d| d.join(sanitize_name(&title)))
                } else {
                    Some(std::path::PathBuf::from(&folder))
                };
                if let Some(dir) = dir {
                    let (images, cover) = indexer::collect_reward_images(&dir);
                    db::set_reward_content(&conn, rid, &dir.to_string_lossy(), cover.as_deref(), &images)
                        .map_err(map_err)?;
                }
            }
        }
        let (artist, place) = reward_place(&conn, dest_reward_id);
        let items = moved
            .iter()
            .map(|(old, new)| history::Item {
                back: srcs.iter().find(|(p, _)| p == old).map(|(_, rid)| *rid),
                into: Some(dest_reward_id),
                ..history::Item::moved(file_name_of(new), old.clone(), new.clone())
            })
            .collect();
        history::log(
            &conn,
            history::Entry { action: "move", kind: "image", artist, place, files: history::Files::None, items },
        );
    }
    allow_asset_dir(&app, &dest_dir.to_string_lossy());
    Ok(count)
}

/// Merge reward folders INTO another reward, re-index it and delete the old rewards.
/// Returns how many files moved.
/// keep_folder = true moves each whole folder as a subfolder, false merges the files.
#[tauri::command]
async fn merge_rewards(
    app: AppHandle,
    db: State<'_, Db>,
    reward_ids: Vec<i64>,
    dest_reward_id: i64,
    keep_folder: Option<bool>,
) -> Result<u32, String> {
    let _work = busy::hold("merging rewards");
    let keep_folder = keep_folder.unwrap_or(false);
    // the target reward's real folder
    let dest_dir = {
        let conn = db.conn();
        let (title, folder, period_id) = db::reward_scope(&conn, dest_reward_id)
            .map_err(map_err)?
            .ok_or_else(|| "Destination reward not found".to_string())?;
        if !folder.contains('\u{1}') {
            std::path::PathBuf::from(folder)
        } else {
            period_month_dir(&conn, period_id)
                .map(|d| d.join(sanitize_name(&title)))
                .ok_or_else(|| "Couldn't locate the destination folder.".to_string())?
        }
    };
    // source rewards (not the target, no placeholders) and their files
    let sources: Vec<(i64, String)> = {
        let conn = db.conn();
        let mut out = Vec::new();
        for id in &reward_ids {
            if *id == dest_reward_id {
                continue;
            }
            if let Some((_t, folder, _p)) = db::reward_scope(&conn, *id).map_err(map_err)? {
                if !folder.contains('\u{1}') {
                    out.push((*id, folder));
                }
            }
        }
        out
    };
    // for the history: what goes in, read before the rows go
    let (merge_items, merge_artist, merge_place) = {
        let conn = db.conn();
        let ids: Vec<i64> = sources.iter().map(|(id, _)| *id).collect();
        let (artist, place) = reward_place(&conn, dest_reward_id);
        (reward_items(&conn, &ids), artist, place)
    };
    let log_merge = |conn: &rusqlite::Connection, to: &str| {
        let items = merge_items
            .iter()
            .map(|it| history::Item { to: Some(to.to_string()), ..it.clone() })
            .collect();
        history::log(
            conn,
            history::Entry {
                action: "merge",
                kind: "reward",
                artist: merge_artist.clone(),
                place: merge_place.clone(),
                files: history::Files::None,
                items,
            },
        );
    };

    // "keep folder": move each source folder in as a subfolder
    if keep_folder {
        let dest_dir2 = dest_dir.clone();
        let src_folders = sources.clone();
        let (moved_dirs, count): (Vec<(String, String)>, u32) =
            tauri::async_runtime::spawn_blocking(move || -> (Vec<(String, String)>, u32) {
                let _ = std::fs::create_dir_all(&dest_dir2);
                let mut moved = Vec::new();
                let mut count = 0u32;
                for (_, folder) in &src_folders {
                    let dir = std::path::Path::new(folder);
                    if !dir.is_dir() || dir == dest_dir2 {
                        continue;
                    }
                    let name = dir
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "folder".into());
                    let target = unique_dir(&dest_dir2, &sanitize_name(&name));
                    if move_tree(dir, &target).is_ok() {
                        // its alts join the target's own, not buried in the subfolder
                        alts::carry_over(&target, &dest_dir2);
                        for e in walkdir::WalkDir::new(&target).into_iter().flatten() {
                            if e.path().is_file() {
                                count += 1;
                            }
                        }
                        moved.push((folder.clone(), target.to_string_lossy().to_string()));
                    }
                }
                (moved, count)
            })
            .await
            .map_err(|e| e.to_string())?;

        {
            let conn = db.conn();
            let src_ids: Vec<i64> = sources.iter().map(|(id, _)| *id).collect();
            // their files are in the target now: the rows go without their versions (the
            // target is indexed again below), and every path under each moved folder moves
            forget_image_rows(&conn, &src_ids).map_err(map_err)?;
            // the merged rewards go first (their folder path is taken by nothing then)
            db::delete_rewards(&conn, &src_ids).map_err(map_err)?;
            for (old_prefix, new_prefix) in &moved_dirs {
                db::relink_folder(&conn, old_prefix, new_prefix).map_err(map_err)?;
            }
            // re-index the target so the subfolder's media is attached
            let (images, cover) = indexer::collect_reward_images(&dest_dir);
            db::set_reward_content(&conn, dest_reward_id, &dest_dir.to_string_lossy(), cover.as_deref(), &images)
                .map_err(map_err)?;
            log_merge(&conn, &dest_dir.to_string_lossy());
        }
        allow_asset_dir(&app, &dest_dir.to_string_lossy());
        return Ok(count);
    }

    let files: Vec<String> = {
        let conn = db.conn();
        let mut out = Vec::new();
        for (id, _) in &sources {
            let mut stmt = conn
                .prepare("SELECT file_path FROM images WHERE reward_id = ?1")
                .map_err(map_err)?;
            let rows = stmt
                .query_map(rusqlite::params![id], |r| r.get::<_, String>(0))
                .map_err(map_err)?;
            for r in rows {
                out.push(r.map_err(map_err)?);
            }
        }
        out
    };

    let dest_dir2 = dest_dir.clone();
    let alt_sources: Vec<String> = sources.iter().map(|(_, f)| f.clone()).collect();
    // move every file into the target, collect (old, new)
    let moved: Vec<(String, String)> =
        tauri::async_runtime::spawn_blocking(move || -> Vec<(String, String)> {
            // the alts come along (they aren't in the images table)
            for f in &alt_sources {
                let from = std::path::Path::new(f);
                if from != dest_dir2.as_path() {
                    alts::carry_over(from, &dest_dir2);
                }
            }
            let _ = std::fs::create_dir_all(&dest_dir2);
            let mut moved = Vec::new();
            for p in &files {
                let src = std::path::Path::new(p);
                if src.parent() == Some(dest_dir2.as_path()) {
                    continue; // already in the destination
                }
                if let Some(name) = src.file_name() {
                    let dest = unique_dest(&dest_dir2, name);
                    let ok = move_file_checked(src, &dest);
                    if ok {
                        moved.push((p.clone(), dest.to_string_lossy().to_string()));
                    }
                }
            }
            moved
        })
        .await
        .map_err(|e| e.to_string())?;
    let count = moved.len() as u32;

    {
        let conn = db.conn();
        let src_ids: Vec<i64> = sources.iter().map(|(id, _)| *id).collect();
        // the moved files' rows go without their versions (the target is indexed again
        // below), and every path of a moved file moves
        forget_image_rows(&conn, &src_ids).map_err(map_err)?;
        for (old, new) in &moved {
            db::relink_exact(&conn, old, new).map_err(map_err)?;
        }
        // delete the now empty rewards
        db::delete_rewards(&conn, &src_ids).map_err(map_err)?;
        // re-index the target (images, cover, count)
        let (images, cover) = indexer::collect_reward_images(&dest_dir);
        db::set_reward_content(&conn, dest_reward_id, &dest_dir.to_string_lossy(), cover.as_deref(), &images)
            .map_err(map_err)?;
        log_merge(&conn, &dest_dir.to_string_lossy());
    }

    // trash the source folders that are empty now. Only the indexed files moved, a
    // folder that still has something (a text file, a subfolder) stays
    {
        let conn = db.conn();
        let boundaries = delete_boundaries(&conn);
        drop(conn);
        for (_, folder) in &sources {
            let dir = std::path::PathBuf::from(folder);
            if dir != dest_dir {
                let _ = trash_if_empty(&dir, &boundaries);
            }
        }
    }

    allow_asset_dir(&app, &dest_dir.to_string_lossy());
    Ok(count)
}

/// Open a month's folder in Explorer (also works for a break without rewards).
#[tauri::command]
fn reveal_period(db: State<Db>, period_id: i64) -> Result<(), String> {
    let conn = db.conn();
    let dir = period_month_dir(&conn, period_id)
        .ok_or_else(|| "Couldn't locate this month's folder.".to_string())?;
    drop(conn);
    open_dir(&dir)
}

/// The year folder a period is in (the period's own folder for the year's own rewards).
fn year_dir_of(conn: &rusqlite::Connection, period_id: i64) -> Option<std::path::PathBuf> {
    let (_, _, year, month, _) = db::period_scope(conn, period_id).ok().flatten()?;
    year?;
    let dir = period_month_dir(conn, period_id)?;
    if month.is_some() {
        dir.parent().map(|p| p.to_path_buf())
    } else {
        Some(dir)
    }
}

/// Open a year's folder (found through one of its periods) in the file manager.
#[tauri::command]
fn reveal_year(db: State<Db>, period_id: i64) -> Result<(), String> {
    let conn = db.conn();
    let dir = year_dir_of(&conn, period_id).ok_or_else(|| "Couldn't locate this year's folder.".to_string())?;
    drop(conn);
    open_dir(&dir)
}

/// The folder that is this period's own: a month, a year or a drop. A period without a
/// date has none, its rebuilt path is the platform's folder (or for no platform the
/// creator's), which holds everything else too.
fn period_own_dir(conn: &rusqlite::Connection, period_id: i64) -> Option<std::path::PathBuf> {
    let (_, _, year, _, number) = db::period_scope(conn, period_id).ok().flatten()?;
    if year.is_none() && number.is_none() {
        return None;
    }
    period_month_dir(conn, period_id)
}

/// Delete a period (a break or empty month), optionally trashing its folder.
#[tauri::command]
async fn delete_period(db: State<'_, Db>, period_id: i64, also_files: bool) -> Result<(), String> {
    let _work = busy::hold("deleting");
    let conn = db.conn();
    // for the history, read before anything goes
    let (h_artist, h_place) = period_place(&conn, period_id);
    let h_ids = db::period_reward_ids(&conn, period_id).map_err(map_err)?;
    let h_items = reward_items(&conn, &h_ids);
    let files = if also_files { history::Files::Trash } else { history::Files::Kept };
    // what undoing it needs: the rows now, the recycled paths as they go
    let journal = TrashJournal::start();
    let mut snap = history::Snapshot::default();
    snap.add(&conn, "periods", &format!("id = {period_id}"), &[]);
    snap_rewards(&conn, &mut snap, &format!("SELECT id FROM rewards WHERE period_id = {period_id}"));
    // a named card's name goes with it (and comes back on undo)
    let card = named_card_of(&conn, period_id);
    if let Some((id, platform, y, m, _)) = &card {
        let scope = platform.clone().unwrap_or_else(|| "Unsorted".into());
        snap.add(
            &conn,
            "custom_names",
            "artist_id = ?1 AND platform = ?2 AND year = ?3 AND month = ?4",
            &[id as &dyn rusqlite::ToSql, &scope, y, m],
        );
    }
    let log_period = |conn: &rusqlite::Connection, items: Vec<history::Item>, files: history::Files, snap: Option<history::Snapshot>| {
        let items = if items.is_empty() {
            vec![history::Item::named(h_place.clone().unwrap_or_default())]
        } else {
            items
        };
        history::log_with_snapshot(
            conn,
            history::Entry { action: "delete", kind: "period", artist: h_artist.clone(), place: h_place.clone(), files, items },
            snap,
        );
    };
    // disk first, the rows only go once the files are really gone
    if also_files {
        let boundaries = delete_boundaries(&conn);
        // before the rewards go, the folder is found through them
        let own_dir = period_own_dir(&conn, period_id);
        let marker_dir = period_month_dir(&conn, period_id);
        let ids = db::period_reward_ids(&conn, period_id).map_err(map_err)?;
        let plan = plan_reward_trash(&conn, &ids).map_err(map_err)?;
        let (done, failed) = trash_rewards(&plan, &boundaries);
        if !failed.is_empty() {
            let items = reward_items(&conn, &done);
            db::delete_rewards(&conn, &done).map_err(map_err)?;
            if !items.is_empty() {
                history::log(
                    &conn,
                    history::Entry {
                        action: "delete",
                        kind: "reward",
                        artist: h_artist.clone(),
                        place: h_place.clone(),
                        files: history::Files::Trash,
                        items,
                    },
                );
            }
            return Err(trash_failure_message(&failed));
        }
        // a break's note is ours
        if let Some(dir) = marker_dir {
            let _ = std::fs::remove_file(dir.join(db::SKIP_MARKER));
        }
        // the month folder itself only when nothing is left in it
        if let Some(why) = own_dir.and_then(|d| trash_if_empty(&d, &boundaries)) {
            return Err(trash_failure_message(&[why]));
        }
    }
    db::delete_period(&conn, period_id).map_err(map_err)?;
    if let Some((id, platform, y, m, dir)) = card {
        db::remove_custom_name(&conn, id, platform.as_deref(), y, m).map_err(map_err)?;
        // its folder only when nothing is left in it (remove_dir leaves a full one)
        if let Some(dir) = dir.filter(|_| also_files) {
            let _ = std::fs::remove_dir(&dir);
        }
    }
    snap.trashed = journal.take();
    log_period(&conn, h_items, files, Some(snap));
    Ok(())
}

/// Total disk size of all images (off the main thread).
#[tauri::command]
async fn library_size(db: State<'_, Db>) -> Result<u64, String> {
    let paths = {
        let conn = db.conn();
        db::all_image_paths(&conn).map_err(map_err)?
    };
    tauri::async_runtime::spawn_blocking(move || {
        paths
            .iter()
            .filter_map(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .sum::<u64>()
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_artist_no_dates(db: State<Db>, artist_id: i64, no_dates: bool) -> Result<(), String> {
    let conn = db.conn();
    db::set_artist_no_dates_by_id(&conn, artist_id, no_dates).map_err(map_err)
}

/// Set how a creator releases: "monthly" | "numbered" | "none" | "custom" (keeps no_dates in sync).
#[tauri::command]
fn set_artist_release_style(db: State<Db>, artist_id: i64, style: String) -> Result<(), String> {
    let conn = db.conn();
    db::set_artist_release_style_by_id(&conn, artist_id, &style).map_err(map_err)
}

/// Release style override for one platform ("Unsorted" = none).
#[tauri::command]
fn set_platform_release_style(
    db: State<Db>,
    artist_id: i64,
    platform: String,
    style: String,
) -> Result<(), String> {
    let conn = db.conn();
    db::set_platform_release_style(&conn, artist_id, &platform, &style).map_err(map_err)
}

/// "Posts without dates" override for one platform ("Unsorted" = none).
#[tauri::command]
fn set_platform_no_dates(
    db: State<Db>,
    artist_id: i64,
    platform: String,
    no_dates: bool,
) -> Result<(), String> {
    let conn = db.conn();
    db::set_platform_no_dates(&conn, artist_id, &platform, no_dates).map_err(map_err)
}

#[tauri::command]
fn set_artist_tag(db: State<Db>, artist_id: i64, tag: Option<String>) -> Result<(), String> {
    let conn = db.conn();
    db::set_artist_tag(&conn, artist_id, tag.as_deref()).map_err(map_err)
}

#[tauri::command]
fn set_artist_links(db: State<Db>, artist_id: i64, links: String) -> Result<(), String> {
    let conn = db.conn();
    db::set_artist_links(&conn, artist_id, &links).map_err(map_err)
}

#[tauri::command]
fn set_artist_notes(db: State<Db>, artist_id: i64, notes: Option<String>) -> Result<(), String> {
    let conn = db.conn();
    // empty = no notes
    let trimmed = notes.as_deref().map(str::trim).filter(|s| !s.is_empty());
    db::set_artist_notes(&conn, artist_id, trimmed).map_err(map_err)
}

#[tauri::command]
fn set_artist_tags(db: State<Db>, artist_id: i64, tags: String) -> Result<(), String> {
    let conn = db.conn();
    db::set_artist_tags(&conn, artist_id, &tags).map_err(map_err)
}

/// Clear a reward's "new" badge (first time its viewer opens).
#[tauri::command]
fn mark_reward_seen(db: State<Db>, reward_id: i64) -> Result<(), String> {
    let conn = db.conn();
    db::mark_reward_seen(&conn, reward_id).map_err(map_err)
}

/// Clear every "new" badge. Returns how many.
#[tauri::command]
fn mark_all_rewards_seen(db: State<Db>) -> Result<usize, String> {
    let conn = db.conn();
    db::mark_all_rewards_seen(&conn).map_err(map_err)
}

#[tauri::command]
fn set_artist_aliases(db: State<Db>, artist_id: i64, aliases: String) -> Result<(), String> {
    let conn = db.conn();
    db::set_artist_aliases(&conn, artist_id, &aliases).map_err(map_err)
}

/// A creator's tier list (Details), as a JSON array.
#[tauri::command]
fn set_artist_tiers(db: State<Db>, artist_id: i64, tiers: Vec<db::TierEntry>) -> Result<(), String> {
    let conn = db.conn();
    db::set_artist_tier_list(&conn, artist_id, &tiers).map_err(map_err)
}

/// What's new in the inbox folder (Settings → Library → Inbox), oldest first. Empty
/// when no inbox is set or it's gone.
#[tauri::command]
async fn inbox_scan(db: State<'_, Db>) -> Result<Vec<inbox::InboxItem>, String> {
    let (dir, seen, known) = {
        let conn = db.conn();
        let dir = db::get_setting(&conn, inbox::FOLDER_KEY).map_err(map_err)?.filter(|d| !d.trim().is_empty());
        let Some(dir) = dir else { return Ok(Vec::new()) };
        // the library's folders inside the inbox (imported in place)
        let inside = format!("{}\\%", norm_path(std::path::Path::new(&dir)));
        let known: Vec<std::path::PathBuf> = conn
            .prepare(
                r"SELECT path FROM roots WHERE lower(replace(path, '/', '\')) LIKE ?1
                 UNION ALL SELECT folder_path FROM periods WHERE lower(replace(folder_path, '/', '\')) LIKE ?1
                 UNION ALL SELECT folder_path FROM rewards WHERE lower(replace(folder_path, '/', '\')) LIKE ?1",
            )
            .and_then(|mut st| st.query_map([&inside], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().map(Into::into).collect()))
            .map_err(map_err)?;
        (dir, inbox::load_seen(&conn), known)
    };
    let items = tauri::async_runtime::spawn_blocking(move || {
        inbox::scan(std::path::Path::new(&dir), &seen, &known, std::time::SystemTime::now())
    })
    .await
    .map_err(|e| e.to_string())?;
    achievements::inbox_now(&db.conn(), items.len());
    Ok(items)
}

/// A creator link's site icon as a data: URL (None = the site has none). Saved after the
/// first fetch, which goes to the site itself, so it shows offline and no third party
/// sees the link's domain.
#[tauri::command]
async fn site_icon(db: State<'_, Db>, host: String) -> Result<Option<String>, String> {
    let host = host.trim().to_ascii_lowercase();
    if !siteicon::valid_host(&host) {
        return Ok(None);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let hit = siteicon::cached(&db.conn(), &host, now);
    if let Some(hit) = hit {
        return Ok(hit);
    }
    let h = host.clone();
    let got = tauri::async_runtime::spawn_blocking(move || siteicon::fetch(&h))
        .await
        .map_err(|e| e.to_string())?;
    // unreachable (offline): nothing saved, asked again next time
    let Ok(icon) = got else { return Ok(None) };
    siteicon::store(&db.conn(), &host, icon.as_ref(), now).map_err(map_err)?;
    Ok(siteicon::cached(&db.conn(), &host, now).flatten())
}

/// Remember inbox items as imported, so they aren't offered again.
#[tauri::command]
fn inbox_mark_seen(db: State<Db>, keys: Vec<String>) -> Result<(), String> {
    let conn = db.conn();
    let dir = db::get_setting(&conn, inbox::FOLDER_KEY).ok().flatten().filter(|d| !d.trim().is_empty());
    inbox::mark_seen(&conn, dir.as_deref().map(std::path::Path::new), &keys).map_err(map_err)
}

/// Delete a tier from a creator: from the list and from every reward that has it.
#[tauri::command]
fn remove_artist_tier(db: State<Db>, artist_id: i64, tier: String, platform: Option<String>) -> Result<u32, String> {
    let conn = db.conn();
    let n = db::remove_artist_tier(&conn, artist_id, &tier, platform.as_deref()).map_err(map_err)?;
    db::checkpoint(&conn);
    Ok(n)
}

#[tauri::command]
fn set_artist_kind(db: State<Db>, artist_id: i64, kind: Option<String>) -> Result<(), String> {
    let conn = db.conn();
    db::set_artist_kind(&conn, artist_id, kind.as_deref()).map_err(map_err)
}

/// Turn "Wallpaper favourites" on/off for an artist.
#[tauri::command]
fn set_artist_wallpaper_fav(db: State<Db>, artist_id: i64, on: bool) -> Result<(), String> {
    let conn = db.conn();
    db::set_artist_wallpaper_fav(&conn, artist_id, on).map_err(map_err)
}

/// Hide or unhide a creator (see db::set_artist_hidden).
#[tauri::command]
fn set_artist_hidden(db: State<Db>, artist_id: i64, hidden: bool) -> Result<(), String> {
    let conn = db.conn();
    db::set_artist_hidden(&conn, artist_id, hidden).map_err(map_err)
}

/// Move a creator into the graveyard or back.
/// In a managed collection the folder moves too (MiColl\<name> <-> MiColl\🪦
/// Graveyard\<name>),
/// then all paths are updated. Outside the collection only the flag changes.
#[tauri::command]
fn set_artist_graveyard(
    app: AppHandle,
    db: State<Db>,
    artist_id: i64,
    on: bool,
) -> Result<(), String> {
    let conn = db.conn();
    if let Some(dir) = graveyard_move(&conn, artist_id, on)? {
        allow_asset_dir(&app, &dir);
    }
    db::checkpoint(&conn);
    Ok(())
}

/// The work of set_artist_graveyard without the app handle (for tests).
/// Returns the new folder if one was moved.
fn graveyard_move(
    conn: &rusqlite::Connection,
    artist_id: i64,
    on: bool,
) -> Result<Option<String>, String> {
    let mut moved = None;
    let (name, _) = db::artist_info(conn, artist_id)
        .map_err(map_err)?
        .ok_or("Creator not found.")?;
    let coll = db::get_setting(conn, "collection_root")
        .map_err(map_err)?
        .filter(|s| !s.trim().is_empty());
    if let (true, Some(coll)) = (managed_collection(conn), coll) {
        let shelf = std::path::Path::new(&coll).join("MiColl");
        let grave = shelf.join(indexer::GRAVEYARD_DIR);
        let (from, to) = if on { (&shelf, &grave) } else { (&grave, &shelf) };
        let expected = from.join(sanitize_name(&name));
        // use the stored spelling so the path update matches exactly (SQL is
        // case-sensitive)
        let want = format!("{}\\", norm_path(&expected));
        let stored = db::artist_reward_folders(conn, artist_id)
            .unwrap_or_default()
            .into_iter()
            .find_map(|f| {
                let n = format!("{}\\", norm_path(std::path::Path::new(&f)));
                n.starts_with(&want)
                    .then(|| f.chars().take(want.chars().count() - 1).collect::<String>())
            });
        let src = stored.map(std::path::PathBuf::from).unwrap_or(expected);
        if src.is_dir() {
            let fname = src.file_name().ok_or("Couldn't resolve the creator's folder.")?;
            let dst = to.join(fname);
            if dst.exists() {
                return Err(format!(
                    "A folder already exists at {}. Rename or remove it first.",
                    dst.display()
                ));
            }
            move_tree(&src, &dst).map_err(map_err)?;
            let (old_s, new_s) =
                (src.to_string_lossy().to_string(), dst.to_string_lossy().to_string());
            if let Err(e) = relink_dir(conn, &old_s, &new_s) {
                // move the folder back rather than leave paths pointing nowhere
                let _ = move_tree(&dst, &src);
                return Err(map_err(e));
            }
            // the last one out removes the empty graveyard folder
            if !on {
                let _ = std::fs::remove_dir(&grave);
            }
            moved = Some(new_s);
        }
        // MiSD rewards remember where "bring back" returns them. The update above only
        // reaches them if the creator's folder existed, so update them here too
        let dir_name = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| sanitize_name(&name));
        repoint_sd_origins(conn, artist_id, &from.join(&dir_name), &to.join(&dir_name))
            .map_err(map_err)?;
    }
    db::set_artist_graveyard(conn, artist_id, on).map_err(map_err)?;
    Ok(moved)
}

/// Update the MiSD return path (sd_origin) of this creator's moved rewards from old
/// to new. Case-insensitive, only this creator's rewards ("Aurora Vale" stays).
fn repoint_sd_origins(
    conn: &rusqlite::Connection,
    artist_id: i64,
    old: &std::path::Path,
    new: &std::path::Path,
) -> rusqlite::Result<()> {
    let old_n = norm_path(old);
    let new_s = new.to_string_lossy().trim_end_matches(['\\', '/']).to_string();
    let rows: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT r.id, r.sd_origin FROM rewards r JOIN periods p ON p.id = r.period_id \
             WHERE p.artist_id = ?1 AND r.sd_origin IS NOT NULL",
        )?;
        let it = stmt.query_map([artist_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        it.collect::<rusqlite::Result<_>>()?
    };
    for (id, origin) in rows {
        let n = norm_path(std::path::Path::new(&origin));
        let Some(rest) = n.strip_prefix(&old_n) else { continue };
        if !rest.is_empty() && !rest.starts_with('\\') {
            continue; // "Aurora Vale" is not inside "Aurora"
        }
        // keep the original spelling of the rest of the path
        let tail: String = origin.chars().skip(origin.chars().count() - rest.chars().count()).collect();
        conn.execute(
            "UPDATE rewards SET sd_origin = ?2 WHERE id = ?1",
            rusqlite::params![id, format!("{new_s}{tail}")],
        )?;
    }
    Ok(())
}

/// Mark/unmark one image as favourite wallpaper.
#[tauri::command]
fn set_image_wallpaper_fav(db: State<Db>, path: String, fav: bool) -> Result<(), String> {
    let conn = db.conn();
    db::set_image_wallpaper_fav(&conn, &path, fav).map_err(map_err)
}

/// Add/remove one file to/from Favourites.
#[tauri::command]
fn set_image_favorite(db: State<Db>, path: String, fav: bool) -> Result<(), String> {
    let conn = db.conn();
    db::set_image_favorite(&conn, &path, fav).map_err(map_err)
}

/// Each creator's number of Favourites (the heart button on the start page).
#[tauri::command]
fn favorite_counts(db: State<Db>) -> Result<Vec<db::FavoriteCount>, String> {
    db::favorite_counts(&db.conn()).map_err(map_err)
}

/// Every file in Favourites over all creators (the "All favourites" page).
#[tauri::command]
fn favorite_images(app: AppHandle, db: State<Db>) -> Result<Vec<db::FavoriteImage>, String> {
    let conn = db.conn();
    // make the roots servable so the URLs load
    if let Ok(roots) = db::list_roots(&conn) {
        for r in roots {
            allow_asset_dir(&app, &r.path);
        }
    }
    db::favorite_images(&conn).map_err(map_err)
}

/* ---- User-made collections (the "+" tabs on a creator's page) ------------- */

#[tauri::command]
fn list_collections(db: State<Db>) -> Result<Vec<db::CollectionRow>, String> {
    let conn = db.conn();
    db::list_collections(&conn).map_err(map_err)
}

/// Create a collection, returns its id. Empty names are refused.
#[tauri::command]
fn create_collection(db: State<Db>, name: String) -> Result<i64, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A collection needs a name.".into());
    }
    let conn = db.conn();
    db::create_collection(&conn, name).map_err(map_err)
}

#[tauri::command]
fn rename_collection(db: State<Db>, id: i64, name: String) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A collection needs a name.".into());
    }
    let conn = db.conn();
    let old: Option<String> = conn
        .query_row("SELECT name FROM collections WHERE id = ?1", rusqlite::params![id], |r| r.get(0))
        .ok();
    db::rename_collection(&conn, id, name).map_err(map_err)?;
    if old.as_deref() != Some(name) {
        history::log(
            &conn,
            history::Entry {
                action: "rename",
                kind: "collection",
                artist: None,
                place: None,
                files: history::Files::None,
                items: vec![history::Item { name: name.to_string(), was: old, id: Some(id), ..Default::default() }],
            },
        );
    }
    Ok(())
}

/// Delete a collection (only the grouping, no files).
#[tauri::command]
fn delete_collection(db: State<Db>, id: i64) -> Result<(), String> {
    let conn = db.conn();
    let name: Option<String> = conn
        .query_row("SELECT name FROM collections WHERE id = ?1", rusqlite::params![id], |r| r.get(0))
        .ok();
    let mut snap = history::Snapshot::default();
    snap.add(&conn, "collections", &format!("id = {id}"), &[]);
    snap.add(&conn, "collection_items", &format!("collection_id = {id}"), &[]);
    db::delete_collection(&conn, id).map_err(map_err)?;
    if let Some(name) = name {
        // only the grouping, the files are untouched
        history::log_with_snapshot(
            &conn,
            history::Entry {
                action: "delete",
                kind: "collection",
                artist: None,
                place: None,
                files: history::Files::Kept,
                items: vec![history::Item::named(name)],
            },
            Some(snap),
        );
    }
    Ok(())
}

/// Add/remove one file to/from a collection.
#[tauri::command]
fn set_image_collection(
    db: State<Db>,
    collection_id: i64,
    path: String,
    on: bool,
) -> Result<(), String> {
    let conn = db.conn();
    db::set_image_collection(&conn, collection_id, &path, on).map_err(map_err)
}

/// A link as it may be opened: only a web page (http or https, with a host). A link
/// without a scheme gets https:// ("example.com"). Everything else is refused: file:
/// links and UNC paths (they'd run a program), Windows protocols (search-ms:,
/// ms-settings:), javascript: … A link comes from the user, a creator's links or a
/// template, so nothing of it may reach Windows unchecked.
fn web_url(input: &str) -> Result<String, String> {
    let s = input.trim();
    if s.is_empty() {
        return Err("empty URL".into());
    }
    let refuse = || Err(format!("Only web links (http, https) open: “{s}”"));
    // a path (\\server\share, C:\x) is never a link
    if s.starts_with('\\') || s.starts_with("//") || s.contains('\\') {
        return refuse();
    }
    // its own scheme ("search-ms:", "javascript:"); "example.com:8080/x" is a host
    let scheme = s.split_once(':').filter(|(a, rest)| {
        let mut ch = a.chars();
        ch.next().is_some_and(|c| c.is_ascii_alphabetic())
            && ch.all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            && !rest.starts_with(|c: char| c.is_ascii_digit())
    });
    let full = if scheme.is_some() || s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let parsed = url::Url::parse(&full).map_err(|_| format!("Not a web link: “{s}”"))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none_or(str::is_empty) {
        return refuse();
    }
    Ok(parsed.to_string())
}

/// Open a web link in the default browser (only http/https, see web_url).
/// Uses ShellExecuteW instead of "cmd /c start" (cmd broke URLs with & % ^ @).
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    let normalized = web_url(&url)?;
    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut core::ffi::c_void,
                lpoperation: *const u16,
                lpfile: *const u16,
                lpparameters: *const u16,
                lpdirectory: *const u16,
                nshowcmd: i32,
            ) -> isize;
        }
        let wide = |s: &str| -> Vec<u16> { OsStr::new(s).encode_wide().chain(Some(0)).collect() };
        let op = wide("open");
        let file = wide(&normalized);
        const SW_SHOWNORMAL: i32 = 1;
        // ShellExecuteW returns > 32 on success
        let ret = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if ret <= 32 {
            return Err(format!("couldn't open the link (ShellExecute error {ret})"));
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = normalized;
    }
    Ok(())
}

/// Set an image as the Windows desktop wallpaper.
#[tauri::command]
fn set_wallpaper(db: State<Db>, path: String) -> Result<(), String> {
    set_wallpaper_file(&path)?;
    // a single picture ends any slideshow
    let conn = db.conn();
    let _ = db::set_setting(&conn, wallsets::ACTIVE_KEY, "");
    Ok(())
}

fn set_wallpaper_file(path: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        const SPI_SETDESKWALLPAPER: u32 = 0x0014;
        const SPIF_UPDATEINIFILE: u32 = 0x01;
        const SPIF_SENDCHANGE: u32 = 0x02;
        #[link(name = "user32")]
        extern "system" {
            fn SystemParametersInfoW(
                action: u32,
                param: u32,
                pv: *mut core::ffi::c_void,
                win_ini: u32,
            ) -> i32;
        }
        if !std::path::Path::new(path).exists() {
            return Err("Image file not found.".into());
        }
        let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(std::iter::once(0)).collect();
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                wide.as_ptr() as *mut core::ffi::c_void,
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        };
        if ok == 0 {
            return Err("Windows rejected the wallpaper (try a JPG/PNG/BMP).".into());
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
    }
    Ok(())
}

/// Set a desktop wallpaper slideshow from image files (they stay where they are).
/// Uses the user's slideshow settings (interval, fill/fit/stretch, shuffle).
/// Missing values: every 10 minutes, fill, shuffled.
#[tauri::command]
fn set_wallpaper_slideshow(
    db: State<Db>,
    paths: Vec<String>,
    interval_minutes: Option<u32>,
    position: Option<String>,
    shuffle: Option<bool>,
) -> Result<(), String> {
    apply_slideshow(paths, interval_minutes, position, shuffle)?;
    // another slideshow took the desktop: no hub slideshow is running anymore
    let conn = db.conn();
    let _ = db::set_setting(&conn, wallsets::ACTIVE_KEY, "");
    Ok(())
}

/// Where pictures from several folders are gathered for Windows' slideshow (set at start,
/// in MiColl's data folder; it must stay while the slideshow runs).
static SLIDESHOW_STAGE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// The pictures as one folder's: as they are when they already share one, else hard
/// links (same disk, no space used) or copies in the stage folder, numbered so the
/// order stays. The stage holds only the newest slideshow.
fn slideshow_one_folder(files: Vec<String>) -> Result<Vec<String>, String> {
    let parent = |f: &String| std::path::Path::new(f).parent().map(|p| p.to_path_buf());
    let first = parent(&files[0]);
    if files.iter().all(|f| parent(f) == first) {
        return Ok(files);
    }
    let dir = SLIDESHOW_STAGE.get().ok_or("The slideshow folder isn't ready yet.")?.clone();
    stage_slideshow(&dir, &files)
}

fn stage_slideshow(dir: &std::path::Path, files: &[String]) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // the last slideshow's pictures go (only what MiColl put there)
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().is_file() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let mut out = Vec::with_capacity(files.len());
    for (i, f) in files.iter().enumerate() {
        let src = std::path::Path::new(f);
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "picture".into());
        let dest = dir.join(format!("{:04} {name}", i + 1));
        if std::fs::hard_link(src, &dest).is_err() {
            std::fs::copy(src, &dest).map_err(|e| format!("{}: {e}", src.display()))?;
        }
        out.push(dest.to_string_lossy().into_owned());
    }
    Ok(out)
}

fn apply_slideshow(
    paths: Vec<String>,
    interval_minutes: Option<u32>,
    position: Option<String>,
    shuffle: Option<bool>,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        // only existing files, zero images would error
        let files: Vec<String> = paths
            .into_iter()
            .filter(|p| std::path::Path::new(p).exists())
            .collect();
        if files.is_empty() {
            return Err("No image files to use as wallpaper.".into());
        }
        // Windows' slideshow only takes pictures from ONE folder ("The parameter is
        // incorrect" otherwise): pictures from several folders (a hub slideshow, a reward
        // with subfolders) are gathered in a folder of MiColl's first
        let files = slideshow_one_folder(files)?;
        // max one day (the tick is ms in a u32)
        let minutes = interval_minutes.unwrap_or(10).clamp(1, 24 * 60);
        let opts = SlideshowOpts {
            tick_ms: minutes * 60 * 1000,
            position: position.unwrap_or_default(),
            shuffle: shuffle.unwrap_or(true),
        };
        // shell + COM on its own STA thread (like props.rs)
        std::thread::scope(|s| {
            s.spawn(|| set_slideshow_sta(&files, &opts)).join().unwrap()
        })?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (paths, interval_minutes, position, shuffle);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
struct SlideshowOpts {
    tick_ms: u32,
    /// "fill" (default), "fit" or "stretch"
    position: String,
    shuffle: bool,
}

/// Build an IShellItemArray from the paths and give it to IDesktopWallpaper's slideshow.
/// Runs on its own STA thread.
#[cfg(target_os = "windows")]
fn set_slideshow_sta(files: &[String], opts: &SlideshowOpts) -> Result<(), String> {
    use std::ffi::c_void;
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        DesktopWallpaper, IDesktopWallpaper, SHCreateShellItemArrayFromIDLists, SHParseDisplayName,
        DESKTOP_SLIDESHOW_OPTIONS, DSO_SHUFFLEIMAGES, DWPOS_FILL, DWPOS_FIT, DWPOS_STRETCH,
    };

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let run = || -> windows::core::Result<()> {
            // each path -> absolute PIDL
            let mut pidls: Vec<*const ITEMIDLIST> = Vec::with_capacity(files.len());
            for f in files {
                let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(f.as_str()), None, &mut pidl, 0, None)?;
                if !pidl.is_null() {
                    pidls.push(pidl as *const ITEMIDLIST);
                }
            }
            if pidls.is_empty() {
                return Err(windows::core::Error::from_win32());
            }
            let array = SHCreateShellItemArrayFromIDLists(&pidls);
            // the array copies the PIDLs, so free ours
            for p in &pidls {
                CoTaskMemFree(Some(*p as *const c_void));
            }
            let array = array?;

            let wp: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
            // SetSlideshow sets the images and starts it
            wp.SetSlideshow(&array)?;
            let order = if opts.shuffle {
                DSO_SHUFFLEIMAGES
            } else {
                DESKTOP_SLIDESHOW_OPTIONS(0)
            };
            let _ = wp.SetSlideshowOptions(order, opts.tick_ms);
            let _ = wp.SetPosition(match opts.position.as_str() {
                "fit" => DWPOS_FIT,
                "stretch" => DWPOS_STRETCH,
                _ => DWPOS_FILL,
            });
            Ok(())
        };
        let out = run().map_err(|e| e.message());
        if hr.is_ok() {
            CoUninitialize();
        }
        out
    }
}

/// Normalize a path for comparing (backslashes, no trailing slash, lowercase).
fn norm_path(p: &std::path::Path) -> String {
    p.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// Folders cleanup must never delete or go above: every root, the collection root
/// and its MiColl folder.
fn delete_boundaries(conn: &rusqlite::Connection) -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    if let Ok(roots) = db::list_roots(conn) {
        for r in roots {
            set.insert(norm_path(std::path::Path::new(&r.path)));
        }
    }
    if let Ok(Some(root)) = db::get_setting(conn, "collection_root") {
        if !root.trim().is_empty() {
            let base = std::path::Path::new(&root);
            set.insert(norm_path(base));
            set.insert(norm_path(&base.join("MiColl")));
        }
    }
    // the MiSD disk too, otherwise the sweep would eat its folders and marker
    if let Ok(Some(root)) = db::get_setting(conn, "sd_root") {
        if !root.trim().is_empty() {
            let base = std::path::Path::new(&root);
            set.insert(norm_path(base));
            set.insert(norm_path(&base.join(sd::BACKUP_DIR)));
        }
    }
    set
}

/// Send one folder to the recycle bin and report if it worked.
/// It used to ignore errors and remove the rows anyway, so the reward disappeared
/// from MiColl while its files were still on disk. Windows refuses e.g. when the
/// item is bigger than the recycle bin quota.
/// Returns None on success, or Some(message) with the folder and the reason.
fn trash_dir(path: &std::path::Path) -> Option<String> {
    if !path.exists() {
        return None;
    }
    match recycle(path) {
        Ok(()) => None,
        Err(e) => Some(format!("{} — {}", path.display(), e)),
    }
}

/// Turn the failures into one message (what stayed and the usual reason).
fn trash_failure_message(failed: &[String]) -> String {
    format!(
        "Couldn't move {} to the Recycle Bin, so {} still in MiColl:\n{}\n\nIf a program is \
         named, close the file there and try again. Otherwise Windows refuses this when an item \
         is larger than the Recycle Bin's quota for that drive: empty the Recycle Bin or raise \
         its size (right-click it → Properties), then try again — or delete the folder in \
         Explorer and use \"Remove from MiColl only\".",
        if failed.len() == 1 { "this folder" } else { "these folders" },
        if failed.len() == 1 { "it is" } else { "they are" },
        failed.join("\n"),
    )
}

/// Go up from dir and delete empty folders until a boundary or a non-empty one.
fn prune_empty_dirs(mut dir: std::path::PathBuf, boundaries: &std::collections::HashSet<String>) {
    for _ in 0..16 {
        if boundaries.contains(&norm_path(&dir)) {
            break;
        }
        match std::fs::read_dir(&dir) {
            Ok(mut entries) => {
                if entries.next().is_some() {
                    break; // not empty — keep it (and everything above)
                }
                if recycle(&dir).is_err() {
                    break;
                }
                match dir.parent() {
                    Some(p) => dir = p.to_path_buf(),
                    None => break,
                }
            }
            Err(_) => break,
        }
    }
}

/// inner is dir or somewhere below it (both as norm_path keys).
fn is_at_or_below(inner: &str, dir: &str) -> bool {
    inner == dir || inner.starts_with(&format!("{dir}\\"))
}

/// What deleting a reward's files sends to the recycle bin.
#[derive(Debug, PartialEq)]
enum RewardTrash {
    /// the reward's own folder
    Folder(std::path::PathBuf),
    /// only its files: another reward lives in or below its folder (a root reward's
    /// files sit loose in the month folder, next to the other rewards' folders)
    Files(Vec<std::path::PathBuf>),
}

/// Plan the recycle bin step for deleting these rewards' files. Picked by the rewards
/// themselves, never by folder names (deleting "Unsorted" matched every folder called
/// Unsorted, also "Twitter\Unsorted\Gifs"). A folder only goes whole when no reward
/// that stays lives inside it. Template placeholders have no folder.
fn plan_reward_trash(
    conn: &rusqlite::Connection,
    ids: &[i64],
) -> rusqlite::Result<Vec<(i64, RewardTrash)>> {
    let going: std::collections::HashSet<i64> = ids.iter().copied().collect();
    let mut staying: Vec<String> = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT id, folder_path FROM rewards")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, folder) = row?;
            if !going.contains(&id) && !folder.contains('\u{1}') {
                staying.push(norm_path(std::path::Path::new(&folder)));
            }
        }
    }
    let mut plan = Vec::new();
    for &id in ids {
        let Some(folder) = db::reward_folder(conn, id)? else { continue };
        if folder.contains('\u{1}') {
            continue;
        }
        let key = norm_path(std::path::Path::new(&folder));
        if staying.iter().any(|s| is_at_or_below(s, &key)) {
            let files = db::image_paths_for_rewards(conn, &[id])?
                .into_iter()
                .map(std::path::PathBuf::from)
                .collect();
            plan.push((id, RewardTrash::Files(files)));
        } else {
            plan.push((id, RewardTrash::Folder(std::path::PathBuf::from(folder))));
        }
    }
    Ok(plan)
}

/// Carry out one planned step. None = done, Some(message) = something stayed on disk.
fn trash_reward(
    item: &RewardTrash,
    boundaries: &std::collections::HashSet<String>,
) -> Option<String> {
    match item {
        RewardTrash::Folder(dir) => {
            if let Some(why) = trash_dir(dir) {
                return Some(why);
            }
            if let Some(parent) = dir.parent() {
                prune_empty_dirs(parent.to_path_buf(), boundaries);
            }
            None
        }
        RewardTrash::Files(files) => {
            let mut failed = Vec::new();
            for f in files.iter().filter(|f| f.exists()) {
                if let Err(e) = recycle(f) {
                    failed.push(format!("{} — {}", f.display(), e));
                }
            }
            (!failed.is_empty()).then(|| failed.join("\n"))
        }
    }
}

/// Run a plan, returns (the rewards whose files are gone, messages for the rest).
fn trash_rewards(
    plan: &[(i64, RewardTrash)],
    boundaries: &std::collections::HashSet<String>,
) -> (Vec<i64>, Vec<String>) {
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for (id, item) in plan {
        match trash_reward(item, boundaries) {
            Some(why) => failed.push(why),
            None => done.push(*id),
        }
    }
    (done, failed)
}

/// A folder that may go to the recycle bin as a whole: no file anywhere inside and not
/// a boundary. A folder with files keeps them whatever its name, they belong to
/// something else (another reward, or something MiColl never indexed).
fn is_empty_tree(dir: &std::path::Path, boundaries: &std::collections::HashSet<String>) -> bool {
    dir.is_dir() && !boundaries.contains(&norm_path(dir)) && !dir_has_files(dir)
}

/// Recycle a folder only when it has no files left, then empty folders above it.
/// Some(message) only when Windows refused.
fn trash_if_empty(
    dir: &std::path::Path,
    boundaries: &std::collections::HashSet<String>,
) -> Option<String> {
    if !is_empty_tree(dir, boundaries) {
        return None;
    }
    if let Some(why) = trash_dir(dir) {
        return Some(why);
    }
    if let Some(parent) = dir.parent() {
        prune_empty_dirs(parent.to_path_buf(), boundaries);
    }
    None
}

/// A rename request from the UI: which item and the new name.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenameItem {
    id: i64,
    name: String,
}

/// A free path in parent for stem (+ extension), adds " (2)", " (3)"...
fn unique_path(parent: &std::path::Path, stem: &str, ext: Option<&str>) -> std::path::PathBuf {
    let build = |n: u32| {
        let base = if n == 0 { stem.to_string() } else { format!("{stem} ({n})") };
        match ext {
            Some(e) if !e.is_empty() => parent.join(format!("{base}.{e}")),
            _ => parent.join(base),
        }
    };
    let mut n = 0;
    loop {
        let p = build(n);
        if !p.exists() || n > 9999 {
            return p;
        }
        n += 1;
    }
}

/// Replace the last part of a relative name.
fn replace_last_segment(rel: &str, new_seg: &str) -> String {
    match rel.rfind(['/', '\\']) {
        Some(i) => format!("{}{}", &rel[..=i], new_seg),
        None => new_seg.to_string(),
    }
}

/// Rename reward folders and update the DB. Two phases (all to temp names, then to
/// the final names) so a batch can reuse names other items currently have.
#[tauri::command]
fn rename_rewards(db: State<Db>, items: Vec<RenameItem>) -> Result<(), String> {
    let conn = db.conn();
    rename_rewards_in(&conn, &items, true)
}

/// rename_rewards on a held connection. log = write the history row (an undo doesn't).
fn rename_rewards_in(conn: &rusqlite::Connection, items: &[RenameItem], log: bool) -> Result<(), String> {
    // resolve everything first
    struct Job {
        id: i64,
        old_folder: String,
        parent: std::path::PathBuf,
        cur_title: String,
        final_stem: String,
        final_title: String,
    }
    let mut jobs: Vec<Job> = Vec::new();
    for it in items {
        let (cur_title, folder) = db::reward_title_folder(conn, it.id)
            .map_err(map_err)?
            .ok_or("Reward not found.")?;
        let title = it.name.trim().to_string();
        let stem = sanitize_name(&title);
        if blank_name(&title) {
            return Err("Name can’t be empty.".into());
        }
        // right in a year (no category folder around it): not a card's or month's name
        let place: Option<(i64, Option<String>)> = conn
            .query_row(
                "SELECT period_id, category FROM rewards WHERE id = ?1",
                rusqlite::params![it.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        if let Some((period_id, None)) = place {
            if db::folder_key(&title) != db::folder_key(&cur_title) {
                check_reward_name(conn, period_id, &title)?;
            }
        }
        let parent = std::path::Path::new(&folder)
            .parent()
            .ok_or("Bad reward path.")?
            .to_path_buf();
        jobs.push(Job { id: it.id, old_folder: folder, parent, cur_title, final_stem: stem, final_title: title });
    }
    // phase 1: each folder to a unique temp name
    let mut temps: Vec<(usize, String)> = Vec::new();
    for (i, j) in jobs.iter().enumerate() {
        let temp = j.parent.join(format!("__micoll_tmp_{}", j.id));
        if std::path::Path::new(&j.old_folder).exists() {
            std::fs::rename(&j.old_folder, &temp).map_err(map_err)?;
        }
        db::apply_reward_rename(conn, j.id, &j.cur_title, &j.old_folder, &temp.to_string_lossy())
            .map_err(map_err)?;
        temps.push((i, temp.to_string_lossy().to_string()));
    }
    // phase 2: each temp to its final name
    let mut finals: Vec<(usize, String)> = Vec::new();
    for (i, temp) in temps {
        let j = &jobs[i];
        let target = unique_path(&j.parent, &j.final_stem, None);
        if std::path::Path::new(&temp).exists() {
            std::fs::rename(&temp, &target).map_err(map_err)?;
        }
        let target_s = target.to_string_lossy().to_string();
        db::apply_reward_rename(conn, j.id, &j.final_title, &temp, &target_s)
            .map_err(map_err)?;
        finals.push((i, target_s));
    }
    // fix the cover if it points at a missing file now (rebuild it from the renamed
    // folder).
    // a valid custom cover stays
    for (i, target) in &finals {
        let id = jobs[*i].id;
        let cover: Option<String> = conn
            .query_row("SELECT cover_image FROM rewards WHERE id = ?1", rusqlite::params![id], |r| {
                r.get::<_, Option<String>>(0)
            })
            .ok()
            .flatten();
        let stale = cover
            .as_deref()
            .map(|c| !std::path::Path::new(c).exists())
            .unwrap_or(true);
        if stale {
            let (_imgs, derived) = indexer::collect_reward_images(std::path::Path::new(target));
            if let Some(c) = derived {
                db::set_reward_cover(conn, id, &c).map_err(map_err)?;
            }
        }
    }
    let (artist, place) = jobs
        .first()
        .and_then(|j| db::reward_scope(conn, j.id).ok().flatten())
        .map(|(_, _, pid)| period_place(conn, pid))
        .unwrap_or((None, None));
    let items = finals
        .iter()
        .map(|(i, target)| {
            let j = &jobs[*i];
            history::Item {
                name: j.final_title.clone(),
                was: Some(j.cur_title.clone()),
                from: real_path(&j.old_folder),
                to: real_path(target),
                id: Some(j.id),
                ..Default::default()
            }
        })
        .filter(|it| it.was.as_deref() != Some(it.name.as_str()) || it.from != it.to)
        .collect();
    if log {
        history::log(
            conn,
            history::Entry { action: "rename", kind: "reward", artist, place, files: history::Files::None, items },
        );
    }
    Ok(())
}

/// Rename image files (keeps the extension) and update the DB. Two phases like
/// rename_rewards.
#[tauri::command]
fn rename_images(db: State<Db>, items: Vec<RenameItem>) -> Result<(), String> {
    let conn = db.conn();
    rename_images_in(&conn, &items, true)
}

/// rename_images on a held connection. log = write the history row (an undo doesn't).
fn rename_images_in(conn: &rusqlite::Connection, items: &[RenameItem], log: bool) -> Result<(), String> {
    struct Job {
        id: i64,
        old_path: String,
        old_rel: String,
        parent: std::path::PathBuf,
        ext: Option<String>,
        final_stem: String,
    }
    let mut jobs: Vec<Job> = Vec::new();
    for it in items {
        let (path, rel, _rid) = db::image_row(conn, it.id).map_err(map_err)?.ok_or("Image not found.")?;
        let stem = sanitize_name(it.name.trim());
        if blank_name(&it.name) {
            return Err("Name can’t be empty.".into());
        }
        let p = std::path::Path::new(&path);
        let parent = p.parent().ok_or("Bad image path.")?.to_path_buf();
        let ext = p.extension().map(|e| e.to_string_lossy().to_string());
        jobs.push(Job {
            id: it.id,
            old_path: path.clone(),
            old_rel: rel.unwrap_or_default(),
            parent,
            ext,
            final_stem: stem,
        });
    }
    // phase 1 -> temp
    let mut temps: Vec<(usize, String)> = Vec::new();
    for (i, j) in jobs.iter().enumerate() {
        let temp = j.parent.join(format!("__micoll_tmp_{}", j.id));
        if std::path::Path::new(&j.old_path).exists() {
            std::fs::rename(&j.old_path, &temp).map_err(map_err)?;
        }
        let temp_s = temp.to_string_lossy().to_string();
        let temp_rel = replace_last_segment(&j.old_rel, "__micoll_tmp");
        db::apply_image_rename(conn, j.id, &j.old_path, &temp_s, &temp_rel).map_err(map_err)?;
        temps.push((i, temp_s));
    }
    // phase 2 -> final
    let mut renamed: Vec<history::Item> = Vec::new();
    for (i, temp) in temps {
        let j = &jobs[i];
        let target = unique_path(&j.parent, &j.final_stem, j.ext.as_deref());
        if std::path::Path::new(&temp).exists() {
            std::fs::rename(&temp, &target).map_err(map_err)?;
        }
        let target_s = target.to_string_lossy().to_string();
        let new_rel = replace_last_segment(
            &j.old_rel,
            target.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default().as_str(),
        );
        db::apply_image_rename(conn, j.id, &temp, &target_s, &new_rel).map_err(map_err)?;
        if target_s != j.old_path {
            renamed.push(history::Item {
                name: file_name_of(&target_s),
                was: Some(file_name_of(&j.old_path)),
                from: Some(j.old_path.clone()),
                to: Some(target_s.clone()),
                id: Some(j.id),
                ..Default::default()
            });
        }
    }
    let (artist, place) = jobs
        .first()
        .and_then(|j| db::image_row(conn, j.id).ok().flatten())
        .map(|(_, _, rid)| reward_place(conn, rid))
        .unwrap_or((None, None));
    if log {
        history::log(
            conn,
            history::Entry { action: "rename", kind: "image", artist, place, files: history::Files::None, items: renamed },
        );
    }
    Ok(())
}

/// A safe folder or file name (organize::sanitize): never empty, never "." or "..",
/// no device names. Joined to a folder it's always right in that folder.
fn sanitize_name(s: &str) -> String {
    organize::sanitize(s)
}

/// Nothing but spaces and dots: no name at all (sanitize_name would make it "_").
fn blank_name(s: &str) -> bool {
    s.trim_matches(|c: char| c == ' ' || c == '.').is_empty()
}

/// Create a user-made artist: optionally empty folders (Platform[/Year/01..12]),
/// a preview image and the release style.
/// "monthly" gets year/month folders and "custom" its year_names, the others stop at the
/// platform.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
fn create_artist(
    app: AppHandle,
    db: State<Db>,
    name: String,
    preview: Option<String>,
    base_dir: Option<String>,
    platforms: Vec<String>,
    years: Vec<i64>,
    months: bool,
    year_names: Vec<String>,
    release_style: Option<String>,
    kind: Option<String>,
) -> Result<i64, String> {
    let conn = db.conn();
    let clean = sanitize_name(&name);
    if blank_name(&name) {
        return Err("Artist name is required.".into());
    }
    // this only makes new creators: it would change an existing one's style and type
    if let Some(known) = db::artist_named(&conn, &clean).map_err(map_err)? {
        return Err(format!("“{known}” already exists."));
    }
    let style = release_style.as_deref().unwrap_or("monthly");
    if !db::RELEASE_STYLES.contains(&style) {
        return Err(format!("Unknown release style '{style}'."));
    }
    for p in &platforms {
        db::check_new_platform(&conn, None, p)?;
    }
    let dated = style == "monthly";
    let no_dates = style == "none";
    // the custom style's years, as their folders are called
    let words: Vec<String> = year_names
        .iter()
        .filter(|_| style == "custom")
        .filter_map(|n| indexer::custom_word(Some(n)))
        .collect();

    // where to create folders (if at all)
    let managed = db::get_setting(&conn, "managed_enabled")
        .map_err(map_err)?
        .as_deref()
        == Some("true");
    let collection = db::get_setting(&conn, "collection_root")
        .map_err(map_err)?
        .filter(|s| !s.trim().is_empty());

    let base: Option<std::path::PathBuf> = if let Some(b) =
        base_dir.as_ref().filter(|s| !s.trim().is_empty())
    {
        Some(std::path::Path::new(b).join(&clean))
    } else if managed {
        collection
            .as_ref()
            .map(|c| std::path::Path::new(c).join("MiColl").join(&clean))
    } else {
        None
    };

    if let Some(base) = base.as_ref() {
        // the folders first: a card whose folders couldn't be made (no write access, the
        // disk gone) isn't created, the user is told why
        let existed = base.exists();
        let mk = |d: &std::path::Path| {
            std::fs::create_dir_all(d).map_err(|e| format!("Couldn't create the folder {}: {e}", d.display()))
        };
        let made = (|| -> Result<(), String> {
            if platforms.is_empty() {
                mk(base)?;
            }
            for p in &platforms {
                let pdir = base.join(sanitize_name(p));
                for word in &words {
                    mk(&pdir.join(word))?;
                }
                if !dated || years.is_empty() {
                    mk(&pdir)?;
                } else {
                    for y in &years {
                        let ydir = pdir.join(y.to_string());
                        if months {
                            for m in 1..=12 {
                                mk(&ydir.join(format!("{:02}", m)))?;
                            }
                        } else {
                            mk(&ydir)?;
                        }
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = made {
            // take back the empty folders this made, never anything with files in it
            if !existed && base.is_dir() && !dir_has_files(base) {
                let _ = std::fs::remove_dir_all(base);
            }
            return Err(e);
        }
        // register the folder so later content gets indexed
        db::add_root(&conn, &base.to_string_lossy(), Some(&clean), None).map_err(map_err)?;
        allow_asset_dir(&app, &base.to_string_lossy());
    }

    let artist_id =
        db::create_artist(&conn, &clean, preview.as_deref(), no_dates).map_err(map_err)?;
    // create_artist only knows the old flag, set the style too ("numbered" needs it)
    db::set_artist_release_style_by_id(&conn, artist_id, style).map_err(map_err)?;

    // optional creator types (comma separated kind)
    if let Some(k) = kind.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let _ = db::set_artist_kind(&conn, artist_id, Some(k));
    }

    // a platform only exists through its periods, so create the periods for the
    // folders: the chosen years/months for monthly, one "Misc" otherwise.
    // Same keys as the indexer, so content dropped in later merges in.
    let seed = |plat: &str, year: Option<i64>, month: Option<i64>| {
        seed_period(&conn, artist_id, &clean, plat, year, month)
    };
    for p in &platforms {
        let p = p.as_str();
        if !words.is_empty() {
            // in the order they were typed, that's the order they sort in
            for word in &words {
                let y = db::custom_year(&conn, artist_id, Some(p), word).map_err(map_err)?;
                seed(p, Some(y), None).map_err(map_err)?;
            }
        } else if dated && !years.is_empty() {
            for &y in &years {
                if months {
                    for m in 1..=12 {
                        seed(p, Some(y), Some(m)).map_err(map_err)?;
                    }
                } else {
                    seed(p, Some(y), None).map_err(map_err)?;
                }
            }
        } else {
            seed(p, None, None).map_err(map_err)?;
        }
    }
    Ok(artist_id)
}

/// An empty period for a new creator's folder.
fn seed_period(
    conn: &rusqlite::Connection,
    artist_id: i64,
    artist: &str,
    platform: &str,
    year: Option<i64>,
    month: Option<i64>,
) -> rusqlite::Result<()> {
    let key = indexer::period_key(artist, Some(platform), year, month, None);
    let label = match year {
        Some(y) => db::custom_label(conn, artist_id, Some(platform), y, month)?
            .unwrap_or_else(|| indexer::fmt_label(y, month)),
        None => db::misc_label(conn, artist_id, Some(platform), month)?,
    };
    indexer::upsert_period(conn, artist_id, Some(platform), year, month, None, &label, &key, false)?;
    Ok(())
}

/// A drop this big (bytes) shows a bar while it's copied for the import.
const STAGE_BAR_FROM: u64 = 64 * 1024 * 1024;

/// Put loose dropped files (single image/video) into a temp reward folder for the import.
/// Returns the folder, or None if nothing needed that (folder/archive dropped).
/// A big copy says how far it is ("fill-progress", phase "copy", tagged with job) and
/// cancel_fill(job) stops it: Err("cancelled"), nothing of it is left.
#[tauri::command]
async fn stage_files_for_import(
    app: AppHandle,
    db: State<'_, Db>,
    paths: Vec<String>,
    job: Option<u64>,
) -> Result<Option<String>, String> {
    let _work = busy::hold("import");
    // read the managed setting here, the frontend doesn't know it yet at this point
    let managed = {
        let conn = db.conn();
        managed_collection(&conn)
    };
    tauri::async_runtime::spawn_blocking(move || -> Result<Option<String>, String> {
        let is_archive = |p: &std::path::Path| {
            matches!(
                p.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref(),
                Some("zip") | Some("rar") | Some("7z")
            )
        };
        // only loose files, folders/archives go the normal way
        let files: Vec<std::path::PathBuf> = paths
            .iter()
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_file() && !is_archive(p))
            .collect();
        if files.is_empty() {
            return Ok(None);
        }
        // folder name: the file's name, else a generic one (can be renamed in the review)
        let reward = if files.len() == 1 {
            files[0]
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .filter(|s| !blank_name(s))
                .map(|s| sanitize_name(&s))
                .unwrap_or_else(|| "New reward".to_string())
        } else {
            "New reward".to_string()
        };
        // unmanaged: put the new reward folder next to the dropped files (not %TEMP%,
        // Windows empties that). The files are MOVED, so there's one copy.
        // Managed mode (and when there's no single source folder) still uses %TEMP%.
        if !managed {
            if let Some(parent) = common_parent(&files) {
                if let Some(dir) = stage_beside_source(&parent, &reward, &files) {
                    return Ok(Some(dir.to_string_lossy().to_string()));
                }
            }
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir()
            .join(format!("micoll-import-{stamp}"))
            .join(&reward);
        let mut plan = space::Plan::default();
        plan.write(&dir, files.iter().map(|f| std::fs::metadata(f).map(|m| m.len()).unwrap_or(0)));
        plan.fits(space::KEEP_FREE)?;
        std::fs::create_dir_all(&dir).map_err(map_err)?;
        let sizes: Vec<u64> = files.iter().map(|f| std::fs::metadata(f).map(|m| m.len()).unwrap_or(0)).collect();
        let total: u64 = sizes.iter().sum();
        // only a copy that takes a moment gets a bar
        let show = total >= STAGE_BAR_FROM;
        let say = |done: u64| {
            if show {
                busy::progress("fill-progress", done, total);
                let _ = app.emit("fill-progress", serde_json::json!({ "job": job, "phase": "copy", "done": done, "total": total }));
            }
        };
        let mut done = 0u64;
        say(0);
        for (f, size) in files.iter().zip(sizes) {
            if let Some(fname) = f.file_name() {
                let dest = unique_dest(&dir, fname);
                let mut said = std::time::Instant::now();
                let copied = transfer::copy_file_checked_with(f, &dest, &mut |n| {
                    if said.elapsed() >= COPY_TICK {
                        said = std::time::Instant::now();
                        say(done + n);
                    }
                    !fill_cancelled(job)
                });
                if let Err(e) = copied {
                    // the temp folder goes, with what's in it already
                    if let Some(stage) = dir.parent() {
                        let _ = std::fs::remove_dir_all(stage);
                    }
                    if let (Some(j), Ok(mut c)) = (job, FILL_CANCELS.lock()) {
                        c.retain(|x| *x != j);
                    }
                    return Err(e);
                }
                done += size;
                say(done);
            }
        }
        Ok(Some(dir.to_string_lossy().to_string()))
    })
    .await
    .map_err(map_err)?
}

/// Read-only: look at a folder and suggest a structure (no DB writes).
#[tauri::command]
async fn analyze_import(db: State<'_, Db>, path: String) -> Result<ImportPlan, String> {
    let _work = busy::hold("import");
    // load the library's platform names first (see indexer::refresh_known_platforms)
    {
        let conn = db.conn();
        indexer::refresh_known_platforms(&conn).map_err(map_err)?;
    }
    tauri::async_runtime::spawn_blocking(move || indexer::analyze(&path))
        .await
        .map_err(|e| e.to_string())
}

/// An incoming reward whose name already exists in that period.
/// Without asking, organize would merge the folders and fail the UNIQUE index,
/// leaving the new card pointing at a deleted folder.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportClash {
    /// Source folder of the incoming row.
    folder: String,
    /// The name both have.
    title: String,
    /// The existing reward (merge target).
    reward_id: i64,
    /// Where its files are now.
    existing_folder: String,
    /// Shelf like "Nora · Patreon · 2026-03".
    location: String,
}

/// An incoming reward whose files are already in the library, under whatever name: the
/// same package imported again with another folder name.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportKnown {
    /// Source folder of the incoming row.
    folder: String,
    /// Its name in the review.
    title: String,
    /// The reward that already has these files.
    reward_id: i64,
    existing_title: String,
    /// Shelf like "Nora · Patreon · 2026-03".
    location: String,
    /// How many of its files are already there, of how many.
    matched: u32,
    files: u32,
}

/// Files the import check skips (Windows' own).
fn import_noise(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == "thumbs.db" || n == "desktop.ini" || n == ".ds_store" || n.starts_with("._")
}

/// Check an import BEFORE writing: which incoming rewards are already in the library by
/// their files (same file name and same size, also for encrypted files), wherever they
/// sit and whatever the folder is called. Most of a reward's files (all of a small one)
/// must be in one existing reward.
#[tauri::command]
async fn import_known(
    db: State<'_, Db>,
    rewards: Vec<indexer::ResolvedReward>,
) -> Result<Vec<ImportKnown>, String> {
    let _work = busy::hold("import");
    use std::collections::HashMap;
    // the library's files by name (lowercase), and where each reward sits
    let (by_name, info) = {
        let conn = db.conn();
        let mut by_name: FilesByName = HashMap::new();
        let mut stmt = conn
            .prepare("SELECT reward_id, file_path, size FROM images")
            .map_err(map_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i64>>(2)?.map(|v| v as u64)))
            })
            .map_err(map_err)?;
        for row in rows.flatten() {
            let name = std::path::Path::new(&row.1)
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if !name.is_empty() {
                by_name.entry(name).or_default().push(row);
            }
        }
        let mut info: HashMap<i64, (String, String)> = HashMap::new();
        let mut stmt = conn
            .prepare(
                "SELECT r.id, r.title, a.name, p.platform, p.label
                   FROM rewards r
                   JOIN periods p ON p.id = r.period_id
                   JOIN artists a ON a.id = p.artist_id
                  WHERE r.status <> 'missing'",
            )
            .map_err(map_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })
            .map_err(map_err)?;
        for (id, title, artist, platform, label) in rows.flatten() {
            let loc = [Some(artist), platform, Some(label)]
                .into_iter()
                .flatten()
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            info.insert(id, (title, loc));
        }
        (by_name, info)
    };

    let (found, learned) = tauri::async_runtime::spawn_blocking(move || known_imports(&rewards, &by_name, &info))
        .await
        .map_err(|e| e.to_string())?;
    // sizes that had to be asked from the disk: kept for next time
    if !learned.is_empty() {
        let conn = db.conn();
        let tx = conn.unchecked_transaction();
        if let Ok(tx) = tx {
            for (path, size) in &learned {
                let _ = tx.execute(
                    "UPDATE images SET size = ?2 WHERE file_path = ?1",
                    rusqlite::params![path, *size as i64],
                );
            }
            let _ = tx.commit();
        }
    }
    if !found.is_empty() {
        achievements::count_once(&db.conn(), achievements::key::DEJA_VU);
    }
    Ok(found)
}

/// The library's files by name (lowercase): (reward id, path, size on disk if known).
type FilesByName = std::collections::HashMap<String, Vec<(i64, String, Option<u64>)>>;

/// import_known's work, off the DB lock: info = reward id -> (title, shelf). Library
/// files are compared by the size stored for them (a stored size is what's on disk: an
/// encrypted copy is OVERHEAD bigger than the incoming plain file); only those without
/// one are looked up, and returned to be stored (path, size).
fn known_imports(
    rewards: &[indexer::ResolvedReward],
    by_name: &FilesByName,
    info: &std::collections::HashMap<i64, (String, String)>,
) -> (Vec<ImportKnown>, Vec<(String, u64)>) {
    use std::collections::{HashMap, HashSet};
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            if ft.is_dir() {
                walk(&p, out);
            } else if ft.is_file() && !import_noise(&e.file_name().to_string_lossy()) {
                out.push(p);
            }
        }
    }
    // library files without a stored size: looked up once each
    let mut sizes: HashMap<String, Option<u64>> = HashMap::new();
    let mut out = Vec::new();
    for r in rewards {
        // root rows have no own folder
        if r.root {
            continue;
        }
        let src = std::path::Path::new(&r.folder);
        let mut files = Vec::new();
        walk(src, &mut files);
        if files.is_empty() {
            continue;
        }
        let mut counts: HashMap<i64, u32> = HashMap::new();
        for f in &files {
            let Some(name) = f.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { continue };
            let Some(cands) = by_name.get(&name) else { continue };
            let Some(size) = crypto::plain_len(f) else { continue };
            let mut hit: HashSet<i64> = HashSet::new();
            for (rid, path, stored) in cands {
                // the same folder again (a rescan, or importing in place) isn't a copy
                if std::path::Path::new(path).starts_with(src) {
                    continue;
                }
                let on_disk = stored.or_else(|| {
                    *sizes
                        .entry(path.clone())
                        .or_insert_with(|| std::fs::metadata(path).ok().map(|m| m.len()))
                });
                if on_disk == Some(size) || on_disk == Some(size + crypto::OVERHEAD) {
                    hit.insert(*rid);
                }
            }
            for rid in hit {
                *counts.entry(rid).or_default() += 1;
            }
        }
        let n = files.len() as u32;
        // a small reward: every file; a bigger one: 4 of 5
        let need = if n <= 3 { n } else { (n * 4).div_ceil(5) };
        let best = counts.into_iter().filter(|(rid, _)| info.contains_key(rid)).max_by_key(|(_, c)| *c);
        if let Some((rid, c)) = best {
            if c >= need {
                let (existing_title, location) = info.get(&rid).cloned().unwrap_or_default();
                out.push(ImportKnown {
                    folder: r.folder.clone(),
                    title: r.title.clone(),
                    reward_id: rid,
                    existing_title,
                    location,
                    matched: c,
                    files: n,
                });
            }
        }
    }
    let learned = sizes.into_iter().filter_map(|(p, s)| s.map(|s| (p, s))).collect();
    (out, learned)
}

/// Name for the clash check (case-insensitive, trimmed).
fn clash_key(s: &str) -> String {
    s.trim().to_lowercase()
}

/// Check an import BEFORE writing: which rows would land on an existing reward name.
#[tauri::command]
fn import_clashes(
    db: State<Db>,
    rewards: Vec<indexer::ResolvedReward>,
) -> Result<Vec<ImportClash>, String> {
    let conn = db.conn();
    let mut out = Vec::new();
    for r in &rewards {
        // root rows have no own folder, so no name to clash
        if r.root {
            continue;
        }
        let (year, month) = match indexer::custom_word(r.custom_year.as_deref()) {
            // names that don't exist yet are a brand-new period too
            Some(name) => {
                let plat = r.platform.as_deref();
                let Some(id) = db::artist_id_by_name(&conn, &r.artist).map_err(map_err)? else {
                    continue;
                };
                let Some(y) = db::custom_year_known(&conn, id, plat, &name).map_err(map_err)? else {
                    continue;
                };
                match indexer::custom_word(r.custom_month.as_deref()) {
                    Some(m) => match db::custom_month_known(&conn, id, plat, y, &m).map_err(map_err)? {
                        Some(m) => (Some(y), Some(m)),
                        None => continue,
                    },
                    None => (Some(y), None),
                }
            }
            None => (r.year, r.month),
        };
        let key = indexer::period_key(&r.artist, r.platform.as_deref(), year, month, r.number);
        let Some(period_id) = db::period_id_by_key(&conn, &key).map_err(map_err)? else {
            continue; // brand-new period: nothing can be in it yet
        };
        let want = clash_key(&r.title);
        let want_cat = r.category.as_deref().map(clash_key);
        let mut stmt = conn
            .prepare(
                "SELECT r.id, r.title, r.folder_path, r.category, p.label
                   FROM rewards r
                   JOIN periods p ON p.id = r.period_id
                  WHERE r.period_id = ?1 AND r.status <> 'missing'",
            )
            .map_err(map_err)?;
        let rows = stmt
            .query_map(rusqlite::params![period_id], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })
            .map_err(map_err)?;
        for row in rows {
            let (id, title, folder_path, category, label) = row.map_err(map_err)?;
            // re-importing the same folder is an update, not a clash
            if clash_key(&folder_path) == clash_key(&r.folder) {
                continue;
            }
            // different categories get different folders, no clash
            if category.as_deref().map(clash_key) != want_cat {
                continue;
            }
            // the title or the folder name being taken counts (they can differ after a
            // rename)
            let taken = clash_key(&title) == want
                || std::path::Path::new(&folder_path)
                    .file_name()
                    .map(|n| clash_key(&n.to_string_lossy()) == want)
                    .unwrap_or(false);
            if !taken {
                continue;
            }
            out.push(ImportClash {
                folder: r.folder.clone(),
                title: r.title.clone(),
                reward_id: id,
                existing_folder: folder_path,
                location: format!(
                    "{} · {} · {}",
                    r.artist,
                    r.platform.as_deref().unwrap_or("Unsorted"),
                    label
                ),
            });
            break; // one warning per incoming row
        }
    }
    Ok(out)
}

/// A release style choice from the import review (artist, or one platform if set).
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StyleChoice {
    artist: String,
    /// "monthly" | "numbered" | "none" | "custom"
    style: String,
    platform: Option<String>,
}

/// Before an import is committed: what it brings into the managed collection fits on that
/// drive (Organize moves it there right after). Err says what's missing.
#[tauri::command]
async fn import_room(db: State<'_, Db>, dek: State<'_, DekState>, folders: Vec<String>) -> Result<(), String> {
    let mut plan = {
        let conn = db.conn();
        if !managed_collection(&conn) {
            return Ok(());
        }
        let root = db::get_setting(&conn, "collection_root").map_err(map_err)?.unwrap_or_default();
        organize::plan(&conn, &root, &folders)?
    };
    if session_key(&dek).is_some() {
        plan.encrypted();
    }
    plan.fits(space::KEEP_FREE)
}

/// Commit an import: write the rewards and remember the source.
#[tauri::command]
fn commit_import(
    app: AppHandle,
    db: State<Db>,
    rewards: Vec<ResolvedReward>,
    source: String,
    styles: Option<Vec<StyleChoice>>,
    open_as_cards: Option<bool>,
) -> Result<ScanSummary, String> {
    let _work = busy::hold("import");
    let conn = db.conn();
    // before anything moves
    for r in &rewards {
        if let Some(p) = r.platform.as_deref() {
            let known = db::artist_id_by_name(&conn, &r.artist).map_err(map_err)?;
            db::check_new_platform(&conn, known, p)?;
        }
    }
    // creators this import makes new (undoing it removes them again when left empty)
    let new_artists: std::collections::HashSet<String> = rewards
        .iter()
        .filter(|r| db::artist_id_by_name(&conn, &r.artist).ok().flatten().is_none())
        .map(|r| r.artist.clone())
        .collect();
    let rewards = free_import_names(&conn, rewards)?;
    let folders: Vec<String> = rewards.iter().map(|r| r.folder.clone()).collect();
    // what's in the library already brings no luck (an import never fails over it)
    if let Err(e) = luck::before_import(&conn, &folders) {
        elog!("micoll: noting the library's pictures skipped: {e}");
    }
    let summary = indexer::commit(&conn, &rewards, open_as_cards).map_err(map_err)?;
    if let Err(e) = luck::imported(&conn, &folders, luck::now()) {
        elog!("micoll: noting the import for its packs skipped: {e}");
    }
    // an import is on purpose, so everything gets the "new" badge (also known folders)
    db::mark_rewards_fresh(&conn, &folders).map_err(map_err)?;
    // the review's "Extra" toggle
    let extras: Vec<String> =
        rewards.iter().filter(|r| r.extra).map(|r| r.folder.clone()).collect();
    db::mark_rewards_extra(&conn, &extras).map_err(map_err)?;
    // and its tiers
    let tiers: Vec<(String, String)> = rewards
        .iter()
        .filter_map(|r| r.tier.as_ref().map(|t| (r.folder.clone(), t.clone())))
        .collect();
    db::set_rewards_tier_by_folder(&conn, &tiers).map_err(map_err)?;
    // update "last edited" of every touched artist
    {
        let mut seen = std::collections::HashSet::new();
        for r in &rewards {
            if seen.insert(r.artist.as_str()) {
                let _ = db::touch_artist_by_name(&conn, &r.artist);
            }
        }
    }
    // save each creator's release style (after commit, so new artists exist)
    for choice in styles.unwrap_or_default() {
        match &choice.platform {
            Some(p) => {
                if let Ok(Some(artist_id)) = db::artist_id_by_name(&conn, &choice.artist) {
                    let _ = db::set_platform_release_style(&conn, artist_id, p, &choice.style);
                }
            }
            None => {
                let _ = db::set_artist_release_style(&conn, &choice.artist, &choice.style);
            }
        }
    }
    // remember the source folder, but never a staging folder (it gets deleted and
    // would show as missing in health). Asset access is granted either way.
    if staging_dir_of(&source).is_none() {
        let _ = db::add_root(&conn, &source, None, None);
    }
    // the history: what came in, with the ids for undo and for jumping to a reward
    {
        use rusqlite::OptionalExtension;
        let mut items = Vec::new();
        for r in &rewards {
            let id: Option<i64> = conn
                .query_row("SELECT id FROM rewards WHERE folder_path = ?1", rusqlite::params![r.folder], |x| x.get(0))
                .optional()
                .ok()
                .flatten();
            let Some(id) = id else { continue };
            let made = if new_artists.contains(&r.artist) {
                db::artist_id_by_name(&conn, &r.artist).ok().flatten()
            } else {
                None
            };
            items.push(history::Item {
                name: r.title.clone(),
                from: Some(r.folder.clone()),
                id: Some(id),
                into: made,
                ..Default::default()
            });
        }
        let first = rewards.first().map(|r| r.artist.clone());
        let one_artist = first.filter(|a| rewards.iter().all(|r| &r.artist == a));
        history::log(
            &conn,
            history::Entry {
                action: "import",
                kind: "reward",
                artist: one_artist,
                place: None,
                files: history::Files::None,
                items,
            },
        );
    }
    // committed: this folder is library content now
    forget_staged(std::path::Path::new(&source));
    // flush to disk right away
    db::checkpoint(&conn);
    allow_asset_dir(&app, &source);
    Ok(summary)
}

/// A reward imported right into a year (or Misc) with the name of one of the year's cards
/// or months becomes "Name (2)": Organize would put it into that card's folder and the
/// next rescan would mix them. Its category folder, when it has one, is what sits in the
/// year, so that one gets the number.
fn free_import_names(
    conn: &rusqlite::Connection,
    mut rewards: Vec<ResolvedReward>,
) -> Result<Vec<ResolvedReward>, String> {
    for r in rewards.iter_mut() {
        if r.root || r.number.is_some() {
            continue;
        }
        // a new creator has no cards yet
        let Some(artist_id) = db::artist_id_by_name(conn, &r.artist).map_err(map_err)? else {
            continue;
        };
        let plat = r.platform.as_deref();
        // where the commit will put it (custom: the typed names, only a known year has cards)
        let (year, in_month) = match indexer::custom_word(r.custom_year.as_deref()) {
            Some(name) => match db::custom_year_known(conn, artist_id, plat, &name).map_err(map_err)? {
                Some(y) => (Some(y), indexer::custom_word(r.custom_month.as_deref()).is_some()),
                None => continue,
            },
            None => (r.year, r.month.is_some()),
        };
        if in_month {
            continue;
        }
        match r.category.as_mut() {
            Some(c) => *c = db::free_reward_name(conn, artist_id, plat, year, None, None, c).map_err(map_err)?,
            None => r.title = db::free_reward_name(conn, artist_id, plat, year, None, None, &r.title).map_err(map_err)?,
        }
    }
    Ok(rewards)
}

/// async so it runs on a worker thread: the import's loading bar follows its
/// "organize-progress" events, a sync command would hold them until the end
#[tauri::command]
async fn organize_collection(app: AppHandle, db: State<'_, Db>) -> Result<OrganizeSummary, String> {
    let _work = busy::hold("import");
    let conn = db.conn();
    let enabled = db::get_setting(&conn, "managed_enabled")
        .map_err(map_err)?
        .as_deref()
        == Some("true");
    if !enabled {
        return Err("Managed library is turned off.".into());
    }
    let root = db::get_setting(&conn, "collection_root")
        .map_err(map_err)?
        .filter(|s| !s.trim().is_empty())
        .ok_or("No collection folder is set.")?;
    let summary =
        organize::organize_collection(&conn, &root, progress_events(&app, "organize-progress"))?;
    // organize changes a lot, flush it
    db::checkpoint(&conn);
    allow_asset_dir(&app, &root);
    Ok(summary)
}

/// After an import into the managed collection: clear what's left of the dropped folder
/// (empty folders, Windows' own files). Never the collection, the inbox folder, a
/// library folder or a drive itself, and nothing inside the collection (Organize keeps
/// that tidy). True if the folder is gone.
#[tauri::command]
fn clear_import_source(db: State<Db>, path: String) -> Result<bool, String> {
    let dir = std::path::PathBuf::from(&path);
    if !dir.is_dir() || dir.parent().is_none() {
        return Ok(false);
    }
    let (collection, keep) = {
        let conn = db.conn();
        let setting = |k: &str| db::get_setting(&conn, k).ok().flatten().filter(|v| !v.trim().is_empty());
        let collection = setting("collection_root");
        let mut keep: Vec<String> = collection.iter().chain(setting(inbox::FOLDER_KEY).iter()).cloned().collect();
        keep.extend(db::list_roots(&conn).map_err(map_err)?.into_iter().map(|r| r.path));
        (collection, keep)
    };
    let here = norm_path(&dir);
    let inside = |outer: &str| here.starts_with(&format!("{outer}\\"));
    // inside the collection: Organize looks after that
    if collection.is_some_and(|c| inside(&norm_path(std::path::Path::new(&c)))) {
        return Ok(false);
    }
    // a protected folder itself, or one of them inside it
    for k in keep {
        let k = norm_path(std::path::Path::new(&k));
        if here == k || k.starts_with(&format!("{here}\\")) {
            return Ok(false);
        }
    }
    Ok(organize::clear_left_over(&dir))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MoveCollectionSummary {
    /// Was an existing MiColl folder moved?
    moved: bool,
    /// How many image paths were updated.
    images: u32,
    /// The new collection root.
    new_root: String,
    /// Everything arrived, but the old folder couldn't be removed completely (a file
    /// was in use): it's left for the user to delete.
    #[serde(skip_serializing_if = "Option::is_none")]
    left_behind: Option<String>,
}

/// Asked to stop move_collection's copy (the Cancel button of its progress window).
static MOVE_COLLECTION_STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Stop a running move_collection. Its copy so far is taken back, the collection stays
/// where it was.
#[tauri::command]
fn cancel_move_collection() {
    MOVE_COLLECTION_STOP.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Move the WHOLE managed collection to a new root (<old>/MiColl -> <new>/MiColl),
/// update all paths and save collection_root. Without an existing folder it just
/// saves the setting. Different from organize_collection.
/// To another disk it's a copy: that runs off the main thread (the window stays alive)
/// with "collection-move-progress" events, and can be cancelled.
#[tauri::command]
async fn move_collection(app: AppHandle, db: State<'_, Db>, new_root: String) -> Result<MoveCollectionSummary, String> {
    let _work = busy::hold("moving the collection");
    let new_root = new_root.trim().to_string();
    if new_root.is_empty() {
        return Err("Pick a destination folder.".into());
    }
    let new_managed = std::path::Path::new(&new_root).join("MiColl");
    let old_managed = {
        let conn = db.conn();
        let old_root = db::get_setting(&conn, "collection_root")
            .map_err(map_err)?
            .filter(|s| !s.trim().is_empty());
        let old_managed = old_root.map(|r| std::path::Path::new(&r).join("MiColl"));
        // no old collection, the same place, or nothing to move: just save the new root
        match old_managed {
            Some(old) if old != new_managed && old.is_dir() => old,
            _ => {
                db::set_setting(&conn, "collection_root", &new_root).map_err(map_err)?;
                return Ok(MoveCollectionSummary { moved: false, images: 0, new_root, left_behind: None });
            }
        }
    };

    // don't overwrite an existing collection at the target
    if new_managed.exists() {
        return Err(format!(
            "A MiColl folder already exists at {}. Pick an empty location (or merge the two folders yourself first).",
            new_managed.display()
        ));
    }

    // the move itself, without holding the database (that would stall everything else)
    MOVE_COLLECTION_STOP.store(false, std::sync::atomic::Ordering::SeqCst);
    let left_behind = {
        let (src, dst, app) = (old_managed.clone(), new_managed.clone(), app.clone());
        tauri::async_runtime::spawn_blocking(move || {
            use tauri::Emitter;
            let report = |phase: &str, files: u64, total_files: u64, bytes: u64, total_bytes: u64| {
                busy::progress("collection-move-progress", bytes, total_bytes);
                let _ = app.emit(
                    "collection-move-progress",
                    serde_json::json!({
                        "phase": phase, "files": files, "totalFiles": total_files,
                        "bytes": bytes, "totalBytes": total_bytes,
                    }),
                );
            };
            move_tree_with(&src, &dst, &report)
        })
        .await
        .map_err(|e| e.to_string())??
    };

    // update all paths under the old root
    let conn = db.conn();
    let old_prefix = old_managed.to_string_lossy().to_string();
    let new_prefix = new_managed.to_string_lossy().to_string();
    let images = db::relink_folder(&conn, &old_prefix, &new_prefix).map_err(map_err)?;

    // sd_origin is a local folder too, so update it here
    // (relink_prefix doesn't touch it, it also runs during transports)
    conn.execute(
        "UPDATE rewards SET sd_origin = ?2 || substr(sd_origin, length(?1)+1)          WHERE substr(sd_origin,1,length(?1)) = ?1",
        rusqlite::params![&old_prefix, &new_prefix],
    )
    .map_err(map_err)?;

    db::set_setting(&conn, "collection_root", &new_root).map_err(map_err)?;
    allow_asset_dir(&app, &new_managed.to_string_lossy());
    history::log(
        &conn,
        history::Entry {
            action: "move",
            kind: "library",
            artist: None,
            place: None,
            files: history::Files::None,
            items: vec![history::Item::moved("MiColl", old_prefix.clone(), new_prefix.clone())],
        },
    );
    db::checkpoint(&conn);
    Ok(MoveCollectionSummary { moved: true, images, new_root, left_behind })
}

/// move_tree for the whole collection: progress per file (phase "copy", then "check" and
/// "clean" with no numbers), and MOVE_COLLECTION_STOP ends the copy, taking it back.
/// Some(path): all of it arrived, but the old folder couldn't be removed completely.
fn move_tree_with(
    src: &std::path::Path,
    dst: &std::path::Path,
    report: &dyn Fn(&str, u64, u64, u64, u64),
) -> Result<Option<String>, String> {
    if dst.starts_with(src) {
        return Err("The new place is inside the collection itself.".into());
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(map_err)?;
    }
    // same disk: one rename, instant
    if std::fs::rename(src, dst).is_ok() {
        return Ok(None);
    }
    // another disk: copy, check every file, and only then remove the source
    let (total_files, total_bytes) = walkdir::WalkDir::new(src)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .fold((0u64, 0u64), |(n, b), e| (n + 1, b + e.metadata().map(|m| m.len()).unwrap_or(0)));
    let (mut files, mut bytes) = (0u64, 0u64);
    let mut last = std::time::Instant::now();
    report("copy", 0, total_files, 0, total_bytes);
    space::room(src, dst, &|_| false, space::KEEP_FREE)?;
    let copied = transfer::copy_tree_with(src, dst, &|_| false, &mut |n| {
        files += 1;
        bytes += n;
        // a few times a second is enough for the bar
        if last.elapsed().as_millis() >= 150 || files == total_files {
            last = std::time::Instant::now();
            report("copy", files, total_files, bytes, total_bytes);
        }
        !MOVE_COLLECTION_STOP.load(std::sync::atomic::Ordering::SeqCst)
    })
    .map_err(|e| {
        if e == transfer::CANCELLED {
            "Stopped. The collection stays where it was, the partial copy was removed.".to_string()
        } else {
            e
        }
    })?;
    report("check", total_files, total_files, total_bytes, total_bytes);
    if let Err(e) = transfer::all_arrived(src, &copied.arrived, &|_| false) {
        copied.undo();
        return Err(e);
    }
    report("clean", total_files, total_files, total_bytes, total_bytes);
    // every file is at the destination now: a source that won't go away completely isn't
    // a reason to stay on it (the paths have to follow the files)
    let _ = std::fs::remove_dir_all(src);
    Ok(src.exists().then(|| src.to_string_lossy().into_owned()))
}

/// Cached thumbnail as base64 data URL.
#[tauri::command]
async fn get_thumbnail(
    app: AppHandle,
    dek: State<'_, DekState>,
    src: String,
    size: Option<u32>,
) -> Result<String, String> {
    let cache = app_cache(&app)?.join("thumbs");
    let size = size.unwrap_or(512);
    let key = session_key(&dek);
    // decoding is CPU heavy, run it on the blocking pool
    tauri::async_runtime::spawn_blocking(move || thumbs::thumb_data_url(&cache, &src, size, key))
        .await
        .map_err(|e| e.to_string())?
}

/// Open a folder in Explorer (showing its contents).
fn open_dir(path: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map_err(map_err)?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
    }
    Ok(())
}

/// Open Explorer with the file/folder selected.
#[tauri::command]
fn show_in_explorer(path: String) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.replace('/', "\\")))
            .spawn()
            .map_err(map_err)?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path; // reveal not implemented for this OS
    }
    Ok(())
}

/// Files Windows would run instead of open: never handed to it.
const RUNNABLE_EXTS: &[&str] = &[
    "exe", "com", "bat", "cmd", "msi", "msp", "scr", "pif", "lnk", "url", "ps1", "psm1", "vbs", "vbe", "js", "jse",
    "wsf", "wsh", "hta", "cpl", "jar", "reg", "inf", "scf", "appref-ms", "application", "msc", "gadget", "settingcontent-ms",
];

/// Open a file with its default app (Photoshop for PSD, PDF reader for PDF...).
/// For the files MiColl can't show itself. Only a file of the library (a picture or
/// file of a reward, or a version of one) and never one Windows would run.
#[tauri::command]
fn open_with_default(app: AppHandle, db: State<Db>, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    if !std::path::Path::new(&path).is_file() {
        return Err(format!("{path} is not there any more."));
    }
    let ext = std::path::Path::new(&path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if RUNNABLE_EXTS.contains(&ext.as_str()) {
        return Err("MiColl doesn't open programs or shortcuts.".into());
    }
    let known: bool = db
        .conn()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM images WHERE file_path = ?1 COLLATE NOCASE)
                 OR EXISTS(SELECT 1 FROM image_versions WHERE file_path = ?1 COLLATE NOCASE)",
            [&path],
            |r| r.get(0),
        )
        .map_err(map_err)?;
    if !known {
        return Err("Only files of the library open from here.".into());
    }
    app.opener().open_path(path, None::<&str>).map_err(map_err)
}

/// Open an artist's own folder (e.g. ...\MiColl\Nora). Taken from a reward path
/// (cut at the artist name), else the managed collection path.
#[tauri::command]
fn reveal_artist(db: State<Db>, artist_id: i64) -> Result<(), String> {
    let conn = db.conn();
    let (name, _) = db::artist_info(&conn, artist_id)
        .map_err(map_err)?
        .ok_or("Artist not found.")?;
    let target = sanitize_name(&name).to_lowercase();

    // cut any reward path at the artist name segment
    let mut dir: Option<std::path::PathBuf> = None;
    for f in db::artist_reward_folders(&conn, artist_id).map_err(map_err)? {
        let parts: Vec<&str> = f.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
        if let Some(idx) = parts.iter().rposition(|s| s.to_lowercase() == target) {
            dir = Some(std::path::PathBuf::from(parts[..=idx].join("\\")));
            break;
        }
    }
    // empty artists: the managed collection location
    if dir.is_none() {
        let managed = db::get_setting(&conn, "managed_enabled")
            .map_err(map_err)?
            .as_deref()
            == Some("true");
        if managed {
            dir = db::get_setting(&conn, "collection_root")
                .map_err(map_err)?
                .filter(|s| !s.trim().is_empty())
                .map(|c| managed_artist_dir(&conn, &c, &name));
        }
    }

    match dir {
        Some(d) if d.exists() => open_dir(&d),
        _ => Err("Couldn't find this artist's folder on disk.".into()),
    }
}

/// The creator's folder, from a reward path (same casing as the stored paths)
/// or the managed layout. Like reveal_artist.
fn artist_dir_on_disk(
    conn: &rusqlite::Connection,
    artist_id: i64,
    name: &str,
) -> Option<std::path::PathBuf> {
    let target = sanitize_name(name).to_lowercase();
    for f in db::artist_reward_folders(conn, artist_id).ok()? {
        let parts: Vec<&str> = f.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
        if let Some(idx) = parts.iter().rposition(|s| s.to_lowercase() == target) {
            return Some(std::path::PathBuf::from(parts[..=idx].join("\\")));
        }
    }
    // creators without files on disk yet: the managed location
    let managed =
        db::get_setting(conn, "managed_enabled").ok().flatten().as_deref() == Some("true");
    if managed {
        return db::get_setting(conn, "collection_root")
            .ok()
            .flatten()
            .filter(|s| !s.trim().is_empty())
            .map(|c| managed_artist_dir(conn, &c, name));
    }
    None
}

/// The folder behind a card, for "Copy path" (Shift + right-click): a creator's, a
/// month's, or with no id the collection's (else the first library folder).
#[tauri::command]
fn folder_path_of(db: State<Db>, kind: String, id: Option<i64>) -> Result<String, String> {
    let conn = db.conn();
    let dir = match (kind.as_str(), id) {
        ("artist", Some(id)) => {
            let (name, _) = db::artist_info(&conn, id).map_err(map_err)?.ok_or("Creator not found.")?;
            artist_dir_on_disk(&conn, id, &name)
        }
        ("period", Some(id)) => period_month_dir(&conn, id),
        ("year", Some(id)) => year_dir_of(&conn, id),
        _ => match db::get_setting(&conn, "collection_root").map_err(map_err)?.filter(|s| !s.trim().is_empty()) {
            Some(root) => {
                let inner = std::path::Path::new(&root).join("MiColl");
                Some(if inner.is_dir() { inner } else { root.into() })
            }
            None => db::list_roots(&conn).map_err(map_err)?.into_iter().next().map(|r| r.path.into()),
        },
    };
    dir.map(|d| d.to_string_lossy().replace('/', "\\"))
        .ok_or_else(|| "Couldn't find this folder.".into())
}

/// Rename a creator. In managed mode the folder is renamed too and all paths updated.
/// Refuses a name another creator uses.
#[tauri::command]
fn rename_artist(
    app: AppHandle,
    db: State<Db>,
    artist_id: i64,
    new_name: String,
) -> Result<(), String> {
    let conn = db.conn();
    rename_artist_in(&app, &conn, artist_id, &new_name, true)
}

/// rename_artist on a held connection. log = write the history row (an undo doesn't).
fn rename_artist_in(
    app: &AppHandle,
    conn: &rusqlite::Connection,
    artist_id: i64,
    new_name: &str,
    log: bool,
) -> Result<(), String> {
    let new_name = new_name.trim().to_string();
    if new_name.is_empty() {
        return Err("Enter a name.".into());
    }
    let (old_name, _) = db::artist_info(conn, artist_id)
        .map_err(map_err)?
        .ok_or("Creator not found.")?;
    if old_name == new_name {
        return Ok(()); // nothing changed
    }
    // only block if a DIFFERENT creator has the name (case changes are fine)
    if db::artist_name_taken(conn, &new_name, artist_id).map_err(map_err)? {
        return Err(format!("A creator named “{new_name}” already exists."));
    }

    // rename the folder and update paths if we can find it
    let mut moved_dir: Option<(String, String)> = None;
    if let Some(old_dir) = artist_dir_on_disk(conn, artist_id, &old_name) {
        if old_dir.is_dir() {
            let new_dir = old_dir
                .parent()
                .map(|p| p.join(sanitize_name(&new_name)))
                .ok_or("Couldn't resolve the new folder path.")?;
            let old_s = old_dir.to_string_lossy().to_string();
            let new_s = new_dir.to_string_lossy().to_string();
            // case-only rename is the same folder on Windows, that's fine
            let case_only =
                old_s.to_lowercase().replace('/', "\\") == new_s.to_lowercase().replace('/', "\\");
            if !case_only && new_dir.exists() {
                return Err(format!(
                    "A folder already exists at {}. Rename or remove it first.",
                    new_dir.display()
                ));
            }
            if old_s != new_s {
                move_tree(&old_dir, &new_dir).map_err(map_err)?;
                relink_dir(conn, &old_s, &new_s).map_err(map_err)?;
                allow_asset_dir(app, &new_s);
                moved_dir = Some((old_s, new_s));
            }
        }
    }

    db::rename_artist(conn, artist_id, &new_name).map_err(map_err)?;
    if log {
        history::log(
            conn,
            history::Entry {
                action: "rename",
                kind: "artist",
                artist: Some(new_name.clone()),
                place: None,
                files: history::Files::None,
                items: vec![history::Item {
                    name: new_name.clone(),
                    was: Some(old_name.clone()),
                    from: moved_dir.as_ref().map(|(o, _)| o.clone()),
                    to: moved_dir.as_ref().map(|(_, n)| n.clone()),
                    id: Some(artist_id),
                    ..Default::default()
                }],
            },
        );
    }
    db::checkpoint(conn);
    Ok(())
}

/// Delete one platform of an artist, optionally trashing its folder.
#[tauri::command]
async fn delete_platform(
    db: State<'_, Db>,
    artist_id: i64,
    platform: String,
    also_files: bool,
) -> Result<(), String> {
    let _work = busy::hold("deleting");
    let conn = db.conn();
    let name = db::artist_info(&conn, artist_id).map_err(map_err)?.map(|(n, _)| n);
    // for the history, read before anything goes
    let h_ids = db::platform_reward_ids(&conn, artist_id, platform.trim()).map_err(map_err)?;
    let h_items = reward_items(&conn, &h_ids);
    let journal = TrashJournal::start();
    let mut snap = history::Snapshot::default();
    let plat_where = format!(
        "artist_id = {artist_id} AND (platform = ?1 OR (?1 = 'Unsorted' AND platform IS NULL))"
    );
    snap.add(&conn, "periods", &plat_where, &[&platform.trim()]);
    snap_rewards(&conn, &mut snap, &ids_sql(&h_ids));

    let mut failed: Vec<String> = Vec::new();
    if also_files {
        let boundaries = delete_boundaries(&conn);
        // this platform's rewards as the library files them
        let ids = db::platform_reward_ids(&conn, artist_id, platform.trim()).map_err(map_err)?;
        let plan = plan_reward_trash(&conn, &ids).map_err(map_err)?;
        let (done, trash_failed) = trash_rewards(&plan, &boundaries);
        if !trash_failed.is_empty() {
            let items = reward_items(&conn, &done);
            db::delete_rewards(&conn, &done).map_err(map_err)?;
            history::log(
                &conn,
                history::Entry {
                    action: "delete",
                    kind: "reward",
                    artist: name.clone(),
                    place: Some(platform.trim().to_string()),
                    files: history::Files::Trash,
                    items,
                },
            );
            return Err(trash_failure_message(&trash_failed));
        }
        // the platform folder itself only when nothing is left in it
        if let Some(name) = &name {
            let managed = db::get_setting(&conn, "managed_enabled")
                .map_err(map_err)?
                .as_deref()
                == Some("true");
            let base: Option<std::path::PathBuf> = if managed {
                db::get_setting(&conn, "collection_root")
                    .map_err(map_err)?
                    .filter(|s| !s.trim().is_empty())
                    .map(|c| managed_artist_dir(&conn, &c, name))
            } else {
                db::list_roots(&conn)
                    .ok()
                    .and_then(|rs| rs.into_iter().find(|r| r.label.as_deref() == Some(name.as_str())))
                    .map(|r| std::path::PathBuf::from(r.path))
            };
            if let Some(base) = base {
                let pdir = base.join(sanitize_name(&platform));
                if let Some(why) = trash_if_empty(&pdir, &boundaries) {
                    failed.push(why);
                }
            }
        }
    }

    if !failed.is_empty() {
        return Err(trash_failure_message(&failed));
    }
    db::delete_artist_platform(&conn, artist_id, platform.trim()).map_err(map_err)?;
    let items = if h_items.is_empty() { vec![history::Item::named(platform.trim())] } else { h_items };
    snap.trashed = journal.take();
    history::log_with_snapshot(
        &conn,
        history::Entry {
            action: "delete",
            kind: "platform",
            artist: name,
            place: Some(platform.trim().to_string()),
            files: if also_files { history::Files::Trash } else { history::Files::Kept },
            items,
        },
        Some(snap),
    );
    Ok(())
}

/// Delete rewards (one, a month or an artist), optionally to the recycle bin.
/// async so it doesn't freeze the main thread.
#[tauri::command]
async fn delete_rewards(
    db: State<'_, Db>,
    reward_ids: Vec<i64>,
    also_files: bool,
) -> Result<(), String> {
    let _work = busy::hold("deleting");
    let conn = db.conn();
    // for the history, read before anything goes
    let (h_artist, h_place) = reward_ids
        .first()
        .and_then(|id| db::reward_scope(&conn, *id).ok().flatten())
        .map(|(_, _, pid)| period_place(&conn, pid))
        .unwrap_or((None, None));
    let h_items: Vec<(i64, history::Item)> = reward_ids
        .iter()
        .filter_map(|id| reward_items(&conn, &[*id]).pop().map(|it| (*id, it)))
        .collect();
    let journal = TrashJournal::start();
    let mut snap = history::Snapshot::default();
    snap_rewards(&conn, &mut snap, &ids_sql(&reward_ids));
    // trash the edit versions of these images first
    let orig_paths = db::image_paths_for_rewards(&conn, &reward_ids).map_err(map_err)?;
    for f in db::version_files_for_orig_paths(&conn, &orig_paths).map_err(map_err)? {
        let vp = std::path::PathBuf::from(&f);
        if vp.exists() {
            let _ = recycle(&vp);
        }
    }
    // only rewards whose files really left the disk leave the library
    let mut removable = reward_ids.clone();
    let mut failed: Vec<String> = Vec::new();
    if also_files {
        let boundaries = delete_boundaries(&conn);
        let plan = plan_reward_trash(&conn, &reward_ids).map_err(map_err)?;
        for (id, item) in &plan {
            if let Some(why) = trash_reward(item, &boundaries) {
                failed.push(why);
                removable.retain(|r| r != id);
            }
        }
    }
    if !removable.is_empty() {
        db::delete_rewards(&conn, &removable).map_err(map_err)?;
        let items = h_items
            .into_iter()
            .filter(|(id, _)| removable.contains(id))
            .map(|(_, it)| it)
            .collect();
        snap.trashed = journal.take();
        history::log_with_snapshot(
            &conn,
            history::Entry {
                action: "delete",
                kind: "reward",
                artist: h_artist,
                place: h_place,
                files: if also_files { history::Files::Trash } else { history::Files::Kept },
                items,
            },
            Some(snap),
        );
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(trash_failure_message(&failed))
    }
}

/// Delete an artist, optionally trashing its folders. Also for empty artists.
#[tauri::command]
async fn delete_artist(
    db: State<'_, Db>,
    artist_id: i64,
    also_files: bool,
) -> Result<(), String> {
    let _work = busy::hold("deleting");
    let conn = db.conn();
    let name = db::artist_info(&conn, artist_id).map_err(map_err)?.map(|(n, _)| n);
    // for the history, read before anything goes
    let h_ids = db::artist_reward_ids(&conn, artist_id).map_err(map_err)?;
    let h_items = reward_items(&conn, &h_ids);
    let journal = TrashJournal::start();
    let mut snap = snap_artist(&conn, artist_id);

    // trash the artist's edit versions first
    let orig_paths = db::image_paths_for_artist(&conn, artist_id).map_err(map_err)?;
    for f in db::version_files_for_orig_paths(&conn, &orig_paths).map_err(map_err)? {
        let vp = std::path::PathBuf::from(&f);
        if vp.exists() {
            let _ = recycle(&vp);
        }
    }

    // the artist's roots aren't boundaries for its own folders, but the rows
    // only go once the files are really gone
    let own_roots: Vec<i64> = match (&name, db::list_roots(&conn)) {
        (Some(name), Ok(roots)) => roots
            .iter()
            .filter(|r| r.label.as_deref() == Some(name.as_str()))
            .map(|r| r.id)
            .collect(),
        _ => Vec::new(),
    };
    let own_root_paths: Vec<String> = match (&name, db::list_roots(&conn)) {
        (Some(name), Ok(roots)) => roots
            .iter()
            .filter(|r| r.label.as_deref() == Some(name.as_str()))
            .map(|r| norm_path(std::path::Path::new(&r.path)))
            .collect(),
        _ => Vec::new(),
    };

    let mut failed: Vec<String> = Vec::new();
    if also_files {
        let mut boundaries = delete_boundaries(&conn);
        for p in &own_root_paths {
            boundaries.remove(p);
        }
        // another creator's reward inside one of these folders keeps its files
        let ids = db::artist_reward_ids(&conn, artist_id).map_err(map_err)?;
        let plan = plan_reward_trash(&conn, &ids).map_err(map_err)?;
        failed.extend(trash_rewards(&plan, &boundaries).1);
        // also trash the artist's base folder
        if let Some(name) = &name {
            let managed = db::get_setting(&conn, "managed_enabled")
                .map_err(map_err)?
                .as_deref()
                == Some("true");
            let base: Option<std::path::PathBuf> = if managed {
                db::get_setting(&conn, "collection_root")
                    .map_err(map_err)?
                    .filter(|s| !s.trim().is_empty())
                    .map(|c| managed_artist_dir(&conn, &c, name))
            } else {
                None
            };
            if let Some(base) = base {
                if !boundaries.contains(&norm_path(&base)) {
                    if let Some(why) = trash_dir(&base) {
                        failed.push(why);
                    }
                }
                if let Some(parent) = base.parent() {
                    prune_empty_dirs(parent.to_path_buf(), &boundaries);
                }
            }
        }
    }

    // anything still on disk keeps the creator in MiColl
    if !failed.is_empty() {
        return Err(trash_failure_message(&failed));
    }
    for id in own_roots {
        let _ = db::remove_root(&conn, id);
    }
    db::delete_artist(&conn, artist_id).map_err(map_err)?;
    let items = if h_items.is_empty() {
        vec![history::Item::named(name.clone().unwrap_or_default())]
    } else {
        h_items
    };
    snap.trashed = journal.take();
    history::log_with_snapshot(
        &conn,
        history::Entry {
            action: "delete",
            kind: "artist",
            artist: name,
            place: None,
            files: if also_files { history::Files::Trash } else { history::Files::Kept },
            items,
        },
        Some(snap),
    );
    Ok(())
}

/// Add a platform to an artist: create its folder and an empty period so it shows
/// as a tab right away. Marks the artist manual.
#[tauri::command]
fn add_artist_platform(
    app: AppHandle,
    db: State<Db>,
    artist_id: i64,
    platform: String,
) -> Result<(), String> {
    let conn = db.conn();
    let (name, _no_dates) = db::artist_info(&conn, artist_id)
        .map_err(map_err)?
        .ok_or("Artist not found.")?;
    let platform = platform.trim();
    db::check_new_platform(&conn, Some(artist_id), platform)?;
    if platform.is_empty() {
        return Err("Platform name is required.".into());
    }

    // the artist's base folder (collection or an existing root)
    let managed = db::get_setting(&conn, "managed_enabled")
        .map_err(map_err)?
        .as_deref()
        == Some("true");
    let base: Option<std::path::PathBuf> = if managed {
        db::get_setting(&conn, "collection_root")
            .map_err(map_err)?
            .filter(|s| !s.trim().is_empty())
            .map(|c| managed_artist_dir(&conn, &c, &name))
    } else {
        db::list_roots(&conn)
            .ok()
            .and_then(|rs| rs.into_iter().find(|r| r.label.as_deref() == Some(name.as_str())))
            .map(|r| std::path::PathBuf::from(r.path))
    };

    if let Some(base) = base.as_ref() {
        let _ = std::fs::create_dir_all(base.join(sanitize_name(platform)));
        let _ = db::add_root(&conn, &base.to_string_lossy(), Some(&name), None);
        allow_asset_dir(&app, &base.to_string_lossy());
    }

    // empty period so the tab shows, same key as the indexer
    db::set_artist_manual(&conn, artist_id, true).map_err(map_err)?;
    let key = indexer::period_key(&name, Some(platform), None, None, None);
    indexer::upsert_period(&conn, artist_id, Some(platform), None, None, None, "Misc", &key, false)
        .map_err(map_err)?;
    Ok(())
}

/// History row + snapshot for deleting images (built first: the rows hold the names
/// and paths). Its reward and period come along, the last image takes the reward.
fn image_delete_entry(conn: &rusqlite::Connection, ids: &[i64], also_files: bool) -> (history::Entry, history::Snapshot) {
    let rows: Vec<(String, i64)> = ids
        .iter()
        .filter_map(|id| db::image_row(conn, *id).ok().flatten())
        .map(|(path, _, rid)| (path, rid))
        .collect();
    let (artist, place) = rows.first().map(|(_, rid)| reward_place(conn, *rid)).unwrap_or((None, None));
    let items = rows.iter().map(|(p, _)| history::Item::at(file_name_of(p), p.clone())).collect();
    let list = ids_sql(ids);
    let mut snap = history::Snapshot::default();
    let rewards = format!("SELECT reward_id FROM images WHERE id IN ({list})");
    let files = format!("SELECT file_path FROM images WHERE id IN ({list})");
    snap.add(conn, "periods", &format!("id IN (SELECT period_id FROM rewards WHERE id IN ({rewards}))"), &[]);
    snap.add(conn, "rewards", &format!("id IN ({rewards})"), &[]);
    snap.add(conn, "images", &format!("id IN ({list})"), &[]);
    snap.add(conn, "reward_collabs", &format!("reward_id IN ({rewards})"), &[]);
    snap.add(conn, "image_versions", &format!("orig_path IN ({files})"), &[]);
    snap.add(conn, "image_active_version", &format!("orig_path IN ({files})"), &[]);
    for t in ["favorites", "wallpaper_favs", "collection_items", "wall_set_items"] {
        snap.add(conn, t, &format!("file_path IN ({files})"), &[]);
    }
    (
        history::Entry {
            action: "delete",
            kind: "image",
            artist,
            place,
            files: if also_files { history::Files::Trash } else { history::Files::Kept },
            items,
        },
        snap,
    )
}

/// Delete one image, optionally trashing the file.
#[tauri::command]
fn delete_image(db: State<Db>, image_id: i64, also_files: bool) -> Result<ImagesDeleted, String> {
    let conn = db.conn();
    delete_images_in(&conn, &[image_id], also_files)
}

/// Delete several images at once (viewer selection), under one DB lock.
#[tauri::command]
fn delete_images(db: State<Db>, image_ids: Vec<i64>, also_files: bool) -> Result<ImagesDeleted, String> {
    let conn = db.conn();
    delete_images_in(&conn, &image_ids, also_files)
}

/// A delete of images: the ones whose file didn't go to the Recycle Bin stay in MiColl
/// (else they'd come back with the next scan), and why.
#[derive(serde::Serialize, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ImagesDeleted {
    /// ids still in MiColl
    kept: Vec<i64>,
    /// files open in other programs: how many per program
    open_in: Vec<OpenIn>,
    /// "name: reason" for any other failure
    failed: Vec<String>,
}

#[derive(serde::Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct OpenIn {
    app: String,
    files: u32,
}

impl ImagesDeleted {
    fn note_open(&mut self, names: &[String]) {
        let app = names.join(", ");
        match self.open_in.iter_mut().find(|o| o.app == app) {
            Some(o) => o.files += 1,
            None => self.open_in.push(OpenIn { app, files: 1 }),
        }
    }
}

fn delete_images_in(conn: &rusqlite::Connection, image_ids: &[i64], also_files: bool) -> Result<ImagesDeleted, String> {
    let journal = TrashJournal::start();
    let mut out = ImagesDeleted::default();
    // the files first: an image whose file stays on the disk stays in MiColl
    if also_files {
        for &image_id in image_ids {
            let Some(p) = db::image_path(conn, image_id).map_err(map_err)? else { continue };
            let path = std::path::Path::new(&p);
            if !path.exists() {
                continue;
            }
            match recycle_why(path) {
                Ok(()) => {}
                Err(Unrecycled::OpenIn(names)) => {
                    out.kept.push(image_id);
                    out.note_open(&names);
                }
                Err(Unrecycled::Other(e)) => {
                    out.kept.push(image_id);
                    out.failed.push(format!("{}: {e}", file_name_of(&p)));
                }
            }
        }
    }
    let gone: Vec<i64> = image_ids.iter().copied().filter(|id| !out.kept.contains(id)).collect();
    if gone.is_empty() {
        return Ok(out);
    }
    let (entry, mut snap) = image_delete_entry(conn, &gone, also_files);
    for &image_id in &gone {
        if let Some(p) = db::image_path(conn, image_id).map_err(map_err)? {
            // always trash its edit versions
            for f in db::version_files_for_orig_paths(conn, &[p]).map_err(map_err)? {
                let vp = std::path::PathBuf::from(&f);
                if vp.exists() {
                    let _ = recycle(&vp);
                }
            }
        }
        db::delete_image(conn, image_id).map_err(map_err)?;
    }
    snap.trashed = journal.take();
    history::log_with_snapshot(conn, entry, Some(snap));
    Ok(out)
}

/// Full size original image as base64 data URL.
#[tauri::command]
async fn read_image(dek: State<'_, DekState>, src: String) -> Result<String, String> {
    let key = session_key(&dek);
    tauri::async_runtime::spawn_blocking(move || thumbs::image_data_url(&src, key))
        .await
        .map_err(|e| e.to_string())?
}

/* ---- archive extraction (zip / rar) ---------------------------------- */

/// Extract a dropped .zip/.rar/.7z and return a folder to import.
/// If everything is in one top folder, that folder is returned.
/// permanent = the folder becomes library content (then in an unmanaged library it's
/// extracted next to the archive instead of into the app cache).
#[tauri::command]
async fn extract_archive(
    app: AppHandle,
    db: State<'_, Db>,
    path: String,
    permanent: Option<bool>,
) -> Result<String, String> {
    let _work = busy::hold("unpacking an archive");
    let managed = {
        let conn = db.conn();
        managed_collection(&conn)
    };
    let cache = app_cache(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let beside = (permanent == Some(true) && !managed)
            .then(|| std::path::Path::new(&path).parent().map(|p| p.to_path_buf()))
            .flatten();
        extract_archive_blocking(&cache, &path, beside.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// After a managed import: send the loose dropped files to the Recycle Bin, each only when
/// a byte-for-byte copy of it is in the library now (the import copied it via staging).
/// Folders and archives are skipped (they have their own way). A file that is itself a
/// library file, or has no identical copy indexed, stays. Returns the ones that stayed
/// although they were loose files.
#[tauri::command]
async fn trash_imported_originals(db: State<'_, Db>, paths: Vec<String>) -> Result<Vec<String>, String> {
    let _work = busy::hold("import");
    let is_archive = |p: &std::path::Path| {
        matches!(
            p.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref(),
            Some("zip") | Some("rar") | Some("7z")
        )
    };
    // per loose file: is it a library file itself, and where could its copy be
    let mut checks: Vec<(String, bool, Vec<String>)> = Vec::new();
    {
        let conn = db.conn();
        for p in &paths {
            let path = std::path::Path::new(p);
            if !path.is_file() || is_archive(path) {
                continue;
            }
            let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                continue;
            };
            let own: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM images WHERE file_path = ?1 COLLATE NOCASE)",
                    rusqlite::params![p],
                    |r| r.get(0),
                )
                .unwrap_or(true);
            let mut stmt = conn
                .prepare("SELECT file_path FROM images WHERE rel_name = ?1 COLLATE NOCASE")
                .map_err(map_err)?;
            let cands: Vec<String> = stmt
                .query_map(rusqlite::params![name], |r| r.get(0))
                .map_err(map_err)?
                .flatten()
                .collect();
            checks.push((p.clone(), own, cands));
        }
    }
    let res = tauri::async_runtime::spawn_blocking(move || {
        let key = |s: &str| s.replace('/', "\\").to_lowercase();
        let mut kept = Vec::new();
        let mut trashed = Vec::new();
        for (p, own, cands) in checks {
            // a file that belongs to the library is never removed here
            if own {
                continue;
            }
            let src = std::path::Path::new(&p);
            let copied = cands
                .iter()
                .any(|c| key(c) != key(&p) && transfer::same_bytes(src, std::path::Path::new(c)));
            if !copied || trash_dir(src).is_some() {
                kept.push(p);
            } else {
                trashed.push(p);
            }
        }
        (kept, trashed)
    })
    .await
    .map_err(|e| e.to_string())?;
    let (kept, trashed) = res;
    if !trashed.is_empty() {
        let conn = db.conn();
        history::log(
            &conn,
            history::Entry {
                action: "trash",
                kind: "source",
                artist: None,
                place: None,
                files: history::Files::Trash,
                items: trashed.iter().map(|p| history::Item::at(file_name_of(p), p.clone())).collect(),
            },
        );
    }
    Ok(kept)
}

/// Re-read rewards from their folders (images, cover, count), like after a move.
fn reindex_rewards(conn: &rusqlite::Connection, ids: &[i64]) -> Result<(), String> {
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    for rid in ids {
        if let Some((title, folder, period_id)) = db::reward_scope(conn, rid).map_err(map_err)? {
            let dir = if folder.contains('\u{1}') {
                period_month_dir(conn, period_id).map(|d| d.join(sanitize_name(&title)))
            } else {
                Some(std::path::PathBuf::from(&folder))
            };
            if let Some(dir) = dir {
                let (images, cover) = indexer::collect_reward_images(&dir);
                db::set_reward_content(conn, rid, &dir.to_string_lossy(), cover.as_deref(), &images)
                    .map_err(map_err)?;
            }
        }
    }
    Ok(())
}

/// Is this Recycle Bin item the path we recycled? Same folder, and the same name. Windows
/// lists files without a known extension ("img 01" for img 01.png), then the extension
/// of the bin's own copy ($R….png, it keeps it) has to match too.
fn bin_item_is(it: &trash::TrashItem, want: &std::path::Path) -> bool {
    let Some(parent) = want.parent() else { return false };
    if norm_path(&it.original_parent) != norm_path(parent) {
        return false;
    }
    let name = it.name.to_string_lossy();
    let Some(file) = want.file_name().map(|f| f.to_string_lossy().to_string()) else { return false };
    if name.eq_ignore_ascii_case(&file) {
        return true;
    }
    match (want.file_stem(), want.extension()) {
        (Some(stem), Some(ext)) => {
            name.eq_ignore_ascii_case(&stem.to_string_lossy())
                && std::path::Path::new(&it.id)
                    .extension()
                    .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(&ext.to_string_lossy()))
        }
        _ => false,
    }
}

/// Take a delete back: the recycled paths come out of the Recycle Bin and the rows
/// from the snapshot go back in. Order, so nothing is left half: check everything
/// (each path still in the bin and free at its old place, kept files still on disk),
/// write the rows in a transaction (anything in the way rolls it back), fetch the
/// files (a failure rolls the rows back), then commit.
fn undo_delete(app: &AppHandle, conn: &rusqlite::Connection, row: &history::Row) -> Result<(), String> {
    let snap = history::get_snapshot(conn, row.id).map_err(map_err)?.ok_or("undo:not-yet:delete")?;
    // the bin's times are UTC like ours; generous, the newest match wins anyway
    let since = history::at_epoch(conn, row.id) - 14 * 3600;
    let mut pending: Vec<trash::TrashItem> = Vec::new();
    if !snap.trashed.is_empty() {
        let bin = trash::os_limited::list().map_err(map_err)?;
        for p in &snap.trashed {
            if std::path::Path::new(p).exists() {
                return Err(format!("undo:taken:{p}"));
            }
            let want = std::path::Path::new(p);
            let hit = bin
                .iter()
                .filter(|it| it.time_deleted >= since && bin_item_is(it, want))
                .max_by_key(|it| it.time_deleted)
                .cloned();
            match hit {
                Some(mut h) => {
                    // the bin may show it without its extension: come back under the full name
                    if let Some(name) = want.file_name() {
                        h.name = name.to_os_string();
                    }
                    pending.push(h)
                }
                None => return Err(format!("undo:gone:{p}")),
            }
        }
    }
    // "only removed from MiColl": the folders must still be where they were
    if row.files.as_deref() == Some("kept") {
        for t in snap.tables.iter().filter(|t| t.table == "rewards") {
            for r in &t.rows {
                let folder = r.get("folder_path").and_then(|v| v.as_str()).unwrap_or_default();
                if !folder.contains('\u{1}') && !std::path::Path::new(folder).exists() {
                    let title = r.get("title").and_then(|v| v.as_str()).unwrap_or(folder);
                    return Err(format!("undo:changed:{title}"));
                }
            }
        }
    }

    let tx = conn.unchecked_transaction().map_err(map_err)?;
    history::restore_rows(&tx, &snap)?;
    // the folders above first (they went last)
    for it in pending.into_iter().rev() {
        let _ = std::fs::create_dir_all(&it.original_parent);
        let path = it.original_path();
        trash::os_limited::restore_all([it])
            .map_err(|e| format!("undo:restore:{} — {e}", path.display()))?;
    }
    tx.commit().map_err(map_err)?;
    for t in snap.tables.iter().filter(|t| t.table == "rewards") {
        for r in &t.rows {
            if let Some(folder) = r.get("folder_path").and_then(|v| v.as_str()) {
                if !folder.contains('\u{1}') {
                    allow_asset_dir(app, folder);
                }
            }
        }
    }
    Ok(())
}

/// What an undo took back, for the toast.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct UndoDone {
    action: String,
    kind: String,
    names: Vec<String>,
}

/// Same place on disk (Windows paths don't care about case or slash direction).
fn same_path(a: &str, b: &str) -> bool {
    norm_path(std::path::Path::new(a)) == norm_path(std::path::Path::new(b))
}

/// Take a history row back (Ctrl+Z = the newest one, the History's button = that one).
/// Renames and moves only. Everything is checked first: if anything was changed since
/// (renamed again, moved, deleted) or something else sits at the old place, nothing is
/// touched. Errors are codes the UI words: undo:nothing, undo:already,
/// undo:not-yet:<action>, undo:changed:<name>, undo:taken:<path>.
#[tauri::command]
fn undo_history(
    app: AppHandle,
    db: State<Db>,
    dek: State<DekState>,
    id: Option<i64>,
) -> Result<UndoDone, String> {
    let done = undo_history_run(app, db.clone(), dek, id)?;
    achievements::count_db(&db, achievements::key::UNDOS, 1);
    Ok(done)
}

fn undo_history_run(
    app: AppHandle,
    db: State<Db>,
    dek: State<DekState>,
    id: Option<i64>,
) -> Result<UndoDone, String> {
    let _work = busy::hold("undo");
    let key = session_key(&dek);
    let conn = db.conn();
    let row = match id {
        Some(id) => history::get(&conn, id),
        None => history::latest_open(&conn),
    }
    .map_err(map_err)?
    .ok_or("undo:nothing")?;
    if row.undone {
        return Err("undo:already".into());
    }
    if !history::undoable(&row) {
        return Err(format!("undo:not-yet:{}", row.action));
    }
    let changed = |name: &str| format!("undo:changed:{name}");
    let taken = |p: &str| format!("undo:taken:{p}");
    let names: Vec<String> = row.items.iter().map(|i| i.was.clone().unwrap_or_else(|| i.name.clone())).collect();

    match (row.action.as_str(), row.kind.as_str()) {
        ("rename", "reward") => {
            for it in &row.items {
                let (title, folder) = db::reward_title_folder(&conn, it.id.unwrap_or_default())
                    .map_err(map_err)?
                    .ok_or_else(|| changed(&it.name))?;
                let moved_since = it.to.as_deref().is_some_and(|to| !same_path(to, &folder));
                if title != it.name || moved_since {
                    return Err(changed(&it.name));
                }
                if let Some(from) = &it.from {
                    if !same_path(from, &folder) && std::path::Path::new(from).exists() {
                        return Err(taken(from));
                    }
                }
            }
            let back: Vec<RenameItem> = row
                .items
                .iter()
                .map(|i| RenameItem { id: i.id.unwrap_or_default(), name: i.was.clone().unwrap_or_default() })
                .collect();
            rename_rewards_in(&conn, &back, false)?;
        }
        ("rename", "image") => {
            for it in &row.items {
                let (path, _, _) = db::image_row(&conn, it.id.unwrap_or_default())
                    .map_err(map_err)?
                    .ok_or_else(|| changed(&it.name))?;
                if it.to.as_deref().is_some_and(|to| !same_path(to, &path)) {
                    return Err(changed(&it.name));
                }
                if let Some(from) = &it.from {
                    if !same_path(from, &path) && std::path::Path::new(from).exists() {
                        return Err(taken(from));
                    }
                }
            }
            // rename_images keeps the extension, it wants the bare name
            let back: Vec<RenameItem> = row
                .items
                .iter()
                .map(|i| {
                    let was = i.was.clone().unwrap_or_default();
                    let stem = std::path::Path::new(&was)
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or(was);
                    RenameItem { id: i.id.unwrap_or_default(), name: stem }
                })
                .collect();
            rename_images_in(&conn, &back, false)?;
        }
        ("rename", "artist") => {
            let it = &row.items[0];
            let id = it.id.unwrap_or_default();
            let (name, _) = db::artist_info(&conn, id).map_err(map_err)?.ok_or_else(|| changed(&it.name))?;
            if name != it.name {
                return Err(changed(&it.name));
            }
            let was = it.was.clone().unwrap_or_default();
            if db::artist_name_taken(&conn, &was, id).map_err(map_err)? {
                return Err(taken(&was));
            }
            rename_artist_in(&app, &conn, id, &was, false)?;
        }
        ("rename", "collection") => {
            let it = &row.items[0];
            let id = it.id.unwrap_or_default();
            let name: Option<String> = conn
                .query_row("SELECT name FROM collections WHERE id = ?1", rusqlite::params![id], |r| r.get(0))
                .ok();
            if name.as_deref() != Some(it.name.as_str()) {
                return Err(changed(&it.name));
            }
            db::rename_collection(&conn, id, it.was.as_deref().unwrap_or_default()).map_err(map_err)?;
        }
        // a mark: only when each still has the value it was given, then all go back
        ("mark", kind) => {
            for it in &row.items {
                let (id, field) = (it.id.unwrap_or_default(), it.field.as_deref().unwrap_or_default());
                let now = history::mark_value(&conn, kind, id, field).map_err(map_err)?.ok_or_else(|| changed(&it.name))?;
                if Some(&now.1) != it.after.as_ref() {
                    return Err(changed(&it.name));
                }
            }
            for it in &row.items {
                let (id, field) = (it.id.unwrap_or_default(), it.field.as_deref().unwrap_or_default());
                history::set_mark_value(&conn, kind, id, field, it.before.as_deref().unwrap_or_default())
                    .map_err(map_err)?;
            }
        }
        ("move", "reward") => {
            for it in &row.items {
                let (_, folder, _) = db::reward_scope(&conn, it.id.unwrap_or_default())
                    .map_err(map_err)?
                    .ok_or_else(|| changed(&it.name))?;
                let (from, to) = (it.from.as_deref().unwrap_or_default(), it.to.as_deref().unwrap_or_default());
                if !same_path(&folder, to) || !std::path::Path::new(to).is_dir() {
                    return Err(changed(&it.name));
                }
                if std::path::Path::new(from).exists() {
                    return Err(taken(from));
                }
                if db::period_scope(&conn, it.back.unwrap_or_default()).map_err(map_err)?.is_none() {
                    return Err(changed(&it.name));
                }
            }
            for it in &row.items {
                let (from, to) = (it.from.as_deref().unwrap_or_default(), it.to.as_deref().unwrap_or_default());
                move_tree(std::path::Path::new(to), std::path::Path::new(from)).map_err(map_err)?;
                db::move_reward(&conn, it.id.unwrap_or_default(), it.back.unwrap_or_default(), to, from)
                    .map_err(map_err)?;
                if let Some(parent) = std::path::Path::new(from).parent() {
                    allow_asset_dir(&app, &parent.to_string_lossy());
                }
            }
        }
        ("move", "image") => {
            for it in &row.items {
                let (from, to) = (it.from.as_deref().unwrap_or_default(), it.to.as_deref().unwrap_or_default());
                if !std::path::Path::new(to).is_file() {
                    return Err(changed(&it.name));
                }
                if std::path::Path::new(from).exists() {
                    return Err(taken(from));
                }
                if db::reward_scope(&conn, it.back.unwrap_or_default()).map_err(map_err)?.is_none() {
                    return Err(changed(&it.name));
                }
            }
            let mut rewards = Vec::new();
            for it in &row.items {
                let (from, to) = (it.from.as_deref().unwrap_or_default(), it.to.as_deref().unwrap_or_default());
                if let Some(parent) = std::path::Path::new(from).parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if !move_file_checked(std::path::Path::new(to), std::path::Path::new(from)) {
                    return Err(changed(&it.name));
                }
                db::relink_exact(&conn, to, from).map_err(map_err)?;
                rewards.push(it.back.unwrap_or_default());
                rewards.push(it.into.unwrap_or_default());
            }
            reindex_rewards(&conn, &rewards)?;
        }
        ("delete", _) => {
            undo_delete(&app, &conn, &row)?;
        }
        ("relink", _) => {
            // back onto the old paths (and not found again by the next rescan)
            let moves: Vec<(String, String)> =
                row.items.iter().filter_map(|i| Some((i.from.clone()?, i.to.clone()?))).collect();
            fileprint::undo(&conn, &moves).map_err(map_err)?;
        }
        ("import", "reward") => {
            undo_import(&app, &conn, &row, key)?;
        }
        ("phone", _) => {
            bridge::undo_phone(&conn, &row, &|p| recycle(p).map_err(map_err))?;
        }
        _ => return Err(format!("undo:not-yet:{}", row.action)),
    }
    history::mark_undone(&conn, row.id);
    db::checkpoint(&conn);
    Ok(UndoDone { action: row.action, kind: row.kind, names })
}

/// What undoing an import does with one reward's files.
enum ImportBack {
    /// Already where they came from (no managed collection) or gone: only MiColl forgets it.
    Stay,
    /// Back to the folder it was imported from.
    Move(std::path::PathBuf),
    /// That folder is gone (an unpacked archive, a staging copy): to the Recycle Bin.
    Trash,
}

/// Undo an import: the rewards leave MiColl, their files go back to where they were
/// imported from (decrypted if encryption is on), or to the Recycle Bin when that place
/// is gone. Creators the import made are removed again if nothing is left in them.
/// Everything is checked first; a reward with another reward inside its folder, or
/// something new at the old place, stops it before anything moves.
fn undo_import(
    app: &AppHandle,
    conn: &rusqlite::Connection,
    row: &history::Row,
    key: Option<[u8; 32]>,
) -> Result<(), String> {
    use std::path::{Path, PathBuf};
    let changed = |n: &str| format!("undo:changed:{n}");
    let taken = |p: &str| format!("undo:taken:{p}");
    let ids: Vec<i64> = row.items.iter().filter_map(|i| i.id).collect();
    let mut plans: Vec<(i64, PathBuf, ImportBack)> = Vec::new();
    for it in &row.items {
        let id = it.id.unwrap_or_default();
        let (_, folder, _) = db::reward_scope(conn, id).map_err(map_err)?.ok_or_else(|| changed(&it.name))?;
        let from = it.from.clone().unwrap_or_default();
        let now = PathBuf::from(&folder);
        // another reward (not from this import) in or under this folder would come along
        let prefix = format!("{}{}", folder.trim_end_matches(['\\', '/']), std::path::MAIN_SEPARATOR);
        let others: i64 = conn
            .query_row(
                &format!(
                    "SELECT COUNT(*) FROM rewards WHERE id NOT IN ({}) AND (folder_path = ?1 OR substr(folder_path, 1, length(?2)) = ?2)",
                    ids_sql(&ids)
                ),
                rusqlite::params![folder, prefix],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        if others > 0 {
            return Err(changed(&it.name));
        }
        let back = if same_path(&folder, &from) || !now.exists() {
            ImportBack::Stay
        } else if Path::new(&from).exists() {
            return Err(taken(&from));
        } else if Path::new(&from).parent().is_some_and(|p| p.is_dir()) {
            ImportBack::Move(PathBuf::from(&from))
        } else {
            ImportBack::Trash
        };
        plans.push((id, now, back));
    }
    // a folder inside one that moves comes along with it
    let moving: Vec<PathBuf> = plans
        .iter()
        .filter(|(_, _, b)| !matches!(b, ImportBack::Stay))
        .map(|(_, p, _)| p.clone())
        .collect();
    for (id, now, back) in &plans {
        let inside = moving.iter().any(|m| m != now && now.starts_with(m));
        if !inside {
            match back {
                ImportBack::Stay => {}
                ImportBack::Move(dest) => {
                    move_back_out(now, dest, key)?;
                    if let Some(parent) = dest.parent() {
                        allow_asset_dir(app, &parent.to_string_lossy());
                    }
                }
                ImportBack::Trash => {
                    recycle(now).map_err(|e| format!("undo:restore:{e}"))?;
                }
            }
        }
        // each reward leaves MiColl right after its files, so a failure halfway
        // never leaves a row pointing at a folder that's gone
        db::delete_rewards(conn, &[*id]).map_err(map_err)?;
    }
    let made: std::collections::HashSet<i64> = row.items.iter().filter_map(|i| i.into).collect();
    for artist_id in made {
        let left: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rewards r JOIN periods p ON r.period_id = p.id WHERE p.artist_id = ?1",
                rusqlite::params![artist_id],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        if left == 0 {
            db::delete_artist(conn, artist_id).map_err(map_err)?;
        }
    }
    Ok(())
}

/// Move a reward folder out of the collection (import undo). Plain files: the checked
/// move_tree. Encrypted ones are written back decrypted, every file checked, and the
/// collection copy only goes when all of them arrived.
fn move_back_out(src: &std::path::Path, dest: &std::path::Path, key: Option<[u8; 32]>) -> Result<(), String> {
    let files: Vec<std::path::PathBuf> = walkdir::WalkDir::new(src)
        .follow_links(false)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| e.path().to_path_buf())
        .collect();
    let encrypted = files.iter().any(|f| crypto::file_is_encrypted(f));
    if !encrypted {
        return move_tree(src, dest).map_err(map_err);
    }
    let mut written: Vec<std::path::PathBuf> = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(src).map_err(map_err)?;
        let out = dest.join(rel);
        let res = (|| -> Result<(), String> {
            if out.exists() {
                return Err(format!("undo:taken:{}", out.display()));
            }
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p).map_err(map_err)?;
            }
            let data = read_decrypted(f, key)?;
            std::fs::write(&out, &data).map_err(map_err)?;
            let ok = std::fs::metadata(&out).map(|m| m.len() == data.len() as u64).unwrap_or(false);
            if !ok {
                return Err(format!("undo:restore:short copy of {}", out.display()));
            }
            Ok(())
        })();
        if let Err(e) = res {
            // take back what was written, the collection copy stays untouched
            for w in &written {
                let _ = std::fs::remove_file(w);
            }
            return Err(e);
        }
        written.push(out);
    }
    std::fs::remove_dir_all(src).map_err(map_err)
}

/// Where a reward lives now (creator + period), for the history's links. None if it's
/// gone, or if `name` is given and the reward with that id has another title (ids of
/// deleted rewards get reused, the link must not open a different reward).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct RewardPlace {
    artist_id: i64,
    period_id: i64,
}

#[tauri::command]
fn locate_reward(db: State<Db>, id: i64, name: Option<String>) -> Result<Option<RewardPlace>, String> {
    use rusqlite::OptionalExtension;
    let conn = db.conn();
    let found: Option<(String, RewardPlace)> = conn
        .query_row(
            "SELECT r.title, p.artist_id, r.period_id FROM rewards r JOIN periods p ON r.period_id = p.id WHERE r.id = ?1",
            rusqlite::params![id],
            |r| Ok((r.get(0)?, RewardPlace { artist_id: r.get(1)?, period_id: r.get(2)? })),
        )
        .optional()
        .map_err(map_err)?;
    Ok(found.and_then(|(title, place)| match &name {
        Some(n) if *n != title => None,
        _ => Some(place),
    }))
}

/// The activity history, newest first (`before` = an id for the next page).
#[tauri::command]
fn list_history(db: State<Db>, before: Option<i64>, limit: Option<i64>) -> Result<Vec<history::Row>, String> {
    let conn = db.conn();
    history::list(&conn, before, limit.unwrap_or(100).clamp(1, 500)).map_err(map_err)
}

/// Empty the activity history (only the log, nothing else changes).
#[tauri::command]
fn clear_history(db: State<Db>) -> Result<(), String> {
    let conn = db.conn();
    history::clear(&conn).map_err(map_err)
}

/// Delete an archive's temporary unpack folder (extract_archive without `permanent`)
/// once its files are copied. Only touches folders under the cache's "extracted".
#[tauri::command]
fn discard_extracted(app: AppHandle, path: String) -> Result<(), String> {
    let base = app_cache(&app)?.join("extracted");
    let p = std::path::Path::new(&path);
    // <cache>/extracted/<nanos>/<name> -> remove the <nanos> folder
    let Some(run) = p.ancestors().find(|a| a.parent() == Some(base.as_path())) else {
        return Err("Not an unpack folder".to_string());
    };
    std::fs::remove_dir_all(run).map_err(map_err)
}

/// Send a file or folder to the recycle bin. reason "import" = the dropped archive after
/// its import (logged in the history).
#[tauri::command]
fn trash_path(db: State<Db>, path: String, reason: Option<String>) -> Result<(), String> {
    if std::path::Path::new(&path).exists() {
        recycle(std::path::Path::new(&path))?;
        if reason.as_deref() == Some("import") {
            let conn = db.conn();
            history::log(
                &conn,
                history::Entry {
                    action: "trash",
                    kind: "source",
                    artist: None,
                    place: None,
                    files: history::Files::Trash,
                    items: vec![history::Item::at(file_name_of(&path), path.clone())],
                },
            );
        }
    }
    Ok(())
}

/// beside = Some(dir) extracts into dir, None into the app cache.
/// if beside fails, fall back to the cache
fn extract_archive_blocking(
    cache: &std::path::Path,
    path: &str,
    beside: Option<&std::path::Path>,
) -> Result<String, String> {
    let p = std::path::Path::new(path);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("archive");
    let dest = match beside {
        // the archive name is fine, just avoid a clash with a neighbour
        Some(parent) => unique_dir(parent, &sanitize_name(stem)),
        // a unique parent with a child named like the archive, so the reward name is clean
        None => {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            cache.join("extracted").join(nanos.to_string()).join(sanitize_name(stem))
        }
    };
    // (an archive that can't be listed says why when it's unpacked)
    let mut plan = space::Plan::default();
    plan.write(&dest, unpacked_sizes(p).into_iter());
    plan.fits(space::KEEP_FREE)?;
    if let Err(e) = std::fs::create_dir_all(&dest) {
        if beside.is_some() {
            return extract_archive_blocking(cache, path, None);
        }
        return Err(map_err(e));
    }

    let lower = path.to_lowercase();
    let extracted = if lower.ends_with(".zip") {
        extract_zip(p, &dest)
    } else if lower.ends_with(".rar") {
        extract_rar(p, &dest)
    } else if lower.ends_with(".7z") {
        sevenz_rust::decompress_file(p, &dest).map_err(|e| format!("7z extract: {e}"))
    } else {
        return Err("Unsupported archive — only .zip, .rar and .7z are supported.".into());
    };
    if let Err(e) = extracted {
        // don't leave a half extracted folder behind
        if beside.is_some() {
            let _ = std::fs::remove_dir_all(&dest);
        }
        return Err(e);
    }
    if beside.is_some() {
        remember_staged(&dest, Staged::Unpacked);
    }
    Ok(descend_single(&dest).to_string_lossy().to_string())
}

/// The sizes of the files in an archive, empty when it can't be listed.
fn unpacked_sizes(path: &std::path::Path) -> Vec<u64> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let list = || -> Option<Vec<u64>> {
        Some(match ext.as_str() {
            "zip" => {
                let mut zip = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
                (0..zip.len()).filter_map(|i| zip.by_index_raw(i).ok().map(|e| e.size())).collect()
            }
            "rar" => {
                let list = unrar::Archive::new(path).open_for_listing().ok()?;
                list.flatten().filter(|e| e.is_file()).map(|e| e.unpacked_size).collect()
            }
            "7z" => sevenz_rust::Archive::open(path).ok()?.files.iter().map(|f| f.size()).collect(),
            _ => return None,
        })
    };
    list().unwrap_or_default()
}

fn extract_zip(path: &std::path::Path, dest: &std::path::Path) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("read zip: {e}"))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("zip entry {i}: {e}"))?;
        // enclosed_name strips .. and absolute parts (zip-slip safe)
        // an unsafe path stops the unpack instead of being left out quietly (the
        // archive would go to the recycle bin with that file missing)
        let rel = match entry.enclosed_name() {
            Some(p) => p.to_path_buf(),
            None => return Err(format!("zip entry “{}” has an unsafe path", entry.name())),
        };
        let out = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(map_err)?;
        } else {
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent).map_err(map_err)?;
            }
            let mut w = std::fs::File::create(&out).map_err(map_err)?;
            // the reader checks the CRC at the end, the length is checked here
            let n = std::io::copy(&mut entry, &mut w).map_err(map_err)?;
            if n != entry.size() {
                return Err(format!("zip entry “{}” came out incomplete", entry.name()));
            }
        }
    }
    Ok(())
}

fn extract_rar(path: &std::path::Path, dest: &std::path::Path) -> Result<(), String> {
    let mut archive = unrar::Archive::new(path)
        .open_for_processing()
        .map_err(|e| format!("open rar: {e}"))?;
    while let Some(header) = archive.read_header().map_err(|e| format!("rar header: {e}"))? {
        archive = if header.entry().is_file() {
            header
                .extract_with_base(dest)
                .map_err(|e| format!("rar extract: {e}"))?
        } else {
            header.skip().map_err(|e| format!("rar skip: {e}"))?
        };
    }
    Ok(())
}

/// If dir has exactly one entry and it's a folder, return it.
fn descend_single(dir: &std::path::Path) -> std::path::PathBuf {
    if let Ok(rd) = std::fs::read_dir(dir) {
        let entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        if entries.len() == 1 {
            let only = entries[0].path();
            if only.is_dir() {
                return only;
            }
        }
    }
    dir.to_path_buf()
}

/* ---- image editing (object remover + crop) --------------------------- */

/// Erase the masked area with the classic fill (no AI).
/// image_b64 = current image, mask_b64 = PNG with the painted area.
/// Returns a PNG data URL. Runs on the blocking pool.
#[tauri::command]
async fn edit_inpaint(app: AppHandle, image_b64: String, mask_b64: String) -> Result<String, String> {
    let out = tauri::async_runtime::spawn_blocking(move || {
        let mut img = edit::decode_rgba(&image_b64)?;
        let mask = edit::decode_mask(&mask_b64, img.width(), img.height())?;
        edit::remove_region(&mut img, &mask);
        edit::encode_png_data_url(&img)
    })
    .await
    .map_err(|e| e.to_string())??;
    ach(&app, achievements::key::ERASED, 1);
    Ok(out)
}

/// Same with the AI engine (local LaMa), needs the model.
#[tauri::command]
async fn edit_inpaint_ai(
    app: AppHandle,
    image_b64: String,
    mask_b64: String,
) -> Result<String, String> {
    let _work = busy::hold("AI edit");
    let data = app_data(&app)?;
    let out = tauri::async_runtime::spawn_blocking(move || {
        let mut img = edit::decode_rgba(&image_b64)?;
        let mask = edit::decode_mask(&mask_b64, img.width(), img.height())?;
        ai::inpaint_lama(&data, &mut img, &mask)?;
        edit::encode_png_data_url(&img)
    })
    .await
    .map_err(|e| e.to_string())??;
    ach(&app, achievements::key::ERASED, 1);
    Ok(out)
}

/// Expand tool: put the image on a width x height canvas at (x, y) and fill the new
/// border, mode "ai" (LaMa, grows in strips), "hq" (LaMa + Stable Diffusion, drawn with
/// seed) or "blur" (blurred copy behind it). fit_w x fit_h: shrink the picture to that
/// first (the editor's output size). people (HQ only): someone reaches to the edge, see
/// diffusion::refine_people (the picture stays untouched, the edge is drawn in detail).
/// One expand at a time, the editor's or the phone's (bridge.rs, /api/expand): see
/// claim_expand.
static EXPAND_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tests that take the one expand place run one after the other.
#[cfg(test)]
pub(crate) static EXPAND_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The one expand that may run: held while it does. Dropping it frees the place and
/// takes back a "Stop" that came too late.
pub(crate) struct ExpandClaim(());

/// The place for an expand, None while another one runs (the editor's or the phone's).
pub(crate) fn claim_expand() -> Option<ExpandClaim> {
    use std::sync::atomic::Ordering::SeqCst;
    EXPAND_RUNNING.compare_exchange(false, true, SeqCst, SeqCst).ok()?;
    ai::STOP.store(false, SeqCst);
    Some(ExpandClaim(()))
}

impl Drop for ExpandClaim {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering::SeqCst;
        ai::STOP.store(false, SeqCst);
        EXPAND_RUNNING.store(false, SeqCst);
    }
}

/// The canvas is at most 16000 px a side and the picture (iw x ih at x, y) lies on it.
pub(crate) fn expand_fits(width: u32, height: u32, iw: u32, ih: u32, x: u32, y: u32) -> Result<(), String> {
    if width == 0 || height == 0 || width > 16_000 || height > 16_000 {
        return Err("That size is out of range.".into());
    }
    if iw == 0 || ih == 0 || x.checked_add(iw).is_none_or(|r| r > width) || y.checked_add(ih).is_none_or(|b| b > height) {
        return Err("The image doesn't fit on that canvas.".into());
    }
    Ok(())
}

/// The model an expand mode needs is missing: what to say, None when it's there.
pub(crate) fn expand_model_missing(data: &std::path::Path, mode: &str) -> Option<&'static str> {
    if matches!(mode, "ai" | "hq") && !ai::model_ready(data, ai::Model::Lama) {
        return Some("The AI model isn't downloaded yet.");
    }
    if mode == "hq" && !ai::model_ready(data, ai::Model::Sd15) {
        return Some("The HQ model isn't downloaded yet.");
    }
    None
}

/// The expand itself (the editor's and the phone's): img on a width x height canvas at
/// (x, y), the border filled. report(phase, done, total): phase "" for "ai" (its strips),
/// "layout", "loading" and "detail" for "hq".
#[allow(clippy::too_many_arguments)]
pub(crate) fn expand_picture(
    data: &std::path::Path,
    img: &image::RgbaImage,
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    mode: &str,
    seed: u64,
    people: bool,
    report: &dyn Fn(&str, u32, u32),
) -> Result<image::RgbaImage, String> {
    expand_fits(width, height, img.width(), img.height(), x, y)?;
    Ok(match mode {
        "ai" => {
            let mut out = ai::outpaint_lama(data, img, width, height, x, y, &|d, t| report("", d, t))?;
            // the strips already held the colour, this adds the picture's grain
            ai::hold_edge_colour(&mut out, img, x, y, 0);
            out
        }
        // LaMa lays out the border, Stable Diffusion redraws it (see diffusion.rs)
        "hq" => {
            if let Some(e) = expand_model_missing(data, mode) {
                return Err(e.into());
            }
            let mut laid = ai::outpaint_lama(data, img, width, height, x, y, &|d, t| report("layout", d, t))?;
            ai::check_stop()?;
            // Stable Diffusion loads its files for every run, that takes a few seconds
            report("loading", 0, 0);
            // SD may blend a bit further into the picture than LaMa (it's drawn at a
            // lower resolution, a wider fade hides that)
            let band = ((width.min(height) as f32 * 0.02).round() as u32).clamp(8, 48);
            if people {
                // LaMa's layout blends into the picture's edge: put the picture back
                // as it was, people mode never touches it
                image::imageops::replace(&mut laid, img, x as i64, y as i64);
                let mut out = diffusion::refine_people(
                    &ai::model_path(data, ai::Model::Sd15),
                    &laid,
                    (x, y, img.width(), img.height()),
                    band,
                    seed,
                    &|d, t| report("detail", d, t),
                )?;
                // SD tints and darkens a plain backdrop too
                ai::hold_edge_colour(&mut out, img, x, y, 0);
                return Ok(out);
            }
            let mut out = diffusion::refine(
                &ai::model_path(data, ai::Model::Sd15),
                &laid,
                (x, y, img.width(), img.height()),
                band,
                seed,
                &|d, t| report("detail", d, t),
            )?;
            ai::hold_edge_colour(&mut out, img, x, y, band);
            out
        }
        "blur" => edit::expand_blur(img, width, height, x, y),
        other => return Err(format!("unknown expand mode '{other}'")),
    })
}

/// "Stop" while an expand runs: it ends at the next strip or step with ai::STOPPED.
#[tauri::command]
fn cancel_expand() {
    if EXPAND_RUNNING.load(std::sync::atomic::Ordering::SeqCst) {
        ai::STOP.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    busy::no_more();
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn edit_expand(
    app: AppHandle,
    image_b64: String,
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    mode: String,
    seed: Option<u64>,
    fit_w: Option<u32>,
    fit_h: Option<u32>,
    people: Option<bool>,
    // "Make 5 at once": which try this is and of how many (one bar over all of them)
    run: Option<u32>,
    runs: Option<u32>,
) -> Result<String, String> {
    let mut work = busy::hold("AI expand");
    let runs = runs.unwrap_or(1).max(1);
    let run = run.unwrap_or(1).clamp(1, runs);
    // how far this try is (0 to 1), as a part of all of them
    let part = move |one: f64| {
        let all = (f64::from(run - 1) + one) / f64::from(runs);
        busy::progress("expand-progress", (all * 1000.0) as u64, 1000);
    };
    if run > 1 {
        part(0.0);
    }
    if width == 0 || height == 0 || width > 16_000 || height > 16_000 {
        return Err("That size is out of range.".into());
    }
    let data = app_data(&app)?;
    // (the phone may be expanding a picture on this PC)
    let claim = claim_expand().ok_or("The phone is expanding a picture on this PC right now. Try again when it's done.")?;
    let counter = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let mut img = edit::decode_rgba(&image_b64)?;
        // the output size: shrink the picture first (far fewer pixels for the AI to fill)
        if let (Some(fw), Some(fh)) = (fit_w, fit_h) {
            if fw > 0 && fh > 0 && (fw, fh) != img.dimensions() {
                img = image::imageops::resize(&img, fw, fh, image::imageops::FilterType::Lanczos3);
            }
        }
        // "3 / 8" in the editor's busy note, a big picture takes a while. HQ: the layout
        // is the first half of the bar, the detail the second (like the phone's)
        let report = |phase: &str, done: u32, total: u32| {
            use tauri::Emitter;
            if phase.is_empty() {
                part(f64::from(done) / f64::from(total.max(1)));
                let _ = app.emit("expand-progress", serde_json::json!({ "done": done, "total": total }));
                return;
            }
            if total > 0 {
                let half = f64::from(done) / f64::from(total) / 2.0;
                part(if phase == "detail" { 0.5 + half } else { half });
            }
            let _ = app.emit("expand-progress", serde_json::json!({ "phase": phase, "done": done, "total": total }));
        };
        let out = expand_picture(&data, &img, width, height, x, y, &mode, seed.unwrap_or(7), people == Some(true), &report)?;
        edit::encode_png_data_url(&out)
    })
    .await;
    drop(claim);
    let res = res.map_err(|e| e.to_string())?;
    // the window comes with the next try (not after a stop or an error)
    if res.is_ok() && run < runs {
        work.more_follows();
    }
    if res.is_ok() {
        ach(&counter, achievements::key::EXPAND, 1);
    }
    res
}

/// Resize to width x height with Lanczos.
#[tauri::command]
async fn edit_resize(image_b64: String, width: u32, height: u32) -> Result<String, String> {
    if width == 0 || height == 0 || width > 16_000 || height > 16_000 {
        return Err("That size is out of range.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let img = edit::decode_rgba(&image_b64)?;
        let resized =
            image::imageops::resize(&img, width, height, image::imageops::FilterType::Lanczos3);
        edit::encode_png_data_url(&resized)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Upscale to width x height with Real-ESRGAN 4x (tiled), then to the exact size.
#[tauri::command]
async fn edit_upscale(
    app: AppHandle,
    image_b64: String,
    width: u32,
    height: u32,
) -> Result<String, String> {
    let _work = busy::hold("AI edit");
    if width == 0 || height == 0 || width > 16_000 || height > 16_000 {
        return Err("That size is out of range.".into());
    }
    let data = app_data(&app)?;
    let up = tauri::async_runtime::spawn_blocking(move || {
        let img = edit::decode_rgba(&image_b64)?;
        let up = ai::upscale(&data, &img, width, height)?;
        edit::encode_png_data_url(&up)
    })
    .await
    .map_err(|e| e.to_string())??;
    ach(&app, achievements::key::UPSCALED, 1);
    Ok(up)
}

/// Cut out the subject with IS-Net (background transparent). feather softens the edge.
/// Returns a PNG data URL.
#[tauri::command]
async fn edit_cutout(
    app: AppHandle,
    image_b64: String,
    feather: Option<u32>,
) -> Result<String, String> {
    let _work = busy::hold("AI edit");
    let data = app_data(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let img = edit::decode_rgba(&image_b64)?;
        let cut = ai::cutout(&data, &img, feather.unwrap_or(0))?;
        edit::encode_png_data_url(&cut)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A mask of a picture for the viewer's holo, as a PNG data URL: "subject" (white =
/// subject) or "depth" (white = near). Without `image_b64` only a mask that is there already (else None). With it
/// (a small copy of the picture as it's shown) the mask is made and kept. While paging
/// fast only the last one asked for is made, the others get "skipped".
#[tauri::command]
async fn holo_mask(
    app: AppHandle,
    dek: State<'_, DekState>,
    kind: String,
    path: String,
    ratio: u32,
    image_b64: Option<String>,
) -> Result<Option<String>, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ASKED: AtomicU64 = AtomicU64::new(0);
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let kind = match kind.as_str() {
        "subject" => thumbs::MaskKind::Subject,
        "depth" => thumbs::MaskKind::Depth,
        other => return Err(format!("unknown mask '{other}'")),
    };
    // only counts the ones that have to be made
    let mine = ASKED.fetch_add(image_b64.is_some() as u64, Ordering::SeqCst) + image_b64.is_some() as u64;
    let key = session_key(&dek);
    let cache = app_cache(&app)?.join("previews");
    let data = app_data(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let png = match (thumbs::cached_mask(&cache, kind, &path, ratio, key)?, image_b64) {
            (Some(png), _) => png,
            (None, None) => return Ok(None),
            (None, Some(b64)) => {
                let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
                if ASKED.load(Ordering::SeqCst) != mine {
                    return Err("skipped".to_string());
                }
                let img = edit::decode_rgba(&b64)?;
                let mask = match kind {
                    thumbs::MaskKind::Subject => ai::matte(&data, &img)?,
                    _ => ai::depth(&data, &img)?,
                };
                thumbs::keep_mask(&cache, kind, &path, ratio, key, mask)?
            }
        };
        Ok(Some(format!("data:image/png;base64,{}", B64.encode(png))))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A mask for the phone's holo of a picture, as a PNG. The one of the viewer when it's there
/// already, else it's made and kept like that one.
fn phone_mask(data: &std::path::Path, cache: &std::path::Path, kind: thumbs::MaskKind, path: &str, key: Option<[u8; 32]>) -> Result<Vec<u8>, String> {
    let small = thumbs::thumb_jpeg(cache, path, 1024, key)?;
    let img = image::load_from_memory(&small).map_err(|e| e.to_string())?.to_rgba8();
    let ratio = (img.width() as f64 * 1000.0 / img.height().max(1) as f64).round() as u32;
    let kept = cache.join("previews");
    if let Some(png) = thumbs::cached_mask(&kept, kind, path, ratio, key)? {
        return Ok(png);
    }
    let mask = match kind {
        thumbs::MaskKind::Depth => ai::depth(data, &img)?,
        _ => ai::matte(data, &img)?,
    };
    thumbs::keep_mask(&kept, kind, path, ratio, key, mask)
}

/// The holo of a picture at rest, as a JPEG data URL. The window draws it once and hands
/// it over to be kept (`image_b64`); without it only one that's there already. `look` =
/// which foil, how strong.
#[tauri::command]
async fn holo_still(
    app: AppHandle,
    dek: State<'_, DekState>,
    path: String,
    look: u32,
    image_b64: Option<String>,
) -> Result<Option<String>, String> {
    let key = session_key(&dek);
    let cache = app_cache(&app)?.join("previews");
    tauri::async_runtime::spawn_blocking(move || {
        let kind = thumbs::MaskKind::Still;
        if let Some(b64) = image_b64 {
            let bytes = b64d(b64.rsplit(',').next().unwrap_or_default())?;
            if !bytes.starts_with(&[0xff, 0xd8]) {
                return Err("not a JPEG".to_string());
            }
            thumbs::keep_bytes(&cache, kind, &path, look, key, &bytes)?;
            return Ok(None);
        }
        let kept = thumbs::cached_mask(&cache, kind, &path, look, key)?;
        Ok(kept.map(|b| format!("data:image/jpeg;base64,{}", B64.encode(b))))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Is an AI model downloaded ("lama" = remover, "esrgan" = upscaler, "isnet" = cutout,
/// "depth" = holo) + size.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AiModelStatus {
    ready: bool,
    size_mb: Option<u64>,
    /// the download URL (the dialog shows exactly this)
    url: &'static str,
    /// the model folder
    folder: String,
}

/// Load an AI model into memory without running it (see ai::warm).
#[tauri::command]
async fn ai_warm(app: AppHandle, model: String) -> Result<(), String> {
    let m = ai::Model::from_id(&model)?;
    let data = app_data(&app)?;
    tauri::async_runtime::spawn_blocking(move || ai::warm(&data, m))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn ai_model_status(app: AppHandle, model: Option<String>) -> Result<AiModelStatus, String> {
    let m = ai::Model::from_id(model.as_deref().unwrap_or("lama"))?;
    let data = app_data(&app)?;
    let ready = ai::model_ready(&data, m);
    let size_mb = if ready {
        ai::model_bytes(&data, m).map(|b| b / (1024 * 1024))
    } else {
        None
    };
    let folder = ai::model_path(&data, m)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok(AiModelStatus { ready, size_mb, url: m.url(), folder })
}

/// Download an AI model once, emits ai-model-progress { model, done, total }.
#[tauri::command]
async fn ai_model_download(app: AppHandle, model: Option<String>) -> Result<(), String> {
    let _work = busy::hold("downloading an AI model");
    let id = model.unwrap_or_else(|| "lama".to_string());
    let m = ai::Model::from_id(&id)?;
    let data = app_data(&app)?;
    let app2 = app.clone();
    let id2 = id.clone();
    tauri::async_runtime::spawn_blocking(move || {
        ai::download_model(&data, m, |done, total| {
            busy::progress("ai-model-progress", done, total);
            let _ = app2.emit(
                "ai-model-progress",
                serde_json::json!({ "model": id2, "done": done, "total": total }),
            );
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    let _ = app.emit(
        "ai-model-progress",
        serde_json::json!({ "model": id, "done": 1u64, "total": 1u64, "ready": true }),
    );
    Ok(())
}

/// Shrink a rough brushed area to the object inside (no AI).
/// Returns the selection as a rose PNG data URL.
#[tauri::command]
async fn edit_detect(
    image_b64: String,
    mask_b64: String,
    strength: Option<f32>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let img = edit::decode_rgba(&image_b64)?;
        let mask = edit::decode_mask(&mask_b64, img.width(), img.height())?;
        let refined = edit::detect_object(&img, &mask, strength.unwrap_or(0.5));
        edit::encode_mask_rose(&refined)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Save an edited image. "copy" = <stem>_edited.png next to it, "overwrite" = replace
/// the original (in its own format). Returns the path.
#[tauri::command]
async fn edit_save(
    dek: State<'_, DekState>,
    image_b64: String,
    src_path: String,
    mode: String,
) -> Result<String, String> {
    let key = session_key(&dek);
    tauri::async_runtime::spawn_blocking(move || {
        let img = edit::decode_rgba(&image_b64)?;
        let src = std::path::Path::new(&src_path);
        let (dest, bytes) = if mode == "overwrite" {
            // keep the path/format, RGB for formats without alpha
            let fmt = image::ImageFormat::from_path(src).unwrap_or(image::ImageFormat::Png);
            let dynimg = image::DynamicImage::ImageRgba8(img);
            let out = match fmt {
                image::ImageFormat::Jpeg | image::ImageFormat::Bmp => {
                    image::DynamicImage::ImageRgb8(dynimg.to_rgb8())
                }
                _ => dynimg,
            };
            let mut buf = Vec::new();
            out.write_to(&mut std::io::Cursor::new(&mut buf), fmt)
                .map_err(|e| format!("encode {src_path}: {e}"))?;
            (src.to_path_buf(), buf)
        } else {
            // copy: "<stem>_edited.png", "_edited2"... if it exists
            let dir = src.parent().unwrap_or_else(|| std::path::Path::new("."));
            let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("image");
            let mut dest = dir.join(format!("{stem}_edited.png"));
            let mut n = 2;
            while dest.exists() {
                dest = dir.join(format!("{stem}_edited{n}.png"));
                n += 1;
            }
            let mut buf = Vec::new();
            image::DynamicImage::ImageRgba8(img)
                .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
                .map_err(|e| format!("encode copy: {e}"))?;
            (dest, buf)
        };
        // encrypt the output if encryption is on and unlocked
        let to_write = match key {
            Some(k) => crypto::Dek::from_bytes(k).encrypt_bytes(&bytes),
            None => bytes,
        };
        crypto::atomic_write(&dest, &to_write)?;
        Ok(dest.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Max long edge of a saved cover crop (covers are shown small).
const COVER_MAX_EDGE: u32 = 2048;

/// Where cover crops are saved: the app data folder, next to the versions.
fn covers_dir<R: tauri::Runtime, M: Manager<R>>(app: &M) -> Result<std::path::PathBuf, String> {
    Ok(app_data(app)?.join("covers"))
}

/// Turn a crop into a cover: max COVER_MAX_EDGE, JPEG unless it really uses
/// transparency. Returns bytes + extension. (Full size PNG crops were ~50 MB.)
fn encode_cover(img: image::RgbaImage) -> Result<(Vec<u8>, &'static str), String> {
    let (w, h) = img.dimensions();
    let dynimg = image::DynamicImage::ImageRgba8(img);
    // only shrink, never enlarge
    let dynimg = if w.max(h) > COVER_MAX_EDGE {
        dynimg.resize(COVER_MAX_EDGE, COVER_MAX_EDGE, image::imageops::FilterType::Lanczos3)
    } else {
        dynimg
    };
    let transparent = dynimg.as_rgba8().is_some_and(|i| i.pixels().any(|p| p[3] < 255));
    let mut bytes = Vec::new();
    if transparent {
        dynimg
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .map_err(|e| format!("encode cover: {e}"))?;
        Ok((bytes, "png"))
    } else {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90)
            .encode_image(&dynimg.to_rgb8())
            .map_err(|e| format!("encode cover: {e}"))?;
        Ok((bytes, "jpg"))
    }
}

/// Save a cropped cover and return its path. Encrypted when unlocked.
/// Saved in <app data>/covers, not in the collection (a reward folder is the
/// creator's content, not ours). Travels with a portable copy and survives
/// moves/renames/MiSD.
#[tauri::command]
async fn save_cover_crop(
    app: AppHandle,
    dek: State<'_, DekState>,
    image_b64: String,
    from: Option<String>,
) -> Result<String, String> {
    let key = session_key(&dek);
    let dir = covers_dir(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let img = edit::decode_rgba(&image_b64)?;
        let (bytes, ext) = encode_cover(img)?;
        std::fs::create_dir_all(&dir).map_err(map_err)?;
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let mut dest = dir.join(format!("cover_{ts}.{ext}"));
        let mut n = 2;
        while dest.exists() {
            dest = dir.join(format!("cover_{ts}_{n}.{ext}"));
            n += 1;
        }
        let to_write = match key {
            Some(k) => crypto::Dek::from_bytes(k).encrypt_bytes(&bytes),
            None => bytes,
        };
        crypto::atomic_write(&dest, &to_write)?;
        // which picture it's from (a holo card of the picture is one of the crop too)
        if let Some(from) = from {
            let _ = crops::made(&app.state::<Db>().conn(), &dest, &from);
        }
        Ok(dest.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Attach a saved copy to the same reward as the original (no full rescan).
#[tauri::command]
fn index_added_image(db: State<Db>, reference_path: String, new_path: String) -> Result<bool, String> {
    let conn = db.conn();
    db::add_image_beside(&conn, &reference_path, &new_path).map_err(map_err)
}

/* ---- Alts: other versions of a reward, as zips in its _Alts folder ------ */

/// The reward's folder, if it's on this PC (not a virtual or MiSD-moved one).
fn alt_reward_dir(db: &Db, reward_id: i64) -> Result<Option<std::path::PathBuf>, String> {
    let conn = db.conn();
    let folder = db::reward_folder(&conn, reward_id).map_err(map_err)?;
    Ok(folder
        .filter(|f| !f.is_empty() && !f.contains('\u{1}'))
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_dir()))
}

#[tauri::command]
fn list_reward_alts(db: State<Db>, reward_id: i64) -> Result<Vec<alts::Alt>, String> {
    Ok(alt_reward_dir(&db, reward_id)?.map(|d| alts::list(&d)).unwrap_or_default())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AltsAdded {
    added: u32,
    /// what couldn't be added, and why
    failed: Vec<String>,
    /// added, but something to know (an original that couldn't be removed)
    notes: Vec<String>,
}

/// Add zips and folders as alts. Both are MOVED: a zip goes into `_Alts`, a folder is
/// packed into a zip there and then goes to the Recycle Bin. Nothing of the library
/// itself (a reward's folder or one around it) is taken. Emits alt-progress.
#[tauri::command]
async fn add_reward_alts(
    app: AppHandle,
    db: State<'_, Db>,
    dek: State<'_, DekState>,
    reward_id: i64,
    paths: Vec<String>,
) -> Result<AltsAdded, String> {
    let _work = busy::hold("adding alts");
    let key = session_key(&dek);
    let reward_dir = alt_reward_dir(&db, reward_id)?
        .ok_or("This reward's folder isn't on this PC (is it on the MiSD disk?)")?;
    let library: Vec<String> = {
        let conn = db.conn();
        let mut stmt = conn
            .prepare("SELECT folder_path FROM rewards WHERE folder_path IS NOT NULL AND folder_path <> ''")
            .map_err(map_err)?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(map_err)?;
        rows.flatten().filter(|f| !f.contains('\u{1}')).collect()
    };
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = alts::dir_of(&reward_dir);
        let mut out = AltsAdded { added: 0, failed: Vec::new(), notes: Vec::new() };
        for p in &paths {
            let src = std::path::Path::new(p);
            let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone());
            if alts::overlaps(p, &reward_dir.to_string_lossy()) || library.iter().any(|f| alts::overlaps(p, f)) {
                out.failed.push(format!("{name}: it's part of your library"));
                continue;
            }
            if let Err(e) = std::fs::create_dir_all(&dir) {
                out.failed.push(format!("{name}: {e}"));
                continue;
            }
            if src.is_dir() {
                let dest = alts::free_name(&dir, &name);
                let mut tick = |done: u64, total: u64| {
                    busy::progress("alt-progress", done, total);
                    let _ = app2.emit("alt-progress", serde_json::json!({ "name": name, "done": done, "total": total }));
                };
                match alts::zip_folder(src, &dest, key, &mut tick) {
                    Ok(()) => {
                        out.added += 1;
                        if let Err(e) = recycle(src) {
                            out.notes.push(format!("{name} was packed, but the folder couldn't go to the Recycle Bin: {e}"));
                        }
                    }
                    Err(e) => out.failed.push(format!("{name}: {e}")),
                }
            } else if src.is_file() && alts::is_zip(src) {
                let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                match alts::move_zip(src, &alts::free_name(&dir, &stem)) {
                    Ok(note) => {
                        out.added += 1;
                        out.notes.extend(note);
                    }
                    Err(e) => out.failed.push(format!("{name}: {e}")),
                }
            } else {
                out.failed.push(format!("{name}: only zip files and folders can be alts"));
            }
        }
        // nothing went in: no empty _Alts left behind
        let _ = std::fs::remove_dir(&dir);
        if out.added > 0 {
            applog::write("info", "alts", &format!("added {} alt(s) to {}", out.added, reward_dir.display()));
        }
        out
    })
    .await
    .map_err(|e| e.to_string())
}

/// An alt to the Recycle Bin (only a zip right inside an `_Alts` folder).
#[tauri::command]
fn remove_reward_alt(path: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    let parent = p.parent().ok_or("not an alt")?;
    if !indexer::is_alts_dir(parent) || !p.is_file() || !alts::is_zip(p) {
        return Err("not an alt".into());
    }
    recycle(p)?;
    let _ = std::fs::remove_dir(parent);
    Ok(())
}

/* ---- Wallpaper Hub: desktop slideshows over every creator (wallsets.rs) ---- */

/// The hub slideshow running now: the one MiColl started last, while Windows still runs
/// a slideshow (the user may have picked another background since).
fn active_wall_set(conn: &rusqlite::Connection) -> Option<i64> {
    let id = db::get_setting(conn, wallsets::ACTIVE_KEY).ok().flatten()?.parse().ok()?;
    desktop_slideshow_running().then_some(id)
}

#[cfg(target_os = "windows")]
fn with_desktop_wallpaper<T: Send>(
    f: impl FnOnce(&windows::Win32::UI::Shell::IDesktopWallpaper) -> windows::core::Result<T> + Send,
) -> Result<T, String> {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
    // shell + COM on its own STA thread (like set_slideshow_sta)
    std::thread::scope(|s| {
        s.spawn(|| unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let out = CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL)
                .and_then(|wp| f(&wp))
                .map_err(|e| e.message());
            if hr.is_ok() {
                CoUninitialize();
            }
            out
        })
        .join()
        .unwrap_or_else(|_| Err("the wallpaper call crashed".into()))
    })
}

fn desktop_slideshow_running() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::Shell::DSS_SLIDESHOW;
        with_desktop_wallpaper(|wp| unsafe { wp.GetStatus() })
            .map(|st| st.0 & DSS_SLIDESHOW.0 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    false
}

#[tauri::command]
fn list_wall_sets(db: State<Db>) -> Result<Vec<wallsets::WallSet>, String> {
    let conn = db.conn();
    let mut sets = wallsets::list(&conn).map_err(map_err)?;
    let active = active_wall_set(&conn);
    let lock = lockscreen::running(&conn);
    let saver = screensaver::options(&conn).set;
    for s in &mut sets {
        s.saver = Some(s.id) == saver;
        s.active = Some(s.id) == active;
        s.lock = Some(s.id) == lock;
    }
    Ok(sets)
}

#[tauri::command]
fn create_wall_set(db: State<Db>, name: String) -> Result<i64, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the slideshow a name.".into());
    }
    let conn = db.conn();
    wallsets::create(&conn, name).map_err(map_err)
}

/// Start a hub slideshow on the desktop (Windows runs one at a time).
fn start_wall_set(conn: &rusqlite::Connection, id: i64) -> Result<(), String> {
    let (minutes, fit, shuffle) = wallsets::get(conn, id).map_err(map_err)?.ok_or("That slideshow is gone.")?;
    let files = wallsets::shown_files(conn, id).map_err(map_err)?;
    if files.is_empty() {
        return Err("None of its pictures can be a wallpaper right now (missing, encrypted or not a picture).".into());
    }
    apply_slideshow(files, Some(minutes as u32), Some(fit), Some(shuffle))?;
    db::set_setting(conn, wallsets::ACTIVE_KEY, &id.to_string()).map_err(map_err)
}

/// A change to the running slideshow goes to the desktop right away.
fn refresh_if_active(conn: &rusqlite::Connection, id: i64) -> Result<(), String> {
    if active_wall_set(conn) == Some(id) {
        start_wall_set(conn, id)?;
    }
    Ok(())
}

#[tauri::command]
fn update_wall_set(
    app: AppHandle,
    db: State<Db>,
    id: i64,
    name: Option<String>,
    minutes: Option<i64>,
    fit: Option<String>,
    shuffle: Option<bool>,
) -> Result<(), String> {
    let conn = db.conn();
    wallsets::update(&conn, id, name.as_deref(), minutes, fit.as_deref(), shuffle).map_err(map_err)?;
    if minutes.is_some() || fit.is_some() || shuffle.is_some() {
        refresh_if_active(&conn, id)?;
    }
    // on the lock screen only the fit shows right away, the rest with the next picture
    if fit.is_some() && lockscreen::running(&conn) == Some(id) {
        std::thread::spawn(move || {
            if let Err(e) = lockscreen::change(&app, lockscreen::Step::Same) {
                crate::elog!("micoll: lock screen: {e}");
            }
        });
    }
    Ok(())
}

/// Where the hub shows a slideshow (wallsets::show_in).
#[tauri::command]
fn show_wall_set_in(db: State<Db>, id: i64, place: String, how: String) -> Result<(), String> {
    let conn = db.conn();
    wallsets::show_in(&conn, id, &place, &how)
}

/// Delete a slideshow (no file is touched). Running, the desktop keeps showing it.
#[tauri::command]
fn delete_wall_set(db: State<Db>, id: i64) -> Result<(), String> {
    let conn = db.conn();
    if db::get_setting(&conn, wallsets::ACTIVE_KEY).ok().flatten().as_deref() == Some(id.to_string().as_str()) {
        let _ = db::set_setting(&conn, wallsets::ACTIVE_KEY, "");
    }
    if db::get_setting(&conn, lockscreen::ACTIVE_KEY).ok().flatten().as_deref() == Some(id.to_string().as_str()) {
        let _ = lockscreen::stop(&conn);
    }
    let saver = screensaver::options(&conn);
    if saver.set == Some(id) {
        let _ = screensaver::save(&conn, screensaver::Options { set: None, ..saver });
    }
    wallsets::delete(&conn, id).map_err(map_err)
}

/// Every saved folder order (key -> JSON list), read once by the frontend.
#[tauri::command]
fn folder_orders(db: State<Db>) -> Result<std::collections::HashMap<String, String>, String> {
    let conn = db.conn();
    let mut stmt = conn
        .prepare("SELECT key, value FROM settings WHERE key LIKE 'folder_order:%' AND value <> ''")
        .map_err(map_err)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(map_err)?;
    rows.collect::<rusqlite::Result<_>>().map_err(map_err)
}

/// Save the order of a reward's subfolders (scope "reward") or a creator's rule ("artist"),
/// None = back to A-Z. Only MiColl's setting, the folders stay. Automatic covers follow.
#[tauri::command]
fn set_folder_order(db: State<Db>, scope: String, id: i64, order: Option<Vec<String>>) -> Result<(), String> {
    if scope != "reward" && scope != "artist" {
        return Err("unknown scope".into());
    }
    let conn = db.conn();
    let value = match order.filter(|o| !o.is_empty()) {
        Some(o) => serde_json::to_string(&o).map_err(map_err)?,
        None => String::new(),
    };
    let rewards: Vec<i64> = if scope == "reward" {
        vec![id]
    } else {
        let mut stmt = conn
            .prepare("SELECT r.id FROM rewards r JOIN periods p ON p.id = r.period_id WHERE p.artist_id = ?1")
            .map_err(map_err)?;
        let rows = stmt.query_map(rusqlite::params![id], |r| r.get(0)).map_err(map_err)?;
        rows.collect::<rusqlite::Result<Vec<i64>>>().map_err(map_err)?
    };
    // the order each reward had, so its old automatic cover is recognized
    let before: Vec<Option<Vec<String>>> =
        rewards.iter().map(|&r| db::folder_order(&conn, r)).collect::<rusqlite::Result<_>>().map_err(map_err)?;
    db::set_setting(&conn, &format!("folder_order:{scope}:{id}"), &value).map_err(map_err)?;
    for (rid, old) in rewards.iter().zip(before) {
        db::refresh_auto_cover(&conn, *rid, old.as_deref()).map_err(map_err)?;
    }
    Ok(())
}

/// The slideshow as library images, for the viewer (it scrolls the slideshow).
#[tauri::command]
fn wall_set_images(app: AppHandle, db: State<Db>, id: i64) -> Result<Vec<db::FavoriteImage>, String> {
    let conn = db.conn();
    // make the roots servable so the URLs load (pictures from every creator)
    if let Ok(roots) = db::list_roots(&conn) {
        for r in roots {
            allow_asset_dir(&app, &r.path);
        }
    }
    wallsets::images(&conn, id).map_err(map_err)
}

#[tauri::command]
fn wall_set_items(db: State<Db>, id: i64) -> Result<Vec<String>, String> {
    let conn = db.conn();
    wallsets::items(&conn, id).map_err(map_err)
}

#[tauri::command]
fn add_to_wall_set(db: State<Db>, id: i64, paths: Vec<String>) -> Result<usize, String> {
    let conn = db.conn();
    let n = wallsets::add(&conn, id, &paths).map_err(map_err)?;
    if n > 0 {
        refresh_if_active(&conn, id)?;
    }
    Ok(n)
}

#[tauri::command]
fn remove_from_wall_set(db: State<Db>, id: i64, paths: Vec<String>) -> Result<usize, String> {
    let conn = db.conn();
    let n = wallsets::remove(&conn, id, &paths).map_err(map_err)?;
    if n > 0 && wallsets::items(&conn, id).map_err(map_err)?.is_empty() {
        // nothing left to show: leave the desktop as it is
        return Ok(n);
    }
    if n > 0 {
        refresh_if_active(&conn, id)?;
    }
    Ok(n)
}

#[tauri::command]
fn activate_wall_set(db: State<Db>, id: i64) -> Result<(), String> {
    let conn = db.conn();
    start_wall_set(&conn, id)
}

/// The next picture of the running slideshow.
#[tauri::command]
fn wall_set_next() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::DSD_FORWARD;
        with_desktop_wallpaper(|wp| unsafe { wp.AdvanceSlideshow(PCWSTR::null(), DSD_FORWARD) })?;
    }
    Ok(())
}

/// Stop the slideshow: the picture on screen now stays as the background.
#[tauri::command]
fn wall_set_stop(db: State<Db>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use windows::core::PCWSTR;
        let current = with_desktop_wallpaper(|wp| unsafe {
            // one path for every screen, else the first screen's
            let p = match wp.GetWallpaper(PCWSTR::null()) {
                Ok(p) => p,
                Err(_) => {
                    let mon = wp.GetMonitorDevicePathAt(0)?;
                    let got = wp.GetWallpaper(PCWSTR(mon.0));
                    windows::Win32::System::Com::CoTaskMemFree(Some(mon.0 as *const core::ffi::c_void));
                    got?
                }
            };
            let s = p.to_string().unwrap_or_default();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
            Ok(s)
        })?;
        if current.is_empty() {
            return Err("Windows didn't say which picture is on screen.".into());
        }
        set_wallpaper_file(&current)?;
    }
    let conn = db.conn();
    db::set_setting(&conn, wallsets::ACTIVE_KEY, "").map_err(map_err)
}

/// Run a hub slideshow on Windows' lock screen (MiColl changes the picture, lockscreen.rs).
#[tauri::command]
async fn lock_set_start(app: AppHandle, id: i64) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || lockscreen::change(&app, lockscreen::Step::Start(id)))
        .await
        .map_err(|e| e.to_string())?
}

/// One picture on Windows' lock screen (it ends a slideshow there).
#[tauri::command]
async fn set_lock_picture(app: AppHandle, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || lockscreen::picture(&app, &path))
        .await
        .map_err(|e| e.to_string())?
}

/// The next picture on the lock screen.
#[tauri::command]
async fn lock_set_next(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || lockscreen::change(&app, lockscreen::Step::Next))
        .await
        .map_err(|e| e.to_string())?
}

/// End the lock screen's slideshow, the picture there stays.
#[tauri::command]
fn lock_set_stop(db: State<Db>) -> Result<(), String> {
    let conn = db.conn();
    lockscreen::stop(&conn)
}

/// The screen saver's options, and whether Windows has one of its own turned on.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SaverState {
    #[serde(flatten)]
    options: screensaver::Options,
    windows_has_own: bool,
}

#[tauri::command]
fn saver_state(db: State<Db>) -> Result<SaverState, String> {
    let conn = db.conn();
    Ok(SaverState { options: screensaver::options(&conn), windows_has_own: screensaver::has_own() })
}

#[tauri::command]
fn set_saver(db: State<Db>, options: screensaver::Options) -> Result<(), String> {
    let conn = db.conn();
    screensaver::save(&conn, options)
}

/// Windows' own screen saver settings.
#[tauri::command]
fn open_windows_saver() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    std::process::Command::new("control.exe").arg("desk.cpl,,@screensaver").spawn().map_err(map_err)?;
    Ok(())
}

/// Show it now.
#[tauri::command]
async fn saver_preview(app: AppHandle, id: i64) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || screensaver::start(&app, id, true))
        .await
        .map_err(|e| e.to_string())?
}

/// What this screen saver window shows (None: it's over already).
#[tauri::command]
fn saver_frames(window: tauri::WebviewWindow) -> Option<screensaver::Frames> {
    screensaver::frames(window.label())
}

/// It has its first picture.
#[tauri::command]
fn saver_ready(window: tauri::WebviewWindow) {
    screensaver::ready(window.label());
}

/// Which pictures are landscape, in the same order (None = can't be told).
#[tauri::command]
async fn landscape_pictures(
    app: AppHandle,
    dek: State<'_, DekState>,
    paths: Vec<String>,
) -> Result<Vec<Option<bool>>, String> {
    let thumbs = app_cache(&app)?.join("thumbs");
    let key = session_key(&dek);
    tauri::async_runtime::spawn_blocking(move || shape::landscapes(&paths, &thumbs, key))
        .await
        .map_err(|e| e.to_string())
}

/// The files of a user collection (the hub takes them over into a slideshow).
#[tauri::command]
fn collection_files(db: State<Db>, id: i64) -> Result<Vec<String>, String> {
    let conn = db.conn();
    let mut stmt = conn
        .prepare("SELECT file_path FROM collection_items WHERE collection_id = ?1 ORDER BY rowid")
        .map_err(map_err)?;
    let rows = stmt.query_map(rusqlite::params![id], |r| r.get(0)).map_err(map_err)?;
    rows.collect::<rusqlite::Result<Vec<String>>>().map_err(map_err)
}

/* ---- Image versions (non-destructive edit history) -------------------- */

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct VersionList {
    versions: Vec<db::ImageVersion>,
    active_id: Option<i64>,
}

/// Is this file a JPEG (by its content, also when it's encrypted)? A file that can't be
/// read (its disk isn't connected): by its name.
fn is_jpeg_file(path: &str, key: Option<[u8; 32]>) -> bool {
    use std::io::Read;
    let p = std::path::Path::new(path);
    let by_name = || {
        p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
    };
    let mut head = Vec::new();
    if std::fs::File::open(p).and_then(|f| f.take(64).read_to_end(&mut head)).is_err() {
        return by_name();
    }
    if crypto::is_encrypted(&head) {
        let plain = key.and_then(|k| crypto::Dek::from_bytes(k).decrypt_bytes(&std::fs::read(p).ok()?).ok());
        return plain.map_or_else(by_name, |b| b.starts_with(&[0xFF, 0xD8, 0xFF]));
    }
    head.starts_with(&[0xFF, 0xD8, 0xFF])
}

/// A version's bytes and file type: a JPEG of a JPEG original (as a PNG it's several
/// times as big), else a PNG. Anything see-through stays a PNG.
fn encode_version(img: image::RgbaImage, jpeg: bool) -> Result<(Vec<u8>, &'static str), String> {
    let mut bytes = Vec::new();
    if jpeg && img.pixels().all(|p| p[3] == 255) {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95)
            .encode_image(&image::DynamicImage::ImageRgba8(img).to_rgb8())
            .map_err(|e| format!("encode version: {e}"))?;
        return Ok((bytes, "jpg"));
    }
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .map_err(|e| format!("encode version: {e}"))?;
    Ok((bytes, "png"))
}

/* ---- holo cards (cards.rs) --------------------------------------------- */

/// nsfw creators stay out when the window or the rest of the app hides them.
fn cards_sfw(sfw: bool) -> bool {
    sfw || hides_nsfw() == Some(true)
}

fn cards_changed(app: &AppHandle) {
    let _ = app.emit(cards::EVENT, ());
}

/// The packs given with the release: how many, for the message about them (0 = none, or
/// it was shown).
#[tauri::command]
fn cards_gift(app: AppHandle, db: State<Db>) -> Result<i64, String> {
    let conn = db.conn();
    cards::give_gift(&conn, env!("CARGO_PKG_VERSION")).map_err(map_err)?;
    let packs = cards::tell_gift(&conn).map_err(map_err)?;
    if packs > 0 {
        cards_changed(&app);
    }
    Ok(packs)
}

/// Packs, polishes, wishes and how far the collection is.
#[tauri::command]
async fn cards_status(app: AppHandle, sfw: bool) -> Result<cards::Status, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let db = app.state::<Db>();
        let conn = db.conn();
        let covers = covers_dir(&app)?;
        achievements::pay_packs(&conn).map_err(map_err)?;
        cards::give_gift(&conn, env!("CARGO_PKG_VERSION")).map_err(map_err)?;
        cards::status(&conn, cards::today(&conn).map_err(map_err)?, cards_sfw(sfw), &covers).map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

/// How far each creator's album page is.
#[tauri::command]
async fn cards_album(app: AppHandle, sfw: bool) -> Result<Vec<cards::AlbumPage>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        cards::album(&app.state::<Db>().conn(), cards_sfw(sfw)).map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

/// The places on a creator's album page.
#[tauri::command]
async fn cards_album_page(app: AppHandle, creator: i64, sfw: bool) -> Result<Vec<cards::Place>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        cards::album_page(&app.state::<Db>().conn(), creator, cards_sfw(sfw)).map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

/// All pulled cards on show, the newest first.
#[tauri::command]
async fn cards_mine(app: AppHandle, sfw: bool) -> Result<Vec<cards::Card>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        cards::mine(&app.state::<Db>().conn(), cards_sfw(sfw)).map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

/// The cards that were pulled last, the newest first (at most `most`).
#[tauri::command]
async fn cards_recent(app: AppHandle, sfw: bool, most: usize) -> Result<Vec<cards::Pull>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        cards::recent(&app.state::<Db>().conn(), cards_sfw(sfw), most.min(1000)).map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

/// An import is done, its files are where they stay: every reward may hold a pack (luck.rs).
#[tauri::command]
fn cards_import_done(app: AppHandle) {
    std::thread::spawn(move || luck::run(&app, i64::MAX));
}

/// The pack press: start it, or take the finished pack out (false = there is none).
#[tauri::command]
fn press_start(app: AppHandle, db: State<Db>) -> Result<(), String> {
    press::start(&db.conn()).map_err(map_err)?;
    cards_changed(&app);
    Ok(())
}

#[tauri::command]
fn press_collect(app: AppHandle, db: State<Db>) -> Result<bool, String> {
    let got = press::collect(&db.conn()).map_err(map_err)?;
    cards_changed(&app);
    Ok(got)
}

/// Open `count` packs at once, the foil of `theme` comes a bit more often. Errors: "no-packs", "no-cards" (nothing left that can be pulled now).
#[tauri::command]
async fn cards_open_packs(app: AppHandle, count: usize, sfw: bool, theme: String) -> Result<Vec<cards::Pack>, String> {
    let key = session_key(&app.state::<DekState>());
    tauri::async_runtime::spawn_blocking(move || {
        let db = app.state::<Db>();
        let packs = {
            let conn = db.conn();
            let today = cards::today(&conn).map_err(map_err)?;
            let at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let (sfw, theme) = (cards_sfw(sfw), cards::theme_foil(&theme));
            let mut packs = Vec::new();
            while packs.len() < count.clamp(1, cards::AT_ONCE) {
                match cards::open_pack(&conn, key, today, at, sfw, theme, &mut rand::thread_rng()) {
                    Ok(p) => packs.push(p),
                    // what's opened already is shown
                    Err(_) if !packs.is_empty() => break,
                    Err(e) => return Err(map_err(e)),
                }
            }
            packs
        };
        cards_changed(&app);
        Ok(packs)
    })
    .await
    .map_err(map_err)?
}

/// All cards of these packs were turned over: from now on they shine.
#[tauri::command]
fn cards_revealed(app: AppHandle, db: State<Db>, packs: Vec<i64>) -> Result<(), String> {
    let mut away = Vec::new();
    {
        let conn = db.conn();
        for pack in packs {
            cards::revealed(&conn, pack).map_err(map_err)?;
            away.extend(cards::away_rewards(&conn, pack).map_err(map_err)?);
        }
        achievements::check_cards(&conn);
    }
    cards_changed(&app);
    // a card from the MiSD disk keeps its picture when the disk is unplugged
    if !away.is_empty() {
        std::thread::spawn(move || {
            let (db, key) = (app.state::<Db>(), session_key(&app.state::<DekState>()));
            for reward in away {
                fill_sd_previews(&app, &db.conn(), key, Some(reward));
            }
        });
    }
    Ok(())
}

/// Take the closed packs back from the phone, they're opened here then.
#[tauri::command]
fn cards_phone_back(app: AppHandle, db: State<Db>) -> Result<(), String> {
    cards::take_back(&db.conn()).map_err(map_err)?;
    cards_changed(&app);
    Ok(())
}

/// Polish a card, returns its new foil.
#[tauri::command]
fn cards_polish(app: AppHandle, db: State<Db>, card: String) -> Result<String, String> {
    let foil = {
        let conn = db.conn();
        let foil = cards::polish(&conn, &card, &mut rand::thread_rng())?;
        achievements::check_cards(&conn);
        foil
    };
    cards_changed(&app);
    Ok(foil)
}

/// Show another foil the card has.
#[tauri::command]
fn cards_show_foil(app: AppHandle, db: State<Db>, card: String, foil: String) -> Result<(), String> {
    cards::show_foil(&db.conn(), &card, &foil)?;
    cards_changed(&app);
    Ok(())
}

/// The ids of the favourite cards, the last added one first.
#[tauri::command]
fn cards_favs(db: State<Db>) -> Result<Vec<String>, String> {
    cards::favs(&db.conn()).map_err(map_err)
}

/// Add a pulled card to the favourite cards, or take it off.
#[tauri::command]
fn cards_set_fav(app: AppHandle, db: State<Db>, card: String, on: bool) -> Result<(), String> {
    cards::set_fav(&db.conn(), &card, on)?;
    cards_changed(&app);
    Ok(())
}

/// Draw only portrait (and square) pictures. The shapes that aren't known yet are looked
/// up right away in the background.
#[tauri::command]
fn cards_set_upright(app: AppHandle, db: State<Db>, dek: State<DekState>, on: bool) -> Result<(), String> {
    cards::set_upright(&db.conn(), on).map_err(map_err)?;
    cards_changed(&app);
    if on {
        let key = session_key(&dek);
        let thumbs = app_cache(&app)?.join("thumbs");
        std::thread::spawn(move || cards::note_shapes(&app.state::<Db>(), &thumbs, key, || cards_changed(&app)));
    }
    Ok(())
}

/// Draw only from creators of these types (empty = all).
#[tauri::command]
fn cards_set_types(app: AppHandle, db: State<Db>, types: Vec<String>) -> Result<(), String> {
    cards::set_types(&db.conn(), &types).map_err(map_err)?;
    cards_changed(&app);
    Ok(())
}

/// Wish for a picture, on a place or the first free one. Errors: "wishes-full",
/// "wish-pulled", "wish-wide" (only portrait ones are drawn), "wish-type" (its creator type isn't drawn), "wish-foreign" (not in the library), "wish-unreadable".
#[tauri::command]
fn cards_wish(app: AppHandle, db: State<Db>, dek: State<DekState>, path: String, slot: Option<i64>, sfw: bool) -> Result<i64, String> {
    let slot = cards::wish(&db.conn(), session_key(&dek), &path, slot, cards_sfw(sfw))?;
    cards_changed(&app);
    Ok(slot)
}

/// Why each of these pictures can't be a wish card, None = it can.
#[tauri::command]
async fn cards_wish_check(app: AppHandle, paths: Vec<String>, sfw: bool) -> Result<Vec<Option<&'static str>>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        cards::wish_check(&app.state::<Db>().conn(), &paths, cards_sfw(sfw)).map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
fn cards_unwish(app: AppHandle, db: State<Db>, slot: i64) -> Result<(), String> {
    cards::unwish(&db.conn(), slot).map_err(map_err)?;
    cards_changed(&app);
    Ok(())
}

/// Every file that shines, with its card and foil.
#[tauri::command]
fn cards_shining(app: AppHandle, db: State<Db>) -> Result<Vec<cards::Shining>, String> {
    cards::shining(&db.conn(), &covers_dir(&app)?).map_err(map_err)
}

/// The last picture taken of the window, until it's saved or the next one.
#[derive(Default)]
struct Snapshot(std::sync::Mutex<Option<Vec<u8>>>);

/// Take a picture of a part of the window (CSS pixels) and put it on the clipboard.
#[tauri::command]
async fn window_snapshot(
    window: tauri::WebviewWindow,
    snap: State<'_, Snapshot>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let png = tauri::async_runtime::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let png = snapshot::take(&window, x, y, width, height)?;
        wshare::copy_image(&png, &image::load_from_memory(&png).map_err(map_err)?.to_rgba8())?;
        Ok(png)
    })
    .await
    .map_err(map_err)??;
    *snap.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(png);
    Ok(())
}

/// Save that picture as a file too.
#[tauri::command]
fn window_snapshot_save(snap: State<Snapshot>, dest: String) -> Result<(), String> {
    let png = snap.0.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::write(&dest, png.as_ref().ok_or("There’s no screenshot anymore.")?).map_err(map_err)
}

/* ---- achievements ------------------------------------------------------ */

/// Everything the Achievements page shows; what the library reached since the last
/// look is stored on the way.
#[tauri::command]
fn achievements_overview(db: State<Db>) -> Result<achievements::Overview, String> {
    achievements::overview(&db.conn()).map_err(map_err)
}

/// The page was seen once (the first visit shows what was already earned).
#[tauri::command]
fn achievements_seen(db: State<Db>) -> Result<(), String> {
    achievements::mark_seen(&db.conn()).map_err(map_err)
}

/// The coins with a tier not looked at yet (the dot on the Achievements button).
#[tauri::command]
fn achievements_fresh(db: State<Db>) -> Result<Vec<String>, String> {
    achievements::fresh_coins(&db.conn()).map_err(map_err)
}

/// A coin was looked at on the page: its NEW badge goes, every window is told
/// ("achievements-fresh") so the dot can go too.
#[tauri::command]
fn achievements_coin_seen(app: AppHandle, db: State<Db>, coin: String) -> Result<(), String> {
    if achievements::coin_seen(&db.conn(), &coin).map_err(map_err)? {
        let _ = app.emit("achievements-fresh", ());
    }
    Ok(())
}

/// Count something only the window sees (a pinned creator, "Check for updates").
#[tauri::command]
fn achievements_count(db: State<Db>, key: String) -> Result<Vec<achievements::Earned>, String> {
    if !achievements::FRONTEND_KEYS.contains(&key.as_str()) {
        return Err(format!("not counted from the window: {key}"));
    }
    let conn = db.conn();
    let got = if achievements::ONCE_KEYS.contains(&key.as_str()) {
        achievements::once(&conn, &key)
    } else {
        achievements::add(&conn, &key, 1)
    }
    .map_err(map_err)?;
    achievements::tell(&got);
    Ok(got)
}

/// Seconds a video played (the viewer and the picture-in-picture window send them now
/// and then, at most 10 minutes at a time): Cinema.
#[tauri::command]
fn achievements_watched(db: State<Db>, seconds: i64) -> Result<Vec<achievements::Earned>, String> {
    let s = seconds.clamp(0, 600);
    if s == 0 {
        return Ok(Vec::new());
    }
    let got = achievements::add(&db.conn(), achievements::key::VIDEO_SECONDS, s).map_err(map_err)?;
    achievements::tell(&got);
    Ok(got)
}

/// Look at the library after it changed (an import, a rescan …): what it reached is
/// stored and told.
#[tauri::command]
fn achievements_check(db: State<Db>) {
    achievements::check(&db.conn());
}

/// The screen saver is on: a new coin's message waits until it's off.
#[tauri::command]
fn achievements_quiet() -> bool {
    screensaver::is_on()
}

/// Count a finished tool run (takes the DB lock: not while holding it).
fn ach(app: &AppHandle, k: &str, n: i64) {
    achievements::count_db(&app.state::<Db>(), k, n);
}

/// Save the edit as a new VERSION of orig_path (the original isn't touched).
/// Saved in <app_data>/versions/<id>.jpg or .png (encode_version; encrypted when
/// unlocked). Becomes active.
#[tauri::command]
fn save_image_version(
    app: AppHandle,
    db: State<Db>,
    dek: State<DekState>,
    orig_path: String,
    image_b64: String,
    label: Option<String>,
) -> Result<db::ImageVersion, String> {
    let key = session_key(&dek);
    let (bytes, ext) = encode_version(edit::decode_rgba(&image_b64)?, is_jpeg_file(&orig_path, key))?;

    let dir = app_data(&app)?.join("versions");
    std::fs::create_dir_all(&dir).map_err(map_err)?;

    let conn = db.conn();
    // insert first to get an id, then name the file after it
    let id = db::add_image_version(&conn, &orig_path, "", label.as_deref()).map_err(map_err)?;
    let dest = dir.join(format!("{id}.{ext}"));
    let to_write = match key {
        Some(k) => crypto::Dek::from_bytes(k).encrypt_bytes(&bytes),
        None => bytes,
    };
    if let Err(e) = crypto::atomic_write(&dest, &to_write) {
        let _ = conn.execute("DELETE FROM image_versions WHERE id = ?1", [id]);
        return Err(e);
    }
    let file_path = dest.to_string_lossy().to_string();
    conn.execute(
        "UPDATE image_versions SET file_path = ?2 WHERE id = ?1",
        rusqlite::params![id, file_path],
    )
    .map_err(map_err)?;
    db::set_active_version(&conn, &orig_path, Some(id)).map_err(map_err)?;
    achievements::count(&conn, achievements::key::EDITS, 1);
    Ok(db::ImageVersion { id, orig_path, file_path, label, created_at: None })
}

/// A picture from disk (edited elsewhere, an own version) added as a VERSION of
/// orig_path. The file is copied, never moved, and kept in its own format. Becomes active.
#[tauri::command]
fn add_image_version_from_file(
    app: AppHandle,
    db: State<Db>,
    dek: State<DekState>,
    orig_path: String,
    src_path: String,
) -> Result<db::ImageVersion, String> {
    let key = session_key(&dek);
    let conn = db.conn();
    store_version_file(&app, &conn, key, orig_path, &src_path)
}

/// Copy a picture from disk into the versions folder as a version of orig_path (kept in
/// its own format, encrypted when the library is). It becomes the shown one.
fn store_version_file(
    app: &AppHandle,
    conn: &rusqlite::Connection,
    key: Option<[u8; 32]>,
    orig_path: String,
    src_path: &str,
) -> Result<db::ImageVersion, String> {
    let src = std::path::Path::new(src_path);
    let bytes = std::fs::read(src).map_err(|e| format!("read {}: {e}", src.display()))?;
    let ext = match image::guess_format(&bytes) {
        Ok(image::ImageFormat::Png) => "png",
        Ok(image::ImageFormat::Jpeg) => "jpg",
        Ok(image::ImageFormat::WebP) => "webp",
        Ok(image::ImageFormat::Gif) => "gif",
        Ok(image::ImageFormat::Bmp) => "bmp",
        _ => return Err(format!("{} isn't a picture MiColl can show", src.display())),
    };
    let label = src
        .file_stem()
        .map(|s| s.to_string_lossy().trim().to_string())
        .filter(|s| !s.is_empty());

    let dir = app_data(app)?.join("versions");
    std::fs::create_dir_all(&dir).map_err(map_err)?;

    let id = db::add_image_version(conn, &orig_path, "", label.as_deref()).map_err(map_err)?;
    // <id>.<ext>, never over a file that's left from an old version
    let mut dest = dir.join(format!("{id}.{ext}"));
    let mut n = 2;
    while dest.exists() {
        dest = dir.join(format!("{id}_{n}.{ext}"));
        n += 1;
    }
    let to_write = match key {
        Some(k) => crypto::Dek::from_bytes(k).encrypt_bytes(&bytes),
        None => bytes,
    };
    if let Err(e) = crypto::atomic_write(&dest, &to_write) {
        let _ = conn.execute("DELETE FROM image_versions WHERE id = ?1", [id]);
        return Err(e);
    }
    let file_path = dest.to_string_lossy().to_string();
    conn.execute(
        "UPDATE image_versions SET file_path = ?2 WHERE id = ?1",
        rusqlite::params![id, file_path],
    )
    .map_err(map_err)?;
    db::set_active_version(conn, &orig_path, Some(id)).map_err(map_err)?;
    Ok(db::ImageVersion { id, orig_path, file_path, label, created_at: None })
}

/* ---- bulk versions: a folder of edited pictures for a whole reward ---- */

/// Pictures that can be versions (what store_version_file takes).
const VERSION_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];

/// One picture of the reward and the folder's files that are its versions.
#[derive(serde::Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct BulkVersionMatch {
    orig_path: String,
    orig_name: String,
    files: Vec<String>,
}

/// What "Add bulk versions" found in a folder for a reward.
#[derive(serde::Serialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
struct BulkVersionPlan {
    /// pictures with at least one version file
    matches: Vec<BulkVersionMatch>,
    /// the reward's pictures nothing was found for (their file names)
    missing: Vec<String>,
    /// folder files whose name has no picture's name in it
    unused: Vec<String>,
    /// folder files that fit two pictures of the same name (in different subfolders)
    unclear: Vec<String>,
}

fn stem_lower(p: &std::path::Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().trim().to_lowercase()).unwrap_or_default()
}

/// Which file is a version of which picture: a file belongs to the picture whose name
/// (without the extension) is in the file's name, any case. When several are in it, the
/// longest wins ("10" over "1" for "10_edit"). Pictures and files keep their order.
fn plan_bulk_versions(originals: &[String], files: &[std::path::PathBuf]) -> BulkVersionPlan {
    let stems: Vec<String> = originals.iter().map(|o| stem_lower(std::path::Path::new(o))).collect();
    let mut found: Vec<Vec<String>> = vec![Vec::new(); originals.len()];
    let mut plan = BulkVersionPlan::default();
    for f in files {
        let name = stem_lower(f);
        let shown = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let best = stems.iter().filter(|s| !s.is_empty() && name.contains(s.as_str())).map(|s| s.len()).max();
        let Some(len) = best else {
            plan.unused.push(shown);
            continue;
        };
        let hits: Vec<usize> = (0..stems.len()).filter(|&i| stems[i].len() == len && name.contains(stems[i].as_str())).collect();
        // same name twice (two subfolders): which one is meant isn't clear
        if hits.len() > 1 {
            plan.unclear.push(shown);
            continue;
        }
        found[hits[0]].push(f.to_string_lossy().to_string());
    }
    for (i, files) in found.into_iter().enumerate() {
        let orig_name = std::path::Path::new(&originals[i])
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if files.is_empty() {
            plan.missing.push(orig_name);
        } else {
            plan.matches.push(BulkVersionMatch { orig_path: originals[i].clone(), orig_name, files });
        }
    }
    plan
}

/// Compare a folder with a reward's pictures (by name only, nothing is added yet).
/// Only the folder itself, not its subfolders.
#[tauri::command]
fn bulk_versions_plan(db: State<Db>, reward_id: i64, folder: String) -> Result<BulkVersionPlan, String> {
    let originals: Vec<String> = {
        let conn = db.conn();
        let mut stmt = conn
            .prepare("SELECT file_path FROM images WHERE reward_id = ?1 ORDER BY sort, rel_name")
            .map_err(map_err)?;
        let rows = stmt.query_map([reward_id], |r| r.get::<_, String>(0)).map_err(map_err)?;
        rows.flatten().filter(|p| indexer::is_image(std::path::Path::new(p))).collect()
    };
    if originals.is_empty() {
        return Err("This reward has no pictures.".into());
    }
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&folder)
        .map_err(|e| format!("Couldn't read {folder}: {e}"))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| VERSION_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        })
        .collect();
    files.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    Ok(plan_bulk_versions(&originals, &files))
}

/// One version to add: the picture and the file.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BulkVersionPair {
    orig_path: String,
    src_path: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct BulkVersionResult {
    added: u32,
    pictures: u32,
    errors: Vec<String>,
}

/// Add the versions "Add bulk versions" found (each file copied, the last one of a
/// picture is the shown one). A file that fails is skipped and named in errors.
#[tauri::command]
async fn bulk_versions_add(
    app: AppHandle,
    db: State<'_, Db>,
    dek: State<'_, DekState>,
    pairs: Vec<BulkVersionPair>,
) -> Result<BulkVersionResult, String> {
    let _work = busy::hold("adding versions");
    let key = session_key(&dek);
    let conn = db.conn();
    let mut added = 0;
    let mut pictures = std::collections::HashSet::new();
    let mut errors = Vec::new();
    for p in pairs {
        match store_version_file(&app, &conn, key, p.orig_path.clone(), &p.src_path) {
            Ok(_) => {
                added += 1;
                pictures.insert(p.orig_path);
            }
            Err(e) => errors.push(e),
        }
    }
    db::checkpoint(&conn);
    Ok(BulkVersionResult { added, pictures: pictures.len() as u32, errors })
}

/// Versions of an image + the active one (None = original).
#[tauri::command]
fn list_image_versions(db: State<Db>, orig_path: String) -> Result<VersionList, String> {
    let conn = db.conn();
    let (versions, active_id) = db::list_image_versions(&conn, &orig_path).map_err(map_err)?;
    Ok(VersionList { versions, active_id })
}

/// Versions of many images at once (only the ones that have any), for the MEGA upload.
/// One call instead of one per file.
#[tauri::command]
fn image_versions_for(
    db: State<Db>,
    orig_paths: Vec<String>,
) -> Result<std::collections::HashMap<String, VersionList>, String> {
    let conn = db.conn();
    let mut out = std::collections::HashMap::new();
    for p in orig_paths {
        let (versions, active_id) = db::list_image_versions(&conn, &p).map_err(map_err)?;
        if !versions.is_empty() {
            out.insert(p, VersionList { versions, active_id });
        }
    }
    Ok(out)
}

/// Switch the shown version, null = original.
#[tauri::command]
fn set_active_version(db: State<Db>, orig_path: String, version_id: Option<i64>) -> Result<(), String> {
    let conn = db.conn();
    db::set_active_version(&conn, &orig_path, version_id).map_err(map_err)
}

/// Delete one version (row + file to the recycle bin).
#[tauri::command]
fn delete_image_version(db: State<Db>, version_id: i64) -> Result<(), String> {
    {
        let conn = db.conn();
        let orig: Option<String> = conn
            .query_row(
                "SELECT orig_path FROM image_versions WHERE id = ?1",
                rusqlite::params![version_id],
                |r| r.get(0),
            )
            .ok();
        let mut snap = history::Snapshot::default();
        snap.add(&conn, "image_versions", &format!("id = {version_id}"), &[]);
        snap.add(&conn, "image_active_version", &format!("version_id = {version_id}"), &[]);
        let file = db::delete_image_version(&conn, version_id).map_err(map_err)?;
        let journal = TrashJournal::start();
        if let Some(fp) = &file {
            let p = std::path::PathBuf::from(fp);
            if p.exists() {
                let _ = recycle(&p);
            }
        }
        snap.trashed = journal.take();
        if let (Some(orig), Some(fp)) = (&orig, &file) {
            let (artist, place) = conn
                .query_row(
                    "SELECT reward_id FROM images WHERE file_path = ?1",
                    rusqlite::params![orig],
                    |r| r.get::<_, i64>(0),
                )
                .ok()
                .map(|rid| reward_place(&conn, rid))
                .unwrap_or((None, None));
            history::log_with_snapshot(
                &conn,
                history::Entry {
                    action: "delete",
                    kind: "version",
                    artist,
                    place,
                    files: history::Files::Trash,
                    items: vec![history::Item::at(file_name_of(orig), fp.clone())],
                },
                Some(snap),
            );
        }
    };
    Ok(())
}

/// The label of the versions "Remove watermark" makes (tells them from own edits).
const WM_VERSION_LABEL: &str = "Watermark removed";

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct RewardVersions {
    all: u32,
    /// Of those, made by "Remove watermark".
    watermark: u32,
}

/// The versions of a reward's pictures: (id, original, file), all or only the watermark ones.
fn reward_versions_of(
    conn: &rusqlite::Connection,
    reward_id: i64,
    only_watermark: bool,
) -> Result<Vec<(i64, String, String)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, orig_path, file_path FROM image_versions
             WHERE orig_path IN (SELECT file_path FROM images WHERE reward_id = ?1)
               AND (?2 = 0 OR label = ?3)
             ORDER BY id",
        )
        .map_err(map_err)?;
    let rows = stmt
        .query_map(rusqlite::params![reward_id, only_watermark as i64, WM_VERSION_LABEL], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(map_err)?;
    Ok(rows.flatten().collect())
}

/// How many versions the pictures of a reward have, and how many of them are
/// "Watermark removed".
#[tauri::command]
fn reward_version_count(db: State<Db>, reward_id: i64) -> Result<RewardVersions, String> {
    let conn = db.conn();
    let all = reward_versions_of(&conn, reward_id, false)?.len() as u32;
    let watermark = reward_versions_of(&conn, reward_id, true)?.len() as u32;
    Ok(RewardVersions { all, watermark })
}

/// Delete the versions of a reward's pictures in one go (rows + files to the recycle
/// bin): all of them, or only those "Remove watermark" made (own edits stay). A picture
/// whose shown version goes shows its newest version left (an own edit), or the
/// original when there's none. One history entry, undone from there. Returns how many
/// went.
#[tauri::command]
fn delete_reward_versions(db: State<Db>, reward_id: i64, only_watermark: bool) -> Result<u32, String> {
    let _work = busy::hold("deleting versions");
    let conn = db.conn();
    let list = reward_versions_of(&conn, reward_id, only_watermark)?;
    if list.is_empty() {
        return Ok(0);
    }
    let ids = list.iter().map(|v| v.0.to_string()).collect::<Vec<_>>().join(",");
    let mut snap = history::Snapshot::default();
    snap.add(&conn, "image_versions", &format!("id IN ({ids})"), &[]);
    snap.add(&conn, "image_active_version", &format!("version_id IN ({ids})"), &[]);
    // the pictures that showed one of them
    let lost: Vec<String> = {
        let mut stmt = conn
            .prepare(&format!("SELECT orig_path FROM image_active_version WHERE version_id IN ({ids})"))
            .map_err(map_err)?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(map_err)?;
        rows.flatten().collect()
    };
    conn.execute(&format!("DELETE FROM image_active_version WHERE version_id IN ({ids})"), [])
        .map_err(map_err)?;
    conn.execute(&format!("DELETE FROM image_versions WHERE id IN ({ids})"), []).map_err(map_err)?;
    // they show the newest version they still have
    for orig in &lost {
        let next: Option<i64> = conn
            .query_row(
                "SELECT MAX(id) FROM image_versions WHERE orig_path = ?1",
                rusqlite::params![orig],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        if next.is_some() {
            db::set_active_version(&conn, orig, next).map_err(map_err)?;
        }
    }
    let journal = TrashJournal::start();
    for (_, _, fp) in &list {
        let p = std::path::PathBuf::from(fp);
        if p.exists() {
            let _ = recycle(&p);
        }
    }
    snap.trashed = journal.take();
    let (artist, place) = reward_place(&conn, reward_id);
    history::log_with_snapshot(
        &conn,
        history::Entry {
            action: "delete",
            kind: "version",
            artist,
            place,
            files: history::Files::Trash,
            items: list.iter().map(|(_, orig, fp)| history::Item::at(file_name_of(orig), fp.clone())).collect(),
        },
        Some(snap),
    );
    Ok(list.len() as u32)
}

/* ---- "keep running in the tray" ------------------------------------- */
/* With this on, closing the window hides it and the app keeps running in the tray.
   Off by default, the tray icon only exists while it's on.
   The flag is also in an AtomicBool so the close handler doesn't need the DB lock. */
const CLOSE_TO_TRAY_KEY: &str = "close_to_tray";
const TRAY_ID: &str = "micoll-tray";

struct CloseToTray(std::sync::atomic::AtomicBool);

/// A normal app window: the first one ("main") or one from the taskbar's "New window"
/// (not a pop-out viewer).
fn is_app_window(label: &str) -> bool {
    label == "main" || label.starts_with("window-")
}

/// Bring MiColl to the front: the main window, or another app window if main was closed,
/// or a new one if none is left (only pop-outs, or all closed while in the tray).
/// Returns the window it showed (None when a new one is still being built).
fn restore_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    let w = app.get_webview_window("main").or_else(|| {
        app.webview_windows()
            .into_iter()
            .filter(|(label, _)| is_app_window(label))
            .map(|(_, w)| w)
            .next()
    });
    // the panic key's own tray icon goes again (Close to tray keeps its own)
    if PANIC_TRAY.swap(false, std::sync::atomic::Ordering::Relaxed) {
        let tray_on = app.try_state::<CloseToTray>().is_some_and(|f| f.0.load(std::sync::atomic::Ordering::Relaxed));
        if !tray_on {
            app.remove_tray_by_id(TRAY_ID);
        }
    }
    // what the panic key hid comes back too (locked)
    let hidden: Vec<String> = std::mem::take(&mut *PANIC_HIDDEN.lock().unwrap_or_else(|e| e.into_inner()));
    for label in hidden {
        if let Some(h) = app.get_webview_window(&label) {
            let _ = h.show();
        }
    }
    match w {
        Some(w) => {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
            Some(w)
        }
        None => {
            open_new_window(app);
            None
        }
    }
}

/* ---- invisible in screen sharing ------------------------------------ */
/* With this on, MiColl's windows are left out of screen sharing, streams, recordings and
   screenshots (the user's own too), they look normal on the screen itself. Off by default.
   Every window gets it when it's made (own_webview), this is for the open ones. */
const HIDE_FROM_CAPTURE_KEY: &str = "hide_from_capture";
static HIDE_FROM_CAPTURE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// One window. Not Tauri's set_content_protected: that one can't say when Windows refuses,
/// and a switch that claims to hide must not.
#[cfg(windows)]
fn hide_window_from_capture(w: &tauri::WebviewWindow, on: bool) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};
    let hwnd = w.hwnd().map_err(map_err)?;
    let hwnd = windows::Win32::Foundation::HWND(hwnd.0 as _);
    unsafe { SetWindowDisplayAffinity(hwnd, if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) }.map_err(map_err)
}

#[cfg(not(windows))]
fn hide_window_from_capture(w: &tauri::WebviewWindow, on: bool) -> Result<(), String> {
    w.set_content_protected(on).map_err(map_err)
}

#[tauri::command]
fn set_hide_from_capture(app: AppHandle, db: State<Db>, on: bool) -> Result<(), String> {
    use std::sync::atomic::Ordering::SeqCst;
    let was = HIDE_FROM_CAPTURE.load(SeqCst);
    let set = |on: bool| -> Result<(), String> {
        // first the flag: a window opening right now has it or is in the list
        HIDE_FROM_CAPTURE.store(on, SeqCst);
        let mut res = Ok(());
        for w in app.webview_windows().values() {
            if let Err(e) = hide_window_from_capture(w, on) {
                res = Err(e);
            }
        }
        res
    };
    let saved = set(on).and_then(|_| {
        let conn = db.conn();
        db::set_setting(&conn, HIDE_FROM_CAPTURE_KEY, if on { "true" } else { "false" }).map_err(map_err)
    });
    if saved.is_err() {
        let _ = set(was);
    }
    saved
}

/* ---- start with Windows --------------------------------------------- */
/* An entry under HKCU\...\Run, off by default. Started that way (--autostart) MiColl
   stays in the tray when "keep running in the tray" is on, else it starts minimized.
   The portable copy has its own entry, so it and an installed MiColl don't overwrite
   each other's. */
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const AUTOSTART_ARG: &str = "--autostart";

fn autostart_name() -> &'static str {
    if portable_root().is_some() {
        "MiColl Portable"
    } else {
        "MiColl"
    }
}

/// What the entry runs: this exe, with --autostart.
fn autostart_command() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(map_err)?;
    Ok(format!("\"{}\" {AUTOSTART_ARG}", exe.display()))
}

#[cfg(windows)]
fn read_run_value(name: &str) -> Option<String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let mut buf = vec![0u16; 2048];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(RUN_KEY),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if r.is_err() {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..len.min(buf.len())]))
}

/// Is MiColl started with Windows (this copy)?
#[tauri::command]
fn get_autostart() -> Result<bool, String> {
    #[cfg(windows)]
    {
        Ok(read_run_value(autostart_name()).is_some_and(|v| v == autostart_command().unwrap_or_default()))
    }
    #[cfg(not(windows))]
    {
        Ok(false)
    }
}

/// Write an entry under Run, or remove it (None). Removing a missing one is fine.
#[cfg(windows)]
fn write_run_value(name: &str, command: Option<&str>) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let (key, value) = (HSTRING::from(RUN_KEY), HSTRING::from(name));
    match command {
        Some(cmd) => {
            let wide: Vec<u16> = cmd.encode_utf16().chain(Some(0)).collect();
            let size = (wide.len() * 2) as u32;
            unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &value, REG_SZ.0, Some(wide.as_ptr().cast()), size) }
                .ok()
                .map_err(map_err)
        }
        None if read_run_value(name).is_some() => {
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &value) }.ok().map_err(map_err)
        }
        None => Ok(()),
    }
}

#[tauri::command]
fn set_autostart(on: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        let cmd = if on { Some(autostart_command()?) } else { None };
        write_run_value(autostart_name(), cmd.as_deref())
    }
    #[cfg(not(windows))]
    {
        let _ = on;
        Err("Only on Windows.".into())
    }
}

/* ---- taskbar tasks -------------------------------------------------- */
/* "Add rewards" from the taskbar's jump list (or a start with --add-rewards): Rust keeps
   it here until the frontend takes it (components/LaunchActions.tsx), so it also works
   while MiColl is still starting or locked. */
static LAUNCH_ACTION: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
const ADD_REWARDS_ARG: &str = "--add-rewards";

fn set_launch_action(action: &str) {
    if let Ok(mut slot) = LAUNCH_ACTION.lock() {
        *slot = Some(action.to_string());
    }
}

/// The waiting action ("add-rewards", "creator:<id>"), once.
#[tauri::command]
fn take_launch_action() -> Option<String> {
    LAUNCH_ACTION.lock().ok()?.take()
}

/// Another app window (taskbar right-click -> "New window"). Same setup as the first
/// window from tauri.conf.json, own label. Same process, so same library and DB.
fn open_new_window(app: &AppHandle) {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(2);
    let Some(mut config) = app.config().app.windows.first().cloned() else { return };
    config.label = format!("window-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let app = app.clone();
    // off the calling thread: building a window from a blocked thread can deadlock
    std::thread::spawn(move || {
        match tauri::WebviewWindowBuilder::from_config(&app, &config).and_then(|b| own_webview(b).visible(false).build()) {
            Ok(w) => {
                // the size of the last window, the place is up to Windows
                winstate::restore(&w, false);
                let _ = w.show();
                let _ = w.set_focus();
            }
            Err(e) => crate::elog!("micoll: new window failed: {e}"),
        }
    });
}

/// The pop-out viewer window (popout.ts). Made here and not in JS so it gets the same
/// webview folder as the main window (own_webview), its data waits in localStorage.
/// async: building a window on the main thread can deadlock.
#[tauri::command]
async fn open_popout(app: AppHandle, id: String, title: String) -> Result<(), String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("bad popout id".into());
    }
    let url = tauri::WebviewUrl::App(format!("index.html?popout={id}").into());
    own_webview(tauri::WebviewWindowBuilder::new(&app, format!("popout-{id}"), url))
        .title(title)
        .inner_size(1000.0, 720.0)
        .decorations(true)
        .build()
        .map_err(map_err)?;
    Ok(())
}

/// The template editor in its own window (templateWindow.ts), MiColl stays usable next
/// to it. Only one: when it's already open it comes to the front and keeps what it has
/// (false). Its template waits in localStorage like the pop-out's.
/// Where the template editor was last (logical px, saved by the window itself).
#[derive(serde::Deserialize)]
struct WinBounds {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[tauri::command]
async fn open_template_editor(
    app: AppHandle,
    id: String,
    title: String,
    bounds: Option<WinBounds>,
) -> Result<bool, String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("bad template window id".into());
    }
    if let Some(w) = app.get_webview_window("popout-template") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(false);
    }
    let url = tauri::WebviewUrl::App(format!("index.html?template={id}").into());
    let builder = own_webview(tauri::WebviewWindowBuilder::new(&app, "popout-template", url))
        .title(title)
        .min_inner_size(640.0, 480.0)
        .resizable(true)
        .decorations(false);
    // the last spot, if its top edge (where it's dragged) is still on a screen
    let on_screen = |b: &WinBounds| {
        app.available_monitors().unwrap_or_default().iter().any(|m| {
            let s = m.scale_factor();
            let (mx, my) = (m.position().x as f64 / s, m.position().y as f64 / s);
            let (mw, mh) = (m.size().width as f64 / s, m.size().height as f64 / s);
            let (gx, gy) = (b.x + 60.0, b.y + 16.0);
            gx >= mx && gx < mx + mw && gy >= my && gy < my + mh
        })
    };
    let builder = match bounds.filter(|b| b.w >= 640.0 && b.h >= 480.0 && on_screen(b)) {
        Some(b) => builder.position(b.x, b.y).inner_size(b.w, b.h),
        None => builder.inner_size(820.0, 820.0).center(),
    };
    builder.build().map_err(map_err)?;
    Ok(true)
}

/// A video in its own small window (picture in picture): only the video and its controls,
/// on top of other windows, MiColl stays usable. Its data waits in localStorage like the
/// pop-out's (pip.ts). w/h: the window's inside, from the video's shape.
#[tauri::command]
async fn open_video_pip(app: AppHandle, id: String, title: String, w: f64, h: f64) -> Result<(), String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("bad pip id".into());
    }
    let url = tauri::WebviewUrl::App(format!("index.html?pip={id}").into());
    own_webview(tauri::WebviewWindowBuilder::new(&app, format!("popout-pip-{id}"), url))
        .title(title)
        .inner_size(w.clamp(240.0, 1600.0), h.clamp(160.0, 1200.0))
        .min_inner_size(240.0, 160.0)
        .always_on_top(true)
        .decorations(true)
        .build()
        .map_err(map_err)?;
    Ok(())
}

/// The frame of a video as a picture next to it: "<name> - 2m07s.jpg" (" (2)" if that's
/// taken), encrypted when encryption is on. Returns the new file's path and the video's
/// reward (to rescan it, so the picture shows up).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct VideoShot {
    path: String,
    reward_id: Option<i64>,
}

#[tauri::command]
async fn save_video_screenshot(
    db: State<'_, Db>,
    dek: State<'_, DekState>,
    video_path: String,
    at: f64,
    image_b64: String,
) -> Result<VideoShot, String> {
    let key = session_key(&dek);
    let reward_id: Option<i64> = {
        let conn = db.conn();
        conn.query_row(
            "SELECT reward_id FROM images WHERE file_path = ?1",
            rusqlite::params![video_path],
            |r| r.get(0),
        )
        .ok()
    };
    let path = tauri::async_runtime::spawn_blocking(move || {
        let raw = edit::decode_data_url(&image_b64)?;
        let src = std::path::Path::new(&video_path);
        let dir = src.parent().ok_or("no folder")?;
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("video");
        let n = at.max(0.0).floor() as u64;
        let when = if n >= 3600 {
            format!("{}h{:02}m{:02}s", n / 3600, (n % 3600) / 60, n % 60)
        } else {
            format!("{}m{:02}s", n / 60, n % 60)
        };
        let base = format!("{stem} - {when}");
        let mut dest = dir.join(format!("{base}.jpg"));
        let mut k = 2;
        while dest.exists() {
            dest = dir.join(format!("{base} ({k}).jpg"));
            k += 1;
        }
        // the player sends a JPEG already, written as it is; anything else becomes one
        let bytes = if raw.starts_with(&[0xFF, 0xD8, 0xFF]) {
            raw
        } else {
            let img = image::load_from_memory(&raw).map_err(|e| format!("decode screenshot: {e}"))?;
            let mut out = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92)
                .encode_image(&img.to_rgb8())
                .map_err(|e| format!("encode screenshot: {e}"))?;
            out
        };
        let to_write = match key {
            Some(k) => crypto::Dek::from_bytes(k).encrypt_bytes(&bytes),
            None => bytes,
        };
        crypto::atomic_write(&dest, &to_write)?;
        Ok::<_, String>(dest.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(VideoShot { path, reward_id })
}

/* ---- watermark remover (WatermarkDialog.tsx, watermark.rs) ----------------- */

/// One picture of a watermark job and what comes off it.
struct WmImage {
    id: i64,
    /// What the viewer shows (its active version, else the original): what gets cleaned.
    shown: String,
    /// The original, the versions hang on it.
    orig: String,
    /// What comes off it, corner by corner: the template laid on, or its own find.
    own: Vec<watermark::Hit>,
    /// Mode B (a framed mark): its strokes' width on this picture, px. None = mode A.
    stroke: Option<f32>,
    /// Mode B: where the mark sits, and what it does around it as all of them show
    /// (shadows, glows: calculated off before it's filled).
    spot: Option<wm_motif::Spot>,
    layer: Option<std::sync::Arc<wm_layer::Layer>>,
    /// Found only through the template (nothing found on it by itself).
    guessed: bool,
    /// Mode B: it may be the mark, the user has to say so.
    unsure: bool,
    /// Its active version before, and the version this job made (for undo).
    before: Option<i64>,
    made: Option<i64>,
}

struct WmJob {
    images: Vec<WmImage>,
}

fn wm_jobs() -> &'static std::sync::Mutex<std::collections::HashMap<u64, WmJob>> {
    static JOBS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, WmJob>>> = std::sync::OnceLock::new();
    JOBS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// "Stop" in the watermark window (scan and removal ask it between pictures and pieces).
static WM_STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn wm_stopped() -> bool {
    WM_STOP.load(std::sync::atomic::Ordering::Relaxed)
}

fn wm_progress(app: &AppHandle, job: u64, phase: &str, done: usize, total: usize) {
    busy::progress("wm-progress", done as u64, total as u64);
    let _ = app.emit(
        "wm-progress",
        serde_json::json!({ "job": job, "phase": phase, "done": done, "total": total }),
    );
}

/// A picture decoded upright (EXIF turn applied, like the viewer shows it), and whether
/// it's a JPEG (its version stays one).
fn wm_load(path: &str, key: Option<[u8; 32]>) -> Result<(image::RgbaImage, bool), String> {
    use image::ImageDecoder;
    let raw = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    let bytes = if crypto::is_encrypted(&raw) {
        crypto::Dek::from_bytes(key.ok_or("locked: cannot decrypt this file")?).decrypt_bytes(&raw)?
    } else {
        raw
    };
    let jpeg = matches!(image::guess_format(&bytes), Ok(image::ImageFormat::Jpeg));
    let mut dec = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|e| format!("{path}: {e}"))?
        .into_decoder()
        .map_err(|e| format!("{path}: {e}"))?;
    let turn = dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(dec).map_err(|e| format!("{path}: {e}"))?;
    img.apply_orientation(turn);
    Ok((img.to_rgba8(), jpeg))
}

/// Everything that comes off one picture, full size.
fn wm_mask(im: &WmImage, w: u32, h: u32) -> image::GrayImage {
    let mut out = image::GrayImage::new(w, h);
    for hit in &im.own {
        for (x, y, p) in hit.mask.enumerate_pixels() {
            let (gx, gy) = (hit.region.x + x, hit.region.y + y);
            if p[0] > 0 && gx < w && gy < h {
                out.put_pixel(gx, gy, image::Luma([255]));
            }
        }
    }
    out
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WmItem {
    id: String,
    /// The file shown (for the thumbnail).
    path: String,
    /// Found only through the other pictures.
    guessed: bool,
    /// Mode B: not sure it's the mark (left out unless ticked).
    unsure: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WmScan {
    /// The pictures something comes off.
    items: Vec<WmItem>,
    /// Pictures looked at, and the rest of the reward (videos, GIFs, other files).
    pictures: u32,
    skipped: u32,
    /// Pictures left out because they have a "Watermark removed" version already.
    done: u32,
    /// A template was used: the watermark from the clearest picture laid onto the rest.
    shared: bool,
    /// The file name of that picture.
    template_from: Option<String>,
    /// Mode B: the file names of the pictures the mark wasn't found on.
    missed: Vec<String>,
}

/// (image id, original, the file that's looked at and cleaned, its active version)
type WmSource = (i64, String, String, Option<i64>);

/// The pictures of a reward a watermark comes off: (image id, original, the file that's
/// looked at = the original, its active version), how many files were left out (videos,
/// GIFs, other files) and how many pictures already have a "Watermark removed" version.
/// Those are left out: done already. A picture with only own edits (expanded, cropped,
/// even with the watermark painted out there) is taken from its original, so it gets a
/// version that's only the watermark off. all: every picture, none left out as done
/// (to pick the one the mark is framed on, and for the phone).
fn wm_pictures_of(
    conn: &rusqlite::Connection,
    reward_id: i64,
    all: bool,
) -> Result<(Vec<WmSource>, u32, u32), String> {
    let mut stmt = conn
        .prepare("SELECT id, file_path FROM images WHERE reward_id = ?1 ORDER BY sort, id")
        .map_err(map_err)?;
    let rows: Vec<(i64, String)> = stmt
        .query_map(rusqlite::params![reward_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(map_err)?
        .flatten()
        .collect();
    let mut pics = Vec::new();
    let mut skipped = 0u32;
    let mut done = 0u32;
    for (id, path) in rows {
        let gif = path.to_ascii_lowercase().ends_with(".gif");
        if !dup::is_image(&path) || gif {
            skipped += 1;
            continue;
        }
        let (versions, active) = db::list_image_versions(conn, &path).map_err(map_err)?;
        if !all && versions.iter().any(|v| v.label.as_deref() == Some(WM_VERSION_LABEL) && !v.file_path.is_empty()) {
            done += 1;
            continue;
        }
        pics.push((id, path.clone(), path, active));
    }
    Ok((pics, skipped, done))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WmPic {
    id: String,
    /// What it shows now (its active version or itself).
    path: String,
}

/// Mode B: the reward's pictures, to pick the one the mark is framed on.
#[tauri::command]
fn wm_pictures(db: State<Db>, reward_id: i64) -> Result<Vec<WmPic>, String> {
    let (pics, _, _) = wm_pictures_of(&db.conn(), reward_id, true)?;
    Ok(pics.into_iter().map(|(id, _, shown, _)| WmPic { id: id.to_string(), path: shown }).collect())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WmMark {
    /// The mark's pixels in the frame (the frame's size), a grey PNG data URL.
    mask: String,
    /// Its strokes' width, px.
    stroke: f32,
}

/// Mode B: the mark inside the frame drawn on a picture (full-size px), picked out by
/// itself (dark or light strokes, specks dropped). Nothing is changed.
#[tauri::command]
async fn wm_mark_auto(dek: State<'_, DekState>, path: String, x: u32, y: u32, w: u32, h: u32) -> Result<WmMark, String> {
    let key = session_key(&dek);
    tauri::async_runtime::spawn_blocking(move || {
        let (img, _) = wm_load(&path, key)?;
        let (mask, stroke) =
            wm_motif::mark_in_box(&img, x, y, w, h).ok_or("No mark found in the frame. Draw it a little bigger, or paint it in.")?;
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageLuma8(mask)
            .write_to(&mut buf, image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        Ok(WmMark { mask: format!("data:image/png;base64,{}", B64.encode(buf.into_inner())), stroke })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Mode A: look for a line of text in the chosen corners of every picture of a reward,
/// compare the finds, and remember what comes off each (as job). Nothing is changed yet.
/// corners: "tl" "tr" "bl" "br" "bc". Progress: "wm-progress" (phase "scan").
#[tauri::command]
async fn wm_scan(
    app: AppHandle,
    db: State<'_, Db>,
    dek: State<'_, DekState>,
    reward_id: i64,
    corners: Vec<String>,
    job: u64,
) -> Result<WmScan, String> {
    let _work = busy::hold("removing watermarks");
    let key = session_key(&dek);
    let corners: Vec<watermark::Corner> = corners.iter().filter_map(|c| watermark::Corner::from_id(c)).collect();
    if corners.is_empty() {
        return Err("Pick a corner to search.".into());
    }
    // the reward's files, and what each shows now
    let (pics, skipped, done) = wm_pictures_of(&db.conn(), reward_id, false)?;
    WM_STOP.store(false, std::sync::atomic::Ordering::Relaxed);
    let app2 = app.clone();
    let (images, template_from) = tauri::async_runtime::spawn_blocking(move || {
        wm_find_text(&pics, &corners, key, &wm_stopped, &|phase, done, total| wm_progress(&app2, job, phase, done, total))
    })
    .await
    .map_err(|e| e.to_string())??;

    let pictures = images.len() as u32;
    let items = wm_items(&images);
    let kept: Vec<WmImage> = images.into_iter().filter(|im| !im.own.is_empty()).collect();
    wm_jobs().lock().map_err(map_err)?.insert(job, WmJob { images: kept });
    Ok(WmScan { items, pictures, skipped, done, shared: template_from.is_some(), template_from, missed: Vec::new() })
}

/// Mode A's search: the text in these corners of each picture, the finds compared. What
/// comes off each (in the list's order), and the file names of the pictures the templates
/// are from. progress: ("scan" or "check", done, of). Used by the window (wm_scan) and the
/// phone (wm_phone.rs).
fn wm_find_text(
    pics: &[WmSource],
    corners: &[watermark::Corner],
    key: Option<[u8; 32]>,
    stop: &dyn Fn() -> bool,
    progress: &dyn Fn(&str, usize, usize),
) -> Result<(Vec<WmImage>, Option<String>), String> {
    let total = pics.len();
    // 1. every picture on its own
    let mut sizes: Vec<(u32, u32)> = Vec::new();
    let mut finds: Vec<Vec<Option<watermark::Hit>>> = Vec::new();
    let mut bands: Vec<Vec<wm_shared::Band>> = Vec::new();
    let mut learn: Vec<Vec<wm_shared::Band>> = Vec::new();
    let edges: Vec<bool> =
        [false, true].into_iter().filter(|top| corners.iter().any(|c| wm_shared::is_top(*c) == *top)).collect();
    for (i, (_, _, shown, _)) in pics.iter().enumerate() {
        if stop() {
            return Err(ai::STOPPED.to_string());
        }
        progress("scan", i, total);
        match wm_load(shown, key) {
            Ok((img, _)) => {
                sizes.push(img.dimensions());
                finds.push(corners.iter().map(|c| watermark::find_text(&img, *c, 0.6)).collect());
                bands.push(edges.iter().filter_map(|top| wm_shared::band(&img, *top)).collect());
                // learned from the original: a version may have it off (half) already
                let orig = &pics[i].1;
                let from = if orig == shown { None } else { wm_load(orig, key).ok().map(|x| x.0) };
                if let Some(o) = from.filter(|o| o.dimensions() == img.dimensions()) {
                    learn.push(edges.iter().filter_map(|top| wm_shared::band(&o, *top)).collect());
                } else {
                    learn.push(Vec::new());
                }
            }
            Err(_) => {
                sizes.push((0, 0));
                finds.push(corners.iter().map(|_| None).collect());
                bands.push(Vec::new());
                learn.push(Vec::new());
            }
        }
    }
    progress("scan", total, total);
    // the text all pictures of a size have in common there (however faint it is)
    let all_bands: Vec<&wm_shared::Band> =
        bands.iter().zip(&learn).flat_map(|(b, l)| if l.is_empty() { b } else { l }).collect();
    let common: Vec<Option<wm_shared::Corners>> =
        corners.iter().map(|c| wm_shared::Corners::of(&all_bands, *c)).collect();
    // 2. per corner the templates: per picture size the clearest find of the whole line
    let templates: Vec<Vec<(usize, watermark::Template)>> = corners
        .iter()
        .enumerate()
        .map(|(ci, corner)| {
            // a size the shared text knows needs none (the shared text is surer there);
            // the other sizes still get theirs: the shared text can be far off on them
            let list: Vec<((u32, u32), Option<&watermark::Hit>)> = finds
                .iter()
                .enumerate()
                .map(|(pi, f)| {
                    let known = common[ci].as_ref().is_some_and(|c| c.knows(sizes[pi]));
                    (sizes[pi], if known { None } else { f[ci].as_ref() })
                })
                .collect();
            // their edges are taken from those pictures, so they're loaded again
            watermark::template_sources(&list)
                .into_iter()
                .filter_map(|pi| {
                    let (img, _) = wm_load(&pics[pi].2, key).ok()?;
                    let mut t = watermark::Template::from_hit(finds[pi][ci].as_ref()?, &img, *corner);
                    // letters its picture missed, from the others of its size
                    let others: Vec<&watermark::Hit> = (0..pics.len())
                        .filter(|k| *k != pi && sizes[*k] == sizes[pi])
                        .filter_map(|k| finds[k][ci].as_ref())
                        .collect();
                    t.fill_in(&img, &others);
                    Some((pi, t))
                })
                .collect()
        })
        .collect();
    // 3. every picture: the template where it fits (only the text, the same on all),
    // or where it fits nearly all of its size; its own find where none does
    let mut images: Vec<WmImage> = pics
        .iter()
        .map(|(id, orig, shown, before)| WmImage {
            id: *id,
            shown: shown.clone(),
            orig: orig.clone(),
            own: Vec::new(),
            stroke: None,
            spot: None,
            layer: None,
            guessed: false,
            unsure: false,
            before: *before,
            made: None,
        })
        .collect();
    let any_template = templates.iter().any(|t| !t.is_empty()) || common.iter().any(|c| c.is_some());
    let mut from: Vec<usize> = Vec::new();
    for (pi, _) in templates.iter().flatten() {
        if !from.contains(pi) {
            from.push(*pi);
        }
    }
    let names: Vec<String> = from
        .iter()
        .filter_map(|pi| std::path::Path::new(&pics[*pi].1).file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    let template_from = (!names.is_empty()).then(|| names.join(", "));
    let templates: Vec<Vec<watermark::Template>> =
        templates.into_iter().map(|ts| ts.into_iter().map(|(_, t)| t).collect()).collect();
    let mut tried: Vec<Vec<watermark::Tried>> = corners.iter().map(|_| Vec::new()).collect();
    for (pi, (_, _, shown, _)) in pics.iter().enumerate() {
        if stop() {
            return Err(ai::STOPPED.to_string());
        }
        progress("check", pi, total);
        let img = if any_template && sizes[pi].0 > 0 { wm_load(shown, key).ok().map(|x| x.0) } else { None };
        for (ci, list) in tried.iter_mut().enumerate() {
            list.push(match &img {
                Some(img) => match &common[ci] {
                    Some(c) => {
                        let top = wm_shared::is_top(corners[ci]);
                        c.try_on_with(img, bands[pi].iter().find(|b| b.is_top() == top), &templates[ci])
                    }
                    None => watermark::try_templates(img, &templates[ci]),
                },
                None => watermark::Tried { fit: None, reserve: None, weak: None },
            });
        }
    }
    for (ci, list) in tried.into_iter().enumerate() {
        let own: Vec<Option<&watermark::Hit>> = finds.iter().map(|f| f[ci].as_ref()).collect();
        // the text all of a size share, and this picture shows it: nothing guessed there
        let sure: Vec<bool> = list
            .iter()
            .enumerate()
            .map(|(pi, t)| t.fit.is_some() && common[ci].as_ref().is_some_and(|c| c.knows(sizes[pi])))
            .collect();
        for (pi, got) in watermark::choose(&sizes, &own, list).into_iter().enumerate() {
            if let Some((hit, guessed)) = got {
                images[pi].guessed |= guessed && !sure[pi];
                images[pi].own.push(hit);
            }
        }
    }
    progress("check", total, total);
    Ok((images, template_from))
}

/// The pictures something comes off, for the window.
fn wm_items(images: &[WmImage]) -> Vec<WmItem> {
    images
        .iter()
        .filter(|im| !im.own.is_empty())
        .map(|im| WmItem { id: im.id.to_string(), path: im.shown.clone(), guessed: im.guessed, unsure: im.unsure })
        .collect()
}

/// Mode B: look for a framed mark on every picture of a reward, anywhere and from half to
/// double its size, dark or light, and remember what comes off each (as job). Nothing is
/// changed yet. path/x/y = the picture it's framed on and the frame's corner (full-size
/// px), mask = its pixels in the frame (grey PNG data URL), stroke = its strokes' width
/// (0: painted by hand, measured here). Progress: "wm-progress" (phase "mark").
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn wm_scan_mark(
    app: AppHandle,
    db: State<'_, Db>,
    dek: State<'_, DekState>,
    reward_id: i64,
    path: String,
    x: u32,
    y: u32,
    mask: String,
    stroke: f32,
    job: u64,
) -> Result<WmScan, String> {
    let _work = busy::hold("removing watermarks");
    let key = session_key(&dek);
    let mut mask = image::load_from_memory(&edit::decode_data_url(&mask)?).map_err(|e| format!("mask: {e}"))?.to_luma8();
    for p in mask.pixels_mut() {
        p[0] = if p[0] > 127 { 255 } else { 0 };
    }
    let stroke = if stroke > 0.0 { stroke } else { wm_motif::stroke_width(&mask) };
    let (pics, skipped, done) = wm_pictures_of(&db.conn(), reward_id, false)?;
    WM_STOP.store(false, std::sync::atomic::Ordering::Relaxed);
    let app2 = app.clone();
    let (images, missed) = tauri::async_runtime::spawn_blocking(move || -> Result<(Vec<WmImage>, Vec<String>), String> {
        let (own, _) = wm_load(&path, key)?;
        let motif = wm_motif::motif_from_mask(&mask, stroke, own.width(), own.height())
            .ok_or("The mark is empty. Draw the frame again, or paint it in.")?;
        // the mark's box on its own picture
        let (bx, by, _, _) = edit::mask_bbox(&mask).ok_or("The mark is empty.")?;
        let own_spot = wm_motif::Spot {
            cx: (x + bx) as f32 + motif.mask.width() as f32 / 2.0,
            cy: (y + by) as f32 + motif.mask.height() as f32 / 2.0,
            scale: 1.0,
            angle: 0.0,
        };
        let own_hit = wm_motif::own_hit(&mask, x, y, stroke, own.width(), own.height());
        drop(own);
        let own = own_hit.and_then(|h| Some((pics.iter().position(|p| p.2 == path)?, own_spot, h)));
        wm_progress(&app2, job, "mark", 0, pics.len());
        let (found, layer) = wm_layer::hunt(
            pics.len(),
            &|i| wm_load(&pics[i].2, key).ok().map(|x| x.0),
            &motif,
            own,
            true,
            &wm_stopped,
            &|round, done, of| wm_progress(&app2, job, if round == 1 { "mark" } else { "again" }, done, of),
        );
        if wm_stopped() {
            return Err(ai::STOPPED.to_string());
        }
        let layer = layer.map(std::sync::Arc::new);
        let mut images = Vec::new();
        let mut missed = Vec::new();
        for ((id, orig, shown, before), f) in pics.into_iter().zip(found) {
            if f.is_none() {
                missed.push(file_name_of(&orig));
            }
            let (own, width, spot, unsure) = match f {
                Some(f) => (vec![f.hit], stroke * f.spot.scale, Some(f.spot), f.unsure),
                None => (Vec::new(), stroke, None, false),
            };
            images.push(WmImage {
                id,
                shown,
                orig,
                own,
                stroke: Some(width),
                spot,
                layer: layer.clone(),
                guessed: false,
                unsure,
                before,
                made: None,
            });
        }
        Ok((images, missed))
    })
    .await
    .map_err(|e| e.to_string())??;

    let pictures = images.len() as u32;
    let items = wm_items(&images);
    let kept: Vec<WmImage> = images.into_iter().filter(|im| !im.own.is_empty()).collect();
    wm_jobs().lock().map_err(map_err)?.insert(job, WmJob { images: kept });
    Ok(WmScan { items, pictures, skipped, done, shared: false, template_from: None, missed })
}

/// A picture and its mask, cloned out of a job (the work runs off the lock).
fn wm_take(job: u64, image_id: i64) -> Result<WmImage, String> {
    let jobs = wm_jobs().lock().map_err(map_err)?;
    let j = jobs.get(&job).ok_or("This search is gone — search again.")?;
    let im = j.images.iter().find(|i| i.id == image_id).ok_or("That picture isn't in this search.")?;
    Ok(WmImage {
        id: im.id,
        shown: im.shown.clone(),
        orig: im.orig.clone(),
        own: im.own.clone(),
        stroke: im.stroke,
        spot: im.spot,
        layer: im.layer.clone(),
        guessed: im.guessed,
        unsure: im.unsure,
        before: im.before,
        made: im.made,
    })
}

/// The picture cleaned in memory: LaMa over its mask, piece by piece.
fn wm_clean(
    data: &std::path::Path,
    im: &WmImage,
    key: Option<[u8; 32]>,
    stop: &dyn Fn() -> bool,
) -> Result<(image::RgbaImage, image::RgbaImage, image::GrayImage, bool), String> {
    let (img, jpeg) = wm_load(&im.shown, key)?;
    let (w, h) = img.dimensions();
    let mask = wm_mask(im, w, h);
    let mut out = img.clone();
    if let (Some(layer), Some(spot)) = (&im.layer, &im.spot) {
        layer.lift(&mut out, spot);
    }
    match im.stroke {
        Some(st) => wm_motif::remove_motif(data, &mut out, &mask, st, stop)?,
        None => watermark::remove_in_pieces(data, &mut out, &mask, stop)?,
    }
    Ok((img, out, mask, jpeg))
}

/// wm_clean as a file's bytes, like its version would be saved ("jpg" or "png").
fn wm_clean_file(
    data: &std::path::Path,
    im: &WmImage,
    key: Option<[u8; 32]>,
    stop: &dyn Fn() -> bool,
) -> Result<(Vec<u8>, &'static str), String> {
    let (_, clean, _, jpeg) = wm_clean(data, im, key, stop)?;
    encode_version(clean, jpeg)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WmPreview {
    /// The spot around the watermark before and after, as JPEG data URLs.
    before: String,
    after: String,
}

/// Before/after of one picture (the spot around the watermark), nothing saved.
#[tauri::command]
async fn wm_preview(app: AppHandle, dek: State<'_, DekState>, job: u64, image_id: String) -> Result<WmPreview, String> {
    let _work = busy::hold("removing watermarks");
    let key = session_key(&dek);
    let data = app_data(&app)?;
    if !ai::model_ready(&data, ai::Model::Lama) {
        return Err("The AI model isn't downloaded yet.".into());
    }
    let id: i64 = image_id.parse().map_err(map_err)?;
    let im = wm_take(job, id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (before, after, mask, _) = wm_clean(&data, &im, key, &wm_stopped)?;
        let (w, h) = before.dimensions();
        let (x0, y0, x1, y1) = edit::mask_bbox(&mask).ok_or("Nothing to remove here.")?;
        // the spot with room around it, at most 760 px wide
        // (a line of text is flat and needs more above and below than a logo)
        let pad = if im.stroke.is_some() { (x1 - x0).max(y1 - y0) / 3 } else { (y1 - y0 + 1) * 3 }.max(40);
        let cx0 = x0.saturating_sub(pad);
        let cy0 = y0.saturating_sub(pad);
        let cx1 = (x1 + pad + 1).min(w);
        let cy1 = (y1 + pad + 1).min(h);
        let url = |img: &image::RgbaImage| -> Result<String, String> {
            let crop = image::imageops::crop_imm(img, cx0, cy0, cx1 - cx0, cy1 - cy0).to_image();
            let crop = if crop.width() > 760 {
                let nh = (crop.height() as f32 * 760.0 / crop.width() as f32).round().max(1.0) as u32;
                image::imageops::resize(&crop, 760, nh, image::imageops::FilterType::Triangle)
            } else {
                crop
            };
            let mut buf = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 88)
                .encode_image(&image::DynamicImage::ImageRgba8(crop).to_rgb8())
                .map_err(|e| e.to_string())?;
            Ok(format!("data:image/jpeg;base64,{}", B64.encode(buf)))
        };
        Ok(WmPreview { before: url(&before)?, after: url(&after)? })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WmApplied {
    done: u32,
    failed: Vec<String>,
    stopped: bool,
}

/// Remove the watermark from these pictures of a job, each saved as a version (the
/// original stays) and switched on. Progress: "wm-progress" (phase "remove"). Stop ends
/// it after the piece it's on; what's done stays done.
#[tauri::command]
async fn wm_apply(
    app: AppHandle,
    db: State<'_, Db>,
    dek: State<'_, DekState>,
    job: u64,
    image_ids: Vec<String>,
) -> Result<WmApplied, String> {
    let _work = busy::hold("removing watermarks");
    let key = session_key(&dek);
    let data = app_data(&app)?;
    if !ai::model_ready(&data, ai::Model::Lama) {
        return Err("The AI model isn't downloaded yet.".into());
    }
    let dir = data.join("versions");
    std::fs::create_dir_all(&dir).map_err(map_err)?;
    WM_STOP.store(false, std::sync::atomic::Ordering::Relaxed);
    let ids: Vec<i64> = image_ids.iter().filter_map(|s| s.parse().ok()).collect();
    let total = ids.len();
    let mut out = WmApplied { done: 0, failed: Vec::new(), stopped: false };
    for (n, id) in ids.iter().enumerate() {
        if wm_stopped() {
            out.stopped = true;
            break;
        }
        wm_progress(&app, job, "remove", n, total);
        let im = match wm_take(job, *id) {
            Ok(x) => x,
            Err(e) => {
                out.failed.push(e);
                continue;
            }
        };
        let name = std::path::Path::new(&im.orig)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let data2 = data.clone();
        let cleaned = tauri::async_runtime::spawn_blocking(move || -> Result<(Vec<u8>, &'static str), String> {
            wm_clean_file(&data2, &im, key, &wm_stopped)
        })
        .await
        .map_err(|e| e.to_string())?;
        let (bytes, ext) = match cleaned {
            Ok(x) => x,
            Err(e) if e == ai::STOPPED => {
                out.stopped = true;
                break;
            }
            Err(e) => {
                out.failed.push(format!("{name}: {e}"));
                continue;
            }
        };
        // a version of the original, switched on (like the editor's save)
        let res: Result<i64, String> = (|| {
            let conn = db.conn();
            let orig = {
                let jobs = wm_jobs().lock().map_err(map_err)?;
                jobs.get(&job).and_then(|j| j.images.iter().find(|i| i.id == *id).map(|i| i.orig.clone())).ok_or("gone")?
            };
            let vid = db::add_image_version(&conn, &orig, "", Some(WM_VERSION_LABEL)).map_err(map_err)?;
            let dest = dir.join(format!("{vid}.{ext}"));
            let to_write = match key {
                Some(k) => crypto::Dek::from_bytes(k).encrypt_bytes(&bytes),
                None => bytes,
            };
            if let Err(e) = crypto::atomic_write(&dest, &to_write) {
                let _ = conn.execute("DELETE FROM image_versions WHERE id = ?1", rusqlite::params![vid]);
                return Err(e);
            }
            conn.execute(
                "UPDATE image_versions SET file_path = ?2 WHERE id = ?1",
                rusqlite::params![vid, dest.to_string_lossy().to_string()],
            )
            .map_err(map_err)?;
            db::set_active_version(&conn, &orig, Some(vid)).map_err(map_err)?;
            Ok(vid)
        })();
        match res {
            Ok(vid) => {
                out.done += 1;
                if let Ok(mut jobs) = wm_jobs().lock() {
                    if let Some(im) = jobs.get_mut(&job).and_then(|j| j.images.iter_mut().find(|i| i.id == *id)) {
                        im.made = Some(vid);
                    }
                }
            }
            Err(e) => out.failed.push(format!("{name}: {e}")),
        }
    }
    wm_progress(&app, job, "remove", total, total);
    achievements::count_db(&db, achievements::key::WATERMARKS, out.done as i64);
    Ok(out)
}

/// Undo a job: every picture it changed shows what it showed before again (the made
/// versions stay in the picture's version list). Returns how many.
#[tauri::command]
fn wm_undo(db: State<Db>, job: u64) -> Result<u32, String> {
    let conn = db.conn();
    let mut jobs = wm_jobs().lock().map_err(map_err)?;
    let j = jobs.get_mut(&job).ok_or("This search is gone.")?;
    let mut n = 0;
    for im in j.images.iter_mut() {
        if im.made.take().is_some() {
            db::set_active_version(&conn, &im.orig, im.before).map_err(map_err)?;
            n += 1;
        }
    }
    Ok(n)
}

/// Stop the running scan or removal.
#[tauri::command]
fn wm_stop() {
    WM_STOP.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The window closed: forget its job.
#[tauri::command]
fn wm_close(job: u64) {
    if let Ok(mut jobs) = wm_jobs().lock() {
        jobs.remove(&job);
    }
}

/* ---- Tools ▸ Upscale: every picture of a reward, each as a version ----------- */

/// The label of what the bulk upscale makes (after the label of what it was made from).
const UPSCALE_LABEL: &str = "Upscaled";
/// Nothing gets longer than this (like the editor's resize).
const UPSCALE_MAX_SIDE: u32 = 16_000;

/// One picture to upscale: (image id, original, the file it shows now, its active version
/// and that one's label).
type UpSource = (i64, String, String, Option<i64>, Option<String>);

/// The pictures of a reward that can be upscaled (videos, GIFs, other files left out),
/// each from what it shows now. Also how many were left out.
fn upscale_pictures(conn: &rusqlite::Connection, reward_id: i64) -> Result<(Vec<UpSource>, u32), String> {
    let (pics, skipped, _) = wm_pictures_of(conn, reward_id, true)?;
    let mut out = Vec::new();
    for (id, orig, _, active) in pics {
        let (versions, _) = db::list_image_versions(conn, &orig).map_err(map_err)?;
        let shown = active.and_then(|a| versions.iter().find(|v| v.id == a && !v.file_path.is_empty()));
        let (path, label) = match shown {
            Some(v) => (v.file_path.clone(), v.label.clone()),
            None => (orig.clone(), None),
        };
        out.push((id, orig, path, active, label));
    }
    Ok((out, skipped))
}

/// The size a picture gets: factor times, the long side at most UPSCALE_MAX_SIDE.
fn upscale_target(w: u32, h: u32, factor: u32) -> (u32, u32) {
    let f = (factor as f64).min(UPSCALE_MAX_SIDE as f64 / w.max(h).max(1) as f64);
    (((w as f64 * f).round() as u32).max(1), ((h as f64 * f).round() as u32).max(1))
}

/// The tools a version label can be made of (VERSION_TOOLS in versionLabel.ts).
const VERSION_TOOLS: &[&str] =
    &["Erased", "Watermark removed", "Cut out", "Cropped", "Rotated", "Flipped", "Resized", "Upscaled", "Expanded", "Adjusted"];

/// A bulk upscale's label: what it was made from, then "Upscaled". A label that isn't
/// made of tools (a file's name) isn't carried on.
fn upscale_label(from: Option<&str>) -> String {
    let tools = |l: &str| l.split(" · ").all(|p| VERSION_TOOLS.contains(&p));
    match from.map(str::trim).filter(|l| !l.is_empty() && tools(l)) {
        Some(l) if l.split(" · ").any(|p| p == UPSCALE_LABEL) => l.to_string(),
        Some(l) => format!("{l} · {UPSCALE_LABEL}"),
        None => UPSCALE_LABEL.to_string(),
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct UpscaleInfo {
    /// Pictures that get upscaled.
    pictures: u32,
    /// Files left out (videos, GIFs, other files).
    skipped: u32,
}

/// How many pictures of a reward the bulk upscale would do.
#[tauri::command]
fn upscale_reward_info(db: State<Db>, reward_id: i64) -> Result<UpscaleInfo, String> {
    let (pics, skipped) = upscale_pictures(&db.conn(), reward_id)?;
    Ok(UpscaleInfo { pictures: pics.len() as u32, skipped })
}

static UPSCALE_STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What a bulk upscale changed, per job: (original, what it showed before).
fn upscale_jobs() -> &'static std::sync::Mutex<std::collections::HashMap<u64, Vec<(String, Option<i64>)>>> {
    static JOBS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, Vec<(String, Option<i64>)>>>> =
        std::sync::OnceLock::new();
    JOBS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct UpscaleDone {
    done: u32,
    failed: Vec<String>,
    stopped: bool,
}

/// Upscale every picture of a reward by factor (2-4) with the AI upscaler, from what it
/// shows now; each is saved as a version (the original stays) and switched on.
/// Progress: "upscale-progress" { job, done, total }. Stop ends it after the picture it's
/// on; what's done stays done (upscale_undo switches them back).
#[tauri::command]
async fn upscale_reward(
    app: AppHandle,
    db: State<'_, Db>,
    dek: State<'_, DekState>,
    reward_id: i64,
    factor: u32,
    job: u64,
) -> Result<UpscaleDone, String> {
    let _work = busy::hold("upscaling");
    if !(2..=4).contains(&factor) {
        return Err("Pick 2×, 3× or 4×.".into());
    }
    let key = session_key(&dek);
    let data = app_data(&app)?;
    if !ai::model_ready(&data, ai::Model::Esrgan) {
        return Err("The AI upscaler isn't downloaded yet.".into());
    }
    let dir = data.join("versions");
    std::fs::create_dir_all(&dir).map_err(map_err)?;
    let (pics, _) = upscale_pictures(&db.conn(), reward_id)?;
    UPSCALE_STOP.store(false, std::sync::atomic::Ordering::Relaxed);
    let total = pics.len();
    let progress = |done: usize| {
        busy::progress("upscale-progress", done as u64, total as u64);
        let _ = app.emit("upscale-progress", serde_json::json!({ "job": job, "done": done, "total": total }));
    };
    let mut out = UpscaleDone { done: 0, failed: Vec::new(), stopped: false };
    let mut changed: Vec<(String, Option<i64>)> = Vec::new();
    for (n, (_, orig, shown, before, from_label)) in pics.into_iter().enumerate() {
        if UPSCALE_STOP.load(std::sync::atomic::Ordering::Relaxed) {
            out.stopped = true;
            break;
        }
        progress(n);
        let name = std::path::Path::new(&orig).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let data2 = data.clone();
        let made = tauri::async_runtime::spawn_blocking(move || -> Result<(Vec<u8>, &'static str), String> {
            let (img, jpeg) = wm_load(&shown, key)?;
            let (w, h) = img.dimensions();
            let (tw, th) = upscale_target(w, h, factor);
            if (tw, th) == (w, h) {
                return Err("already as big as it can get".into());
            }
            let up = ai::upscale(&data2, &img, tw, th)?;
            encode_version(up, jpeg)
        })
        .await
        .map_err(|e| e.to_string())?;
        let (bytes, ext) = match made {
            Ok(x) => x,
            Err(e) => {
                out.failed.push(format!("{name}: {e}"));
                continue;
            }
        };
        // a version of the original, switched on (like the watermark tool's)
        let saved: Result<(), String> = (|| {
            let conn = db.conn();
            let label = upscale_label(from_label.as_deref());
            let vid = db::add_image_version(&conn, &orig, "", Some(&label)).map_err(map_err)?;
            let dest = dir.join(format!("{vid}.{ext}"));
            let to_write = match key {
                Some(k) => crypto::Dek::from_bytes(k).encrypt_bytes(&bytes),
                None => bytes,
            };
            if let Err(e) = crypto::atomic_write(&dest, &to_write) {
                let _ = conn.execute("DELETE FROM image_versions WHERE id = ?1", rusqlite::params![vid]);
                return Err(e);
            }
            conn.execute(
                "UPDATE image_versions SET file_path = ?2 WHERE id = ?1",
                rusqlite::params![vid, dest.to_string_lossy().to_string()],
            )
            .map_err(map_err)?;
            db::set_active_version(&conn, &orig, Some(vid)).map_err(map_err)?;
            Ok(())
        })();
        match saved {
            Ok(()) => {
                out.done += 1;
                changed.push((orig, before));
            }
            Err(e) => out.failed.push(format!("{name}: {e}")),
        }
    }
    progress(total);
    if let Ok(mut jobs) = upscale_jobs().lock() {
        jobs.insert(job, changed);
    }
    achievements::count_db(&db, achievements::key::UPSCALED, out.done as i64);
    Ok(out)
}

/// Stop the running bulk upscale (after the picture it's on).
#[tauri::command]
fn upscale_stop() {
    UPSCALE_STOP.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Undo a bulk upscale: every picture shows what it showed before again (the made
/// versions stay in its version list). Returns how many.
#[tauri::command]
fn upscale_undo(db: State<Db>, job: u64) -> Result<u32, String> {
    let list = upscale_jobs().lock().map_err(map_err)?.remove(&job).ok_or("This upscale is gone.")?;
    let conn = db.conn();
    for (orig, before) in &list {
        db::set_active_version(&conn, orig, *before).map_err(map_err)?;
    }
    Ok(list.len() as u32)
}

/* ---- the editor's watermark tool (one picture, wm_single.rs) ---------------- */

/// Other pictures of the same reward, from all over it. The originals: a version may
/// have its watermark off already.
fn wm_others(conn: &rusqlite::Connection, path: &str, max: usize) -> Vec<String> {
    let get = || -> rusqlite::Result<Vec<String>> {
        let reward: i64 = conn.query_row("SELECT reward_id FROM images WHERE file_path = ?1", [path], |r| r.get(0))?;
        let mut stmt = conn.prepare("SELECT file_path FROM images WHERE reward_id = ?1 ORDER BY sort, id")?;
        let rows = stmt.query_map([reward], |r| r.get::<_, String>(0))?;
        Ok(rows.flatten().collect())
    };
    let list: Vec<String> = get()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p != path && dup::is_image(p) && !p.to_ascii_lowercase().ends_with(".gif"))
        .collect();
    wm_single::spread(list, max)
}

/// How many of the reward's other pictures the tool looks at: for a line of text (its
/// first letters can drown in the background on most of them), and for what's around a mark (a shadow).
const WM_OTHERS_TEXT: usize = 24;
const WM_OTHERS_MARK: usize = 14;

/// "Text in a corner": the line of text as a selection (a rose PNG like Detect's).
/// path = the original (its reward's pictures help), strength 0..1.
#[tauri::command]
async fn edit_wm_text(
    db: State<'_, Db>,
    dek: State<'_, DekState>,
    image_b64: String,
    path: String,
    corners: Vec<String>,
    strength: f32,
) -> Result<String, String> {
    let _work = busy::hold("AI edit");
    let key = session_key(&dek);
    let corners: Vec<watermark::Corner> = corners.iter().filter_map(|c| watermark::Corner::from_id(c)).collect();
    if corners.is_empty() {
        return Err("Pick a corner to search.".into());
    }
    let others = wm_others(&db.conn(), &path, WM_OTHERS_TEXT);
    tauri::async_runtime::spawn_blocking(move || {
        let img = edit::decode_rgba(&image_b64)?;
        let load = |p: &str| wm_load(p, key).ok().map(|x| x.0);
        let mask = wm_single::text_mask(&img, &others, &load, &corners, strength)
            .ok_or("No watermark found in the chosen corners.")?;
        edit::encode_mask_rose(&mask)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// "Frame a mark": the mark inside the frame as a selection of the frame's size (rose PNG).
#[tauri::command]
async fn edit_wm_mark(image_b64: String, x: u32, y: u32, w: u32, h: u32) -> Result<WmMark, String> {
    let _work = busy::hold("AI edit");
    tauri::async_runtime::spawn_blocking(move || {
        let img = edit::decode_rgba(&image_b64)?;
        let (mask, stroke) = wm_motif::mark_in_box(&img, x, y, w, h)
            .ok_or("No mark found in the frame. Draw it a little bigger, or paint it in.")?;
        Ok(WmMark { mask: edit::encode_mask_rose(&mask)?, stroke })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Take the selected watermark off. kind "text" or "mark" (filled the way that suits
/// it), stroke = the mark's strokes' width (0: painted by hand, measured).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn edit_wm_remove(
    app: AppHandle,
    db: State<'_, Db>,
    dek: State<'_, DekState>,
    image_b64: String,
    mask_b64: String,
    path: String,
    kind: String,
    stroke: f32,
) -> Result<String, String> {
    let _work = busy::hold("AI edit");
    let key = session_key(&dek);
    let data = app_data(&app)?;
    if !ai::model_ready(&data, ai::Model::Lama) {
        return Err("The AI model isn't downloaded yet.".into());
    }
    let others = if kind == "mark" { wm_others(&db.conn(), &path, WM_OTHERS_MARK) } else { Vec::new() };
    let out = tauri::async_runtime::spawn_blocking(move || {
        let mut img = edit::decode_rgba(&image_b64)?;
        let mask = edit::decode_mask(&mask_b64, img.width(), img.height())?;
        if edit::mask_bbox(&mask).is_none() {
            return Err("The selection is empty.".into());
        }
        if kind == "mark" {
            let load = |p: &str| wm_load(p, key).ok().map(|x| x.0);
            wm_single::remove_mark(&data, &mut img, &mask, stroke, &others, &load)?;
        } else {
            wm_single::remove_text(&data, &mut img, &mask)?;
        }
        edit::encode_png_data_url(&img)
    })
    .await
    .map_err(|e| e.to_string())??;
    ach(&app, achievements::key::WATERMARKS, 1);
    Ok(out)
}

/// The reward a picture (or one of its versions) belongs to, for the editor's button.
#[tauri::command]
fn wm_reward_of(db: State<Db>, path: String) -> Result<Option<(i64, String)>, String> {
    let conn = db.conn();
    let find = |p: &str| -> Option<(i64, String)> {
        conn.query_row(
            "SELECT r.id, r.title FROM images i JOIN rewards r ON r.id = i.reward_id WHERE i.file_path = ?1",
            rusqlite::params![p],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()
    };
    if let Some(x) = find(&path) {
        return Ok(Some(x));
    }
    let orig: Option<String> = conn
        .query_row(
            "SELECT orig_path FROM image_versions WHERE file_path = ?1",
            rusqlite::params![path],
            |r| r.get(0),
        )
        .ok();
    Ok(orig.and_then(|o| find(&o)))
}

/* The tray menu: Open, Add rewards, Lock, the recently opened creators, Quit. The
   window sends the labels in its language and whether the creators may show (not while
   locked, in safe mode or SFW mode: the menu is outside the lock), see TraySync.tsx.
   Until it does: English labels and no creators. */
#[derive(serde::Deserialize, Clone)]
struct TrayLabels {
    open: String,
    add: String,
    lock: String,
    recent: String,
    quit: String,
}

struct TrayInfo {
    labels: Option<TrayLabels>,
    locked: bool,
    show_recent: bool,
    /// SFW mode (safe mode is one too), None = the window hasn't said yet.
    sfw: Option<bool>,
}

static TRAY_INFO: std::sync::Mutex<TrayInfo> =
    std::sync::Mutex::new(TrayInfo { labels: None, locked: true, show_recent: false, sfw: None });

/// Creators tagged nsfw aren't shown right now. None = not known yet.
fn hides_nsfw() -> Option<bool> {
    TRAY_INFO.lock().ok()?.sfw
}
/// Setting with the recently opened creators (ids, newest first).
const RECENT_CREATORS_KEY: &str = "tray_recent_creators";
const RECENT_CREATORS: usize = 5;

fn recent_creators(conn: &rusqlite::Connection) -> Vec<i64> {
    db::get_setting(conn, RECENT_CREATORS_KEY)
        .ok()
        .flatten()
        .map(|s| s.split(',').filter_map(|id| id.trim().parse().ok()).collect())
        .unwrap_or_default()
}

fn tray_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};

    let (labels, locked, show_recent) = match TRAY_INFO.lock() {
        Ok(info) => (info.labels.clone(), info.locked, info.show_recent),
        Err(_) => (None, true, false),
    };
    let l = labels.unwrap_or_else(|| TrayLabels {
        open: "Open MiColl".into(),
        add: "Add rewards…".into(),
        lock: "Lock MiColl".into(),
        recent: "Recently opened".into(),
        quit: "Quit MiColl".into(),
    });
    // whether there's a password, and the recent creators' names (deleted ones drop out)
    let db = app.try_state::<Db>();
    let (has_password, recent) = match db.as_ref().map(|db| db.conn()) {
        Some(conn) => {
            let pw = db::get_setting(&conn, "lock_pw_hash").ok().flatten().is_some_and(|s| !s.is_empty());
            let names: Vec<(i64, String)> = if show_recent {
                recent_creators(&conn)
                    .into_iter()
                    .filter_map(|id| {
                        conn.query_row("SELECT name FROM artists WHERE id = ?1", [id], |r| r.get::<_, String>(0))
                            .ok()
                            .map(|name| (id, name))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            (pw, names)
        }
        _ => (false, Vec::new()),
    };

    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(app, "show", &l.open, true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "add", &l.add, true, None::<&str>)?)?;
    // only with a password, and not when it's locked already
    menu.append(&MenuItem::with_id(app, "lock", &l.lock, has_password && !locked, None::<&str>)?)?;
    if !recent.is_empty() {
        let sub = Submenu::with_id(app, "recent", &l.recent, true)?;
        for (id, name) in recent {
            // a single "&" would underline the next letter in a Windows menu
            let item = MenuItem::with_id(app, format!("creator:{id}"), name.replace('&', "&&"), true, None::<&str>)?;
            sub.append(&item)?;
        }
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        menu.append(&sub)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "quit", &l.quit, true, None::<&str>)?)?;
    Ok(menu)
}

/// Build the tray menu again (labels, lock or recent creators changed).
fn refresh_tray(app: &AppHandle) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        match tray_menu(app) {
            Ok(menu) => {
                let _ = tray.set_menu(Some(menu));
            }
            Err(e) => crate::elog!("micoll: tray menu not updated: {e}"),
        }
    }
}

/// The window's language and lock state, for the tray menu (TraySync.tsx).
#[tauri::command]
fn sync_tray(app: AppHandle, labels: TrayLabels, locked: bool, show_recent: bool, sfw: bool) {
    if let Ok(mut info) = TRAY_INFO.lock() {
        info.labels = Some(labels);
        info.locked = locked;
        info.show_recent = show_recent;
        info.sfw = Some(sfw);
    }
    refresh_tray(&app);
}

/// A creator page was opened: first in the tray's "Recently opened".
#[tauri::command]
fn note_recent_creator(app: AppHandle, db: State<Db>, id: String) -> Result<(), String> {
    let Ok(id) = id.parse::<i64>() else { return Ok(()) };
    {
        let conn = db.conn();
        let mut list = recent_creators(&conn);
        if list.first() == Some(&id) {
            return Ok(());
        }
        list.retain(|x| *x != id);
        list.insert(0, id);
        list.truncate(RECENT_CREATORS);
        let joined: Vec<String> = list.iter().map(i64::to_string).collect();
        db::set_setting(&conn, RECENT_CREATORS_KEY, &joined.join(",")).map_err(map_err)?;
    }
    refresh_tray(&app);
    Ok(())
}

/// Show MiColl and have it do `action` (LaunchActions.tsx takes it, after unlocking when
/// it's locked).
fn launch(app: &AppHandle, action: &str) {
    set_launch_action(action);
    // a new window takes it when it starts, a shown one gets told
    if let Some(w) = restore_window(app) {
        let _ = app.emit_to(w.label(), "micoll://launch-action", ());
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    if app.tray_by_id(TRAY_ID).is_some() {
        return Ok(()); // already there — turning the option on twice is a no-op
    }
    let menu = tray_menu(app)?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("MiColl")
        .menu(&menu)
        // left click opens the window, right click the menu
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => {
                restore_window(app);
            }
            "add" => launch(app, "add-rewards"),
            // every app window locks (TraySync.tsx), a hidden one stays hidden
            "lock" => {
                for label in app.webview_windows().into_keys().filter(|l| is_app_window(l)) {
                    let _ = app.emit_to(label.as_str(), "micoll://lock", ());
                }
            }
            id if id.starts_with("creator:") => launch(app, id),
            // the normal way to quit now, so fold the WAL first (app.exit skips the
            // teardown,
            // an unflushed WAL once lost a month of data, see db::open). Off the
            // window's thread: a running command (an import) is waited for first.
            "quit" => {
                let app = app.clone();
                std::thread::spawn(move || {
                    drop(wait_for_command());
                    if let Some(db) = app.try_state::<Db>() {
                        db::checkpoint(&db.conn());
                    }
                    app.exit(0);
                });
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                restore_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    Ok(())
}

/// The thumbnail cache's size now and its limit (Settings > Performance).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ThumbCacheInfo {
    bytes: u64,
    /// 0 = unlimited
    limit_mb: u64,
}

#[tauri::command]
async fn thumb_cache_info(app: AppHandle) -> Result<ThumbCacheInfo, String> {
    let cache = app_cache(&app)?;
    let bytes = tauri::async_runtime::spawn_blocking(move || thumbs::cache_size(&cache))
        .await
        .map_err(map_err)?;
    Ok(ThumbCacheInfo { bytes, limit_mb: thumbs::limit_bytes() / (1024 * 1024) })
}

/// Save a new limit (MB, 0 = unlimited) and trim to it right away. Returns the size after.
#[tauri::command]
async fn set_thumb_cache_limit(app: AppHandle, db: State<'_, Db>, limit_mb: u64) -> Result<u64, String> {
    db::set_setting(&db.conn(), thumbs::LIMIT_KEY, &limit_mb.to_string()).map_err(map_err)?;
    thumbs::set_limit_mb(limit_mb);
    let cache = app_cache(&app)?;
    tauri::async_runtime::spawn_blocking(move || thumbs::trim(&cache, thumbs::limit_bytes()))
        .await
        .map_err(map_err)
}

#[tauri::command]
fn set_close_to_tray(app: AppHandle, db: State<Db>, on: bool) -> Result<(), String> {
    {
        let conn = db.conn();
        db::set_setting(&conn, CLOSE_TO_TRAY_KEY, if on { "true" } else { "false" })
            .map_err(map_err)?;
    }
    if let Some(flag) = app.try_state::<CloseToTray>() {
        flag.0.store(on, std::sync::atomic::Ordering::Relaxed);
    }
    if on {
        // (the panic key's tray icon is the setting's from now on)
        PANIC_TRAY.store(false, std::sync::atomic::Ordering::Relaxed);
        build_tray(&app).map_err(map_err)?;
    } else {
        app.remove_tray_by_id(TRAY_ID);
        // turning it off while hidden would leave no way back, so show the window
        restore_window(&app);
    }
    Ok(())
}

#[tauri::command]
fn get_setting(db: State<Db>, key: String) -> Result<Option<String>, String> {
    let conn = db.conn();
    db::get_setting(&conn, &key).map_err(map_err)
}

#[tauri::command]
fn set_setting(db: State<Db>, key: String, value: String) -> Result<(), String> {
    let conn = db.conn();
    db::set_setting(&conn, &key, &value).map_err(map_err)
}

/* ---- lock-screen password (salted SHA-256, stored in settings) ------- */

fn sha256_hex(parts: &[&[u8]]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A salt from the current time (good enough for a local single-user app).
fn gen_salt() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    sha256_hex(&[&n.to_le_bytes(), b"micoll-salt"])
}

/// Set or clear (empty) the lock password. With encryption on, a new password
/// re-wraps the data key and clearing is blocked (it would lose the key).
#[tauri::command]
fn set_password(db: State<Db>, dek_state: State<DekState>, password: String) -> Result<(), String> {
    let conn = db.conn();
    if password.is_empty() {
        if enc_enabled(&conn) {
            return Err("Can't remove the password while encryption is on — disable encryption first.".into());
        }
        db::set_setting(&conn, "lock_pw_hash", "").map_err(map_err)?;
        db::set_setting(&conn, "lock_pw_salt", "").map_err(map_err)?;
        return Ok(());
    }
    // re-wrap the DEK with the new password (must be unlocked)
    if enc_enabled(&conn) {
        let guard = dek_state.lock().map_err(map_err)?;
        let dek = guard.as_ref().ok_or("Unlock MiColl before changing the password.")?;
        let pw_salt = crypto::gen_salt();
        let kek = crypto::derive_kek(&password, &pw_salt);
        db::set_setting(&conn, "enc_kdf_salt", &b64e(&pw_salt)).map_err(map_err)?;
        db::set_setting(&conn, "enc_dek_pw", &b64e(&crypto::wrap_dek(&kek, dek))).map_err(map_err)?;
    }
    let salt = gen_salt();
    let hash = sha256_hex(&[salt.as_bytes(), password.as_bytes()]);
    db::set_setting(&conn, "lock_pw_salt", &salt).map_err(map_err)?;
    db::set_setting(&conn, "lock_pw_hash", &hash).map_err(map_err)?;
    Ok(())
}

/// Is a lock password set?
#[tauri::command]
fn has_password(db: State<Db>) -> Result<bool, String> {
    let conn = db.conn();
    Ok(db::get_setting(&conn, "lock_pw_hash")
        .map_err(map_err)?
        .filter(|s| !s.is_empty())
        .is_some())
}

/// Check a password. Always true without a password.
#[tauri::command]
fn verify_password(db: State<Db>, password: String) -> Result<bool, String> {
    let conn = db.conn();
    match db::get_setting(&conn, "lock_pw_hash")
        .map_err(map_err)?
        .filter(|s| !s.is_empty())
    {
        None => Ok(true),
        Some(stored) => {
            let salt = db::get_setting(&conn, "lock_pw_salt")
                .map_err(map_err)?
                .unwrap_or_default();
            Ok(sha256_hex(&[salt.as_bytes(), password.as_bytes()]) == stored)
        }
    }
}

/* ---- decoy ("safe mode") password ------------------------------------ */

/// Check a password against the decoy hash (false when none is set).
fn decoy_ok(conn: &rusqlite::Connection, password: &str) -> bool {
    match db::get_setting(conn, "lock_pw2_hash").ok().flatten().filter(|s| !s.is_empty()) {
        None => false,
        Some(stored) => {
            let salt = db::get_setting(conn, "lock_pw2_salt").ok().flatten().unwrap_or_default();
            sha256_hex(&[salt.as_bytes(), password.as_bytes()]) == stored
        }
    }
}

/// Set or clear the decoy password. It opens safe mode (SFW only, no settings).
/// Nothing on screen shows which password was used.
/// With encryption on, the data key is also wrapped with it, so the app must be unlocked.
#[tauri::command]
fn set_decoy_password(
    db: State<Db>,
    dek_state: State<DekState>,
    password: String,
) -> Result<(), String> {
    let conn = db.conn();
    if password.is_empty() {
        for k in ["lock_pw2_hash", "lock_pw2_salt", "enc_kdf_salt2", "enc_dek_pw2"] {
            db::set_setting(&conn, k, "").map_err(map_err)?;
        }
        return Ok(());
    }
    let has_real = db::get_setting(&conn, "lock_pw_hash")
        .map_err(map_err)?
        .filter(|s| !s.is_empty())
        .is_some();
    if !has_real {
        return Err("Set a password for MiColl first — a decoy needs a real one to hide behind.".into());
    }
    if password_ok(&conn, &password) {
        return Err("The decoy has to be different from your real password.".into());
    }
    if enc_enabled(&conn) {
        let guard = dek_state.lock().map_err(map_err)?;
        let dek = guard
            .as_ref()
            .ok_or("Unlock MiColl before setting a decoy password.")?;
        let salt = crypto::gen_salt();
        let kek = crypto::derive_kek(&password, &salt);
        db::set_setting(&conn, "enc_kdf_salt2", &b64e(&salt)).map_err(map_err)?;
        db::set_setting(&conn, "enc_dek_pw2", &b64e(&crypto::wrap_dek(&kek, dek))).map_err(map_err)?;
    }
    let salt = gen_salt();
    let hash = sha256_hex(&[salt.as_bytes(), password.as_bytes()]);
    db::set_setting(&conn, "lock_pw2_salt", &salt).map_err(map_err)?;
    db::set_setting(&conn, "lock_pw2_hash", &hash).map_err(map_err)?;
    Ok(())
}

/// Is a decoy password set?
#[tauri::command]
fn has_decoy_password(db: State<Db>) -> Result<bool, String> {
    let conn = db.conn();
    Ok(db::get_setting(&conn, "lock_pw2_hash")
        .map_err(map_err)?
        .filter(|s| !s.is_empty())
        .is_some())
}

/* ---- at-rest encryption ---------------------------------------------- */

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};

fn b64e(b: &[u8]) -> String {
    B64.encode(b)
}
fn b64d(s: &str) -> Result<Vec<u8>, String> {
    B64.decode(s).map_err(map_err)
}

/// Is encryption on?
fn enc_enabled(conn: &rusqlite::Connection) -> bool {
    db::get_setting(conn, "enc_enabled").ok().flatten().as_deref() == Some("true")
}

/// Copy of the data key for background work, or None if locked.
fn session_key(dek: &DekState) -> Option<[u8; 32]> {
    dek.lock().ok().and_then(|g| g.as_ref().map(|d| d.raw()))
}

/// Check a password against the lock hash (false when none is set).
fn password_ok(conn: &rusqlite::Connection, password: &str) -> bool {
    match db::get_setting(conn, "lock_pw_hash").ok().flatten().filter(|s| !s.is_empty()) {
        None => false,
        Some(stored) => {
            let salt = db::get_setting(conn, "lock_pw_salt").ok().flatten().unwrap_or_default();
            sha256_hex(&[salt.as_bytes(), password.as_bytes()]) == stored
        }
    }
}

/// Media files to (de)encrypt: collection, roots, the MiSD disk, and our own
/// cover crops and edit versions.
fn collect_media_files(
    conn: &rusqlite::Connection,
    data_dir: Option<&std::path::Path>,
) -> Vec<std::path::PathBuf> {
    use std::collections::HashSet;
    const EXTS: &[&str] = &[
        "jpg", "jpeg", "jfif", "png", "gif", "webp", "bmp", "avif", "tif", "tiff", "mp4", "webm",
        "mov", "m4v", "mkv", "avi", "wmv", "flv",
    ];
    let is_media = |p: &std::path::Path| {
        p.extension()
            .and_then(|e| e.to_str())
            .map(|e| EXTS.contains(&e.to_ascii_lowercase().as_str()))
            .unwrap_or(false)
    };
    let mut bases: Vec<std::path::PathBuf> = Vec::new();
    if let Some(root) = db::get_setting(conn, "collection_root")
        .ok()
        .flatten()
        .filter(|s| !s.trim().is_empty())
    {
        bases.push(std::path::Path::new(&root).join("MiColl"));
    }
    if let Ok(roots) = db::list_roots(conn) {
        for r in roots {
            bases.push(std::path::PathBuf::from(r.path));
        }
    }
    // the MiSD disk isn't a root, without this turning encryption off would leave
    // its files encrypted forever
    if let Ok(dirs) = sd::encrypted_sd_dirs(conn) {
        for d in dirs {
            bases.push(std::path::PathBuf::from(d));
        }
    }
    // covers and versions are written encrypted, so they must be in the sweep too
    if let Some(data) = data_dir {
        bases.push(data.join("covers"));
        bases.push(data.join("versions"));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for base in bases {
        for entry in walkdir::WalkDir::new(&base).into_iter().flatten() {
            let p = entry.path();
            if p.is_file() && is_media(p) && seen.insert(p.to_string_lossy().to_string()) {
                out.push(p.to_path_buf());
            }
        }
    }
    out
}

/// Encrypt or decrypt files off the main thread, emits encrypt-progress.
async fn run_sweep(
    app: &AppHandle,
    dek_raw: [u8; 32],
    files: Vec<std::path::PathBuf>,
    encrypt: bool,
) -> Result<usize, String> {
    let app2 = app.clone();
    let total = files.len();
    let errors = tauri::async_runtime::spawn_blocking(move || {
        let dek = crypto::Dek::from_bytes(dek_raw);
        let mut done = 0usize;
        let mut errors = 0usize;
        for f in &files {
            let r = if encrypt {
                crypto::encrypt_file_in_place(&dek, f)
            } else {
                crypto::decrypt_file_in_place(&dek, f)
            };
            if r.is_err() {
                errors += 1;
            }
            done += 1;
            if done.is_multiple_of(8) || done == total {
                busy::progress("encrypt-progress", done as u64, total as u64);
                let _ = app2.emit(
                    "encrypt-progress",
                    serde_json::json!({ "done": done, "total": total, "errors": errors, "encrypt": encrypt }),
                );
            }
        }
        errors
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(errors)
}

/// Encryption on and unlocked (DEK loaded)?
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct EncState {
    enabled: bool,
    unlocked: bool,
}

#[tauri::command]
fn encryption_state(db: State<Db>, dek: State<DekState>) -> Result<EncState, String> {
    let enabled = {
        let conn = db.conn();
        enc_enabled(&conn)
    };
    let unlocked = dek.lock().map_err(map_err)?.is_some();
    Ok(EncState { enabled, unlocked })
}

/// Turn on encryption: create keys, enable, load the DEK, encrypt everything.
/// Returns a one-time recovery code.
#[tauri::command]
async fn enable_encryption(
    app: AppHandle,
    db: State<'_, Db>,
    dek_state: State<'_, DekState>,
    password: String,
) -> Result<String, String> {
    let _work = busy::hold("encrypting");
    let (dek_raw, files, recovery) = {
        let conn = db.conn();
        if !password_ok(&conn, &password) {
            return Err("Wrong password.".into());
        }
        if enc_enabled(&conn) {
            return Err("Encryption is already enabled.".into());
        }
        // files on an unplugged MiSD disk just stay plain for now (warn, don't refuse)
        if sd::has_sd_content(&conn) && !sd::available(&conn) {
            return Err(
                "Your MiSD disk isn't connected. Plug it in first so the rewards stored \
                 on it are encrypted too — otherwise they'd stay unprotected on a disk \
                 you carry around."
                    .into(),
            );
        }
        let dek = crypto::generate_dek();
        let pw_salt = crypto::gen_salt();
        let rec_salt = crypto::gen_salt();
        let recovery = crypto::gen_recovery_code();
        let kek_pw = crypto::derive_kek(&password, &pw_salt);
        let kek_rec = crypto::derive_kek(&recovery, &rec_salt);
        db::set_setting(&conn, "enc_kdf_salt", &b64e(&pw_salt)).map_err(map_err)?;
        db::set_setting(&conn, "enc_dek_pw", &b64e(&crypto::wrap_dek(&kek_pw, &dek))).map_err(map_err)?;
        db::set_setting(&conn, "enc_rec_salt", &b64e(&rec_salt)).map_err(map_err)?;
        db::set_setting(&conn, "enc_dek_rec", &b64e(&crypto::wrap_dek(&kek_rec, &dek))).map_err(map_err)?;
        db::set_setting(&conn, "enc_verifier", &b64e(&crypto::make_verifier(&dek))).map_err(map_err)?;
        db::set_setting(&conn, "enc_enabled", "true").map_err(map_err)?;
        // a decoy password can't wrap the new key (only its hash is saved), so remove it
        for k in ["lock_pw2_hash", "lock_pw2_salt", "enc_kdf_salt2", "enc_dek_pw2"] {
            db::set_setting(&conn, k, "").map_err(map_err)?;
        }
        let files = collect_media_files(&conn, app_data(&app).ok().as_deref());
        (dek.raw(), files, recovery)
    };
    // load the DEK so reads decrypt during the sweep
    *dek_state.lock().map_err(map_err)? = Some(crypto::Dek::from_bytes(dek_raw));
    if let Ok(cache) = app_cache(&app) {
        prints::forget(&cache);
    }
    run_sweep(&app, dek_raw, files, true).await?;
    Ok(recovery)
}

/// Turn off encryption: decrypt everything, then remove the keys.
#[tauri::command]
async fn disable_encryption(
    app: AppHandle,
    db: State<'_, Db>,
    dek_state: State<'_, DekState>,
    password: String,
) -> Result<(), String> {
    let _work = busy::hold("encrypting");
    let (dek_raw, files) = {
        let conn = db.conn();
        if !enc_enabled(&conn) {
            return Ok(());
        }
        if !password_ok(&conn, &password) {
            return Err("Wrong password.".into());
        }
        let dek_raw = match dek_state.lock().map_err(map_err)?.as_ref() {
            Some(d) => d.raw(),
            None => return Err("Unlock MiColl first.".into()),
        };
        // hard stop if the MiSD disk is unplugged: its files would stay encrypted forever
        if sd::has_sd_content(&conn) && !sd::available(&conn) {
            return Err(
                "Connect your MiSD disk first. Turning encryption off deletes the key, \
                 and the rewards stored on that disk have to be decrypted before it goes \
                 — otherwise they could never be opened again."
                    .into(),
            );
        }
        (dek_raw, collect_media_files(&conn, app_data(&app).ok().as_deref()))
    };
    run_sweep(&app, dek_raw, files, false).await?;
    let conn = db.conn();
    for k in ["enc_enabled", "enc_kdf_salt", "enc_dek_pw", "enc_rec_salt", "enc_dek_rec", "enc_verifier"] {
        db::set_setting(&conn, k, "").map_err(map_err)?;
    }
    *dek_state.lock().map_err(map_err)? = None;
    Ok(())
}

/// Encrypt any new plain files (idempotent, used after imports). Does nothing when off.
#[tauri::command]
async fn encrypt_collection(
    app: AppHandle,
    db: State<'_, Db>,
    dek_state: State<'_, DekState>,
) -> Result<(), String> {
    let _work = busy::hold("encrypting");
    let (dek_raw, files) = {
        let conn = db.conn();
        if !enc_enabled(&conn) {
            return Ok(());
        }
        let dek_raw = match dek_state.lock().map_err(map_err)?.as_ref() {
            Some(d) => d.raw(),
            None => return Err("Unlock MiColl first.".into()),
        };
        (dek_raw, collect_media_files(&conn, app_data(&app).ok().as_deref()))
    };
    run_sweep(&app, dek_raw, files, true).await?;
    Ok(())
}

/// Unlock result: did it work, and was it the decoy password?
#[derive(serde::Serialize)]
pub struct UnlockResult {
    ok: bool,
    decoy: bool,
}

/// Unlock. With encryption the DEK is loaded from the password, otherwise like
/// verify_password. The decoy is tried second, so the real password wins.
#[tauri::command]
fn unlock(
    db: State<Db>,
    dek_state: State<DekState>,
    password: String,
) -> Result<UnlockResult, String> {
    let conn = db.conn();
    let no = UnlockResult { ok: false, decoy: false };
    if !enc_enabled(&conn) {
        // no encryption, only the password check
        let has = db::get_setting(&conn, "lock_pw_hash").map_err(map_err)?.filter(|s| !s.is_empty()).is_some();
        if !has || password_ok(&conn, &password) {
            return Ok(UnlockResult { ok: true, decoy: false });
        }
        return Ok(UnlockResult { ok: decoy_ok(&conn, &password), decoy: true });
    }
    let verifier = b64d(&db::get_setting(&conn, "enc_verifier").map_err(map_err)?.unwrap_or_default())?;
    // both passwords unwrap the same key, the decoy only changes what's shown
    for (salt_key, wrap_key, decoy) in [
        ("enc_kdf_salt", "enc_dek_pw", false),
        ("enc_kdf_salt2", "enc_dek_pw2", true),
    ] {
        let salt = b64d(&db::get_setting(&conn, salt_key).map_err(map_err)?.unwrap_or_default())?;
        let wrapped = b64d(&db::get_setting(&conn, wrap_key).map_err(map_err)?.unwrap_or_default())?;
        if salt.is_empty() || wrapped.is_empty() {
            continue;
        }
        let kek = crypto::derive_kek(&password, &salt);
        if let Ok(dek) = crypto::unwrap_dek(&kek, &wrapped) {
            if crypto::check_verifier(&dek, &verifier) {
                *dek_state.lock().map_err(map_err)? = Some(dek);
                return Ok(UnlockResult { ok: true, decoy });
            }
        }
    }
    Ok(no)
}

/// Unlock with the recovery code.
#[tauri::command]
fn unlock_recovery(db: State<Db>, dek_state: State<DekState>, code: String) -> Result<bool, String> {
    let conn = db.conn();
    if !enc_enabled(&conn) {
        return Ok(false);
    }
    let salt = b64d(&db::get_setting(&conn, "enc_rec_salt").map_err(map_err)?.unwrap_or_default())?;
    let wrapped = b64d(&db::get_setting(&conn, "enc_dek_rec").map_err(map_err)?.unwrap_or_default())?;
    let verifier = b64d(&db::get_setting(&conn, "enc_verifier").map_err(map_err)?.unwrap_or_default())?;
    let kek = crypto::derive_kek(code.trim(), &salt);
    match crypto::unwrap_dek(&kek, &wrapped) {
        Ok(dek) if crypto::check_verifier(&dek, &verifier) => {
            *dek_state.lock().map_err(map_err)? = Some(dek);
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// Wipe the DEK from memory (on lock). A video in its own window (picture in picture)
/// closes too, it's outside the lock screen.
#[tauri::command]
fn lock(app: AppHandle, dek_state: State<DekState>) -> Result<(), String> {
    *dek_state.lock().map_err(map_err)? = None;
    lock_rest(&app);
    Ok(())
}

/// What a lock does besides the data key: the phone's jobs, the notes, the video in its
/// own window.
fn lock_rest(app: &AppHandle) {
    bridge::forget_watermarks(app);
    notes::lock_now(app);
    for (label, w) in app.webview_windows() {
        if label.starts_with("popout-pip-") {
            let _ = w.close();
        }
    }
}

/* ---- the panic key ----------------------------------------------------- */

/// The tray icon is only there for the panic key (Close to tray is off): it goes again
/// with the next restore_window.
static PANIC_TRAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The windows the panic key hid: they come back with the next restore_window.
static PANIC_HIDDEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// The panic key was pressed (anywhere in Windows): what plays stops, MiColl locks (with
/// a password) and every window hides. Back from the tray or a second start, locked.
fn panic_now(app: &AppHandle) {
    for (_, w) in app.webview_windows() {
        let _ = w.eval("document.querySelectorAll('video,audio').forEach(function(m){try{m.pause()}catch(e){}})");
    }
    let has_password = app
        .try_state::<Db>()
        .and_then(|db| db::get_setting(&db.conn(), "lock_pw_hash").ok().flatten())
        .is_some_and(|s| !s.is_empty());
    if has_password {
        // the key goes right now, not when the window gets to it
        if let Some(dek) = app.try_state::<DekState>() {
            if let Ok(mut d) = dek.lock() {
                *d = None;
            }
        }
        lock_rest(app);
    }
    // the windows show their lock screen (TraySync.tsx, as from the tray's Lock)
    for label in app.webview_windows().into_keys().filter(|l| is_app_window(l)) {
        let _ = app.emit_to(label.as_str(), "micoll://lock", ());
    }
    let mut hid = PANIC_HIDDEN.lock().unwrap_or_else(|e| e.into_inner());
    for (label, w) in app.webview_windows() {
        if w.is_visible().unwrap_or(false) && w.hide().is_ok() && !hid.contains(&label) {
            hid.push(label);
        }
    }
    // a way back even with Close to tray off: the tray icon, until MiColl is back
    if app.tray_by_id(TRAY_ID).is_none() && build_tray(app).is_ok() {
        PANIC_TRAY.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PanicKey {
    /// "ctrl+alt+l", "" = off
    combo: String,
    /// why it isn't on (another program has it)
    error: Option<String>,
}

#[tauri::command]
fn get_panic_hotkey() -> PanicKey {
    let (combo, error) = panic_key::status();
    PanicKey { combo, error }
}

/// Another panic key ("" = off). When Windows won't take it the old one stays.
#[tauri::command]
fn set_panic_hotkey(db: State<Db>, combo: String) -> Result<(), String> {
    let combo = combo.trim().to_ascii_lowercase();
    #[cfg(windows)]
    {
        let (old, _) = panic_key::status();
        if let Err(e) = panic_key::change(&combo) {
            if old != combo {
                let _ = panic_key::change(&old);
            }
            return Err(e);
        }
    }
    db::set_setting(&db.conn(), panic_key::SETTING, &combo).map_err(map_err)?;
    Ok(())
}

/* ---- database backup / restore --------------------------------------- */

fn db_path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(app_data(app)?.join("micoll.db"))
}

/* ---- automatic daily snapshots --------------------------------------- */

/// Does the daily backup run at startup? Missing = on.
const AUTO_BACKUP_KEY: &str = "auto_backup";

/// One daily backup for the Settings list.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct BackupInfo {
    /// File name micoll-YYYYMMDD.db.
    name: String,
    /// Date from the name (2026-08-18), or the raw name if it doesn't parse.
    day: String,
    bytes: u64,
    /// Has a WAL file, restoring must take it too.
    has_wal: bool,
    /// Copy of the library made right before a restore (unix secs), not a daily one.
    #[serde(skip_serializing_if = "Option::is_none")]
    before_restore: Option<u64>,
}

fn backups_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(app_data(app)?.join("backups"))
}

/// Copy a picture for a wish and return its path.
/// A wish has no folder (missing reward), and a picture in the collection would
/// make the indexer mark it owned, so it goes into its own app data folder.
#[tauri::command]
fn import_wish_cover(app: AppHandle, src: String) -> Result<String, String> {
    let src = std::path::PathBuf::from(&src);
    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .filter(|e| matches!(e.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp"))
        .ok_or_else(|| "Pick an image file (jpg, png, webp, gif or bmp).".to_string())?;
    let dir = app_data(&app)?.join("wish-covers");
    std::fs::create_dir_all(&dir).map_err(map_err)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dest = dir.join(format!("wish-{stamp}.{ext}"));
    std::fs::copy(&src, &dest).map_err(map_err)?;
    let out = dest.to_string_lossy().into_owned();
    allow_asset_dir(&app, &dir.to_string_lossy());
    Ok(out)
}

/// Read the auto-backup flag WITHOUT opening the DB read-write.
/// The backup runs before db::open (which folds the WAL), so a read-only connection
/// is used. Any problem = on.
/// A "true"/"false" setting read before the database is opened (read-only).
/// Missing or unreadable = false.
fn setting_is_true(db_file: &std::path::Path, key: &str) -> bool {
    let Ok(conn) = rusqlite::Connection::open_with_flags(
        db_file,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    ) else {
        return false;
    };
    conn.query_row("SELECT value FROM settings WHERE key = ?1", rusqlite::params![key], |r| {
        r.get::<_, String>(0)
    })
    .map(|v| v == "true")
    .unwrap_or(false)
}

fn auto_backup_enabled(db_file: &std::path::Path) -> bool {
    let Ok(conn) = rusqlite::Connection::open_with_flags(
        db_file,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    ) else {
        return true;
    };
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        rusqlite::params![AUTO_BACKUP_KEY],
        |r| r.get::<_, String>(0),
    )
    .map(|v| v != "false")
    .unwrap_or(true)
}

/// The daily backups, newest first.
#[tauri::command]
fn list_backups(app: AppHandle) -> Result<Vec<BackupInfo>, String> {
    let dir = backups_dir(&app)?;
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(Vec::new()); // never run yet
    };
    let mut out: Vec<BackupInfo> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if !name.starts_with("micoll-") || !name.ends_with(".db") {
                return None;
            }
            let stem = name.trim_start_matches("micoll-").trim_end_matches(".db").to_string();
            let day = if stem.len() == 8 && stem.chars().all(|c| c.is_ascii_digit()) {
                format!("{}-{}-{}", &stem[0..4], &stem[4..6], &stem[6..8])
            } else {
                stem
            };
            Some(BackupInfo {
                before_restore: name
                    .strip_prefix(db::BEFORE_RESTORE_PREFIX)
                    .and_then(|s| s.strip_suffix(".db"))
                    .and_then(|s| s.parse().ok()),
                has_wal: dir.join(format!("{name}-wal")).is_file(),
                bytes: e.metadata().map(|m| m.len()).unwrap_or(0),
                name,
                day,
            })
        })
        .collect();
    // names are micoll-YYYYMMDD.db, so sorting sorts by date
    out.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(out)
}

/// Restore one of the daily backups.
#[tauri::command]
fn restore_backup(
    app: AppHandle,
    db: State<Db>,
    dek_state: State<DekState>,
    name: String,
) -> Result<(), String> {
    let dir = backups_dir(&app)?;
    let src = dir.join(&name);
    // resolve inside the folder, refuse anything outside
    if src.parent() != Some(dir.as_path()) || !src.is_file() {
        return Err("That snapshot isn't in the backups folder any more.".into());
    }
    let wal = dir.join(format!("{name}-wal"));
    swap_in_database(&app, &db, &dek_state, &src, Some(&wal))
}

/* ---- error log (applog.rs) -------------------------------------------- */

/// Turn the error log on/off (off deletes the log files) and remember it.
#[tauri::command]
fn log_set_enabled(app: AppHandle, db: State<Db>, on: bool) -> Result<(), String> {
    applog::set_enabled(on)?;
    let conn = db.conn();
    db::set_setting(&conn, applog::SETTING_KEY, if on { "true" } else { "false" }).map_err(map_err)?;
    if on {
        applog::write(
            "INFO",
            "app",
            &format!("Error log turned on (MiColl {}, {})", app.package_info().version, std::env::consts::OS),
        );
    }
    Ok(())
}

/// A line from the webview (console errors, failed actions, crashes).
#[tauri::command]
fn log_write(level: String, message: String) {
    let level = match level.as_str() {
        "warn" => "WARN",
        "info" => "INFO",
        _ => "ERROR",
    };
    applog::write(level, "ui", &message);
}

/// The newest log lines for the feedback form, user folder hidden ("" = none).
#[tauri::command]
fn log_recent() -> String {
    applog::recent()
}

/// Open the logs folder in Explorer.
#[tauri::command]
fn open_log_folder() -> Result<(), String> {
    let dir = applog::dir().ok_or("The log isn’t set up.")?;
    std::fs::create_dir_all(&dir).map_err(map_err)?;
    open_dir(&dir)
}

/// Open the backups folder in Explorer.
#[tauri::command]
fn reveal_backups(app: AppHandle) -> Result<(), String> {
    let dir = backups_dir(&app)?;
    std::fs::create_dir_all(&dir).map_err(map_err)?;
    open_dir(&dir)
}

/// Write a clean snapshot of the database to dest (artists, tags, notes, templates,
/// covers, settings, encryption), not the media files.
#[tauri::command]
fn backup_database(db: State<Db>, dest: String) -> Result<(), String> {
    let conn = db.conn();
    // VACUUM INTO needs the target not to exist
    let _ = std::fs::remove_file(&dest);
    conn.execute("VACUUM INTO ?1", rusqlite::params![dest])
        .map_err(map_err)?;
    Ok(())
}

/// Replace the live DB with a backup and reopen it. Locks the session
/// (the backup may have another password/encryption).
#[tauri::command]
fn restore_database(
    app: AppHandle,
    db: State<Db>,
    dek_state: State<DekState>,
    src: String,
) -> Result<(), String> {
    let src_path = std::path::PathBuf::from(&src);
    if !src_path.is_file() {
        return Err("Backup file not found.".into());
    }
    // check it's really a MiColl database first
    {
        let probe = rusqlite::Connection::open(&src_path).map_err(map_err)?;
        let has_artists: i64 = probe
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='artists'",
                [],
                |r| r.get(0),
            )
            .map_err(|_| "That file isn't a MiColl backup.".to_string())?;
        if has_artists == 0 {
            return Err("That file isn't a MiColl backup.".into());
        }
    }

    swap_in_database(&app, &db, &dek_state, &src_path, None)
}

/// Put src_db in place as the live DB and reopen it.
/// src_wal: daily backups are raw copies and keep their WAL, restoring without
/// it would lose that session's last changes. A manual backup has none.
fn swap_in_database(
    app: &AppHandle,
    db: &State<Db>,
    dek_state: &State<DekState>,
    src_db: &std::path::Path,
    src_wal: Option<&std::path::Path>,
) -> Result<(), String> {
    let path = db_path(app)?;
    let keep_dir = backups_dir(app)?;
    let mut guard = db.conn();
    // checked temp copy, safety copy of the live db, rollback on failure (db::restore_into)
    db::restore_into(&mut guard, &path, src_db, src_wal, &keep_dir)?;
    drop(guard);
    // lock the session
    if let Ok(mut d) = dek_state.lock() {
        *d = None;
    }
    Ok(())
}

/* ---- video streaming (decrypting custom protocol) -------------------- */

fn video_mime(path: &str) -> &'static str {
    match path.rsplit('.').next().map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("m4v") => "video/x-m4v",
        Some("mkv") => "video/x-matroska",
        Some("avi") => "video/x-msvideo",
        Some("wmv") => "video/x-ms-wmv",
        Some("flv") => "video/x-flv",
        _ => "video/mp4",
    }
}

/// MIME type of a media file (for the LAN share).
fn media_mime(path: &str) -> &'static str {
    match path.rsplit('.').next().map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("jpg") | Some("jpeg") | Some("jfif") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        Some("avif") => "image/avif",
        Some("tif") | Some("tiff") => "image/tiff",
        Some("zip") => "application/zip",
        Some("webm") | Some("mov") | Some("m4v") | Some("mkv") | Some("avi") | Some("wmv")
        | Some("flv") | Some("mp4") => video_mime(path),
        _ => "application/octet-stream",
    }
}

/// Parse a "Range: bytes=start-end" header into (start, end).
fn parse_range(header: &str, total: usize) -> Option<(usize, usize)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    let mut it = spec.splitn(2, '-');
    let s = it.next()?.trim();
    let e = it.next().unwrap_or("").trim();
    if total == 0 {
        return None;
    }
    if s.is_empty() {
        // "bytes=-N" = the last N bytes
        let n: usize = e.parse().ok()?;
        if n == 0 {
            return None;
        }
        return Some((total.saturating_sub(n), total - 1));
    }
    let start: usize = s.parse().ok()?;
    let end: usize = if e.is_empty() { total - 1 } else { e.parse().ok()? };
    if start > end || start >= total {
        return None;
    }
    Some((start, end.min(total - 1)))
}

/// Read len bytes from start without loading the whole file.
fn read_window(p: &std::path::Path, start: usize, len: usize) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(p)?;
    f.seek(SeekFrom::Start(start as u64))?;
    let mut buf = vec![0u8; len];
    f.read_exact(&mut buf)?;
    Ok(buf)
}

/// Max size of one Range response. Videos ask for "bytes=0-" (everything),
/// answering fully used hundreds of MB per request and crashed WebView2.
/// A shorter answer is valid HTTP, the client asks for the rest.
const RANGE_CHUNK: usize = 8 * 1024 * 1024;

/// Serve media over micollmedia:// (full files with Range for seeking, and
/// cached thumbnails with ?thumb=N). Encrypted files are decrypted. ETag from
/// (path, mtime, size) so edits show up right away (no-cache -> cheap 304).
fn serve_media(app: &AppHandle, request: &tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let bail = |code: u16| {
        tauri::http::Response::builder()
            .status(code)
            .header("Access-Control-Allow-Origin", "*")
            .body(Vec::new())
            .unwrap()
    };
    // the path is the URL path (percent-encoded by convertFileSrc)
    let raw = request.uri().path().trim_start_matches('/');
    let path = match urlencoding::decode(raw) {
        Ok(p) => p.into_owned(),
        Err(_) => return bail(400),
    };
    let pth = std::path::Path::new(&path);
    let Ok(meta) = std::fs::metadata(pth) else {
        // file not reachable + thumbnail request -> the saved MiSD preview. Full files
        // still 404.
        let wants_thumb = request
            .uri()
            .query()
            .unwrap_or("")
            .split('&')
            .any(|kv| kv.starts_with("thumb="));
        if wants_thumb {
            if let Ok(cache) = app_cache(app) {
                let key = session_key(&app.state::<DekState>());
                if let Some(jpeg) = thumbs::sd_preview_jpeg(&cache.join("thumbs"), &path, key) {
                    return tauri::http::Response::builder()
                        .status(200)
                        .header("Content-Type", "image/jpeg")
                        .header("Content-Length", jpeg.len().to_string())
                        .header("Cache-Control", "no-cache")
                        .header("Access-Control-Allow-Origin", "*")
                        .body(jpeg)
                        .unwrap();
                }
            }
        }
        return bail(404);
    };
    if !meta.is_file() {
        return bail(404);
    }

    let key = session_key(&app.state::<DekState>());
    // locked + encrypted -> refuse before any cache shortcut
    if crypto::file_is_encrypted(pth) && key.is_none() {
        return bail(403);
    }

    // ?thumb=N -> the cached thumbnail
    let thumb_size: Option<u32> = request
        .uri()
        .query()
        .unwrap_or("")
        .split('&')
        .find_map(|kv| kv.strip_prefix("thumb="))
        .and_then(|v| v.parse().ok());

    // ?gif=N -> a GIF cover re-encoded to fit N x N (see thumbs::gif_thumb)
    let gif_size: Option<u32> = request
        .uri()
        .query()
        .unwrap_or("")
        .split('&')
        .find_map(|kv| kv.strip_prefix("gif="))
        .and_then(|v| v.parse().ok());

    // ?preview=N -> for VERY large images a cached smaller JPEG (fit N x N).
    // Smaller images are served normally. Used by "Optimize large images".
    let preview_size: Option<u32> = request
        .uri()
        .query()
        .unwrap_or("")
        .split('&')
        .find_map(|kv| kv.strip_prefix("preview="))
        .and_then(|v| v.parse().ok());

    // cheap ETag: path + mtime + size (+ thumb size)
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let etag = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        path.hash(&mut h);
        mtime.hash(&mut h);
        meta.len().hash(&mut h);
        thumb_size.unwrap_or(0).hash(&mut h);
        gif_size.unwrap_or(0).hash(&mut h);
        preview_size.unwrap_or(0).hash(&mut h);
        format!("\"{:016x}\"", h.finish())
    };
    if request
        .headers()
        .get("if-none-match")
        .and_then(|v| v.to_str().ok())
        == Some(etag.as_str())
    {
        return tauri::http::Response::builder()
            .status(304)
            .header("ETag", etag)
            .header("Cache-Control", "no-cache")
            .header("Access-Control-Allow-Origin", "*")
            .body(Vec::new())
            .unwrap();
    }

    if let Some(size) = thumb_size {
        let Ok(cache) = app_cache(app) else {
            return bail(500);
        };
        return match thumbs::thumb_jpeg(&cache.join("thumbs"), &path, size.clamp(64, 1024), key) {
            Ok(jpeg) => tauri::http::Response::builder()
                .status(200)
                .header("Content-Type", "image/jpeg")
                .header("Content-Length", jpeg.len().to_string())
                .header("ETag", etag)
                .header("Cache-Control", "no-cache")
                .header("Access-Control-Allow-Origin", "*")
                .body(jpeg)
                .unwrap(),
            Err(_) => bail(415), // not decodable (e.g. a video) — no thumbnail
        };
    }

    // ?gif=N: if it's not worth it (already small, can't decode) serve the original
    if let Some(edge) = gif_size {
        if path.to_ascii_lowercase().ends_with(".gif") {
            if let Ok(cache) = app_cache(app) {
                if let Ok(Some(bytes)) = thumbs::gif_thumb(&cache.join("thumbs"), &path, edge, key) {
                    return tauri::http::Response::builder()
                        .status(200)
                        .header("Content-Type", "image/gif")
                        .header("Content-Length", bytes.len().to_string())
                        .header("ETag", etag)
                        .header("Cache-Control", "no-cache")
                        .header("Access-Control-Allow-Origin", "*")
                        .body(bytes)
                        .unwrap();
                }
            }
        }
    }

    // ?preview=N: only for big images (see thumbs::worth_a_preview), cached. Anything else
    // (or any failure) serves the original.
    if let Some(edge) = preview_size {
        let huge = thumbs::dimensions(&path, key)
            .map(|(w, h)| thumbs::worth_a_preview(w, h))
            .unwrap_or(false);
        if huge {
            if let Ok(cache) = app_cache(app) {
                if let Ok(jpeg) =
                    thumbs::preview_jpeg(&cache.join("previews"), &path, edge.clamp(1024, 4096), key)
                {
                    return tauri::http::Response::builder()
                        .status(200)
                        .header("Content-Type", "image/jpeg")
                        .header("Content-Length", jpeg.len().to_string())
                        .header("ETag", etag)
                        .header("Cache-Control", "no-cache")
                        .header("Access-Control-Allow-Origin", "*")
                        .body(jpeg)
                        .unwrap();
                }
            }
        }
        // not huge (or failed) -> serve normally
    }

    let ctype = media_mime(&path);
    let range_hdr = request.headers().get("range").and_then(|v| v.to_str().ok());
    // Access-Control-Allow-Origin on every response so canvas reads (video thumbs, glow)
    // work
    let part = |start: usize, end: usize, total: usize, body: Vec<u8>| {
        tauri::http::Response::builder()
            .status(206)
            .header("Content-Type", ctype)
            .header("Accept-Ranges", "bytes")
            .header("Access-Control-Allow-Origin", "*")
            .header("Content-Range", format!("bytes {start}-{end}/{total}"))
            .header("Content-Length", body.len().to_string())
            .body(body)
            .unwrap()
    };

    // plain files: seek + read only the requested window (capped)
    if !crypto::file_is_encrypted(pth) {
        let total = meta.len() as usize;
        if let Some((start, end)) = range_hdr.and_then(|r| parse_range(r, total)) {
            let end = end.min(start.saturating_add(RANGE_CHUNK - 1));
            return match read_window(pth, start, end - start + 1) {
                Ok(body) => part(start, end, total, body),
                Err(_) => bail(404),
            };
        }
        let data = match std::fs::read(pth) {
            Ok(b) => b,
            Err(_) => return bail(404),
        };
        return tauri::http::Response::builder()
            .status(200)
            .header("Content-Type", ctype)
            .header("Accept-Ranges", "bytes")
            .header("Access-Control-Allow-Origin", "*")
            .header("ETag", etag)
            .header("Cache-Control", "no-cache")
            .header("Content-Length", data.len().to_string())
            .body(data)
            .unwrap();
    }

    // encrypted files: must be decrypted fully (no random access), the body is still capped
    let bytes = match std::fs::read(pth) {
        Ok(b) => b,
        Err(_) => return bail(404),
    };
    let data = match key {
        Some(k) => match crypto::Dek::from_bytes(k).decrypt_bytes(&bytes) {
            Ok(d) => d,
            Err(_) => return bail(403),
        },
        None => return bail(403), // locked
    };
    let total = data.len();
    if let Some((start, end)) = range_hdr.and_then(|r| parse_range(r, total)) {
        let end = end.min(start.saturating_add(RANGE_CHUNK - 1));
        return part(start, end, total, data[start..=end].to_vec());
    }
    tauri::http::Response::builder()
        .status(200)
        .header("Content-Type", ctype)
        .header("Accept-Ranges", "bytes")
        .header("Access-Control-Allow-Origin", "*")
        .header("ETag", etag)
        .header("Cache-Control", "no-cache")
        .header("Content-Length", total.to_string())
        .body(data)
        .unwrap()
}

/* ---- share to phone (LAN QR) ----------------------------------------- */

/// The PC's LAN IP (asks which interface routes outward, no packets are sent).
fn lan_ip() -> Option<std::net::IpAddr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    sock.local_addr().ok().map(|a| a.ip())
}

/// Handle one request: /s/<token> -> the (decrypted) file with Range support.
/// Unknown/expired tokens -> 404.
fn handle_share(
    app: &AppHandle,
    tokens: &std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, ShareEntry>>>,
    req: tiny_http::Request,
) {
    let hdr = |k: &str, v: &str| tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap();
    let fail = |req: tiny_http::Request, code: u16| {
        let _ = req.respond(tiny_http::Response::from_string("").with_status_code(code));
    };

    let url = req.url().to_string();
    let token = url
        .trim_start_matches('/')
        .strip_prefix("s/")
        .map(|s| s.split('?').next().unwrap_or(s).to_string());
    let path = token.and_then(|t| {
        let mut map = tokens.lock().ok()?;
        let now = std::time::Instant::now();
        // remove expired links and their temp zips
        let dead: Vec<String> = map.iter().filter(|(_, e)| e.expires <= now).map(|(k, _)| k.clone()).collect();
        for k in dead {
            if let Some(e) = map.remove(&k) {
                if e.cleanup {
                    let _ = std::fs::remove_file(&e.path);
                }
            }
        }
        map.get(&t).map(|e| e.path.clone())
    });
    let path = match path {
        Some(p) if p.is_file() => p,
        _ => return fail(req, 404),
    };

    let _awake = awake::hold("phone transfer");
    let path_str = path.to_string_lossy().into_owned();
    let ctype = media_mime(&path_str);
    let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let disp = format!("inline; filename=\"{fname}\"");

    let range = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Range"))
        .map(|h| h.value.as_str().to_string());

    // plain files: answer Range with a seek + capped window (phones seek a lot in videos)
    if !crypto::file_is_encrypted(&path) {
        if let Some(r) = &range {
            let total = match std::fs::metadata(&path) {
                Ok(m) => m.len() as usize,
                Err(_) => return fail(req, 404),
            };
            if let Some((start, end)) = parse_range(r, total) {
                let end = end.min(start.saturating_add(RANGE_CHUNK - 1));
                let Ok(body) = read_window(&path, start, end - start + 1) else {
                    return fail(req, 404);
                };
                let resp = tiny_http::Response::from_data(body)
                    .with_status_code(206)
                    .with_header(hdr("Content-Type", ctype))
                    .with_header(hdr("Accept-Ranges", "bytes"))
                    .with_header(hdr("Content-Range", &format!("bytes {start}-{end}/{total}")))
                    .with_header(hdr("Content-Disposition", &disp));
                let _ = req.respond(resp);
                return;
            }
        }
    }

    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => return fail(req, 404),
    };
    let data = if crypto::is_encrypted(&bytes) {
        match session_key(&app.state::<DekState>()) {
            Some(k) => match crypto::Dek::from_bytes(k).decrypt_bytes(&bytes) {
                Ok(d) => d,
                Err(_) => return fail(req, 403),
            },
            None => return fail(req, 503), // MiColl is locked
        }
    } else {
        bytes
    };
    let total = data.len();

    if let Some(r) = range {
        if let Some((start, end)) = parse_range(&r, total) {
            let end = end.min(start.saturating_add(RANGE_CHUNK - 1));
            let resp = tiny_http::Response::from_data(data[start..=end].to_vec())
                .with_status_code(206)
                .with_header(hdr("Content-Type", ctype))
                .with_header(hdr("Accept-Ranges", "bytes"))
                .with_header(hdr("Content-Range", &format!("bytes {start}-{end}/{total}")))
                .with_header(hdr("Content-Disposition", &disp));
            let _ = req.respond(resp);
            return;
        }
    }
    let resp = tiny_http::Response::from_data(data)
        .with_status_code(200)
        .with_header(hdr("Content-Type", ctype))
        .with_header(hdr("Accept-Ranges", "bytes"))
        .with_header(hdr("Content-Disposition", &disp));
    let _ = req.respond(resp);
}

/// Start the LAN share server once and return its port.
fn ensure_share_server(app: &AppHandle, share: &State<ShareState>) -> Result<u16, String> {
    let mut inner = share.lock().map_err(map_err)?;
    if let Some(p) = inner.port {
        return Ok(p);
    }
    let server = tiny_http::Server::http("0.0.0.0:0").map_err(|e| e.to_string())?;
    let port = server
        .server_addr()
        .to_ip()
        .map(|a| a.port())
        .ok_or_else(|| "Couldn't bind a local port.".to_string())?;
    inner.port = Some(port);
    let tokens = inner.tokens.clone();
    let app2 = app.clone();
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            handle_share(&app2, &tokens, req);
        }
    });
    Ok(port)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ShareInfo {
    url: String,
    qr_svg: String,
    expires_secs: u64,
}

/// Register a file under a random time-limited token, return URL + QR.
/// cleanup = it's a temp zip to delete when the link ends.
fn publish_share(
    app: &AppHandle,
    share: &State<ShareState>,
    path: std::path::PathBuf,
    cleanup: bool,
) -> Result<ShareInfo, String> {
    if !path.is_file() {
        return Err("File not found.".into());
    }
    let port = ensure_share_server(app, share)?;
    let ip = lan_ip()
        .ok_or("Couldn't find your local network address — are you on Wi-Fi/LAN?".to_string())?;

    let mut raw = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut raw);
    let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();

    const TTL: u64 = 600; // 10 minutes
    let tokens = { share.lock().map_err(map_err)?.tokens.clone() };
    tokens.lock().map_err(map_err)?.insert(
        token.clone(),
        ShareEntry {
            path,
            expires: std::time::Instant::now() + std::time::Duration::from_secs(TTL),
            cleanup,
        },
    );

    let url = format!("http://{ip}:{port}/s/{token}");
    let code = qrcode::QrCode::new(url.as_bytes()).map_err(map_err)?;
    let qr_svg = code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(240, 240)
        .quiet_zone(true)
        .build();
    Ok(ShareInfo { url, qr_svg, expires_secs: TTL })
}

/// Share one file on the LAN (scan the QR on the phone).
#[tauri::command]
fn share_to_phone(app: AppHandle, share: State<ShareState>, path: String) -> Result<ShareInfo, String> {
    publish_share(&app, &share, std::path::PathBuf::from(&path), false)
}

/// Zip a reward's (decrypted) files and share that.
#[tauri::command]
async fn share_folder_to_phone(
    app: AppHandle,
    share: State<'_, ShareState>,
    dek: State<'_, DekState>,
    srcs: Vec<String>,
    name: String,
) -> Result<ShareInfo, String> {
    let _work = busy::hold("packing for the phone");
    let key = session_key(&dek);
    let cache = app_cache(&app)?;
    let app2 = app.clone();
    let zip_path = tauri::async_runtime::spawn_blocking(move || build_reward_zip(&app2, srcs, key, &cache, &name))
        .await
        .map_err(|e| e.to_string())??;
    publish_share(&app, &share, zip_path, true)
}

/// Stop all share links (when the dialog closes) and delete temp zips.
#[tauri::command]
fn stop_sharing(share: State<ShareState>) -> Result<(), String> {
    let inner = share.lock().map_err(map_err)?;
    let mut map = inner.tokens.lock().map_err(map_err)?;
    for e in map.values() {
        if e.cleanup {
            let _ = std::fs::remove_file(&e.path);
        }
    }
    map.clear();
    Ok(())
}

/// Read a file, decrypting it if needed.
fn read_decrypted(path: &std::path::Path, key: Option<[u8; 32]>) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(map_err)?;
    if crypto::is_encrypted(&bytes) {
        match key {
            Some(k) => crypto::Dek::from_bytes(k)
                .decrypt_bytes(&bytes)
                .map_err(|_| "Couldn't decrypt — is MiColl unlocked?".to_string()),
            None => Err("MiColl is locked — unlock first.".into()),
        }
    } else {
        Ok(bytes)
    }
}

/// Make a temp .zip of a reward's decrypted files (stored, media is already compressed).
/// Returns the path. app is unused for now.
fn build_reward_zip(
    _app: &AppHandle,
    srcs: Vec<String>,
    key: Option<[u8; 32]>,
    cache: &std::path::Path,
    name: &str,
) -> Result<std::path::PathBuf, String> {
    use std::io::Write;
    let dir = cache.join("share-tmp");
    std::fs::create_dir_all(&dir).map_err(map_err)?;
    let zip_path = dir.join(format!("{}.zip", sanitize_name(name)));
    let file = std::fs::File::create(&zip_path).map_err(map_err)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut used = std::collections::HashSet::new();
    for s in &srcs {
        let p = std::path::Path::new(s);
        let data = read_decrypted(p, key)?;
        let base = p.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
        // avoid duplicate names across subfolders
        let mut entry = base.clone();
        let mut i = 2;
        while !used.insert(entry.clone()) {
            entry = match base.rsplit_once('.') {
                Some((stem, ext)) => format!("{stem} ({i}).{ext}"),
                None => format!("{base} ({i})"),
            };
            i += 1;
        }
        zip.start_file(entry, opts).map_err(map_err)?;
        zip.write_all(&data).map_err(map_err)?;
    }
    zip.finish().map_err(map_err)?;
    Ok(zip_path)
}

/// Save a decrypted copy of a media file to dest ("Save a copy...").
#[tauri::command]
fn export_file(dek: State<DekState>, src: String, dest: String) -> Result<(), String> {
    let bytes = std::fs::read(&src).map_err(map_err)?;
    let data = if crypto::is_encrypted(&bytes) {
        match session_key(&dek) {
            Some(k) => crypto::Dek::from_bytes(k)
                .decrypt_bytes(&bytes)
                .map_err(|_| "Couldn't decrypt the file.".to_string())?,
            None => return Err("MiColl is locked — unlock to export.".into()),
        }
    } else {
        bytes
    };
    std::fs::write(&dest, data).map_err(map_err)?;
    Ok(())
}

/// Save a reward's decrypted files into dest_dir/<name>/. Returns the count.
#[tauri::command]
async fn export_files(
    dek: State<'_, DekState>,
    srcs: Vec<String>,
    dest_dir: String,
    name: String,
) -> Result<u32, String> {
    let _work = busy::hold("exporting");
    let key = session_key(&dek);
    tauri::async_runtime::spawn_blocking(move || -> Result<u32, String> {
        let target = std::path::Path::new(&dest_dir).join(sanitize_name(&name));
        std::fs::create_dir_all(&target).map_err(map_err)?;
        let mut n = 0u32;
        for s in &srcs {
            let p = std::path::Path::new(s);
            let data = read_decrypted(p, key)?;
            if let Some(fname) = p.file_name() {
                let dest = unique_dest(&target, fname);
                std::fs::write(&dest, data).map_err(map_err)?;
                n += 1;
            }
        }
        Ok(n)
    })
    .await
    .map_err(|e| e.to_string())?
}

/* ---- native share destinations (clipboard + Windows share sheet) ----- */

/// Where decrypted copies for the clipboard/share sheet go. Not share-tmp (that one
/// is wiped when the dialog closes, clipboard paths must live longer).
fn share_stage_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(app_cache(app)?.join("share-stage"))
}

/// Put files on the clipboard like Explorer (Ctrl+V into Discord, Telegram...).
/// Returns the count.
#[tauri::command]
async fn copy_files_to_clipboard(
    app: AppHandle,
    dek: State<'_, DekState>,
    srcs: Vec<String>,
) -> Result<u32, String> {
    let _work = busy::hold("copying");
    let key = session_key(&dek);
    let dir = share_stage_dir(&app)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<u32, String> {
        let paths = wshare::stage(&dir, &srcs, key)?;
        wshare::copy_files(&paths)?;
        Ok(paths.len() as u32)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Put a single image on the clipboard as a picture.
#[tauri::command]
async fn copy_image_to_clipboard(dek: State<'_, DekState>, src: String) -> Result<(), String> {
    let key = session_key(&dek);
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let data = read_decrypted(std::path::Path::new(&src), key)?;
        let img = image::load_from_memory(&data)
            .map_err(|e| format!("MiColl couldn’t read that as an image ({e})."))?;
        // re-encode, the PNG clipboard format must really be PNG (the source is often
        // JPEG/WebP)
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).map_err(map_err)?;
        wshare::copy_image(&png.into_inner(), &img.to_rgba8())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Open the Windows share sheet for files (only registered apps, the clipboard covers the
/// rest).
#[cfg(windows)]
#[tauri::command]
async fn windows_share(
    app: AppHandle,
    window: tauri::WebviewWindow,
    dek: State<'_, DekState>,
    srcs: Vec<String>,
    name: String,
) -> Result<(), String> {
    let key = session_key(&dek);
    let dir = share_stage_dir(&app)?;
    // stage off the UI thread (decrypting a whole reward would freeze it)
    let paths = tauri::async_runtime::spawn_blocking(move || wshare::stage(&dir, &srcs, key))
        .await
        .map_err(|e| e.to_string())??;
    let paths: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();

    // the sheet must be made on the window's thread (see wshare::show_share_sheet),
    // and the result is sent back so errors show as a toast
    let (tx, rx) = std::sync::mpsc::channel();
    let win = window.clone();
    window
        .run_on_main_thread(move || {
            let res = match win.hwnd() {
                Ok(h) => wshare::show_share_sheet(h.0 as isize, paths, name),
                Err(e) => Err(map_err(e)),
            };
            let _ = tx.send(res);
        })
        .map_err(map_err)?;
    rx.recv_timeout(std::time::Duration::from_secs(15))
        .map_err(|_| "The Windows share sheet didn’t respond.".to_string())?
}

#[cfg(not(windows))]
#[tauri::command]
async fn windows_share(_srcs: Vec<String>, _name: String) -> Result<(), String> {
    Err("The system share sheet is only available on Windows.".into())
}

/// Drag files out of the viewer (desktop, Explorer, a chat) as COPIES: one picture or
/// the whole selection. The frontend calls this while the left button is still held.
/// Encrypted files go out as decrypted copies from the share stage, like Share does.
#[tauri::command]
async fn drag_out(
    app: AppHandle,
    window: tauri::WebviewWindow,
    dek: State<'_, DekState>,
    srcs: Vec<String>,
) -> Result<(), String> {
    let key = session_key(&dek);
    let dir = share_stage_dir(&app)?;
    let paths = tauri::async_runtime::spawn_blocking(move || wshare::stage(&dir, &srcs, key))
        .await
        .map_err(|e| e.to_string())??;
    // OLE drag must run on the window's thread, it returns once the files are dropped
    let (tx, rx) = std::sync::mpsc::channel();
    window
        .run_on_main_thread(move || {
            let _ = tx.send(wshare::drag_files(&paths));
        })
        .map_err(map_err)?;
    tauri::async_runtime::spawn_blocking(move || {
        rx.recv().unwrap_or_else(|_| Err("The drag was interrupted.".into()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/* ---- Volume mixer name ---------------------------------------------- */

/// Rename our audio sessions to "MiColl" in the volume mixer (see audio.rs).
/// Called when a video starts, the session only exists while playing.
#[cfg(windows)]
#[tauri::command]
async fn claim_audio_name() -> Result<u32, String> {
    tauri::async_runtime::spawn_blocking(|| audio::claim("MiColl"))
        .await
        .map_err(map_err)
}

#[cfg(not(windows))]
#[tauri::command]
async fn claim_audio_name() -> Result<u32, String> {
    Ok(0)
}

/* ---- MEGA upload (via the official MEGAcmd CLI) ---------------------- */

/// Build a Command for a MEGAcmd command (e.g. "mega-put"). On Windows MEGAcmd has
/// .bat wrappers, run via cmd /C without a console. None if MEGAcmd isn't found.
#[cfg(windows)]
fn megacmd_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    for var in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(p) = std::env::var(var) {
            dirs.push(std::path::PathBuf::from(p).join("MEGAcmd"));
        }
    }
    dirs
}

#[cfg(windows)]
fn mega_command(name: &str) -> Option<std::process::Command> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    for d in megacmd_dirs() {
        let bat = d.join(format!("{name}.bat"));
        if bat.is_file() {
            let mut c = std::process::Command::new("cmd");
            c.arg("/C").arg(bat).creation_flags(CREATE_NO_WINDOW);
            return Some(c);
        }
    }
    None
}

#[cfg(not(windows))]
fn mega_command(name: &str) -> Option<std::process::Command> {
    Some(std::process::Command::new(name))
}

/// Open the MEGAcmd app so the user can log in.
#[cfg(windows)]
#[tauri::command]
fn open_megacmd() -> Result<(), String> {
    for d in megacmd_dirs() {
        for exe in ["MEGAcmd.exe", "MEGAcmdShell.exe"] {
            let p = d.join(exe);
            if p.is_file() {
                std::process::Command::new(&p).spawn().map_err(map_err)?;
                return Ok(());
            }
        }
    }
    Err("Couldn't find the MEGAcmd app — open it from the Start menu and run `login`.".into())
}

#[cfg(not(windows))]
#[tauri::command]
fn open_megacmd() -> Result<(), String> {
    std::process::Command::new("mega-cmd")
        .spawn()
        .map_err(|_| "Couldn't open MEGAcmd.".to_string())?;
    Ok(())
}

/// Decode MEGAcmd output: UTF-16 with BOM on Windows, else UTF-8.
fn decode_cli(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Run a MEGAcmd command with a timeout, reading stdout/stderr on threads so it
/// can't hang. Returns (exit code, stdout, stderr). Blocks, so never on the UI thread.
fn run_mega_timed(
    name: &str,
    args: &[&str],
    timeout: std::time::Duration,
) -> Result<(i32, String, String), String> {
    use std::io::Read;
    let mut cmd = mega_command(name)
        .ok_or_else(|| "MEGAcmd isn't installed (or wasn't found).".to_string())?;
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "MEGAcmd isn't installed (or wasn't found).".to_string()
        } else {
            e.to_string()
        }
    })?;

    // read both pipes at the same time so a full buffer can't stall it
    let mut so = child.stdout.take();
    let mut se = child.stderr.take();
    let t_out = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(s) = so.as_mut() {
            let _ = s.read_to_end(&mut b);
        }
        b
    });
    let t_err = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(s) = se.as_mut() {
            let _ = s.read_to_end(&mut b);
        }
        b
    });

    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait().map_err(map_err)? {
            Some(st) => break st,
            None => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(
                        "MEGAcmd didn't respond in time — is the MEGAcmd server running, and are you logged in (mega-login)?"
                            .to_string(),
                    );
                }
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
        }
    };
    let out = t_out.join().unwrap_or_default();
    let err = t_err.join().unwrap_or_default();
    Ok((status.code().unwrap_or(-1), decode_cli(&out), decode_cli(&err)))
}

/// Path of a MEGAcmd command (for diagnostics).
#[cfg(windows)]
fn mega_resolved_path(name: &str) -> Option<String> {
    for d in megacmd_dirs() {
        let b = d.join(format!("{name}.bat"));
        if b.is_file() {
            return Some(b.to_string_lossy().into_owned());
        }
    }
    None
}
#[cfg(not(windows))]
fn mega_resolved_path(name: &str) -> Option<String> {
    Some(name.to_string())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MegaStatus {
    installed: bool,
    logged_in: bool,
    account: Option<String>,
    /// Raw mega-whoami details for the diagnostics box.
    raw: Option<String>,
}

/// Clean MEGAcmd output: keep only printable ASCII + whitespace (UTF-16 leaves NUL bytes).
fn clean_cli_text(text: &str) -> String {
    text.chars()
        .filter(|&c| c == '\n' || c == '\t' || c == ' ' || c.is_ascii_graphic())
        .collect()
}

/// Find an email in the whoami output.
fn parse_mega_email(text: &str) -> Option<String> {
    clean_cli_text(text).split_whitespace().find_map(|w| {
        w.split_once('@')
            .filter(|(user, dom)| !user.is_empty() && dom.contains('.') && dom.len() >= 3)
            .map(|_| w.to_string())
    })
}

/// Is MEGAcmd installed and logged in? Async so a slow first call doesn't freeze the UI.
#[tauri::command]
async fn mega_status() -> MegaStatus {
    tauri::async_runtime::spawn_blocking(|| {
        if mega_command("mega-whoami").is_none() {
            return MegaStatus { installed: false, logged_in: false, account: None, raw: None };
        }
        let cmd_path = mega_resolved_path("mega-whoami").unwrap_or_else(|| "mega-whoami".into());
        match run_mega_timed("mega-whoami", &[], std::time::Duration::from_secs(40)) {
            Ok((code, out, err)) => {
                let email = parse_mega_email(&out).or_else(|| parse_mega_email(&err));
                let raw = Some(format!(
                    "cmd: {cmd_path}\nexit: {code}\n--- stdout ---\n{}\n--- stderr ---\n{}",
                    clean_cli_text(&out).trim(),
                    clean_cli_text(&err).trim()
                ));
                match email {
                    Some(account) => MegaStatus { installed: true, logged_in: true, account: Some(account), raw },
                    None => MegaStatus { installed: true, logged_in: false, account: None, raw },
                }
            }
            Err(e) => MegaStatus {
                installed: true,
                logged_in: false,
                account: None,
                raw: Some(format!("cmd: {cmd_path}\nerror: {e}")),
            },
        }
    })
    .await
    .unwrap_or(MegaStatus { installed: false, logged_in: false, account: None, raw: None })
}

/// Upload a (decrypted) copy of a file to MEGA into folder (created if missing).
/// Encrypted files are decrypted to a temp file that's deleted after. Async.
#[tauri::command]
async fn mega_upload(
    app: AppHandle,
    dek: State<'_, DekState>,
    src: String,
    folder: String,
) -> Result<(), String> {
    let _work = busy::hold("uploading");
    let key = session_key(&dek);
    let cache = app_cache(&app)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let srcp = std::path::Path::new(&src);
        if !srcp.is_file() {
            return Err("File not found.".into());
        }
        if mega_command("mega-put").is_none() {
            return Err("MEGAcmd isn't installed. Install it and run `mega-login` once.".into());
        }

        let bytes = std::fs::read(srcp).map_err(map_err)?;
        let data = if crypto::is_encrypted(&bytes) {
            match key {
                Some(k) => crypto::Dek::from_bytes(k)
                    .decrypt_bytes(&bytes)
                    .map_err(|_| "Couldn't decrypt the file.".to_string())?,
                None => return Err("MiColl is locked — unlock to upload.".into()),
            }
        } else {
            bytes
        };

        let fname = srcp.file_name().and_then(|n| n.to_str()).unwrap_or("file");
        let tmpdir = cache.join("mega-tmp");
        std::fs::create_dir_all(&tmpdir).map_err(map_err)?;
        let tmp = tmpdir.join(fname);
        std::fs::write(&tmp, &data).map_err(map_err)?;

        let folder = {
            let f = folder.trim();
            if f.is_empty() { "/".to_string() } else { f.to_string() }
        };
        let _ = run_mega_timed("mega-mkdir", &["-p", &folder], std::time::Duration::from_secs(60));
        let dest = if folder.ends_with('/') { folder.clone() } else { format!("{folder}/") };

        let result = run_mega_timed(
            "mega-put",
            &[&tmp.to_string_lossy(), &dest],
            std::time::Duration::from_secs(1800),
        );
        let _ = std::fs::remove_file(&tmp); // delete the plaintext immediately
        let (code, out, err) = result?;
        if code != 0 {
            let err = clean_cli_text(&err);
            let out = clean_cli_text(&out);
            let msg = if !err.trim().is_empty() {
                err.trim().to_string()
            } else {
                out.trim().to_string()
            };
            return Err(if msg.is_empty() {
                "MEGA upload failed. Is MEGAcmd logged in (run `mega-login`)?".to_string()
            } else {
                format!("MEGA upload failed: {msg}")
            });
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Upload a reward's (decrypted) files to MEGA under folder/<name>/.
/// Decrypted into a temp folder, uploaded, then removed.
#[tauri::command]
async fn mega_upload_files(
    app: AppHandle,
    dek: State<'_, DekState>,
    srcs: Vec<String>,
    folder: String,
    name: String,
) -> Result<(), String> {
    let _work = busy::hold("uploading");
    let key = session_key(&dek);
    let cache = app_cache(&app)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        if mega_command("mega-put").is_none() {
            return Err("MEGAcmd isn't installed. Install it and run `mega-login` once.".into());
        }
        // decrypt into cache/mega-tmp/<name>/
        let tmpdir = cache.join("mega-tmp").join(sanitize_name(&name));
        let _ = std::fs::remove_dir_all(&tmpdir);
        std::fs::create_dir_all(&tmpdir).map_err(map_err)?;
        for s in &srcs {
            let p = std::path::Path::new(s);
            let data = read_decrypted(p, key)?;
            if let Some(fname) = p.file_name() {
                let dest = unique_dest(&tmpdir, fname);
                std::fs::write(&dest, data).map_err(map_err)?;
            }
        }

        let folder = {
            let f = folder.trim();
            if f.is_empty() { "/".to_string() } else { f.to_string() }
        };
        let _ = run_mega_timed("mega-mkdir", &["-p", &folder], std::time::Duration::from_secs(60));
        let dest = if folder.ends_with('/') { folder.clone() } else { format!("{folder}/") };
        // -c creates the remote path, the folder lands as <folder>/<name>/
        let result = run_mega_timed(
            "mega-put",
            &["-c", &tmpdir.to_string_lossy(), &dest],
            std::time::Duration::from_secs(1800),
        );
        let _ = std::fs::remove_dir_all(&tmpdir); // delete plaintext immediately
        let (code, out, err) = result?;
        if code != 0 {
            let err = clean_cli_text(&err);
            let out = clean_cli_text(&out);
            let msg = if !err.trim().is_empty() { err.trim().to_string() } else { out.trim().to_string() };
            return Err(if msg.is_empty() {
                "MEGA upload failed. Is MEGAcmd logged in (run `mega-login`)?".to_string()
            } else {
                format!("MEGA upload failed: {msg}")
            });
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/* ---- MEGA upload with optional downscale ------------------------------ */

/// How to shrink images before upload. One field is used, never bigger, keeps the ratio.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResizeSpec {
    /// Scale to this percent (1-100).
    pct: Option<f32>,
    /// Max width in px (height follows).
    width: Option<u32>,
    /// Max height in px (width follows).
    height: Option<u32>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MegaUploadSummary {
    uploaded: usize,
    resized: usize,
}

/// Target size for a w x h image, or None to keep it.
fn shrink_target(w: u32, h: u32, spec: &ResizeSpec) -> Option<(u32, u32)> {
    if w == 0 || h == 0 {
        return None;
    }
    let (tw, th) = if let Some(p) = spec.pct {
        let f = (p as f64 / 100.0).clamp(0.01, 1.0);
        if f >= 1.0 {
            return None;
        }
        (
            ((w as f64) * f).round() as u32,
            ((h as f64) * f).round() as u32,
        )
    } else if let Some(wt) = spec.width {
        if wt >= w {
            return None;
        }
        (wt, (((h as f64) * (wt as f64)) / (w as f64)).round() as u32)
    } else if let Some(ht) = spec.height {
        if ht >= h {
            return None;
        }
        ((((w as f64) * (ht as f64)) / (h as f64)).round() as u32, ht)
    } else {
        return None;
    };
    let t = (tw.clamp(1, w), th.clamp(1, h));
    if t == (w, h) {
        None
    } else {
        Some(t)
    }
}

/// Formats we can shrink (GIFs are passed through so animations survive).
const RESIZABLE_EXTS: &[&str] = &["jpg", "jpeg", "jfif", "png", "webp", "bmp"];

fn is_resizable_image(p: &std::path::Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| RESIZABLE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Size of each file ((0,0) for videos/unreadable), for the "very large" warning.
#[tauri::command]
async fn media_dimensions(
    dek: State<'_, DekState>,
    paths: Vec<String>,
) -> Result<Vec<(u32, u32)>, String> {
    let key = session_key(&dek);
    tauri::async_runtime::spawn_blocking(move || {
        paths
            .iter()
            .map(|s| {
                let p = std::path::Path::new(s);
                let imagey = is_resizable_image(p)
                    || p.extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("gif"))
                        .unwrap_or(false);
                if !imagey || !p.is_file() {
                    return (0, 0);
                }
                if crypto::file_is_encrypted(p) {
                    let Some(k) = key else { return (0, 0) };
                    std::fs::read(p)
                        .ok()
                        .and_then(|b| crypto::Dek::from_bytes(k).decrypt_bytes(&b).ok())
                        .and_then(|d| {
                            image::ImageReader::new(std::io::Cursor::new(d))
                                .with_guessed_format()
                                .ok()
                        })
                        .and_then(|r| r.into_dimensions().ok())
                        .unwrap_or((0, 0))
                } else {
                    image::image_dimensions(p).unwrap_or((0, 0))
                }
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

/// Upload to MEGA with optional shrinking and progress. Files are staged (decrypted
/// + shrunk) into a temp folder and uploaded one by one, then the temp is deleted.
/// name = subfolder. Emits mega-progress { phase, done, total }, "resize" then "upload".
#[tauri::command]
async fn mega_upload_media(
    app: AppHandle,
    dek: State<'_, DekState>,
    srcs: Vec<String>,
    folder: String,
    name: Option<String>,
    resize: Option<ResizeSpec>,
    // Optional new names (with extension), same order as srcs.
    // Only the uploaded copies are renamed.
    names: Option<Vec<String>>,
) -> Result<MegaUploadSummary, String> {
    let _work = busy::hold("uploading");
    let key = session_key(&dek);
    let cache = app_cache(&app)?;
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<MegaUploadSummary, String> {
        if srcs.is_empty() {
            return Err("Nothing to upload.".into());
        }
        if mega_command("mega-put").is_none() {
            return Err("MEGAcmd isn't installed. Install it and run `mega-login` once.".into());
        }
        let total = srcs.len();
        let emit = |phase: &str, done: usize| {
            busy::progress("mega-progress", done as u64, total as u64);
            let _ = app2.emit(
                "mega-progress",
                serde_json::json!({ "phase": phase, "done": done, "total": total }),
            );
        };

        // stage: decrypt (+ shrink) into a temp folder
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmpdir = cache.join("mega-tmp").join(nanos.to_string());
        std::fs::create_dir_all(&tmpdir).map_err(map_err)?;
        let mut resized = 0usize;
        let mut staged: Vec<std::path::PathBuf> = Vec::new();
        emit("resize", 0);
        let stage = (|| -> Result<(), String> {
            for (i, s) in srcs.iter().enumerate() {
                let p = std::path::Path::new(s);
                let data = read_decrypted(p, key)?;
                let fname = p.file_name().ok_or("bad file name")?;
                // a rename wins over the original name, empty keeps it
                let renamed = names
                    .as_ref()
                    .and_then(|ns| ns.get(i))
                    .filter(|s| !blank_name(s))
                    .map(|s| sanitize_name(s));
                let dest = match renamed {
                    Some(nm) => unique_dest(&tmpdir, std::ffi::OsStr::new(&nm)),
                    None => unique_dest(&tmpdir, fname),
                };
                let mut wrote = false;
                if let Some(spec) = resize.as_ref() {
                    if is_resizable_image(p) {
                        if let Ok(img) = image::load_from_memory(&data) {
                            if let Some((tw, th)) = shrink_target(img.width(), img.height(), spec) {
                                let small = image::imageops::resize(
                                    &img.to_rgba8(),
                                    tw,
                                    th,
                                    image::imageops::FilterType::Lanczos3,
                                );
                                let fmt = image::ImageFormat::from_path(p)
                                    .unwrap_or(image::ImageFormat::Png);
                                let mut buf = Vec::new();
                                let ok = match fmt {
                                    image::ImageFormat::Jpeg => {
                                        let rgb =
                                            image::DynamicImage::ImageRgba8(small.clone()).to_rgb8();
                                        image::codecs::jpeg::JpegEncoder::new_with_quality(
                                            &mut std::io::Cursor::new(&mut buf),
                                            88,
                                        )
                                        .encode_image(&rgb)
                                        .is_ok()
                                    }
                                    _ => image::DynamicImage::ImageRgba8(small)
                                        .write_to(&mut std::io::Cursor::new(&mut buf), fmt)
                                        .is_ok(),
                                };
                                if ok {
                                    std::fs::write(&dest, &buf).map_err(map_err)?;
                                    wrote = true;
                                    resized += 1;
                                }
                            }
                        }
                    }
                }
                if !wrote {
                    std::fs::write(&dest, &data).map_err(map_err)?;
                }
                staged.push(dest);
                emit("resize", i + 1);
            }
            Ok(())
        })();
        if let Err(e) = stage {
            let _ = std::fs::remove_dir_all(&tmpdir);
            return Err(e);
        }

        // remote folder (created if missing)
        let folder = {
            let f = folder.trim();
            if f.is_empty() { "/".to_string() } else { f.to_string() }
        };
        let remote = match name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            Some(n) => format!("{}/{}", folder.trim_end_matches('/'), sanitize_name(n)),
            None => folder,
        };
        let _ = run_mega_timed("mega-mkdir", &["-p", &remote], std::time::Duration::from_secs(60));
        let dest = if remote.ends_with('/') { remote.clone() } else { format!("{remote}/") };

        // one by one so the count is real
        let mut uploaded = 0usize;
        let mut first_err: Option<String> = None;
        emit("upload", 0);
        for (i, f) in staged.iter().enumerate() {
            match run_mega_timed(
                "mega-put",
                &[&f.to_string_lossy(), &dest],
                std::time::Duration::from_secs(1800),
            ) {
                Ok((0, _, _)) => uploaded += 1,
                Ok((_, out, err)) => {
                    if first_err.is_none() {
                        let err = clean_cli_text(&err);
                        let out = clean_cli_text(&out);
                        let msg =
                            if !err.trim().is_empty() { err.trim().to_string() } else { out.trim().to_string() };
                        first_err = Some(if msg.is_empty() {
                            "MEGA upload failed. Is MEGAcmd logged in (run `mega-login`)?".into()
                        } else {
                            format!("MEGA upload failed: {msg}")
                        });
                    }
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
            emit("upload", i + 1);
        }
        let _ = std::fs::remove_dir_all(&tmpdir); // delete plaintext immediately
        if uploaded == 0 {
            return Err(first_err.unwrap_or_else(|| "MEGA upload failed.".into()));
        }
        Ok(MegaUploadSummary { uploaded, resized })
    })
    .await
    .map_err(|e| e.to_string())?
}

/* ---- artist templates ------------------------------------------------ */

/// Where imported templates are saved.
fn templates_dir(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    let dir = app_data(app)?.join("templates");
    std::fs::create_dir_all(&dir).map_err(map_err)?;
    Ok(dir)
}

/// Check a template, save it and return a summary. replace_file = the old file name
/// when editing, if the name changed the old file is removed (no duplicate). anyway =
/// save it even with a month twice (the editor asked), it can't be applied until fixed.
#[tauri::command]
fn import_template(
    app: AppHandle,
    json: String,
    replace_file: Option<String>,
    anyway: Option<bool>,
) -> Result<TemplatePreview, String> {
    let t = template::parse(&json)?;
    // don't save a template that has a month twice, unless the user wants to fix it later
    if !anyway.unwrap_or(false) {
        template::check_no_duplicate_periods(&t)?;
    }
    let dir = templates_dir(&app)?;
    // include the label so several templates per artist don't overwrite each other
    let stem = if t.label.trim().is_empty() {
        sanitize_name(&t.artist.name)
    } else {
        format!("{}__{}", sanitize_name(&t.artist.name), sanitize_name(t.label.trim()))
    };
    let file_name = format!("{stem}.micoll.json");
    std::fs::write(dir.join(&file_name), &json).map_err(map_err)?;
    // the edit renamed it, remove the old file
    if let Some(old) = replace_file {
        let old = old.trim();
        if !old.is_empty() && old != file_name {
            // only delete inside the templates folder
            let candidate = dir.join(old);
            if candidate.parent() == Some(dir.as_path()) && candidate.is_file() {
                let _ = std::fs::remove_file(candidate);
            }
        }
    }
    Ok(template::preview(&t, &file_name))
}

/// Import a template from a file.
#[tauri::command]
fn import_template_file(app: AppHandle, path: String) -> Result<TemplatePreview, String> {
    // not read at all when it's too big (template::parse says so too)
    let size = std::fs::metadata(&path).map_err(|e| format!("Couldn't read {path}: {e}"))?.len();
    if template::SIZE_LIMIT_ON && size > template::MAX_BYTES {
        return Err(format!("This template is too big (over {} MB).", template::MAX_BYTES / (1024 * 1024)));
    }
    let json = std::fs::read_to_string(&path).map_err(|e| format!("Couldn't read {path}: {e}"))?;
    import_template(app, json, None, None)
}

/// What keeps this template from being applied, None = it's fine (the editor asks
/// before saving one with a problem).
#[tauri::command]
fn template_problem(json: String) -> Result<Option<String>, String> {
    Ok(template::duplicate_period(&template::parse(&json)?))
}

/// Write a template's JSON to a chosen path ("Download").
#[tauri::command]
fn export_template(path: String, raw: String) -> Result<(), String> {
    std::fs::write(&path, raw).map_err(|e| format!("Couldn't write {path}: {e}"))
}

/// List all templates. applied is per template (by label).
///
/// The JSON of one template, loaded when needed (templates can be huge).
///
/// What a cover shrink did (numbers for the UI).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ShrinkResult {
    covers: u32,
    before: u64,
    after: u64,
}

/// Shrink a template's inline covers (they used to be full size, 78 MB for one template).
/// The original is kept as <name>.orig so it can be undone (restore_template_covers).
/// Signed templates: shrinking breaks the signature, your own ones are re-signed,
/// someone else's are refused.
/// Async, so it runs off the main thread: re-encoding big covers takes a while and the
/// window would stop answering meanwhile.
#[tauri::command]
async fn shrink_template_covers(app: AppHandle, file_name: String, max_px: u32) -> Result<ShrinkResult, String> {
    let path = template_file_path(&app, &file_name)?;
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("Couldn't read {file_name}: {e}"))?;
    let before = raw.len() as u64;

    let envelope = signing::detect_envelope(&raw)?;
    let inner = match &envelope {
        Some(env) => {
            if !signing::can_sign() {
                return Err("This template is signed by someone else. Shrinking its covers                             would break the signature, and only whoever signed it can put                             that right."
                    .into());
            }
            String::from_utf8(
                base64::engine::general_purpose::STANDARD
                    .decode(env.payload.trim())
                    .map_err(|_| "This signed template file is broken (bad payload encoding).")?,
            )
            .map_err(|_| "This signed template file is broken (payload isn't UTF-8).")?
        }
        None => raw.clone(),
    };

    let mut v: serde_json::Value =
        serde_json::from_str(&inner).map_err(|e| format!("This template isn't valid JSON: {e}"))?;
    let mut covers = 0u32;
    if let Some(platforms) = v.get_mut("platforms").and_then(|p| p.as_array_mut()) {
        for platform in platforms.iter_mut() {
            let Some(periods) = platform.get_mut("periods").and_then(|p| p.as_array_mut()) else {
                continue;
            };
            for period in periods.iter_mut() {
                let Some(cover) = period.get("cover").and_then(|c| c.as_str()) else { continue };
                if let Some(small) = thumbs::shrink_data_url(cover, max_px) {
                    period["cover"] = serde_json::Value::String(small);
                    covers += 1;
                }
            }
        }
    }
    if covers == 0 {
        return Ok(ShrinkResult { covers: 0, before, after: before });
    }

    let shrunk = serde_json::to_string_pretty(&v).map_err(map_err)?;
    let out = match envelope {
        Some(_) => signing::sign_template(&shrunk)?,
        None => shrunk,
    };

    // back up first, but never over an existing backup (that's the real original)
    let backup = path.with_file_name(format!("{file_name}.orig"));
    if !backup.exists() {
        std::fs::copy(&path, &backup).map_err(|e| format!("Couldn't save a backup: {e}"))?;
    }
    std::fs::write(&path, &out).map_err(|e| format!("Couldn't write {file_name}: {e}"))?;
    Ok(ShrinkResult { covers, before, after: out.len() as u64 })
}

/// Restore the file shrink_template_covers saved and delete the backup.
#[tauri::command]
fn restore_template_covers(app: AppHandle, file_name: String) -> Result<(), String> {
    let path = template_file_path(&app, &file_name)?;
    let backup = path.with_file_name(format!("{file_name}.orig"));
    if !backup.is_file() {
        return Err("There's no original to go back to for this template.".into());
    }
    std::fs::copy(&backup, &path).map_err(|e| format!("Couldn't restore {file_name}: {e}"))?;
    std::fs::remove_file(&backup).map_err(|e| format!("Restored, but couldn't remove the backup: {e}"))?;
    Ok(())
}

#[tauri::command]
fn read_template(app: AppHandle, file_name: String) -> Result<String, String> {
    let p = template_file_path(&app, &file_name)?;
    std::fs::read_to_string(&p).map_err(|e| format!("Couldn't read {file_name}: {e}"))
}

/// Parsed templates cached by path (parsing an 82 MB template on every Settings visit was
/// slow).
/// Reused while mtime and size match. applied isn't cached (it's a DB fact).
type TemplateRow = (std::time::SystemTime, u64, String, TemplatePreview);
static TEMPLATE_CACHE: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, TemplateRow>>,
> =
    std::sync::OnceLock::new();

#[tauri::command]
fn list_templates(app: AppHandle, db: State<Db>) -> Result<Vec<TemplatePreview>, String> {
    let dir = templates_dir(&app)?;
    let cache = TEMPLATE_CACHE.get_or_init(Default::default);
    let mut cache = cache.lock().map_err(map_err)?;

    // phase 1: file work without the DB lock
    let mut rows: Vec<(String, TemplatePreview)> = Vec::new();
    let mut seen: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let stamp = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok().map(|t| (t, m.len())));
            seen.push(path.clone());
            if let (Some((mtime, len)), Some(hit)) = (stamp, cache.get(&path)) {
                if hit.0 == mtime && hit.1 == len {
                    rows.push((hit.2.clone(), hit.3.clone()));
                    continue;
                }
            }
            let Ok(raw) = std::fs::read_to_string(&path) else { continue };
            let Ok(t) = template::parse(&raw) else { continue };
            let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            let mut p = template::preview(&t, &fname);
            p.bytes = stamp.map(|(_, len)| len).unwrap_or(0);
            let artist = t.artist.name.trim().to_string();
            if let Some((mtime, len)) = stamp {
                cache.insert(path.clone(), (mtime, len, artist.clone(), p.clone()));
            }
            rows.push((artist, p));
        }
    }
    cache.retain(|k, _| seen.contains(k)); // deleted templates shouldn't linger
    drop(cache);

    // phase 2: is each template applied (from the DB)
    let conn = db.conn();
    let mut out: Vec<TemplatePreview> = Vec::new();
    for (artist, mut p) in rows {
        // not cached, a backup can appear/disappear on its own
        p.has_original = dir.join(format!("{}.orig", p.file_name)).is_file();
        if let Ok(Some(aid)) = db::artist_id_by_name(&conn, &artist) {
            let label = template::preview_label(&p);
            if let Ok(applied) = db::applied_templates(&conn, aid) {
                p.applied = applied.iter().any(|x| x.name == label);
            }
        }
        out.push(p);
    }
    out.sort_by_key(|a| a.artist.to_lowercase());
    Ok(out)
}

/// Template file name -> path inside the templates folder (refuses anything outside).
fn template_file_path(app: &AppHandle, file_name: &str) -> Result<std::path::PathBuf, String> {
    let dir = templates_dir(app)?;
    let p = dir.join(file_name);
    if p.parent() != Some(dir.as_path()) {
        return Err("Invalid template file.".into());
    }
    Ok(p)
}

/// Show a template file in Explorer (Shift+right-click).
#[tauri::command]
fn reveal_template(app: AppHandle, file_name: String) -> Result<(), String> {
    let p = template_file_path(&app, &file_name)?;
    if !p.is_file() {
        return Err("Template file not found.".into());
    }
    show_in_explorer(p.to_string_lossy().to_string())
}

/// Delete a template file (library data stays, deactivate handles that).
#[tauri::command]
fn delete_template(app: AppHandle, file_name: String) -> Result<(), String> {
    let p = template_file_path(&app, &file_name)?;
    if p.is_file() {
        std::fs::remove_file(&p).map_err(map_err)?;
    }
    Ok(())
}

/// Deactivate a template: clear its period totals, remove its "missing" placeholders,
/// remove its record and un-verify the artist if none are left.
/// Files on disk and the template file stay.
#[tauri::command]
fn deactivate_template(db: State<Db>, json: String) -> Result<(), String> {
    let conn = db.conn();
    let t = template::parse(&json)?;
    let name = t.artist.name.trim();
    let artist_id = match db::artist_id_by_name(&conn, name).map_err(map_err)? {
        Some(id) => id,
        None => return Ok(()), // never applied — nothing to undo
    };
    // reset every covered period to "untracked"
    for ck in template::coverage(&t) {
        let Some((year, month)) = ck.numbers(&conn, artist_id).map_err(map_err)? else {
            continue;
        };
        let key = indexer::period_key(name, Some(&ck.platform), year, month, None);
        if let Some(pid) = db::period_id_by_key(&conn, &key).map_err(map_err)? {
            db::clear_period_official_total(&conn, pid).map_err(map_err)?;
            db::clear_period_verified(&conn, pid).map_err(map_err)?;
            db::delete_missing_rewards(&conn, pid).map_err(map_err)?;
        }
    }
    db::remove_applied_template(&conn, artist_id, &template::template_label(&t)).map_err(map_err)?;
    // no templates left -> remove the verified / personal log flag
    if db::applied_templates(&conn, artist_id).map_err(map_err)?.is_empty() {
        db::set_artist_template(&conn, artist_id, None, None, false).map_err(map_err)?;
    }
    let _ = db::touch_artist_by_name(&conn, name);
    Ok(())
}

/* ---- signing & licensing (see signing.rs) ----------------------------- */

/// Can this PC sign templates? Only on the owner's PC (key installed + matching).
#[tauri::command]
fn can_sign() -> bool {
    signing::can_sign()
}

/// Sign a template's JSON (owner only). Only signed files show the check.
#[tauri::command]
fn sign_template(json: String) -> Result<String, String> {
    if signing::detect_envelope(&json)?.is_some() {
        return Err("This template is already signed.".into());
    }
    // must be a valid template first
    template::parse(&json)?;
    signing::sign_template(&json)
}

/// Make a premium theme key for a buyer (owner only). pack = the pack's id, expires
/// (YYYY-MM-DD) or days for a test key, neither = permanent.
#[tauri::command]
fn issue_theme_key(
    pack: String,
    buyer: String,
    expires: Option<String>,
    days: Option<u32>,
) -> Result<String, String> {
    let trial = match (expires, days) {
        (None, None) => None,
        (Some(date), None) => Some(signing::TrialTerms::Until(date)),
        (None, Some(n)) => Some(signing::TrialTerms::Days(n)),
        (Some(_), Some(_)) => {
            return Err("A test key ends on a date or after a run of days, not both.".into())
        }
    };
    signing::issue_theme_key(&pack, &buyer, trial)
}

/// What a pasted key is.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ThemeLicenseInfo {
    /// The pack this key unlocks.
    pack: String,
    /// The buyer name, shown in Settings.
    buyer: String,
    /// True for a test key.
    trial: bool,
    /// Last day of a test key, None for a bought one.
    until: Option<String>,
}

/// Last day of a days-long run starting at started, and if today is past it.
/// In days since epoch. The paste day is day zero, 30 days = 30 more days.
/// Separate so it can be tested.
fn trial_window(started: i64, days: u32, today: i64) -> (i64, bool) {
    let last = started + i64::from(days);
    (last, today > last)
}

/// Check a pasted key. Err with a message if it fails (also revoked keys and expired test
/// keys).
/// A "N days from redemption" test key is finished here: the first paste day is saved
/// in this library under the key's fingerprint. The clock starts on the first check.
#[tauri::command]
fn verify_theme_license(db: State<Db>, token: String) -> Result<ThemeLicenseInfo, String> {
    let lic = signing::verify_theme_key(&token)?;
    let (pack, trial) = signing::theme_product(&lic.product)
        .ok_or("This key unlocks a different product.")?;
    let mut until = lic.expires.clone();
    if let Some(days) = lic.days {
        let fp = signing::theme_key_fingerprint(&token)?;
        let row = format!("trial_started_{fp}");
        let conn = db.conn();
        let started = match db::get_setting(&conn, &row).map_err(map_err)? {
            Some(v) => v.trim().parse::<i64>().unwrap_or_else(|_| signing::epoch_day()),
            None => {
                let today = signing::epoch_day();
                db::set_setting(&conn, &row, &today.to_string()).map_err(map_err)?;
                today
            }
        };
        let (last, over) = trial_window(started, days, signing::epoch_day());
        let last_date = signing::civil_from_days(last);
        if over {
            return Err(format!("This test key stopped working on {last_date}."));
        }
        until = Some(last_date);
    }
    Ok(ThemeLicenseInfo {
        pack: pack.to_string(),
        buyer: lic.buyer,
        trial,
        until,
    })
}

/// Short fingerprint of a key (shown next to the buyer, used in REVOKED_SIGS).
/// Works for invalid keys too.
#[tauri::command]
fn theme_key_fingerprint(token: String) -> Result<String, String> {
    signing::theme_key_fingerprint(&token)
}

/// One-time owner setup: create the signing key pair and return the public key hex
/// for signing::OFFICIAL_KEYS.
#[tauri::command]
fn generate_signing_keypair() -> Result<String, String> {
    signing::generate_keypair()
}

/* ---- MiSD — external-disk offload (see sd.rs) ------------------------- */

/// Called right before installing an update. The installer ends the app without
/// the normal teardown, so fold the WAL first (like the tray Quit does).
#[tauri::command]
fn prepare_for_update(db: State<Db>) -> Result<(), String> {
    let conn = db.conn();
    db::checkpoint(&conn);
    Ok(())
}

/// True for a portable copy (it has to update itself, see portable_update.rs).
#[tauri::command]
fn is_portable() -> bool {
    portable_root().is_some()
}

/// Update a portable copy: swap in the new MiColl.exe, start it, quit this one.
#[tauri::command]
async fn portable_update(app: AppHandle, db: State<'_, Db>, version: String) -> Result<(), String> {
    let _work = busy::hold("updating");
    if portable_root().is_none() {
        return Err("This isn't a portable copy.".into());
    }
    let exe = std::env::current_exe().map_err(map_err)?;
    let target = exe.clone();
    tauri::async_runtime::spawn_blocking(move || portable_update::swap_in(&target, &version))
        .await
        .map_err(map_err)??;
    // save the database before the new version opens it
    db::checkpoint(&db.conn());
    std::process::Command::new(&exe)
        .spawn()
        .map_err(|e| format!("the update is in place, but MiColl couldn't restart: {e}"))?;
    app.exit(0);
    Ok(())
}

/// Set up (or rename) the MiSD folder.
#[tauri::command]
fn sd_setup(db: State<Db>, path: String, label: String) -> Result<sd::SdStatus, String> {
    let conn = db.conn();
    sd::setup(&conn, &path, &label)
}

/// Current MiSD state (also fixes a changed drive letter).
#[tauri::command]
fn sd_status(app: AppHandle, db: State<Db>, dek: State<DekState>) -> Result<sd::SdStatus, String> {
    // probe the drive letter before taking the lock (see sd::preheal), Settings calls this
    // a lot
    sd::preheal(db.inner())?;
    let conn = db.conn();
    let st = sd::status(&conn)?;
    // disk is here: fill missing offline previews (only this call has the key when
    // encrypted)
    if st.available {
        // backups of rewards that moved in MiColl follow them on the disk (also the
        // moves made while it was away). The top bar asks after every library change.
        match sd::follow_backups(&conn) {
            Ok(n) if n > 0 => applog::write("info", "misd", &format!("moved {n} backup(s) along with their rewards")),
            Ok(_) => {}
            Err(e) => applog::write("error", "misd", &format!("following backups: {e}")),
        }
        fill_sd_previews(&app, &conn, session_key(&dek), None);
    }
    Ok(st)
}

/// Quick check before opening an SD reward.
#[tauri::command]
fn sd_available(db: State<Db>) -> Result<bool, String> {
    sd::preheal(db.inner())?; // runs on every click into an offloaded reward
    let conn = db.conn();
    Ok(sd::available(&conn))
}

/// Queue/unqueue rewards for MiSD (single, per period or per artist).
/// mode "move" (default) or "backup". Returns how many changed.
#[tauri::command]
fn sd_mark(
    db: State<Db>,
    reward_ids: Option<Vec<i64>>,
    period_id: Option<i64>,
    artist_id: Option<i64>,
    marked: bool,
    mode: Option<String>,
) -> Result<u32, String> {
    let conn = db.conn();
    let mode = sd::SdMode::parse(mode.as_deref().unwrap_or("move"));
    let mut n = 0;
    if let Some(ids) = reward_ids {
        n += sd::mark_rewards(&conn, &ids, mode, marked)?;
    }
    if let Some(pid) = period_id {
        n += sd::mark_period(&conn, pid, mode, marked)?;
    }
    if let Some(aid) = artist_id {
        n += sd::mark_artist(&conn, aid, mode, marked)?;
    }
    Ok(n)
}

/// Queue/unqueue a whole year of a platform and set the rule for it.
/// With rule, rewards added to that year later get queued too (see sd::rule_mode_sql).
#[tauri::command]
fn sd_mark_year(
    db: State<Db>,
    artist_id: i64,
    platform: Option<String>,
    year: Option<i64>,
    marked: bool,
    mode: Option<String>,
    rule: bool,
) -> Result<u32, String> {
    let conn = db.conn();
    let mode = sd::SdMode::parse(mode.as_deref().unwrap_or("move"));
    let n = sd::mark_year(&conn, artist_id, platform.as_deref(), year, mode, marked)?;
    if rule {
        sd::set_year_rule(
            &conn,
            artist_id,
            platform.as_deref(),
            year,
            if marked { Some(mode) } else { None },
        )?;
    }
    Ok(n)
}

/// Turn a year rule on/off on its own, queued stuff stays.
#[tauri::command]
fn sd_year_rule(
    db: State<Db>,
    artist_id: i64,
    platform: Option<String>,
    year: Option<i64>,
    mode: Option<String>,
) -> Result<(), String> {
    let conn = db.conn();
    sd::set_year_rule(
        &conn,
        artist_id,
        platform.as_deref(),
        year,
        mode.as_deref().map(sd::SdMode::parse),
    )
}

/// All year rules of a creator (for the year headers).
#[tauri::command]
fn sd_year_rules(db: State<Db>, artist_id: i64) -> Result<Vec<sd::YearRule>, String> {
    let conn = db.conn();
    sd::year_rules(&conn, artist_id)
}

/// Every reward the next transport/backup takes, with how and how big (the transport
/// window). Sizes are read off the disk after the lock is let go.
#[tauri::command]
async fn sd_queued_rewards(db: State<'_, Db>) -> Result<Vec<sd::QueuedReward>, String> {
    let mut rows = {
        let conn = db.conn();
        sd::queued_rewards(&conn)?
    };
    tauri::async_runtime::spawn_blocking(move || {
        sd::queued_sizes(&mut rows);
        rows
    })
    .await
    .map_err(|e| e.to_string())
}

/// Creators the next job would touch (for the confirmation).
#[tauri::command]
fn sd_queued_creators(db: State<Db>) -> Result<Vec<sd::QueuedCreator>, String> {
    let conn = db.conn();
    sd::queued_creators(&conn)
}

/// sd-progress { phase, done, total, item } for the progress bar.
fn sd_progress<'a>(app: &'a AppHandle, phase: &'static str) -> impl Fn(u32, u32, &str) + 'a {
    move |done, total, item| {
        busy::progress("sd-progress", done.into(), total.into());
        let _ = app.emit(
            "sd-progress",
            serde_json::json!({ "phase": phase, "done": done, "total": total, "item": item }),
        );
    }
}

/// Move every marked reward to the MiSD disk: previews first, then a SHA-256
/// checked copy, the source is deleted only after everything checked out.
/// Async so the progress events reach the window.
#[tauri::command]
async fn sd_transport(
    app: AppHandle,
    db: State<'_, Db>,
    dek: State<'_, DekState>,
    // the backup queue runs right after: both have to fit on the disk
    then_backup: Option<bool>,
) -> Result<sd::SdSummary, String> {
    let _work = busy::hold("MiSD transport");
    let thumbs_dir = app_cache(&app)?.join("thumbs");
    let key = session_key(&dek);
    let conn = db.conn();
    let sum = sd::transport(&conn, &thumbs_dir, key, then_backup == Some(true), &sd_progress(&app, "transport"))?;
    achievements::count(&conn, achievements::key::MISD_BYTES, sum.bytes as i64);
    Ok(sum)
}

/// Bring rewards back from the disk (same check). reward_ids None = all.
#[tauri::command]
async fn sd_return(
    app: AppHandle,
    db: State<'_, Db>,
    reward_ids: Option<Vec<i64>>,
) -> Result<sd::SdSummary, String> {
    let _work = busy::hold("MiSD transport");
    let conn = db.conn();
    sd::bring_back(&conn, reward_ids.as_deref(), &sd_progress(&app, "return"))
}

/// Copy every reward queued for backup to the disk (same check), nothing deleted locally.
#[tauri::command]
async fn sd_backup_now(app: AppHandle, db: State<'_, Db>) -> Result<sd::SdSummary, String> {
    let _work = busy::hold("MiSD transport");
    let conn = db.conn();
    let sum = sd::backup(&conn, &sd_progress(&app, "backup"))?;
    achievements::count(&conn, achievements::key::MISD_BYTES, sum.bytes as i64);
    Ok(sum)
}

/// Mark rewards as extras or not.
/// Extras stay in the month but aren't used for the month mosaic.
#[tauri::command]
fn set_rewards_extra(db: State<Db>, reward_ids: Vec<i64>, extra: bool) -> Result<u32, String> {
    let conn = db.conn();
    let n = logged_marks(&conn, "reward", "extra", &reward_ids, || db::set_rewards_extra(&conn, &reward_ids, extra))?;
    db::checkpoint(&conn);
    Ok(n)
}

/// Mark rewards as partial (only part of the release is in the folder) or complete.
#[tauri::command]
fn set_rewards_partial(db: State<Db>, reward_ids: Vec<i64>, partial: bool) -> Result<u32, String> {
    let conn = db.conn();
    let n = logged_marks(&conn, "reward", "partial", &reward_ids, || db::set_rewards_partial(&conn, &reward_ids, partial))?;
    db::checkpoint(&conn);
    Ok(n)
}

/// A short note on rewards' cards (under the tier), blank removes it. How many changed.
#[tauri::command]
fn set_rewards_card_note(db: State<Db>, reward_ids: Vec<i64>, note: Option<String>) -> Result<u32, String> {
    let conn = db.conn();
    let n = logged_marks(&conn, "reward", "card_note", &reward_ids, || {
        db::set_rewards_card_note(&conn, &reward_ids, note.as_deref())
    })?;
    db::checkpoint(&conn);
    Ok(n)
}

/// Give rewards exactly these tags (empty clears them). How many changed.
#[tauri::command]
fn set_rewards_tags(db: State<Db>, reward_ids: Vec<i64>, tags: Vec<String>) -> Result<u32, String> {
    let conn = db.conn();
    let n = logged_marks(&conn, "reward", "tags", &reward_ids, || db::set_rewards_tags(&conn, &reward_ids, &tags))?;
    db::checkpoint(&conn);
    Ok(n)
}

/// Add and remove tags on several rewards, their other tags stay. How many changed.
#[tauri::command]
fn change_rewards_tags(db: State<Db>, reward_ids: Vec<i64>, add: Vec<String>, remove: Vec<String>) -> Result<u32, String> {
    let conn = db.conn();
    let n = logged_marks(&conn, "reward", "tags", &reward_ids, || {
        db::change_rewards_tags(&conn, &reward_ids, &add, &remove)
    })?;
    db::checkpoint(&conn);
    Ok(n)
}

#[derive(serde::Serialize)]
struct TagCount {
    tag: String,
    count: u32,
}

/// Every reward tag in the library with its count, the most used first.
#[tauri::command]
fn reward_tags(db: State<Db>) -> Result<Vec<TagCount>, String> {
    let conn = db.conn();
    Ok(db::reward_tag_counts(&conn).map_err(map_err)?.into_iter().map(|(tag, count)| TagCount { tag, count }).collect())
}

/// Rename a tag on every reward that has it, or delete it everywhere (to = None). A name
/// that's already a tag merges the two. One history entry. How many rewards changed.
#[tauri::command]
fn replace_reward_tag(db: State<Db>, tag: String, to: Option<String>) -> Result<u32, String> {
    if to.as_deref().is_some_and(|t| db::clean_tag(t).is_none()) {
        return Err("The new name is empty.".into());
    }
    let conn = db.conn();
    let ids = db::rewards_with_tag(&conn, &tag).map_err(map_err)?;
    let n = logged_marks(&conn, "reward", "tags", &ids, || db::replace_tag(&conn, &ids, &tag, to.as_deref()))?;
    db::checkpoint(&conn);
    Ok(n)
}

/// A month card's notes (Details), blank clears them.
#[tauri::command]
fn set_period_notes(db: State<Db>, period_id: i64, notes: Option<String>) -> Result<(), String> {
    let conn = db.conn();
    logged_marks(&conn, "period", "notes", &[period_id], || db::set_period_notes(&conn, period_id, notes.as_deref()))
}

/// A reward's notes (Details), blank clears them.
#[tauri::command]
fn set_reward_notes(db: State<Db>, reward_id: i64, notes: Option<String>) -> Result<(), String> {
    let conn = db.conn();
    logged_marks(&conn, "reward", "notes", &[reward_id], || db::set_reward_notes(&conn, reward_id, notes.as_deref()))
}

/// Mark rewards free / paid / leaked (None removes it).
#[tauri::command]
fn set_rewards_access(db: State<Db>, reward_ids: Vec<i64>, access: Option<String>) -> Result<u32, String> {
    let conn = db.conn();
    let n = logged_marks(&conn, "reward", "access", &reward_ids, || {
        db::set_rewards_access(&conn, &reward_ids, access.as_deref())
    })?;
    db::checkpoint(&conn);
    Ok(n)
}

/// A month's free / paid / leaked mark (None removes it).
#[tauri::command]
fn set_period_access(db: State<Db>, period_id: i64, access: Option<String>) -> Result<(), String> {
    let conn = db.conn();
    logged_marks(&conn, "period", "access", &[period_id], || db::set_period_access(&conn, period_id, access.as_deref()))?;
    db::checkpoint(&conn);
    Ok(())
}

/// Set or remove (None / empty) a month's tier: its rewards without their own get it.
#[tauri::command]
fn set_period_tier(db: State<Db>, period_id: i64, tier: Option<String>) -> Result<(), String> {
    let conn = db.conn();
    logged_marks(&conn, "period", "tier", &[period_id], || db::set_period_tier(&conn, period_id, tier.as_deref()))?;
    db::checkpoint(&conn);
    Ok(())
}

/// Set or remove (None / empty) the tier of rewards.
#[tauri::command]
fn set_rewards_tier(db: State<Db>, reward_ids: Vec<i64>, tier: Option<String>) -> Result<u32, String> {
    let conn = db.conn();
    let n = logged_marks(&conn, "reward", "tier", &reward_ids, || db::set_rewards_tier(&conn, &reward_ids, tier.as_deref()))?;
    db::checkpoint(&conn);
    Ok(n)
}

/// Stop the running MiSD job (the current reward finishes, the rest stays queued).
/// No State<Db> on purpose: the job holds the lock, so we couldn't get it until it's done.
#[tauri::command]
fn sd_cancel() {
    sd::request_cancel();
}

/// Remove MiSD backups (local files stay). reward_ids None = all.
#[tauri::command]
fn sd_backup_drop(db: State<Db>, reward_ids: Option<Vec<i64>>) -> Result<sd::SdSummary, String> {
    let _work = busy::hold("MiSD transport");
    let conn = db.conn();
    sd::drop_backup(&conn, reward_ids.as_deref())
}

/// period_key -> {normalized titles} of a template, to diff template versions.
fn template_expected(
    conn: &rusqlite::Connection,
    artist_id: i64,
    t: &template::TemplateFile,
    artist: &str,
) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    let mut map: std::collections::HashMap<String, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    for plat in &t.platforms {
        let platform = plat.name.trim();
        for per in &plat.periods {
            // a custom name that's gone has no period left to compare with
            let Ok(Some((year, month))) = per.numbers(conn, artist_id, Some(platform), false) else {
                continue;
            };
            let key = indexer::period_key(artist, Some(platform), year, month, None);
            let set = map.entry(key).or_default();
            for rw in &per.rewards {
                let title = rw.title.trim();
                if !title.is_empty() {
                    set.insert(indexer::norm_title(title));
                }
            }
        }
    }
    map
}

/// True if a folder has at least one file (anywhere below).
fn dir_has_files(p: &std::path::Path) -> bool {
    walkdir::WalkDir::new(p)
        .into_iter()
        .flatten()
        .any(|e| e.path().is_file())
}

/// After a template (re-)apply, remove rewards it doesn't expect in a period anymore
/// (unless another applied template still does). Empty ones are deleted, folders with
/// files are moved into that year's "Misc".
fn reconcile_dropped_rewards(
    app: &AppHandle,
    conn: &rusqlite::Connection,
    artist: &str,
    artist_id: i64,
    old_expected: &std::collections::HashMap<String, std::collections::HashSet<String>>,
) -> Result<(), String> {
    // titles still expected by any applied template (so we never remove those)
    let mut keep: std::collections::HashMap<String, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    for at in db::applied_templates(conn, artist_id).map_err(map_err)? {
        if let Some(raw) = at.raw.as_deref() {
            if let Ok(tt) = template::parse(raw) {
                for (k, set) in template_expected(conn, artist_id, &tt, artist) {
                    keep.entry(k).or_default().extend(set);
                }
            }
        }
    }

    for (key, old_titles) in old_expected {
        let kept = keep.get(key);
        let stale: std::collections::HashSet<&String> = old_titles
            .iter()
            .filter(|t| kept.is_none_or(|ks| !ks.contains(*t)))
            .collect();
        if stale.is_empty() {
            continue;
        }
        let Some(pid) = db::period_id_by_key(conn, key).map_err(map_err)? else {
            continue;
        };
        let (p_artist, p_platform, p_year, _p_month, _p_number) =
            match db::period_scope(conn, pid).map_err(map_err)? {
                Some(x) => x,
                None => continue,
            };
        for (rid, title, status, _count) in db::period_rewards(conn, pid).map_err(map_err)? {
            if !stale.contains(&indexer::norm_title(&title)) {
                continue;
            }
            let folder = db::reward_scope(conn, rid)
                .map_err(map_err)?
                .map(|(_, f, _)| f)
                .unwrap_or_default();
            let synthetic = folder.contains('\u{1}');
            let path = std::path::Path::new(&folder);
            let has_files = !synthetic && path.is_dir() && dir_has_files(path);

            if status == "missing" || !has_files {
                // a placeholder or empty folder -> remove it
                if !synthetic && path.is_dir() {
                    let _ = std::fs::remove_dir_all(path);
                }
                db::delete_rewards(conn, &[rid]).map_err(map_err)?;
            } else {
                // owned content that doesn't belong here -> move it into the year's "Misc"
                let misc_key = indexer::period_key(&p_artist, p_platform.as_deref(), p_year, None, None);
                let misc_pid = match db::period_id_by_key(conn, &misc_key).map_err(map_err)? {
                    Some(id) => id,
                    None => {
                        let label = match p_year {
                            Some(y) => db::custom_label(conn, artist_id, p_platform.as_deref(), y, None)
                                .map_err(map_err)?
                                .unwrap_or_else(|| indexer::fmt_label(y, None)),
                            None => "Misc".to_string(),
                        };
                        indexer::upsert_period(
                            conn,
                            artist_id,
                            p_platform.as_deref(),
                            p_year,
                            None,
                            None,
                            &label,
                            &misc_key,
                            false,
                        )
                        .map_err(map_err)?
                    }
                };
                if let Some(dest_dir) = period_month_dir(conn, misc_pid) {
                    let _ = std::fs::create_dir_all(&dest_dir);
                    let target = unique_dir(&dest_dir, &sanitize_name(&title));
                    if move_tree(path, &target).is_ok() {
                        db::move_reward(conn, rid, misc_pid, &folder, &target.to_string_lossy())
                            .map_err(map_err)?;
                        allow_asset_dir(app, &dest_dir.to_string_lossy());
                    }
                }
            }
        }
    }
    Ok(())
}

/// Apply a template: artist + verified, "missing" rewards, period totals,
/// optionally folders, then rescan so existing files match up. Async, so the rescan of a
/// big creator runs off the main thread (the window stays alive).
#[tauri::command]
async fn apply_template(
    app: AppHandle,
    db: State<'_, Db>,
    json: String,
    create_folders: bool,
    base_dir: Option<String>,
) -> Result<ScanSummary, String> {
    let _work = busy::hold("applying a template");
    let conn = db.conn();
    let t = template::parse(&json)?;
    // refuse before changing anything if a month is listed twice
    template::check_no_duplicate_periods(&t)?;
    let artist_name = t.artist.name.trim().to_string();

    // remember what THIS template expected before, to clean up later
    let old_expected = {
        let label = template::template_label(&t);
        db::artist_id_by_name(&conn, &artist_name)
            .map_err(map_err)?
            .and_then(|aid| {
                let old = db::applied_templates(&conn, aid).ok()?.into_iter().find(|a| a.name == label)?;
                let old = template::parse(&old.raw?).ok()?;
                Some(template_expected(&conn, aid, &old, &artist_name))
            })
            .unwrap_or_default()
    };

    // where to create folders (like create_artist)
    let managed = db::get_setting(&conn, "managed_enabled")
        .map_err(map_err)?
        .as_deref()
        == Some("true");
    let collection = db::get_setting(&conn, "collection_root")
        .map_err(map_err)?
        .filter(|s| !s.trim().is_empty());
    let base: Option<std::path::PathBuf> =
        if let Some(b) = base_dir.as_ref().filter(|s| !s.trim().is_empty()) {
            Some(std::path::PathBuf::from(b))
        } else if managed {
            collection
                .as_ref()
                // the graveyard if the creator is already there
                .map(|c| {
                    let shelf = std::path::Path::new(c).join("MiColl");
                    if artist_in_graveyard(&conn, &artist_name) {
                        shelf.join(indexer::GRAVEYARD_DIR)
                    } else {
                        shelf
                    }
                })
        } else {
            None
        };

    let scaffold = template::apply_template(
        &conn,
        &t,
        &json,
        create_folders && base.is_some(),
        base.as_deref(),
    )?;
    let _ = db::touch_artist_by_name(&conn, t.artist.name.trim());

    if let Some(abase) = scaffold {
        let s = abase.to_string_lossy().to_string();
        let _ = db::add_root(&conn, &s, Some(t.artist.name.trim()), None);
        allow_asset_dir(&app, &s);
    }

    // rescan all roots so existing files become owned
    let roots = db::list_roots(&conn).map_err(map_err)?;
    let mut total = ScanSummary::default();
    for root in &roots {
        allow_asset_dir(&app, &root.path);
        let scan = indexer::scan_root(&conn, root).map_err(map_err)?;
        total.artists += scan.artists;
        total.periods += scan.periods;
        total.rewards += scan.rewards;
        total.images += scan.images;
        total.needs_review += scan.needs_review;
    }

    // clean up rewards the template doesn't expect anymore (after the rescan)
    if !old_expected.is_empty() {
        if let Some(aid) = db::artist_id_by_name(&conn, &artist_name).map_err(map_err)? {
            reconcile_dropped_rewards(&app, &conn, &artist_name, aid, &old_expected)?;
            let _ = db::touch_artist_by_name(&conn, &artist_name);
        }
    }
    Ok(total)
}

/* ---- duplicate finder + storage breakdown ---------------------------- */

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct DupImage {
    id: String,
    path: String,
    name: String,
    reward: String,
    artist: String,
    bytes: u64,
    width: u32,
    height: u32,
    /// For grouping by reward: which reward, where it sits and how many images it has.
    reward_id: String,
    period: String,
    platform: Option<String>,
    reward_images: u32,
}

/// The duplicate scan that's running (the id the window gave it); 0 = none. A new scan or
/// a cancel replaces it, the old one stops at its next file.
static DUP_SCAN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// "dup-progress" events for the finder's bar (at most every 150 ms) and the stop check.
struct DupProgress {
    app: tauri::AppHandle,
    scan: u64,
    last: std::time::Instant,
}

impl DupProgress {
    fn live(&self) -> bool {
        self.scan == 0 || DUP_SCAN.load(std::sync::atomic::Ordering::SeqCst) == self.scan
    }
    fn tick(&mut self, phase: &str, done: u64, total: u64) {
        if done < total && done > 0 && self.last.elapsed() < std::time::Duration::from_millis(150) {
            return;
        }
        self.last = std::time::Instant::now();
        use tauri::Emitter;
        busy::progress("dup-progress", done, total);
        let _ = self.app.emit(
            "dup-progress",
            serde_json::json!({ "scan": self.scan, "phase": phase, "done": done, "total": total }),
        );
    }
}

/// Stop the duplicate scan with this id (the finder was closed). A newer scan stays.
#[tauri::command]
fn cancel_duplicate_scan(scan_id: u64) {
    let _ = DUP_SCAN.compare_exchange(
        scan_id,
        0,
        std::sync::atomic::Ordering::SeqCst,
        std::sync::atomic::Ordering::SeqCst,
    );
}

/// A picture's fingerprint and pixel size for the similar scan. None = it can't be read now
/// (nothing is kept, the next scan tries again).
fn look_at(thumb_dir: &std::path::Path, path: &str, key: Option<[u8; 32]>) -> Option<prints::Seen> {
    // hash the cached thumbnail instead of the original (same result, much faster)
    let print = match thumbs::thumb_jpeg(thumb_dir, path, 256, key).ok().and_then(|t| dup::fingerprint(&t)) {
        Some(p) => Some(p),
        None => dup::fingerprint_keyed(std::path::Path::new(path), key)?,
    };
    let (width, height) = match &print {
        Some(_) => thumbs::dimensions(path, key).unwrap_or((0, 0)),
        None => (0, 0),
    };
    Some(prints::Seen { print, width, height })
}

/// Find groups of duplicate images, optionally for one artist / platform / period.
/// Biggest groups first.
/// Without similar: identical bytes (only same-size files are hashed, fast).
/// With similar: by appearance (finds resized copies, can be wrong). What was worked out
/// per picture is kept (prints.rs), a scan only looks at new and changed ones.
/// scan_id: the window's id for this run, for the progress events and to stop it.
#[tauri::command]
async fn find_duplicates(
    app: tauri::AppHandle,
    db: State<'_, Db>,
    dek: State<'_, DekState>,
    artist_id: Option<i64>,
    platform: Option<String>,
    period_id: Option<i64>,
    reward_id: Option<i64>,
    similar: Option<bool>,
    scan_id: Option<u64>,
) -> Result<Vec<Vec<DupImage>>, String> {
    let _work = busy::hold("finding duplicates");
    use std::collections::HashMap;
    let key = session_key(&dek);
    let scan = scan_id.unwrap_or(0);
    if scan != 0 {
        DUP_SCAN.store(scan, std::sync::atomic::Ordering::SeqCst);
    }
    let cancelled = || "cancelled".to_string();
    let rows = {
        let conn = db.conn();
        db::images_for_dup(&conn).map_err(map_err)?
    };
    // every image a reward has (also outside the scope): "12 of 14 have copies"
    let mut per_reward: HashMap<i64, u32> = HashMap::new();
    let mut library: std::collections::HashSet<String> = Default::default();
    for r in &rows {
        if dup::is_image(&r.file_path) {
            *per_reward.entry(r.reward_id).or_default() += 1;
            library.insert(r.file_path.clone());
        }
    }
    // images in the scope (by id)
    let candidates: Vec<db::DupRow> = rows
        .into_iter()
        .filter(|r| {
            if !dup::is_image(&r.file_path) {
                return false;
            }
            if let Some(rid) = reward_id {
                return r.reward_id == rid;
            }
            if let Some(pid) = period_id {
                return r.period_id == pid;
            }
            if let Some(aid) = artist_id {
                if r.artist_id != aid {
                    return false;
                }
                if let Some(plat) = platform.as_deref() {
                    return match (plat, &r.platform) {
                        ("Unsorted", None) => true,
                        (p, Some(rp)) => rp.eq_ignore_ascii_case(p),
                        _ => false,
                    };
                }
                return true;
            }
            true
        })
        .collect();
    let item = |r: &db::DupRow, bytes: u64, width: u32, height: u32| DupImage {
        id: r.id.to_string(),
        path: r.file_path.clone(),
        name: std::path::Path::new(&r.file_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string(),
        reward: r.reward.clone(),
        artist: r.artist.clone(),
        bytes,
        width,
        height,
        reward_id: r.reward_id.to_string(),
        period: r.period.clone(),
        platform: r.platform.clone(),
        reward_images: per_reward.get(&r.reward_id).copied().unwrap_or(0),
    };
    let mut prog = DupProgress { app: app.clone(), scan, last: std::time::Instant::now() };

    // ---- similar mode: grouped by how they look ----
    if similar.unwrap_or(false) {
        let cache = app_cache(&app)?;
        let thumb_dir = cache.join("thumbs");
        let work: Vec<(i64, String)> =
            candidates.iter().map(|r| (r.id, r.file_path.clone())).collect();
        type SimMeta = (dup::Fingerprint, u64, u32, u32); // fingerprint, bytes, w, h
        let measured = tauri::async_runtime::spawn_blocking(move || {
            let total = work.len() as u64;
            let mut store = prints::Store::open(&cache, key);
            let mut out: Vec<(i64, SimMeta)> = Vec::new();
            for (i, (id, p)) in work.into_iter().enumerate() {
                if !prog.live() {
                    return None;
                }
                prog.tick("look", i as u64, total);
                // unreadable files are skipped (an unplugged MiSD file would be hashed from
                // its small preview and marked for deletion)
                let Ok(md) = std::fs::metadata(&p) else { continue };
                let file = prints::File::new(&p, &md);
                let seen = match store.as_mut().and_then(|s| s.known(&file)) {
                    Some(seen) => seen,
                    None => {
                        let Some(seen) = look_at(&thumb_dir, &p, key) else { continue };
                        // (a size that couldn't be read is asked again next time)
                        if let Some(s) = store.as_mut().filter(|_| seen.print.is_none() || seen.width > 0) {
                            s.keep(file, &seen);
                        }
                        seen
                    }
                };
                let Some(print) = seen.print else { continue };
                if dup::is_featureless(print.hash) {
                    continue;
                }
                out.push((id, (print, md.len(), seen.width, seen.height)));
            }
            if let Some(s) = store.as_mut() {
                s.prune(&library);
            }
            drop(store);
            prog.tick("look", total, total);

            // union-find so a chain of near copies (A=B, B=C) becomes one group
            fn root(parent: &mut [usize], mut x: usize) -> usize {
                while parent[x] != x {
                    parent[x] = parent[parent[x]];
                    x = parent[x];
                }
                x
            }
            let n = out.len();
            let pairs = (n as u64 * n.saturating_sub(1) as u64 / 2).max(1);
            let mut parent: Vec<usize> = (0..n).collect();
            for i in 0..n {
                if !prog.live() {
                    return None;
                }
                // pairs already compared before row i
                let done = i as u64 * (2 * n as u64 - i as u64 - 1) / 2;
                prog.tick("compare", done, pairs);
                for j in (i + 1)..n {
                    if dup::same_picture(&out[i].1 .0, &out[j].1 .0) {
                        let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                        if a != b {
                            parent[a] = b;
                        }
                    }
                }
            }
            prog.tick("compare", pairs, pairs);
            let roots: Vec<usize> = (0..n).map(|i| root(&mut parent, i)).collect();
            Some((out, roots))
        })
        .await
        .map_err(|e| e.to_string())?;
        let Some((measured, roots)) = measured else { return Err(cancelled()) };

        let by_id: HashMap<i64, &db::DupRow> = candidates.iter().map(|r| (r.id, r)).collect();
        let mut clusters: HashMap<usize, Vec<DupImage>> = HashMap::new();
        for (i, (id, (_, bytes, w, h))) in measured.iter().enumerate() {
            let Some(r) = by_id.get(id) else { continue };
            clusters.entry(roots[i]).or_default().push(item(r, *bytes, *w, *h));
        }
        let mut out: Vec<Vec<DupImage>> = clusters.into_values().filter(|g| g.len() > 1).collect();
        // biggest image first in a group (the one to keep)
        for g in out.iter_mut() {
            g.sort_by(|a, b| {
                (b.width as u64 * b.height as u64)
                    .cmp(&(a.width as u64 * a.height as u64))
                    .then(b.bytes.cmp(&a.bytes))
            });
        }
        out.sort_by_key(|g| std::cmp::Reverse(g.len()));
        return Ok(out);
    }

    // off the main thread: group by size, then hash only the collisions
    let work: Vec<(i64, String)> = candidates.iter().map(|r| (r.id, r.file_path.clone())).collect();
    type Meta = (String, u64, u32, u32); // hash, bytes, w, h
    let measured = tauri::async_runtime::spawn_blocking(move || {
        let mut by_size: HashMap<u64, Vec<(i64, String)>> = HashMap::new();
        for (id, p) in work {
            if let Ok(md) = std::fs::metadata(&p) {
                by_size.entry(md.len()).or_default().push((id, p));
            }
        }
        // unique size → cannot be a duplicate, skip
        by_size.retain(|_, items| items.len() > 1);
        let total: u64 = by_size.values().map(|v| v.len() as u64).sum();
        let mut done = 0u64;
        let mut out: Vec<(i64, Meta)> = Vec::new();
        for (size, items) in by_size {
            for (id, p) in items {
                if !prog.live() {
                    return None;
                }
                prog.tick("hash", done, total);
                done += 1;
                if let Some((h, (w, h2))) = dup::content_hash_keyed(std::path::Path::new(&p), key) {
                    out.push((id, (h, size, w, h2)));
                }
            }
        }
        prog.tick("hash", total, total);
        Some(out)
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(measured) = measured else { return Err(cancelled()) };

    let meta: HashMap<i64, Meta> = measured.into_iter().collect();
    let mut groups: HashMap<String, Vec<DupImage>> = HashMap::new();
    for r in &candidates {
        if let Some((h, bytes, w, ht)) = meta.get(&r.id) {
            groups.entry(h.clone()).or_default().push(item(r, *bytes, *w, *ht));
        }
    }
    let mut out: Vec<Vec<DupImage>> = groups.into_values().filter(|g| g.len() > 1).collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.len()));
    Ok(out)
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ArtistStorage {
    id: String,
    name: String,
    bytes: u64,
    files: u64,
}

/// Disk size per artist (bytes + count), largest first.
#[tauri::command]
async fn storage_breakdown(db: State<'_, Db>) -> Result<Vec<ArtistStorage>, String> {
    use std::collections::HashMap;
    let rows = {
        let conn = db.conn();
        db::images_with_artist(&conn).map_err(map_err)?
    };
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut map: HashMap<i64, (String, u64, u64)> = HashMap::new();
        for (id, name, path) in rows {
            if let Ok(md) = std::fs::metadata(&path) {
                let e = map.entry(id).or_insert((name, 0, 0));
                e.1 += md.len();
                e.2 += 1;
            }
        }
        let mut v: Vec<ArtistStorage> = map
            .into_iter()
            .map(|(id, (name, bytes, files))| ArtistStorage {
                id: id.to_string(),
                name,
                bytes,
                files,
            })
            .collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.bytes));
        v
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(result)
}

/* ---- commands off the window's thread -------------------------------- */
/* Tauri runs every command that isn't async on the window's thread. An import (commit +
   organize) held it for seconds, Windows then showed the window as "Not Responding" and
   the taskbar kept the default icon and that title even after it came back. So all
   commands go to one thread of their own: one, so they still run one at a time and in
   the order they came in, like before. */

/// Held while the command thread runs a command, so ending the app can wait for it.
static COMMAND_RUNNING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Wait until no command is running (and keep the next one from starting while held).
fn wait_for_command() -> std::sync::MutexGuard<'static, ()> {
    COMMAND_RUNNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Wrap generate_handler! so its commands run on the command thread.
fn command_thread(
    handler: impl Fn(tauri::ipc::Invoke) -> bool + Send + 'static,
) -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    let (tx, rx) = std::sync::mpsc::channel::<tauri::ipc::Invoke>();
    std::thread::Builder::new()
        .name("micoll-commands".into())
        .spawn(move || {
            for invoke in rx {
                let resolver = invoke.resolver.clone();
                let command = invoke.message.command().to_string();
                let _running = wait_for_command();
                // a panic fails that one call instead of ending the thread (and with it
                // every later command)
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(invoke))) {
                    Ok(true) => {}
                    Ok(false) => resolver.reject(format!("Command {command} not found")),
                    Err(_) => {
                        // reject panics itself if the call was already answered
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            resolver.reject(format!("{command} failed with an internal error."))
                        }));
                    }
                }
            }
        })
        .expect("couldn't start the command thread");
    move |invoke| tx.send(invoke).is_ok()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // one MiColl per library: a second start hands over to the running one and ends here
    // (see single_instance.rs)
    #[cfg(windows)]
    {
        let scope = portable_root()
            .map(|root| root.to_string_lossy().into_owned())
            .unwrap_or_else(|| "appdata".into());
        if !single_instance::acquire(&scope) {
            return;
        }
    }
    // started from the taskbar's "Add rewards" while MiColl wasn't running
    if std::env::args().skip(1).any(|a| a == ADD_REWARDS_ARG) {
        set_launch_action("add-rewards");
    }
    tauri::Builder::default()
        // with "keep running in the tray" the close button hides the window (AtomicBool, no
        // DB lock)
        // Only the window that stands for the app hides: "main", or the last app window
        // if main was closed. Extra windows and pop-outs really close.
        .on_window_event(|window, event| {
            // remember where the app windows are (winstate.rs), not the pop-outs
            if matches!(event, tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_))
                && is_app_window(window.label())
            {
                winstate::track(window);
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let tray = app
                    .try_state::<CloseToTray>()
                    .map(|f| f.0.load(std::sync::atomic::Ordering::Relaxed))
                    .unwrap_or(false);
                let label = window.label();
                let stands_for_app = label == "main"
                    || (is_app_window(label)
                        && app.get_webview_window("main").is_none()
                        && !app.webview_windows().iter().any(|(other, w)| {
                            other != label
                                && is_app_window(other)
                                && w.is_visible().unwrap_or(false)
                        }));
                if tray && stands_for_app {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        // in-app updates (check/download/install from lib/updater.ts) + process for the
        // relaunch
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .register_asynchronous_uri_scheme_protocol("micollmedia", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            std::thread::spawn(move || {
                let resp = serve_media(&app, &request);
                responder.respond(resp);
            });
        })
        .setup(|app| {
            // a portable update leaves the old exe behind, remove it
            if portable_root().is_some() {
                if let Ok(exe) = std::env::current_exe() {
                    portable_update::clean_up_old(&exe);
                }
            }
            // open (or create) the database in the app data folder (next to the exe when
            // portable)
            let dir = app_data(app)?;
            std::fs::create_dir_all(&dir)?;
            // the main window is made here and not by Tauri from the config ("create":
            // false), so it opens where it was last time without visibly jumping there
            app.manage(winstate::WinState::new(&dir));
            busy::watch(app.handle());
            let autostarted = std::env::args().skip(1).any(|a| a == AUTOSTART_ARG);
            let mut main_window = None;
            prepare_webview_dir(app);
            // before the first window
            HIDE_FROM_CAPTURE.store(
                setting_is_true(&dir.join("micoll.db"), HIDE_FROM_CAPTURE_KEY),
                std::sync::atomic::Ordering::SeqCst,
            );
            if let Some(config) = app.config().app.windows.first().cloned() {
                let main = own_webview(tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?)
                    .visible(false)
                    .build()?;
                winstate::restore(&main, true);
                // started with Windows it waits for the tray (below)
                if autostarted {
                    main_window = Some(main);
                } else {
                    main.show()?;
                }
            }
            // the error log (off unless turned on in Settings), first so startup errors
            // land in it too
            applog::init(&dir, setting_is_true(&dir.join("micoll.db"), applog::SETTING_KEY));
            let _ = SLIDESHOW_STAGE.set(dir.join("wallpaper-slideshow"));
            lockscreen::keep(app.handle().clone(), &dir);
            screensaver::keep(app.handle().clone());
            if applog::enabled() {
                applog::write(
                    "INFO",
                    "app",
                    &format!(
                        "MiColl {} started ({}{})",
                        app.package_info().version,
                        std::env::consts::OS,
                        if portable_root().is_some() { ", portable" } else { "" }
                    ),
                );
            }
            // a portable copy doesn't take the installed library by itself anymore, it asks
            // (see portable_first_run).
            // daily backup of the db as it was BEFORE this session (open() folds the WAL
            // after).
            // Can be turned off in Settings, the flag is read read-only.
            if auto_backup_enabled(&dir.join("micoll.db")) {
                if let Err(e) = db::backup_rotate(&dir) {
                    crate::elog!("micoll: db backup skipped: {e}");
                }
            }
            let conn = db::open(&dir.join("micoll.db"))?;
            // load the tray option before the window can close (icon only when on)
            let tray_on =
                db::get_setting(&conn, CLOSE_TO_TRAY_KEY).ok().flatten().as_deref() == Some("true");
            app.manage(CloseToTray(std::sync::atomic::AtomicBool::new(tray_on)));
            // the thumbnail cache limit (Settings > Performance)
            let cache_limit = db::get_setting(&conn, thumbs::LIMIT_KEY).ok().flatten();
            thumbs::set_limit_mb(thumbs::limit_mb_from(cache_limit.as_deref()));
            let mut in_tray = false;
            if tray_on {
                match build_tray(app.handle()) {
                    Ok(()) => in_tray = true,
                    Err(e) => crate::elog!("micoll: tray icon unavailable: {e}"),
                }
            }
            // the panic key (Settings › Shortcuts), Ctrl+Alt+L unless changed, "" = off
            #[cfg(windows)]
            {
                let combo = db::get_setting(&conn, panic_key::SETTING).ok().flatten().unwrap_or_else(|| panic_key::DEFAULT.to_string());
                let handle = app.handle().clone();
                panic_key::start(combo, move || {
                    let h = handle.clone();
                    let _ = handle.run_on_main_thread(move || panic_now(&h));
                });
            }
            // started with Windows: quietly in the tray, or minimized without it
            if let Some(main) = main_window.filter(|_| !in_tray) {
                main.show()?;
                main.minimize()?;
            }
            // a second start (pinned icon while in the tray, Start menu) shows this one,
            // the taskbar's "New window" task opens another window, "Add rewards" shows
            // this one and starts the import there
            #[cfg(windows)]
            {
                let handle = app.handle().clone();
                single_instance::listen(move |args| {
                    let has = |arg: &str| args.iter().skip(1).any(|a| a == arg);
                    if has("--new-window") {
                        open_new_window(&handle);
                        return;
                    }
                    if has(ADD_REWARDS_ARG) {
                        launch(&handle, "add-rewards");
                    } else {
                        restore_window(&handle);
                    }
                });
                single_instance::register_jump_list(&[
                    ("Add rewards", ADD_REWARDS_ARG),
                    ("New window", "--new-window"),
                ]);
            }
            // fingerprints of the pictures something hangs on, noted in the background
            fileprint::start(app.handle().clone());
            // holo cards find their pictures, old cropped covers their originals
            if let (Ok(cache), Ok(covers)) = (app_cache(app), covers_dir(app.handle())) {
                cards::start(app.handle().clone(), cache.join("thumbs"), covers);
            }
            // a cache that grew past its limit while MiColl was closed (or under an
            // older build without one) shrinks in the background
            if let Ok(cache) = app_cache(app) {
                std::thread::spawn(move || {
                    startup_step("thumbnail cache trim", || {
                        thumbs::trim(&cache, thumbs::limit_bytes());
                    })
                });
            }
            // allow the thumbnail cache folder for the asset protocol
            let thumbs = app_cache(app).ok().map(|cache| cache.join("thumbs"));
            if let Some(thumbs) = &thumbs {
                let _ = std::fs::create_dir_all(thumbs);
                let _ = app.asset_protocol_scope().allow_directory(thumbs, true);
            }
            // allow existing roots
            if let Ok(roots) = db::list_roots(&conn) {
                for r in roots {
                    let _ = app.asset_protocol_scope().allow_directory(&r.path, true);
                }
            }
            // allow the managed collection folder
            if let Ok(Some(root)) = db::get_setting(&conn, "collection_root") {
                if !root.trim().is_empty() {
                    let _ = app.asset_protocol_scope().allow_directory(&root, true);
                }
            }
            // achievements: a day for Loyalty, an update for Up to Date
            if let Err(e) = achievements::started(&conn, &app.package_info().version.to_string()) {
                eprintln!("achievements at start: {e}");
            }
            app.manage(std::sync::Mutex::new(conn));
            achievements::init(app.handle());
            achievements::keep(app.handle().clone());
            // (counts right away, so it needs the DB to be there)
            press::watch(app.handle().clone());
            app.manage(std::sync::Mutex::new(None::<crypto::Dek>));
            app.manage(ShareState::default());
            app.manage(bridge::BridgeState::default());
            app.manage(notes::NotesState::default());
            app.manage(Snapshot::default());
            // the upkeep runs on its own thread, setup blocks the main thread and the page
            // (even the splash) can't load until it returns. The thread takes the DB lock
            // first, so the first library read still sees the result.
            let handle = app.handle().clone();
            let covers = covers_dir(app).ok();
            let unpacked = app_cache(app).ok().map(|c| c.join("extracted"));
            let versions = dir.join("versions");
            std::thread::spawn(move || {
                let db = handle.state::<Db>();
                let conn = db.conn();
                // remove verified marks whose template doesn't verify anymore
                startup_step("template re-verification", || {
                    if let Err(e) = template::reverify_applied(&conn) {
                        crate::elog!("micoll: template re-verification skipped: {e}");
                    }
                });
                // fix previews of rewards moved by older builds
                if let Some(thumbs) = &thumbs {
                    startup_step("MiSD preview repair", || {
                        match sd::repair_previews(&conn, thumbs) {
                            Ok(n) if n > 0 => eprintln!("micoll: re-keyed {n} MiSD preview(s)"),
                            Err(e) => crate::elog!("micoll: MiSD preview repair skipped: {e}"),
                            _ => {}
                        }
                    });
                    // with the disk connected, save the previews the transport missed
                    startup_step("MiSD preview fill", || {
                        fill_sd_previews(&handle, &conn, None, None)
                    });
                }
                // versions and cover crops saved under an older app folder. Has to run
                // before the orphan cover sweep, which would take them for unused.
                startup_step("moved path repair", || {
                    let mut n = heal_moved_paths(&conn, &versions, &[("image_versions", "file_path")]);
                    // a cover can also be an edited version of an image
                    n += heal_moved_paths(&conn, &versions, COVER_COLUMNS);
                    if let Some(dir) = &covers {
                        n += heal_moved_paths(&conn, dir, COVER_COLUMNS);
                    }
                    if n > 0 {
                        eprintln!("micoll: pointed {n} moved path(s) at this app folder");
                    }
                });
                // remove staging folders from earlier sessions
                startup_step("import staging sweep", || sweep_import_staging(&conn));
                // empty leftovers of unpacked archives (never a folder with a file in it)
                if let Some(dir) = &unpacked {
                    startup_step("unpack leftovers sweep", || {
                        let n = sweep_empty_unpacked(&conn, dir, STAGING_MAX_AGE);
                        if n > 0 {
                            eprintln!("micoll: removed {n} empty unpack folder(s)");
                        }
                    });
                }
                if let Some(dir) = &covers {
                    startup_step("orphan cover sweep", || sweep_orphan_covers(&conn, dir));
                }
            });
            Ok(())
        })
        .invoke_handler(command_thread(tauri::generate_handler![
            list_roots,
            add_root,
            remove_root,
            clear_library,
            clear_roots,
            rescan,
            rescan_collection,
            rescan_artist,
            get_library,
            artist_images,
            set_reward_status,
            set_reward_collabs,
            clear_broken_collabs,
            set_period_platform,
            set_period_span,
            set_period_skipped,
            add_skipped_period,
            add_break_range,
            add_custom_break,
            reorder_custom,
            reveal_period,
            delete_period,
            fill_reward,
            fill_reward_plan,
            create_reward,
            create_missing_reward,
            ensure_period,
            ensure_custom_period,
            rename_custom_period,
            add_named_card,
            reveal_year,
            move_rewards,
            move_images,
            merge_rewards,
            media_stats,
            import_stats,
            preview_media,
            read_file_props,
            write_file_props,
            summarize_file_props,
            clear_file_props,
            library_health,
            data_locations,
            portable_first_run,
            portable_adopt,
            portable_start_fresh,
            first_run_pending,
            relink_library,
            prune_missing,
            find_duplicates,
            cancel_duplicate_scan,
            storage_breakdown,
            set_artist_preview,
            reset_missing_covers,
            set_reward_cover,
            set_period_preview,
            rename_rewards,
            rename_images,
            library_size,
            set_artist_no_dates,
            set_platform_no_dates,
            set_artist_release_style,
            set_platform_release_style,
            set_artist_tag,
            set_artist_tags,
            set_artist_aliases,
            mark_reward_seen,
            mark_all_rewards_seen,
            set_artist_links,
            set_artist_notes,
            set_artist_kind,
            open_url,
            set_wallpaper,
            list_wall_sets,
            create_wall_set,
            update_wall_set,
            show_wall_set_in,
            delete_wall_set,
            wall_set_items,
            wall_set_images,
            set_folder_order,
            folder_orders,
            add_to_wall_set,
            remove_from_wall_set,
            activate_wall_set,
            wall_set_next,
            wall_set_stop,
            landscape_pictures,
            lock_set_start,
            set_lock_picture,
            lock_set_next,
            lock_set_stop,
            saver_state,
            set_saver,
            open_windows_saver,
            saver_preview,
            saver_frames,
            saver_ready,
            collection_files,
            set_wallpaper_slideshow,
            set_artist_wallpaper_fav,
            set_artist_hidden,
            set_artist_graveyard,
            artist_size,
            library_sizes,
            set_image_wallpaper_fav,
            set_image_favorite,
            favorite_counts,
            favorite_images,
            list_collections,
            create_collection,
            rename_collection,
            delete_collection,
            set_image_collection,
            create_artist,
            stage_files_for_import,
            analyze_import,
            import_clashes,
            import_known,
            import_room,
            commit_import,
            organize_collection,
            clear_import_source,
            move_collection,
            cancel_move_collection,
            show_in_explorer,
            reveal_artist,
            folder_path_of,
            rename_artist,
            delete_rewards,
            import_wish_cover,
            add_wish,
            set_wished,
            delete_artist,
            add_artist_platform,
            delete_platform,
            delete_image,
            delete_images,
            get_thumbnail,
            read_image,
            get_setting,
            set_setting,
            import_template,
            import_template_file,
            export_template,
            apply_template,
            list_templates,
            read_template,
            shrink_template_covers,
            restore_template_covers,
            reveal_template,
            delete_template,
            deactivate_template,
            can_sign,
            sign_template,
            issue_theme_key,
            verify_theme_license,
            theme_key_fingerprint,
            generate_signing_keypair,
            sd_setup,
            sd_status,
            sd_available,
            sd_mark,
            sd_queued_creators,
            sd_queued_rewards,
            artist_cover_history,
            sd_mark_year,
            sd_year_rule,
            sd_year_rules,
            sd_transport,
            sd_return,
            sd_backup_now,
            sd_backup_drop,
            sd_cancel,
            prepare_for_update,
            set_rewards_extra,
            set_rewards_partial,
            set_rewards_tier,
            set_period_tier,
            set_rewards_access,
            set_period_access,
            set_reward_notes,
            set_period_notes,
            set_rewards_card_note,
            set_rewards_tags,
            change_rewards_tags,
            reward_tags,
            replace_reward_tag,
            set_artist_tiers,
            remove_artist_tier,
            inbox_scan,
            site_icon,
            inbox_mark_seen,
            rescan_reward,
            scan_file_count,
            scan_cancel,
            migrate_cover_crops,
            discard_staging,
            open_with_default,
            edit_inpaint,
            edit_inpaint_ai,
            edit_resize,
            edit_expand,
            edit_upscale,
            edit_cutout,
            holo_mask,
            holo_still,
            ai_model_status,
            ai_warm,
            ai_model_download,
            edit_detect,
            edit_wm_text,
            edit_wm_mark,
            edit_wm_remove,
            edit_save,
            save_cover_crop,
            index_added_image,
            save_image_version,
            add_image_version_from_file,
            cancel_expand,
            list_reward_alts,
            add_reward_alts,
            remove_reward_alt,
            list_image_versions,
            image_versions_for,
            set_active_version,
            delete_image_version,
            reward_version_count,
            delete_reward_versions,
            bulk_versions_plan,
            bulk_versions_add,
            set_password,
            has_password,
            get_panic_hotkey,
            set_panic_hotkey,
            verify_password,
            encryption_state,
            enable_encryption,
            disable_encryption,
            encrypt_collection,
            unlock,
            unlock_recovery,
            lock,
            set_decoy_password,
            has_decoy_password,
            backup_database,
            list_backups,
            restore_backup,
            reveal_backups,
            restore_database,
            share_to_phone,
            share_folder_to_phone,
            stop_sharing,
            bridge::phone_bridge_start,
            notes::notes_status,
            cards_status,
            cards_gift,
            cards_album,
            cards_album_page,
            cards_open_packs,
            cards_revealed,
            cards_phone_back,
            cards_polish,
            cards_show_foil,
            cards_favs,
            cards_set_fav,
            cards_wish,
            cards_unwish,
            cards_wish_check,
            cards_mine,
            cards_recent,
            cards_shining,
            cards_import_done,
            press_start,
            press_collect,
            cards_set_upright,
            cards_set_types,
            window_snapshot,
            window_snapshot_save,
            achievements_overview,
            achievements_seen,
            achievements_fresh,
            achievements_coin_seen,
            achievements_count,
            achievements_watched,
            achievements_check,
            achievements_quiet,
            notes::notes_list,
            notes::notes_get,
            notes::notes_save,
            notes::notes_trash,
            notes::notes_purge,
            notes::notes_vault_create,
            notes::notes_unlock,
            notes::notes_change_password,
            notes::notes_set_recovery,
            notes::notes_remove_vault,
            notes::notes_lock,
            notes::notes_set_autolock,
            notes::notes_copy,
            bridge::phone_bridge_stop,
            bridge::phone_bridge_new_key,
            bridge::phone_bridge_trust_network,
            copy_files_to_clipboard,
            copy_image_to_clipboard,
            windows_share,
            drag_out,
            log_set_enabled,
            log_write,
            log_recent,
            open_log_folder,
            claim_audio_name,
            export_file,
            export_files,
            mega_status,
            mega_upload,
            mega_upload_files,
            media_dimensions,
            mega_upload_media,
            open_megacmd,
            extract_archive,
            trash_path,
            discard_extracted,
            trash_imported_originals,
            cancel_fill,
            list_history,
            clear_history,
            undo_history,
            locate_reward,
            set_close_to_tray,
            set_hide_from_capture,
            thumb_cache_info,
            set_thumb_cache_limit,
            sync_tray,
            note_recent_creator,
            get_autostart,
            set_autostart,
            take_launch_action,
            open_popout,
            open_template_editor,
            template_problem,
            open_video_pip,
            wm_scan,
            wm_preview,
            wm_apply,
            wm_undo,
            wm_stop,
            wm_close,
            upscale_reward_info,
            upscale_reward,
            upscale_stop,
            upscale_undo,
            wm_reward_of,
            wm_pictures,
            wm_mark_auto,
            wm_scan_mark,
            save_video_screenshot,
            is_portable,
            portable_update,
        ]))
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            // never end in the middle of a command (closing the window during an import):
            // wait for it off the window's thread, then end the way it was asked to
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                bridge::forget_watermarks(app);
                notes::lock_now(app);
                notes::clear_copied();
                match COMMAND_RUNNING.try_lock() {
                    // nothing running: keep it locked so no command starts while ending
                    Ok(idle) => std::mem::forget(idle),
                    Err(std::sync::TryLockError::Poisoned(idle)) => std::mem::forget(idle),
                    Err(std::sync::TryLockError::WouldBlock) => {
                        api.prevent_exit();
                        let app = app.clone();
                        std::thread::spawn(move || {
                            drop(wait_for_command());
                            app.exit(code.unwrap_or(0));
                        });
                    }
                }
            }
        });
}

/* ---- integration test against the real sample data ------------------- */

#[cfg(test)]
mod web_url_tests {
    use super::web_url;

    #[test]
    fn only_web_links_open() {
        assert_eq!(web_url("https://example.com").unwrap(), "https://example.com/");
        assert_eq!(web_url("example.com").unwrap(), "https://example.com/");
        assert_eq!(web_url("  example.com/a b ").unwrap(), "https://example.com/a%20b");
        assert_eq!(web_url("http://example.com/a?b=1&c=%20").unwrap(), "http://example.com/a?b=1&c=%20");
        assert_eq!(web_url("example.com:8080/x").unwrap(), "https://example.com:8080/x");
        assert_eq!(web_url("HTTPS://Example.com").unwrap(), "https://example.com/");
        for bad in [
            "file:///C:/x.exe",
            "file://server/share/x.exe",
            "search-ms://query",
            "search-ms:query=x",
            "ms-settings://",
            "ms-settings:display",
            "\\\\server\\share\\x.exe",
            "//server/share/x.exe",
            "C:\\x.exe",
            "C:/x.exe",
            "javascript:alert(1)",
            "mailto:a@b.c",
            "",
            "   ",
            "https://",
        ] {
            assert!(web_url(bad).is_err(), "{bad:?} must not open");
        }
    }
}

#[cfg(test)]
mod misplaced_tests {
    use super::misplaced_rewards;

    /// A reward whose folder is a month's or a year's (a ".." from an old template) is
    /// listed, an ordinary one, a nested one and one of loose files aren't.
    #[test]
    fn rewards_out_of_their_folder_are_listed() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO artists(id, name) VALUES(1, 'Nora');
             INSERT INTO periods(id, artist_id, platform, year, month, span, label, folder_path) VALUES
               (1, 1, 'P', 2026, 3, 1, 'm', 'k1'), (2, 1, 'P', 2026, 4, 1, 'm', 'k2');
             INSERT INTO rewards(id, period_id, title, folder_path, is_root) VALUES
               (1, 1, 'Backstage', 'C:/lib/Nora/P/2026/03/Backstage', 0),
               (2, 1, 'Bonus', 'C:/lib/Nora/P/2026/03/Backstage/Bonus', 0),
               (3, 2, 'Photoshoot', 'C:/lib/Nora/P/2026/04/Photoshoot', 0),
               (4, 2, 'loose', 'C:/lib/Nora/P/2026/04', 1),
               (5, 2, '..', 'C:/lib/Nora/P/2026', 0),
               (6, 1, 'dots', 'C:/lib/Nora/P/2026/03/../03/x', 0);",
        )
        .unwrap();
        let got: Vec<String> = misplaced_rewards(&conn).unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(got, vec!["5".to_string(), "6".to_string()]);
    }
}

#[cfg(test)]
mod upscale_tests {
    use super::{upscale_label, upscale_pictures, upscale_target};

    #[test]
    fn the_size_grows_by_the_factor_up_to_the_limit() {
        assert_eq!(upscale_target(1000, 500, 2), (2000, 1000));
        assert_eq!(upscale_target(1000, 500, 4), (4000, 2000));
        // the long side stops at 16000, the other keeps the shape
        assert_eq!(upscale_target(6000, 3000, 4), (16000, 8000));
        // already that big: stays
        assert_eq!(upscale_target(16000, 9000, 2), (16000, 9000));
    }

    #[test]
    fn the_label_says_what_it_was_made_from() {
        assert_eq!(upscale_label(None), "Upscaled");
        assert_eq!(upscale_label(Some("  ")), "Upscaled");
        assert_eq!(upscale_label(Some("Watermark removed")), "Watermark removed · Upscaled");
        // upscaled again: said once
        assert_eq!(upscale_label(Some("Watermark removed · Upscaled")), "Watermark removed · Upscaled");
        // a file's name as the label: not carried on
        assert_eq!(upscale_label(Some("02 nowm")), "Upscaled");
    }

    /// Pictures only (no videos, GIFs, other files), each from the version it shows.
    #[test]
    fn it_takes_the_pictures_as_they_are_shown() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO artists(id, name) VALUES(1, 'Nora');
             INSERT INTO periods(id, artist_id, platform, year, month, span, label, folder_path) VALUES(1, 1, 'P', 2026, 3, 1, 'm', 'C:/m');
             INSERT INTO rewards(id, period_id, title, folder_path) VALUES(7, 1, 'R', 'C:/r');",
        )
        .unwrap();
        for (i, f) in ["C:/r/a.jpg", "C:/r/b.png", "C:/r/c.mp4", "C:/r/d.gif", "C:/r/e.zip"].iter().enumerate() {
            conn.execute("INSERT INTO images(reward_id, file_path, sort) VALUES(7, ?1, ?2)", rusqlite::params![f, i as i64]).unwrap();
        }
        let vid = crate::db::add_image_version(&conn, "C:/r/a.jpg", "C:/v/1.jpg", Some("Watermark removed")).unwrap();
        crate::db::set_active_version(&conn, "C:/r/a.jpg", Some(vid)).unwrap();
        let (pics, skipped) = upscale_pictures(&conn, 7).unwrap();
        assert_eq!(skipped, 3);
        let got: Vec<(&str, &str, Option<i64>, Option<&str>)> =
            pics.iter().map(|p| (p.1.as_str(), p.2.as_str(), p.3, p.4.as_deref())).collect();
        assert_eq!(
            got,
            vec![
                ("C:/r/a.jpg", "C:/v/1.jpg", Some(vid), Some("Watermark removed")),
                ("C:/r/b.png", "C:/r/b.png", None, None),
            ]
        );
    }
}

#[cfg(test)]
mod wm_app_probe {
    /// before over after around the boxes, half size
    fn probe_out(dir: &std::path::Path, n: &str, im: &super::WmImage, out: &image::RgbaImage, tag: &str) {
        let (w, h) = out.dimensions();
        let bx0 = im.own.iter().map(|h| h.bbox.0).min().unwrap().saturating_sub(120);
        let by0 = im.own.iter().map(|h| h.bbox.1).min().unwrap().saturating_sub(120);
        let bx1 = (im.own.iter().map(|h| h.bbox.2).max().unwrap() + 120).min(w - 1);
        let by1 = (im.own.iter().map(|h| h.bbox.3).max().unwrap() + 120).min(h - 1);
        let (cw, ch) = (bx1 - bx0 + 1, by1 - by0 + 1);
        let orig = image::open(&im.orig).unwrap().to_rgba8();
        let mut both = image::RgbaImage::new(cw, ch * 2);
        image::imageops::overlay(&mut both, &image::imageops::crop_imm(&orig, bx0, by0, cw, ch).to_image(), 0, 0);
        image::imageops::overlay(&mut both, &image::imageops::crop_imm(out, bx0, by0, cw, ch).to_image(), 0, ch as i64);
        let small = image::imageops::resize(&both, cw / 2, ch, image::imageops::FilterType::Triangle);
        small.save(dir.join("out").join(format!("{tag}_{n}.png"))).unwrap();
    }

    /// Mode B like the window: WM_APP = folder with orig/, WM_APPDATA, WM_MARK =
    /// "file,x,y,w,h" (the frame). Writes out/mark_<name>.png.
    #[test]
    #[ignore]
    fn wm_mark_flow() {
        let Ok(dir) = std::env::var("WM_APP") else { return };
        let Ok(spec) = std::env::var("WM_MARK") else { return };
        let dir = std::path::PathBuf::from(dir);
        let ad = std::path::PathBuf::from(std::env::var("WM_APPDATA").unwrap());
        let only: Vec<String> = std::env::var("WM_ONLY").map(|v| v.split(',').map(String::from).collect()).unwrap_or_default();
        let parts: Vec<&str> = spec.split(',').collect();
        let (fname, x, y, fw, fh): (String, u32, u32, u32, u32) =
            (parts[0].into(), parts[1].parse().unwrap(), parts[2].parse().unwrap(), parts[3].parse().unwrap(), parts[4].parse().unwrap());
        let mut names: Vec<String> = std::fs::read_dir(dir.join("orig")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        let pics: Vec<String> = names.iter().map(|n| dir.join("orig").join(n).to_string_lossy().into_owned()).collect();
        let own_i = names.iter().position(|n| *n == fname).unwrap();
        let own_img = image::open(&pics[own_i]).unwrap().to_rgba8();
        let (mask, stroke) = crate::wm_motif::mark_in_box(&own_img, x, y, fw, fh).expect("no mark");
        let motif = crate::wm_motif::motif_from_mask(&mask, stroke, own_img.width(), own_img.height()).unwrap();
        let (bx, by, _, _) = crate::edit::mask_bbox(&mask).unwrap();
        let own_spot = crate::wm_motif::Spot {
            cx: (x + bx) as f32 + motif.mask.width() as f32 / 2.0,
            cy: (y + by) as f32 + motif.mask.height() as f32 / 2.0,
            scale: 1.0,
            angle: 0.0,
        };
        let own_hit = crate::wm_motif::own_hit(&mask, x, y, stroke, own_img.width(), own_img.height()).unwrap();
        std::fs::create_dir_all(dir.join("out")).unwrap();
        image::DynamicImage::ImageLuma8(mask.clone()).save(dir.join("out").join("mark_mask.png")).unwrap();
        eprintln!("stroke {stroke} motif {}x{}", motif.mask.width(), motif.mask.height());
        drop(own_img);
        let t = std::time::Instant::now();
        let (found, layer) = crate::wm_layer::hunt(
            pics.len(),
            &|i| image::open(&pics[i]).ok().map(|x| x.to_rgba8()),
            &motif,
            Some((own_i, own_spot, own_hit)),
            true,
            &|| false,
            &|_, _, _| {},
        );
        eprintln!("hunt {:?} layer {}", t.elapsed(), layer.is_some());
        let layer = layer.map(std::sync::Arc::new);
        for ((n, p), f) in names.iter().zip(&pics).zip(found) {
            let Some(f) = f else { eprintln!("{n}: missed"); continue };
            eprintln!("{n}: scale {:.3} angle {:.2} unsure {} box {:?}", f.spot.scale, f.spot.angle, f.unsure, f.hit.bbox);
            if !only.is_empty() && !only.contains(n) { continue; }
            let im = super::WmImage {
                id: 0, shown: p.clone(), orig: p.clone(), own: vec![f.hit], stroke: Some(stroke * f.spot.scale),
                spot: Some(f.spot), layer: layer.clone(), guessed: false, unsure: f.unsure, before: None, made: None,
            };
            let (_, out, _, _) = super::wm_clean(&ad, &im, None, &|| false).unwrap();
            probe_out(&dir, n, &im, &out, "mark");
        }
    }

    /// Mode A like the window does it: WM_APP = folder with orig/, WM_APPDATA = app data
    /// (LaMa), WM_CORNERS = "br" etc. Writes out/after_<name>.png (bottom strip).
    #[test]
    #[ignore]
    fn wm_app_flow() {
        let Ok(dir) = std::env::var("WM_APP") else { return };
        let dir = std::path::PathBuf::from(dir);
        let ad = std::path::PathBuf::from(std::env::var("WM_APPDATA").unwrap());
        let corners: Vec<crate::watermark::Corner> = std::env::var("WM_CORNERS").unwrap_or("br".into()).split(',').filter_map(crate::watermark::Corner::from_id).collect();
        let mut names: Vec<String> = std::fs::read_dir(dir.join("orig")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        let pics: Vec<super::WmSource> = names.iter().enumerate().map(|(i, n)| {
            let p = dir.join("orig").join(n).to_string_lossy().into_owned();
            (i as i64, p.clone(), p, None)
        }).collect();
        let (images, from) = super::wm_find_text(&pics, &corners, None, &|| false, &|_, _, _| {}).unwrap();
        eprintln!("templates from {from:?}");
        std::fs::create_dir_all(dir.join("out")).unwrap();
        for (n, im) in names.iter().zip(&images) {
            let boxes: Vec<_> = im.own.iter().map(|h| h.bbox).collect();
            eprintln!("{n}: guessed {} boxes {:?}", im.guessed, boxes);
            if im.own.is_empty() { continue; }
            let (bytes, _) = super::wm_clean_file(&ad, im, None, &|| false).unwrap();
            let out = image::load_from_memory(&bytes).unwrap().to_rgba8();
            probe_out(&dir, n, im, &out, "app");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        clear_missing_covers, common_parent, encode_cover, forget_staged, heal_moved_paths,
        is_legacy_cover_crop,
        migrate_cover_crops_in, remember_staged, staged_here,
        staging_dir_of, stage_beside_source, sweep_orphan_covers, sweep_staging_folders,
        undo_staged, Staged, COVER_MAX_EDGE, STAGING_PREFIX,
    };
    use super::{is_empty_tree, period_month_dir, period_own_dir, plan_reward_trash, RewardTrash};
    use std::path::PathBuf;

    /// the tables the delete plans read
    fn delete_db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT, value TEXT);
             CREATE TABLE artists (id INTEGER, name TEXT, graveyard INTEGER DEFAULT 0);
             CREATE TABLE periods (id INTEGER, artist_id INTEGER, platform TEXT, year INTEGER,
                                   month INTEGER, number INTEGER);
             CREATE TABLE rewards (id INTEGER, period_id INTEGER, folder_path TEXT);
             CREATE TABLE images (reward_id INTEGER, file_path TEXT);
             INSERT INTO settings VALUES ('collection_root', 'C:\\coll');
             INSERT INTO artists (id, name) VALUES (1, 'A');",
        )
        .unwrap();
        conn
    }

    /// deleting the empty "Unsorted" tab took Twitter\Unsorted\Gifs with it, the
    /// folders were picked by name
    #[test]
    fn deleting_a_platform_never_picks_folders_by_name() {
        let conn = delete_db();
        conn.execute_batch(
            "INSERT INTO periods VALUES (1, 1, 'Twitter', NULL, NULL, NULL), (2, 1, NULL, NULL, NULL, NULL);
             INSERT INTO rewards VALUES (10, 1, 'C:\\coll\\MiColl\\A\\Twitter\\Unsorted\\Gifs');",
        )
        .unwrap();
        let unsorted = crate::db::platform_reward_ids(&conn, 1, "Unsorted").unwrap();
        assert!(unsorted.is_empty());
        assert!(plan_reward_trash(&conn, &unsorted).unwrap().is_empty());

        let twitter = crate::db::platform_reward_ids(&conn, 1, "Twitter").unwrap();
        assert_eq!(
            plan_reward_trash(&conn, &twitter).unwrap(),
            vec![(10, RewardTrash::Folder(PathBuf::from(r"C:\coll\MiColl\A\Twitter\Unsorted\Gifs")))]
        );
    }

    /// a root reward's folder is the month folder, the other rewards live in it
    #[test]
    fn a_root_reward_only_takes_its_own_files() {
        let conn = delete_db();
        conn.execute_batch(
            "INSERT INTO periods VALUES (1, 1, 'Patreon', 2026, 3, NULL);
             INSERT INTO rewards VALUES
                (20, 1, 'C:\\coll\\MiColl\\A\\Patreon\\2026\\03'),
                (21, 1, 'C:\\Coll\\MiColl\\a\\Patreon\\2026\\03\\Sub'),
                (22, 1, 'A' || char(1) || 'Patreon' || char(1) || '2026' || char(1) || 'placeholder');
             INSERT INTO images VALUES (20, 'C:\\coll\\MiColl\\A\\Patreon\\2026\\03\\a.jpg');",
        )
        .unwrap();
        // another reward stays inside (case doesn't matter on Windows): only its file
        assert_eq!(
            plan_reward_trash(&conn, &[20]).unwrap(),
            vec![(20, RewardTrash::Files(vec![PathBuf::from(r"C:\coll\MiColl\A\Patreon\2026\03\a.jpg")]))]
        );
        // both go: the folder can go whole. The placeholder has no folder
        let plan = plan_reward_trash(&conn, &[20, 21, 22]).unwrap();
        assert_eq!(plan.len(), 2);
        assert!(plan.iter().all(|(_, t)| matches!(t, RewardTrash::Folder(_))));
    }

    /// a period without a date rebuilt its folder as the platform's, or the whole creator's
    #[test]
    fn a_period_without_a_date_has_no_own_folder() {
        let conn = delete_db();
        conn.execute_batch(
            "INSERT INTO periods VALUES
                (1, 1, NULL, NULL, NULL, NULL),
                (2, 1, 'Twitter', NULL, NULL, NULL),
                (3, 1, 'Patreon', 2026, 3, NULL);",
        )
        .unwrap();
        // what delete_period used to send to the recycle bin
        assert_eq!(period_month_dir(&conn, 1), Some(PathBuf::from(r"C:\coll\MiColl\A")));
        assert_eq!(period_own_dir(&conn, 1), None);
        assert_eq!(period_own_dir(&conn, 2), None);
        assert_eq!(
            period_own_dir(&conn, 3),
            Some(PathBuf::from(r"C:\coll\MiColl\A\Patreon\2026\03"))
        );
    }

    /// a dropped folder in keep lands with its name, any other only brings its contents
    #[test]
    fn dropped_folders_keep_their_name_when_asked() {
        let base = std::env::temp_dir().join(format!("micoll_fillkeep_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let folder = base.join("xyreward");
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        std::fs::write(folder.join("a.png"), b"x").unwrap();
        std::fs::write(folder.join("sub").join("b.png"), b"x").unwrap();
        std::fs::write(base.join("loose.png"), b"x").unwrap();
        let folder_s = folder.to_string_lossy().to_string();
        let loose_s = base.join("loose.png").to_string_lossy().to_string();
        let rels = |keep: &[String]| {
            let mut v: Vec<String> = super::collect_fill_items(&[folder_s.clone(), loose_s.clone()], keep)
                .0
                .iter()
                .map(|(_, rel)| super::rel_key(rel))
                .collect();
            v.sort();
            v
        };
        assert_eq!(rels(&[folder_s.clone()]), ["loose.png", "xyreward/a.png", "xyreward/sub/b.png"]);
        assert_eq!(rels(&[]), ["a.png", "loose.png", "sub/b.png"]);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// a drop on a folder of a reward goes into that folder, and never out of the reward
    #[test]
    fn a_fill_can_go_into_a_folder_of_the_reward() {
        let base = std::env::temp_dir().join(format!("micoll_fillinto_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let reward = base.join("Reward");
        std::fs::create_dir_all(reward.join("Set A").join("more")).unwrap();
        std::fs::create_dir_all(base.join("Other")).unwrap();
        let sub = |p: String| super::fill_subfolder(&reward, Some(&p));
        let r = reward.to_string_lossy().to_string();
        assert_eq!(super::fill_subfolder(&reward, None).unwrap(), std::path::PathBuf::new());
        assert_eq!(sub(r.clone()).unwrap(), std::path::PathBuf::new());
        assert_eq!(sub(format!("{r}/Set A")).unwrap(), std::path::PathBuf::from("Set A"));
        // the viewer's paths have forward slashes
        assert_eq!(sub(format!("{r}/Set A/more").replace('\\', "/")).unwrap(), std::path::Path::new("Set A").join("more"));
        assert!(sub(format!("{r}/Set B")).is_err());
        assert!(sub(format!("{r}/../Other")).is_err());
        assert!(sub(base.join("Other").to_string_lossy().to_string()).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// the rewards inside a month folder are found, the month itself and others not
    #[test]
    fn rewards_in_a_months_folder_are_nested() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r"CREATE TABLE rewards(id INTEGER PRIMARY KEY, folder_path TEXT);
              INSERT INTO rewards VALUES (1, 'C:\c\03'), (2, 'C:\c\03\One'), (3, 'C:\c\033'), (4, 'C:\c\04\Two');",
        )
        .unwrap();
        let dir = std::path::Path::new(r"C:\c\03");
        assert_eq!(super::nested_rewards(&conn, 1, dir).unwrap(), [r"C:\c\03\One"]);
        assert!(super::nested_rewards(&conn, 2, std::path::Path::new(r"C:\c\03\One")).unwrap().is_empty());
    }

    /// a folder only goes whole when no file is left anywhere inside
    #[test]
    fn folders_with_files_never_go_whole() {
        let base = std::env::temp_dir().join(format!("micoll_emptytree_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("Unsorted").join("Unsorted")).unwrap();
        let none = std::collections::HashSet::new();
        assert!(is_empty_tree(&base.join("Unsorted"), &none));
        std::fs::create_dir_all(base.join("Unsorted").join("2026").join("Gifs")).unwrap();
        std::fs::write(base.join("Unsorted").join("2026").join("Gifs").join("a.gif"), b"x").unwrap();
        assert!(!is_empty_tree(&base.join("Unsorted"), &none));
        // a boundary never goes, even empty
        let bound: std::collections::HashSet<String> =
            [super::norm_path(&base.join("Unsorted").join("Unsorted"))].into_iter().collect();
        assert!(!is_empty_tree(&base.join("Unsorted").join("Unsorted"), &bound));
        assert!(!is_empty_tree(&base.join("missing"), &none));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// only covers whose file is really gone are reset, not ones on a missing drive
    #[test]
    fn only_really_missing_covers_are_reset() {
        let dir = std::env::temp_dir().join(format!("micoll_missing_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let there = dir.join("there.jpg");
        std::fs::write(&there, b"x").unwrap();
        let there = there.to_string_lossy().to_string();
        let gone = dir.join("gone.jpg").to_string_lossy().to_string();
        // a drive letter that isn't mounted, like an unplugged disk
        let offline_drive = ('D'..='Z')
            .rev()
            .find(|c| !std::path::Path::new(&format!("{c}:\\")).exists())
            .expect("a free drive letter");
        let offline = format!("{offline_drive}:\\Creator\\cover.jpg");

        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE artists (id INTEGER, preview_image TEXT);
             CREATE TABLE periods (id INTEGER, preview_image TEXT);
             CREATE TABLE rewards (id INTEGER, cover_image TEXT, cover_custom INTEGER);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO artists VALUES (1, ?1), (2, ?2), (3, ?3), (4, NULL)",
            [&there, &gone, &offline],
        )
        .unwrap();
        conn.execute("INSERT INTO rewards VALUES (1, ?1, 1)", [&gone]).unwrap();

        assert_eq!(clear_missing_covers(&conn), 2);
        let artist = |id: i64| -> Option<String> {
            conn.query_row("SELECT preview_image FROM artists WHERE id = ?1", [id], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(artist(1), Some(there));
        assert_eq!(artist(2), None);
        assert_eq!(artist(3), Some(offline));
        let (cover, custom): (Option<String>, i64) = conn
            .query_row("SELECT cover_image, cover_custom FROM rewards", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((cover, custom), (None, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// paths from an old app folder move to the new one, but only when the file is there
    #[test]
    fn moved_paths_point_at_the_current_folder() {
        let root = std::env::temp_dir().join(format!("micoll_heal_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("versions");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("3.png"), b"v").unwrap();
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE image_versions (id INTEGER, file_path TEXT);").unwrap();
        let here = dir.join("3.png").to_string_lossy().to_string();
        conn.execute(
            r"INSERT INTO image_versions VALUES (1, 'C:\old\app\versions\3.png'),
                                               (2, 'C:\old\app\versions\4.png'),
                                               (3, ?1),
                                               (4, 'F:\Creator\2024\3.png')",
            [&here],
        )
        .unwrap();

        let n = heal_moved_paths(&conn, &dir, &[("image_versions", "file_path")]);

        assert_eq!(n, 1);
        let get = |id: i64| -> String {
            conn.query_row("SELECT file_path FROM image_versions WHERE id = ?1", [id], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(get(1), here);
        assert_eq!(get(2), r"C:\old\app\versions\4.png"); // no file here, left alone
        assert_eq!(get(3), here);
        // same file name, but not from a versions folder (a reward image on a disk)
        assert_eq!(get(4), r"F:\Creator\2024\3.png");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// the path check before a recursive delete, only the last case may be deleted
    #[test]
    fn only_our_own_folder_in_temp_counts_as_staging() {
        let temp = std::env::temp_dir();
        let ours = temp.join(format!("{STAGING_PREFIX}12345"));

        // the folder and anything inside resolve to the folder
        assert_eq!(staging_dir_of(&ours.to_string_lossy()).as_deref(), Some(ours.as_path()));
        assert_eq!(
            staging_dir_of(&ours.join("New reward").join("a.jpg").to_string_lossy()).as_deref(),
            Some(ours.as_path()),
            "a path inside it still resolves to the folder, never deeper"
        );

        // not the temp folder itself
        assert_eq!(staging_dir_of(&temp.to_string_lossy()), None);
        // not an unrelated folder in it
        assert_eq!(staging_dir_of(&temp.join("something-else").to_string_lossy()), None);
        // not the same NAME somewhere else (that would have deleted a real collection)
        assert_eq!(
            staging_dir_of(&format!(r"D:\Collection\{STAGING_PREFIX}12345\Nora")),
            None,
            "the name alone is not enough; it has to sit in temp"
        );
        // not one nested deeper
        assert_eq!(
            staging_dir_of(&temp.join("sub").join(format!("{STAGING_PREFIX}9")).to_string_lossy()),
            None,
        );
    }

    /// second check: an unmanaged import's rewards may be inside the staging folder
    #[test]
    fn a_folder_that_still_holds_an_indexed_reward_is_not_disposable() {
        let base = std::env::temp_dir().join(format!("micoll_stage_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let conn = db::open(&base.join("t.db")).unwrap();
        conn.execute("INSERT INTO artists(name) VALUES('Nora')", []).unwrap();
        let aid: i64 = conn.query_row("SELECT id FROM artists", [], |r| r.get(0)).unwrap();
        conn.execute(
            "INSERT INTO periods(artist_id, label, folder_path) VALUES(?1, 'Misc', 'k1')",
            rusqlite::params![aid],
        )
        .unwrap();
        let pid: i64 = conn.query_row("SELECT id FROM periods", [], |r| r.get(0)).unwrap();

        let staged = r"C:\Temp\micoll-import-1";
        assert!(!db::any_reward_under(&conn, staged).unwrap(), "empty to begin with");

        conn.execute(
            "INSERT INTO rewards(period_id, title, folder_path) VALUES(?1, 'Pack', ?2)",
            rusqlite::params![pid, format!(r"{staged}\New reward")],
        )
        .unwrap();
        assert!(db::any_reward_under(&conn, staged).unwrap(), "a reward lives in there now");

        // a sibling with a similar name doesn't count
        assert!(
            !db::any_reward_under(&conn, r"C:\Temp\micoll-import-12").unwrap(),
            "prefix match must respect the separator"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// "where it came from" only works with one source folder
    #[test]
    fn a_drop_from_two_folders_has_no_source_folder() {
        use std::path::PathBuf;
        let a = PathBuf::from(r"D:\Downloads\a.jpg");
        let b = PathBuf::from(r"D:\Downloads\b.jpg");
        let elsewhere = PathBuf::from(r"E:\Pics\c.jpg");
        assert_eq!(
            common_parent(&[a.clone(), b]),
            Some(PathBuf::from(r"D:\Downloads")),
        );
        assert_eq!(common_parent(&[a, elsewhere]), None, "two folders, no answer");
        assert_eq!(common_parent(&[]), None);
    }

    /// An archive's unpacked size is known before it's unpacked, and a drive that's too
    /// full isn't filled half.
    #[test]
    fn an_archive_is_only_unpacked_where_it_fits() {
        let base = std::env::temp_dir().join(format!("micoll_unpackroom_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("cache")).unwrap();
        std::fs::create_dir_all(base.join("in/sub")).unwrap();
        std::fs::write(base.join("in/a.bin"), vec![0u8; 50_000]).unwrap();
        std::fs::write(base.join("in/sub/b.bin"), vec![1u8; 30_000]).unwrap();
        let zip_at = base.join("pack.zip");
        {
            use std::io::Write;
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_at).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            for (name, data) in [("a.bin", vec![0u8; 50_000]), ("sub/b.bin", vec![1u8; 30_000])] {
                z.start_file(name, o).unwrap();
                z.write_all(&data).unwrap();
            }
            z.finish().unwrap();
        }
        let seven_at = base.join("pack.7z");
        sevenz_rust::compress_to_path(base.join("in"), &seven_at).unwrap();
        for at in [&zip_at, &seven_at] {
            // (packed they're tiny)
            assert!(std::fs::metadata(at).unwrap().len() < 10_000);
            assert_eq!(unpacked_sizes(at).iter().sum::<u64>(), 80_000, "{}", at.display());
            let cache = base.join("cache");
            let free = |n: u64| space::FAKE.with(|f| *f.borrow_mut() = Some((cache.clone(), n)));
            free(space::KEEP_FREE + 79_999);
            let err = extract_archive_blocking(&cache, &at.to_string_lossy(), None).unwrap_err();
            assert!(err.starts_with("Not enough space on "), "{err}");
            assert!(!cache.join("extracted").exists(), "nothing was started");
            free(space::KEEP_FREE + 80_000);
            let dir = extract_archive_blocking(&cache, &at.to_string_lossy(), None).unwrap();
            assert!(std::path::Path::new(&dir).exists());
            std::fs::remove_dir_all(cache.join("extracted")).unwrap();
        }
        // no archive at all: says nothing here
        assert!(unpacked_sizes(&base.join("in/a.bin")).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// staging next to the source MOVES the files, and if one fails nothing changes
    #[test]
    fn staging_beside_the_source_moves_everything_or_puts_it_all_back() {
        let base = std::env::temp_dir().join(format!("micoll_beside_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("Downloads");
        std::fs::create_dir_all(&src).unwrap();
        let (a, b) = (src.join("a.jpg"), src.join("b.jpg"));
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();

        let dir = stage_beside_source(&src, "New reward", &[a.clone(), b.clone()]).unwrap();
        assert_eq!(dir, src.join("New reward"));
        assert_eq!(std::fs::read(dir.join("a.jpg")).unwrap(), b"a");
        assert_eq!(std::fs::read(dir.join("b.jpg")).unwrap(), b"b");
        assert!(!a.exists() && !b.exists(), "moved, not copied — exactly one copy exists");

        // one file is gone: the other goes back
        let c = src.join("c.jpg");
        std::fs::write(&c, b"c").unwrap();
        let ghost = src.join("never-existed.jpg");
        assert!(stage_beside_source(&src, "Another", &[c.clone(), ghost]).is_none());
        assert_eq!(std::fs::read(&c).unwrap(), b"c", "the moved file was put back");
        assert!(!src.join("Another").exists(), "and the half-made folder is gone");

        let _ = std::fs::remove_dir_all(&base);
    }

    /// the 50 MB cover case: now it comes out small as JPEG
    #[test]
    fn a_cover_crop_is_cover_sized() {
        // noise, flat color would compress to nothing
        let mut seed = 7u32;
        let big = image::RgbaImage::from_fn(4000, 6000, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let b = seed.to_le_bytes();
            image::Rgba([b[0], b[1], b[2], 255])
        });
        let (bytes, ext) = encode_cover(big).unwrap();
        assert_eq!(ext, "jpg", "an opaque crop is a JPEG");
        let back = image::load_from_memory(&bytes).unwrap();
        assert_eq!(back.height(), COVER_MAX_EDGE, "long edge capped");
        assert_eq!(back.width(), COVER_MAX_EDGE * 4 / 6, "aspect kept");

        // small crops aren't enlarged
        let small = image::RgbaImage::from_pixel(300, 200, image::Rgba([9, 9, 9, 255]));
        let back = image::load_from_memory(&encode_cover(small).unwrap().0).unwrap();
        assert_eq!((back.width(), back.height()), (300, 200));

        // a transparent crop stays transparent
        let clear = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
        assert_eq!(encode_cover(clear).unwrap().1, "png");
    }

    /// only the exact crop tool names count
    #[test]
    fn only_the_crop_tools_own_names_are_crops() {
        for yes in ["_cover_1727000000000.png", "_cover_1727000000000_2.png", "_cover_5.PNG"] {
            assert!(is_legacy_cover_crop(yes), "{yes}");
        }
        for no in [
            "_cover.jpg",            // a template's cover, not a crop
            "_cover.png",
            "my_cover_1.png",        // a creator's own file
            "_cover_final.png",
            "_cover_123.jpg",        // the crop tool never wrote JPEG
            "_cover_123_.png",
            "_cover__1.png",
            "_cover_.png",
            "cover_123.png",
            "01.png",
        ] {
            assert!(!is_legacy_cover_crop(no), "{no}");
        }
    }

    /// the migration only takes crops, and used ones are re-pointed first
    #[test]
    fn the_migration_moves_crops_and_only_crops() {
        let base = std::env::temp_dir().join(format!("micoll_cmig_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let pack = base.join("coll").join("Nora").join("Pack");
        std::fs::create_dir_all(&pack).unwrap();
        let used = pack.join("_cover_123.png");
        image::RgbaImage::from_pixel(3000, 1000, image::Rgba([200, 40, 40, 255]))
            .save(&used)
            .unwrap();
        let stale = pack.join("_cover_456_2.png");
        let keep = ["01.jpg", "_cover.jpg", "my_cover_1.png", "_cover_final.png"];
        std::fs::write(&stale, b"old crop").unwrap();
        for k in keep {
            std::fs::write(pack.join(k), b"not ours").unwrap();
        }

        let db: db::Db = std::sync::Mutex::new(db::open(&base.join("t.db")).unwrap());
        let gone = pack.join("_cover_999.png"); // on a disk that isn't here
        {
            let conn = db.lock().unwrap();
            conn.execute(
                "INSERT INTO artists(name, preview_image) VALUES('Nora', ?1)",
                rusqlite::params![gone.to_string_lossy()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO periods(artist_id, label, folder_path, preview_image) VALUES(1, 'Misc', 'k', ?1)",
                rusqlite::params![used.to_string_lossy()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO rewards(period_id, title, folder_path, cover_image, cover_custom) VALUES(1, 'Pack', ?1, ?2, 1)",
                rusqlite::params![pack.to_string_lossy(), used.to_string_lossy()],
            )
            .unwrap();
        }

        let covers = base.join("covers");
        let out = migrate_cover_crops_in(
            &db,
            &[base.join("coll")],
            &covers,
            None,
            false,
            &|p| std::fs::remove_file(p).map_err(|e| e.to_string()),
        )
        .unwrap();
        assert_eq!((out.moved, out.binned, out.deferred), (1, 1, 1), "{:?}", out.errors);

        assert!(!used.exists() && !stale.exists(), "both crops are out of the folder");
        for k in keep {
            assert!(pack.join(k).is_file(), "{k} is not a crop and stays");
        }

        let conn = db.lock().unwrap();
        let cover: String = conn.query_row("SELECT cover_image FROM rewards", [], |r| r.get(0)).unwrap();
        let month: String = conn.query_row("SELECT preview_image FROM periods", [], |r| r.get(0)).unwrap();
        let artist: String = conn.query_row("SELECT preview_image FROM artists", [], |r| r.get(0)).unwrap();
        assert_eq!(cover, month, "both uses of the crop follow it");
        assert!(cover.starts_with(&*covers.to_string_lossy()), "{cover}");
        let img = image::open(&cover).unwrap();
        assert_eq!((img.width(), img.height()), (2048, 683), "and it is cover-sized now");
        assert_eq!(artist, gone.to_string_lossy(), "an unreachable one waits, untouched");
        drop(conn);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// unused crops go, used ones and non-crops stay
    #[test]
    fn only_unreferenced_crops_are_swept() {
        let base = std::env::temp_dir().join(format!("micoll_covers_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("covers");
        std::fs::create_dir_all(&dir).unwrap();
        let conn = db::open(&base.join("t.db")).unwrap();

        let used = dir.join("cover_1.jpg");
        let orphan = dir.join("cover_2.jpg");
        let foreign = dir.join("keep-me.txt");
        for f in [&used, &orphan, &foreign] {
            std::fs::write(f, b"x").unwrap();
        }
        conn.execute("INSERT INTO artists(name, preview_image) VALUES('Nora', ?1)",
                     rusqlite::params![used.to_string_lossy()])
            .unwrap();

        sweep_orphan_covers(&conn, &dir);
        assert!(used.is_file(), "a creator still shows it");
        assert!(!orphan.exists(), "nothing shows this one");
        assert!(foreign.is_file(), "not a crop, not ours");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// the registry tells our folders apart from the user's
    #[test]
    fn only_a_folder_we_made_can_be_taken_back() {
        let base = std::env::temp_dir().join(format!("micoll_reg_{}", std::process::id()));
        let mine = base.join("New reward");
        let theirs = base.join("A folder they dropped");
        remember_staged(&mine, Staged::MovedFiles);

        assert_eq!(staged_here(&mine).map(|(_, k)| k), Some(Staged::MovedFiles));
        assert_eq!(
            staged_here(&mine.join("inner")).map(|(d, _)| d),
            Some(mine.clone()),
            "a path inside it resolves to the folder we made — an archive's import \
             path can sit a level down"
        );
        assert!(staged_here(&theirs).is_none(), "a folder they dropped is never ours");
        assert!(staged_here(&base).is_none(), "and neither is the folder above ours");

        forget_staged(&mine);
        assert!(staged_here(&mine).is_none(), "committed or undone, the door closes");
    }

    /// cancelling puts the user's folder back like before
    #[test]
    fn cancelling_puts_the_files_back_where_they_came_from() {
        let base = std::env::temp_dir().join(format!("micoll_undo_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("Downloads");
        std::fs::create_dir_all(&src).unwrap();
        let (a, b) = (src.join("a.jpg"), src.join("b.jpg"));
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();

        let dir = stage_beside_source(&src, "New reward", &[a.clone(), b.clone()]).unwrap();
        assert!(!a.exists(), "staged: the files moved into the reward folder");

        undo_staged(&dir, Staged::MovedFiles);
        assert_eq!(std::fs::read(&a).unwrap(), b"a", "back where it came from");
        assert_eq!(std::fs::read(&b).unwrap(), b"b");
        assert!(!dir.exists(), "and the folder we made is gone again");

        // anything not from us keeps the folder
        let dir = stage_beside_source(&src, "Another", &[a.clone()]).unwrap();
        std::fs::create_dir(dir.join("they put this here")).unwrap();
        undo_staged(&dir, Staged::MovedFiles);
        assert_eq!(std::fs::read(&a).unwrap(), b"a", "our file still went back");
        assert!(dir.is_dir(), "but the folder stays — it still holds something");

        // an unpacked archive folder just goes, the archive stays
        let zip = src.join("pack.zip");
        std::fs::write(&zip, b"PK").unwrap();
        let unpacked = src.join("pack");
        std::fs::create_dir(&unpacked).unwrap();
        std::fs::write(unpacked.join("01.jpg"), b"x").unwrap();
        undo_staged(&unpacked, Staged::Unpacked);
        assert!(!unpacked.exists(), "the extracted folder is gone");
        assert!(zip.is_file(), "the archive is exactly where it was");

        let _ = std::fs::remove_dir_all(&base);
    }

    /// the sweep deletes, respects the age, and never takes a folder with an indexed reward
    #[test]
    fn the_startup_sweep_takes_old_staging_folders_and_nothing_else() {
        use std::time::Duration;
        let base = std::env::temp_dir().join(format!("micoll_sweep_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let fake_temp = base.join("temp");
        std::fs::create_dir_all(&fake_temp).unwrap();
        let conn = db::open(&base.join("t.db")).unwrap();

        let stale = fake_temp.join(format!("{STAGING_PREFIX}1"));
        let occupied = fake_temp.join(format!("{STAGING_PREFIX}2"));
        let foreign = fake_temp.join("something-else");
        for d in [&stale, &occupied, &foreign] {
            std::fs::create_dir_all(d.join("New reward")).unwrap();
            std::fs::write(d.join("New reward").join("a.jpg"), b"x").unwrap();
        }

        // occupied = an unmanaged import, its reward is indexed there
        conn.execute("INSERT INTO artists(name) VALUES('Nora')", []).unwrap();
        let aid: i64 = conn.query_row("SELECT id FROM artists", [], |r| r.get(0)).unwrap();
        conn.execute(
            "INSERT INTO periods(artist_id, label, folder_path) VALUES(?1, 'Misc', 'k1')",
            rusqlite::params![aid],
        )
        .unwrap();
        let pid: i64 = conn.query_row("SELECT id FROM periods", [], |r| r.get(0)).unwrap();
        conn.execute(
            "INSERT INTO rewards(period_id, title, folder_path) VALUES(?1, 'Pack', ?2)",
            rusqlite::params![pid, occupied.join("New reward").to_string_lossy()],
        )
        .unwrap();

        // all just made, a one-day threshold takes nothing
        sweep_staging_folders(&conn, &fake_temp, Duration::from_secs(24 * 60 * 60));
        assert!(stale.is_dir(), "a fresh staging folder is left alone");

        // threshold 0: only the other two checks protect them now
        sweep_staging_folders(&conn, &fake_temp, Duration::ZERO);
        assert!(!stale.exists(), "the leftover folder is gone");
        assert!(occupied.is_dir(), "not one that still holds an indexed reward");
        assert!(foreign.is_dir(), "and never a folder that isn't ours");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn unpack_sweep_only_removes_runs_without_any_file() {
        use std::time::Duration;
        let base = std::env::temp_dir().join(format!("micoll_unpack_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("extracted");
        // run a: only empty folders left -> goes
        std::fs::create_dir_all(root.join("a/Set/sub")).unwrap();
        // run b: one file deep inside -> stays, the file untouched
        std::fs::create_dir_all(root.join("b/Set/sub")).unwrap();
        std::fs::write(root.join("b/Set/sub/keep.png"), b"x").unwrap();
        // run c: empty, but a reward points into it -> stays
        std::fs::create_dir_all(root.join("c/Set")).unwrap();
        let conn = db::open(&base.join("t.db")).unwrap();
        conn.execute("INSERT INTO artists(name) VALUES('Nora')", []).unwrap();
        let aid: i64 = conn.query_row("SELECT id FROM artists", [], |r| r.get(0)).unwrap();
        conn.execute(
            "INSERT INTO periods(artist_id, label, folder_path) VALUES(?1, 'Misc', 'k1')",
            rusqlite::params![aid],
        )
        .unwrap();
        let pid: i64 = conn.query_row("SELECT id FROM periods", [], |r| r.get(0)).unwrap();
        conn.execute(
            "INSERT INTO rewards(period_id, title, folder_path) VALUES(?1, 'Set', ?2)",
            rusqlite::params![pid, root.join("c/Set").to_string_lossy()],
        )
        .unwrap();

        // all just made, a one-day threshold takes nothing
        assert_eq!(sweep_empty_unpacked(&conn, &root, Duration::from_secs(24 * 60 * 60)), 0);
        assert!(root.join("a").is_dir());

        assert_eq!(sweep_empty_unpacked(&conn, &root, Duration::ZERO), 1);
        assert!(!root.join("a").exists(), "only empty folders: gone");
        assert_eq!(std::fs::read(root.join("b/Set/sub/keep.png")).unwrap(), b"x", "a file keeps its run");
        assert!(root.join("c/Set").is_dir(), "a reward still points there");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// paste day = day zero, a 30-day key works through day 30
    #[test]
    fn a_trial_runs_through_its_last_day() {
        let start = 20_000; // any day
        let (last, over) = trial_window(start, 30, start);
        assert_eq!(last, 20_030);
        assert!(!over, "the day it is pasted is inside the window");
        assert!(!trial_window(start, 30, 20_030).1, "the last day still counts");
        assert!(trial_window(start, 30, 20_031).1, "the day after does not");
        // a key pasted and opened months later
        assert!(trial_window(start, 30, start + 400).1);
        // the clock going backwards can't make it expire
        assert!(!trial_window(start, 30, start - 5).1);
    }

    use super::*;

    /// the auto-backup flag is read read-only before the DB opens:
    /// on when not set, off only for "false", on without a database
    #[test]
    fn auto_backup_flag_is_read_without_disturbing_the_database() {
        let base = std::env::temp_dir().join(format!("micoll-autobk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let file = base.join("micoll.db");

        assert!(auto_backup_enabled(&file), "no database yet → the snapshot still runs");

        {
            let conn = db::open(&file).unwrap();
            assert!(auto_backup_enabled(&file), "unset → on");
            db::set_setting(&conn, AUTO_BACKUP_KEY, "false").unwrap();
            db::checkpoint(&conn);
        }
        assert!(!auto_backup_enabled(&file), "explicitly off");

        {
            let conn = db::open(&file).unwrap();
            db::set_setting(&conn, AUTO_BACKUP_KEY, "true").unwrap();
            db::checkpoint(&conn);
        }
        assert!(auto_backup_enabled(&file), "back on");

        let _ = std::fs::remove_dir_all(&base);
    }

    /// taking over the installed library copies the extras (with subfolders), not the
    /// database files and not the other copy's backups
    #[test]
    fn adopting_copies_the_extras_but_not_the_database_or_backups() {
        let base = std::env::temp_dir().join(format!("micoll-portable-{}", std::process::id()));
        let installed = base.join("appdata");
        let portable = base.join("beside-exe").join("data");
        std::fs::create_dir_all(installed.join("templates")).unwrap();
        std::fs::create_dir_all(installed.join("versions").join("nested")).unwrap();
        std::fs::create_dir_all(installed.join("backups")).unwrap();
        std::fs::create_dir_all(&portable).unwrap();
        std::fs::write(installed.join("micoll.db"), b"library").unwrap();
        std::fs::write(installed.join("micoll.db-wal"), b"wal").unwrap();
        std::fs::write(installed.join("templates").join("a.micoll.json"), b"{}").unwrap();
        std::fs::write(installed.join("versions").join("nested").join("v1.png"), b"px").unwrap();
        std::fs::write(installed.join("backups").join("old.db"), b"old").unwrap();
        // the portable copy already has its own empty database
        std::fs::write(portable.join("micoll.db"), b"mine").unwrap();

        copy_data_extras(&installed, &portable);

        assert!(portable.join("templates").join("a.micoll.json").is_file());
        assert!(portable.join("versions").join("nested").join("v1.png").is_file());
        // the database is swapped elsewhere, the other copy's WAL must not land here
        assert_eq!(std::fs::read(portable.join("micoll.db")).unwrap(), b"mine");
        assert!(!portable.join("micoll.db-wal").exists());
        // the other copy's backups stay theirs
        assert!(!portable.join("backups").exists());
        // the source isn't changed
        assert!(installed.join("micoll.db").is_file());
        assert!(installed.join("templates").join("a.micoll.json").is_file());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Range parsing: open, bounded, suffix and invalid
    #[test]
    fn ranges_parse_and_reject_correctly() {
        // bytes=0- = the whole file (capped later)
        assert_eq!(parse_range("bytes=0-", 100), Some((0, 99)));
        assert_eq!(parse_range("bytes=10-19", 100), Some((10, 19)));
        // end is clamped to the file
        assert_eq!(parse_range("bytes=90-1000", 100), Some((90, 99)));
        // suffix = the LAST n bytes
        assert_eq!(parse_range("bytes=-10", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=-1000", 100), Some((0, 99)));
        // invalid
        assert_eq!(parse_range("bytes=100-", 100), None);
        assert_eq!(parse_range("bytes=5-2", 100), None);
        assert_eq!(parse_range("bytes=0-", 0), None);
        assert_eq!(parse_range("bytes=-0", 100), None);
        assert_eq!(parse_range("items=0-5", 100), None);
    }

    /// a Range response reads only its window
    #[test]
    fn range_windows_read_exact_slices() {
        let p = std::env::temp_dir().join(format!("micoll_rw_{}.bin", std::process::id()));
        let all: Vec<u8> = (0..=255u8).collect();
        std::fs::write(&p, &all).unwrap();

        assert_eq!(read_window(&p, 0, 16).unwrap(), &all[0..16]);
        assert_eq!(read_window(&p, 250, 6).unwrap(), &all[250..256]);
        assert!(read_window(&p, 250, 10).is_err()); // past EOF

        // bytes=0- on a big file stays capped
        let (start, end) = parse_range("bytes=0-", 500 * 1024 * 1024).unwrap();
        let end = end.min(start.saturating_add(RANGE_CHUNK - 1));
        assert_eq!((start, end), (0, RANGE_CHUNK - 1));

        let _ = std::fs::remove_file(&p);
    }

    /// shrink targets: keeps the ratio, never bigger, one rule at a time
    #[test]
    fn shrink_targets_keep_ratio_and_never_enlarge() {
        let none = ResizeSpec { pct: None, width: None, height: None };
        assert_eq!(shrink_target(380, 720, &none), None);

        // percent
        let half = ResizeSpec { pct: Some(50.0), width: None, height: None };
        assert_eq!(shrink_target(380, 720, &half), Some((190, 360)));
        let over = ResizeSpec { pct: Some(150.0), width: None, height: None };
        assert_eq!(shrink_target(380, 720, &over), None); // never enlarge

        // max width -> height follows
        let w300 = ResizeSpec { pct: None, width: Some(300), height: None };
        assert_eq!(shrink_target(380, 720, &w300), Some((300, 568)));
        assert_eq!(shrink_target(200, 100, &w300), None); // already smaller

        // max height -> width follows
        let h360 = ResizeSpec { pct: None, width: None, height: Some(360) };
        assert_eq!(shrink_target(380, 720, &h360), Some((190, 360)));
        assert_eq!(shrink_target(4000, 6000, &h360), Some((240, 360)));
    }

    /// MEGAcmd prints UTF-16LE with BOM on Windows, decode it and find the email
    #[test]
    fn mega_whoami_utf16_is_parsed() {
        // same byte layout as mega-whoami.bat prints
        let bytes: &[u8] = &[
            0xFF, 0xFE, 0x41, 0x00, 0x63, 0x00, 0x63, 0x00, 0x6F, 0x00, 0x75, 0x00, 0x6E, 0x00,
            0x74, 0x00, 0x20, 0x00, 0x65, 0x00, 0x2D, 0x00, 0x6D, 0x00, 0x61, 0x00, 0x69, 0x00,
            0x6C, 0x00, 0x3A, 0x00, 0x20, 0x00, 0x73, 0x00, 0x6F, 0x00, 0x6D, 0x00, 0x65, 0x00,
            0x6F, 0x00, 0x6E, 0x00, 0x65, 0x00, 0x40, 0x00, 0x65, 0x00, 0x78, 0x00, 0x61, 0x00,
            0x6D, 0x00, 0x70, 0x00, 0x6C, 0x00, 0x65, 0x00, 0x2E, 0x00, 0x63, 0x00, 0x6F, 0x00,
            0x6D, 0x00, 0x0D, 0x00, 0x0A, 0x00,
        ];
        let text = decode_cli(bytes);
        assert!(text.contains("Account e-mail:"), "decoded: {text:?}");
        assert_eq!(parse_mega_email(&text).as_deref(), Some("someone@example.com"));
    }

    /// Temp folder like a real download pack, so the test doesn't depend on live data.
    #[test]
    fn indexes_download_pack_shape() {
        let base = std::env::temp_dir().join(format!("micoll_idx_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let touch = |p: std::path::PathBuf| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        };
        // Pixelfox240_2026-02 / 2026-02 / <galleries> + Extra/<galleries>
        let month = base.join("Pixelfox240_2026-02").join("2026-02");
        touch(month.join("Juno - Starfall").join("01a.jpg"));
        touch(month.join("Juno - Starfall").join("00Step_by_Step").join("01.jpg"));
        touch(month.join("Aria - Skyline").join("01a.jpg"));
        touch(month.join("Extra").join("Lumi - Starfall").join("01a.jpg"));

        let conn = db::open(&base.join("t.db")).unwrap();
        let root = Root {
            id: 1,
            path: base.to_string_lossy().to_string(),
            label: Some("Test".into()),
            default_platform: Some("Patreon".into()),
        };
        indexer::scan_root(&conn, &root).unwrap();

        let lib = db::get_library(&conn).unwrap();
        let artist = lib.iter().find(|a| a.name == "Pixelfox240").expect("artist");
        let period = &artist.periods[0];
        assert_eq!(period.label, "2026-02");
        let titles: Vec<&str> = period.rewards.iter().map(|r| r.title.as_str()).collect();
        assert!(titles.contains(&"Aria - Skyline"), "got {:?}", titles);
        assert!(titles.contains(&"Juno - Starfall"));
        assert!(!titles.contains(&"Extra")); // "Extra" is a category, not a reward
        let extras: Vec<&str> = period
            .rewards
            .iter()
            .filter(|r| r.category.as_deref() == Some("Extra"))
            .map(|r| r.title.as_str())
            .collect();
        assert!(extras.contains(&"Lumi - Starfall"), "got {:?}", extras);

        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod version_format_tests {
    use super::*;

    fn img(alpha: u8) -> image::RgbaImage {
        image::RgbaImage::from_fn(64, 48, |x, y| image::Rgba([(x * 4) as u8, (y * 5) as u8, 90, if x == 3 && y == 3 { alpha } else { 255 }]))
    }

    #[test]
    fn a_version_of_a_jpeg_is_a_jpeg_unless_it_is_see_through() {
        let (b, ext) = encode_version(img(255), true).unwrap();
        assert_eq!((ext, image::guess_format(&b).unwrap()), ("jpg", image::ImageFormat::Jpeg));
        let back = image::load_from_memory(&b).unwrap().to_rgba8();
        assert_eq!(back.dimensions(), (64, 48));
        assert!(back.get_pixel(40, 20).0.iter().zip(img(255).get_pixel(40, 20).0).all(|(a, b)| a.abs_diff(b) < 8));
        // one pixel is enough: it would turn black
        let (b, ext) = encode_version(img(254), true).unwrap();
        assert_eq!((ext, image::guess_format(&b).unwrap()), ("png", image::ImageFormat::Png));
        assert_eq!(encode_version(img(255), false).unwrap().1, "png");
    }

    #[test]
    fn the_original_counts_by_what_it_is() {
        let dir = std::env::temp_dir().join(format!("micoll-jpeg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let jpeg = encode_version(img(255), true).unwrap().0;
        let png = encode_version(img(255), false).unwrap().0;
        let dek = crypto::generate_dek();
        let put = |n: &str, b: &[u8]| {
            let p = dir.join(n);
            std::fs::write(&p, b).unwrap();
            p.to_string_lossy().into_owned()
        };
        assert!(is_jpeg_file(&put("a.jpg", &jpeg), None));
        // the name doesn't decide
        assert!(!is_jpeg_file(&put("b.jpg", &png), None));
        assert!(is_jpeg_file(&put("c.png", &jpeg), None));
        // encrypted
        assert!(is_jpeg_file(&put("d.bin", &dek.encrypt_bytes(&jpeg)), Some(dek.raw())));
        assert!(!is_jpeg_file(&put("e.jpg", &dek.encrypt_bytes(&png)), Some(dek.raw())));
        // not there (its disk isn't connected): by its name
        assert!(is_jpeg_file(&dir.join("gone.JPEG").to_string_lossy(), None));
        assert!(!is_jpeg_file(&dir.join("gone.webp").to_string_lossy(), None));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod import_known_tests {
    use super::*;

    /// The same package under another folder name is found; other files aren't.
    #[test]
    fn a_package_under_another_folder_name_is_known() {
        let base = std::env::temp_dir().join(format!("micoll-known-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let lib = base.join("lib").join("Set A");
        let inc = base.join("in").join("Set A (copy)");
        let other = base.join("in").join("Other");
        for d in [&lib, &inc, &other] {
            std::fs::create_dir_all(d).unwrap();
        }
        for (n, size) in [("01.jpg", 10usize), ("02.jpg", 20), ("03.jpg", 30), ("04.jpg", 40), ("05.jpg", 50)] {
            std::fs::write(lib.join(n), vec![0u8; size]).unwrap();
            std::fs::write(inc.join(n), vec![1u8; size]).unwrap();
        }
        // same names, other sizes: a different set
        std::fs::write(other.join("01.jpg"), vec![0u8; 11]).unwrap();
        std::fs::write(other.join("02.jpg"), vec![0u8; 21]).unwrap();
        let mut by_name: FilesByName = std::collections::HashMap::new();
        for e in std::fs::read_dir(&lib).unwrap().flatten() {
            // 01: its size stored (as an encrypted copy would be), the rest looked up
            let name = e.file_name().to_string_lossy().to_lowercase();
            let stored = (name == "01.jpg").then_some(10 + crate::crypto::OVERHEAD);
            by_name.entry(name).or_default().push((7, e.path().to_string_lossy().into_owned(), stored));
        }
        let mut info = std::collections::HashMap::new();
        info.insert(7i64, ("Set A".to_string(), "Nora · Patreon · 2026-03".to_string()));
        let row = |folder: &std::path::Path, title: &str| indexer::ResolvedReward {
            artist: "Nora".into(),
            platform: None,
            year: None,
            month: None,
            number: None,
            category: None,
            title: title.into(),
            folder: folder.to_string_lossy().into_owned(),
            root: false,
            extra: false,
            tier: None,
            custom_year: None,
            custom_month: None,
        };
        let (found, learned) =
            known_imports(&[row(&inc, "Set A (copy)"), row(&other, "Other"), row(&lib, "Set A")], &by_name, &info);
        // only the copy: the other set differs, the library's own folder is a rescan
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].reward_id, found[0].matched, found[0].files), (7, 5, 5));
        // the four without a stored size were looked up, to be kept
        assert_eq!(learned.len(), 4);
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod sd_queue_size_tests {
    #[test]
    fn sizes_count_subfolders_and_nested_rewards_are_flagged() {
        let base = std::env::temp_dir().join(format!("micoll-sdq-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("Set").join("Bonus")).unwrap();
        std::fs::write(base.join("Set").join("a.jpg"), [0u8; 10]).unwrap();
        std::fs::write(base.join("Set").join("Bonus").join("b.jpg"), [0u8; 5]).unwrap();
        let row = |folder: std::path::PathBuf| crate::sd::QueuedReward {
            id: 0,
            artist_id: 0,
            period_id: 0,
            title: String::new(),
            artist: String::new(),
            platform: None,
            period: String::new(),
            mode: "move",
            bytes: 0,
            files: 0,
            nested: false,
            folder: folder.to_string_lossy().into_owned(),
        };
        let mut rows = vec![row(base.join("Set")), row(base.join("Set").join("Bonus"))];
        crate::sd::queued_sizes(&mut rows);
        assert_eq!((rows[0].bytes, rows[0].files, rows[0].nested), (15, 2, false));
        assert_eq!((rows[1].bytes, rows[1].files, rows[1].nested), (5, 1, true));
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod slideshow_stage_tests {
    #[test]
    fn pictures_from_several_folders_land_in_one() {
        let base = std::env::temp_dir().join(format!("micoll-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for (d, f) in [("A", "1.jpg"), ("B", "1.jpg")] {
            std::fs::create_dir_all(base.join(d)).unwrap();
            std::fs::write(base.join(d).join(f), d).unwrap();
        }
        let stage = base.join("stage");
        std::fs::create_dir_all(&stage).unwrap();
        std::fs::write(stage.join("old.jpg"), b"x").unwrap();
        let files = vec![
            base.join("A").join("1.jpg").to_string_lossy().into_owned(),
            base.join("B").join("1.jpg").to_string_lossy().into_owned(),
        ];
        let out = super::stage_slideshow(&stage, &files).unwrap();
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|p| std::path::Path::new(p).parent() == Some(stage.as_path())));
        assert_eq!(std::fs::read(&out[0]).unwrap(), b"A");
        assert_eq!(std::fs::read(&out[1]).unwrap(), b"B", "same names, both kept");
        assert!(!stage.join("old.jpg").exists(), "the last slideshow's pictures go");
        assert!(base.join("A").join("1.jpg").exists(), "the originals stay");
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod autostart_tests {
    use super::*;

    /// The Run entry round trip, under a name of its own (removed again right away).
    #[cfg(windows)]
    #[test]
    fn run_entry_round_trip() {
        let name = format!("MiColl test {}", std::process::id());
        let cmd = "\"C:\\Program Files\\MiColl\\micoll.exe\" --autostart";
        assert_eq!(read_run_value(&name), None);
        write_run_value(&name, Some(cmd)).unwrap();
        assert_eq!(read_run_value(&name).as_deref(), Some(cmd));
        write_run_value(&name, None).unwrap();
        assert_eq!(read_run_value(&name), None);
        // removing what isn't there
        write_run_value(&name, None).unwrap();
        assert!(autostart_command().unwrap().ends_with(" --autostart"));
    }
}

#[cfg(test)]
mod graveyard_tests {
    use super::{db, graveyard_move, indexer, relink_dir, sync_graveyard_from_disk};
    use std::path::Path;

    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }

    fn image_paths(conn: &rusqlite::Connection, artist: i64) -> Vec<String> {
        db::artist_own_image_paths(conn, artist).unwrap()
    }

    /// graveyard round trip on a real folder tree: in, rescan, out
    #[test]
    fn a_creator_moves_into_the_graveyard_folder_and_back() {
        // scanning changes the global platform list, take turns with the indexer tests
        let _list = indexer::tests::PLATFORM_LIST.lock().unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!("micoll_grave_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let coll = base.join("coll");
        let shelf = coll.join("MiColl");
        // "Aurora" and "Aurora Vale": without a separator the path update would move both
        touch(&shelf.join("Aurora").join("Patreon").join("2026").join("02").join("Set").join("a.jpg"));
        touch(&shelf.join("Aurora Vale").join("Patreon").join("2026").join("03").join("Set").join("b.jpg"));

        let conn = db::open(&base.join("t.db")).unwrap();
        db::set_setting(&conn, "managed_enabled", "true").unwrap();
        db::set_setting(&conn, "collection_root", &coll.to_string_lossy()).unwrap();
        let root = db::Root {
            id: 0,
            path: shelf.to_string_lossy().into_owned(),
            label: None,
            default_platform: None,
        };
        let scan = |conn: &rusqlite::Connection| {
            let plan = indexer::plan_root(conn, &root).unwrap();
            indexer::commit(conn, &plan, None).unwrap();
        };
        scan(&conn);
        let aurora = db::artist_id_by_name(&conn, "Aurora").unwrap().unwrap();
        let vale = db::artist_id_by_name(&conn, "Aurora Vale").unwrap().unwrap();
        let vale_before = image_paths(&conn, vale);

        // in: folder moves, paths follow, the neighbour stays
        let moved = graveyard_move(&conn, aurora, true).unwrap();
        let grave = shelf.join(indexer::GRAVEYARD_DIR);
        assert_eq!(moved.as_deref(), Some(grave.join("Aurora").to_string_lossy().as_ref()));
        assert!(!shelf.join("Aurora").exists());
        let paths = image_paths(&conn, aurora);
        assert_eq!(paths.len(), 1);
        assert!(paths[0].contains(indexer::GRAVEYARD_DIR), "{paths:?}");
        assert!(Path::new(&paths[0]).is_file(), "the stored path must point at the moved file");
        assert_eq!(image_paths(&conn, vale), vale_before, "Aurora Vale must not be re-pointed");

        // a rescan reads the graveyard as a shelf of creators and finds new files
        touch(&grave.join("Aurora").join("Patreon").join("2026").join("04").join("New").join("c.jpg"));
        scan(&conn);
        let names: Vec<String> = {
            let mut st = conn.prepare("SELECT name FROM artists ORDER BY name").unwrap();
            st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        let reward_owner: Vec<(String, String)> = {
            let mut st = conn
                .prepare(
                    "SELECT a.name, r.folder_path FROM rewards r JOIN periods p ON p.id = r.period_id
                       JOIN artists a ON a.id = p.artist_id ORDER BY r.folder_path",
                )
                .unwrap();
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap()
        };
        assert_eq!(names, vec!["Aurora".to_string(), "Aurora Vale".to_string()], "{reward_owner:?}");
        assert!(
            reward_owner.iter().all(|(a, f)| f.contains(&format!("\\{a}\\"))),
            "every reward must stay with the creator whose folder holds it: {reward_owner:?}"
        );
        assert!(
            db::artist_id_by_name(&conn, indexer::GRAVEYARD_DIR).unwrap().is_none(),
            "the graveyard folder must not become a creator"
        );
        assert_eq!(db::artist_id_by_name(&conn, "Aurora").unwrap(), Some(aurora));
        assert_eq!(
            image_paths(&conn, aurora).len(),
            2,
            "the new file is found, and the old one isn't doubled"
        );
        sync_graveyard_from_disk(&conn, &shelf).unwrap();
        let flag = |id: i64| -> i64 {
            conn.query_row("SELECT graveyard FROM artists WHERE id=?1", [id], |r| r.get(0)).unwrap()
        };
        assert_eq!((flag(aurora), flag(vale)), (1, 0));

        // out again, the empty graveyard folder is gone
        graveyard_move(&conn, aurora, false).unwrap();
        assert!(shelf.join("Aurora").is_dir());
        assert!(!grave.exists());
        let paths = image_paths(&conn, aurora);
        assert!(paths.iter().all(|p| Path::new(p).is_file() && !p.contains(indexer::GRAVEYARD_DIR)));
        assert_eq!(flag(aurora), 0);

        drop(conn);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// everything on the unplugged MiSD disk and the creator folder gone: "bring back"
    /// must still follow the creator into the graveyard and out
    #[test]
    fn offloaded_rewards_come_back_to_where_the_creator_lies() {
        let _list = indexer::tests::PLATFORM_LIST.lock().unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!("micoll_grave_sd_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let coll = base.join("coll");
        let shelf = coll.join("MiColl");
        let sd = base.join("sd");
        touch(&shelf.join("Aurora").join("Patreon").join("2026").join("02").join("Set").join("a.jpg"));
        touch(&shelf.join("Aurora Vale").join("Patreon").join("2026").join("03").join("Set").join("b.jpg"));

        let conn = db::open(&base.join("t.db")).unwrap();
        db::set_setting(&conn, "managed_enabled", "true").unwrap();
        db::set_setting(&conn, "collection_root", &coll.to_string_lossy()).unwrap();
        let root = db::Root {
            id: 0,
            path: shelf.to_string_lossy().into_owned(),
            label: None,
            default_platform: None,
        };
        let plan = indexer::plan_root(&conn, &root).unwrap();
        indexer::commit(&conn, &plan, None).unwrap();
        let aurora = db::artist_id_by_name(&conn, "Aurora").unwrap().unwrap();
        let vale = db::artist_id_by_name(&conn, "Aurora Vale").unwrap().unwrap();

        // offload both creators like MiSD does: files on the disk, old folder remembered
        std::fs::create_dir_all(&sd).unwrap();
        for name in ["Aurora", "Aurora Vale"] {
            let (from, to) = (shelf.join(name), sd.join(name));
            std::fs::rename(&from, &to).unwrap();
            let (from, to) = (from.to_string_lossy().into_owned(), to.to_string_lossy().into_owned());
            relink_dir(&conn, &from, &to).unwrap();
            conn.execute(
                "UPDATE rewards SET sd_volume = 'MiSD', \
                 sd_origin = ?1 || substr(folder_path, length(?2)+1) \
                 WHERE substr(folder_path,1,length(?2)+1) = ?2 || '\\'",
                rusqlite::params![from, to],
            )
            .unwrap();
        }
        let origins = |id: i64| -> Vec<String> {
            let mut st = conn
                .prepare(
                    "SELECT r.sd_origin FROM rewards r JOIN periods p ON p.id = r.period_id \
                     WHERE p.artist_id = ?1",
                )
                .unwrap();
            st.query_map([id], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        let vale_before = origins(vale);
        let grave = shelf.join(indexer::GRAVEYARD_DIR);
        let under = |dir: &Path, o: &str| o.starts_with(&format!("{}\\", dir.to_string_lossy()));

        assert_eq!(graveyard_move(&conn, aurora, true).unwrap(), None, "nothing to move");
        let o = origins(aurora);
        assert!(!o.is_empty() && o.iter().all(|o| under(&grave.join("Aurora"), o)), "{o:?}");
        assert!(o.iter().all(|o| o.ends_with("\\Patreon\\2026\\02\\Set")), "{o:?}");
        assert_eq!(origins(vale), vale_before, "Aurora Vale must not be re-pointed");

        graveyard_move(&conn, aurora, false).unwrap();
        let o = origins(aurora);
        assert!(o.iter().all(|o| under(&shelf.join("Aurora"), o)), "{o:?}");

        drop(conn);
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod bulk_version_tests {
    use super::*;
    use std::path::PathBuf;

    /// a file goes to the picture whose name is in its name, the longest name wins
    #[test]
    fn versions_are_matched_by_name() {
        let originals: Vec<String> = ["C:/r/1.jpg", "C:/r/10.jpg", "C:/r/Cover.png", "C:/r/2.jpg", "C:/r/a/Same.jpg", "C:/r/b/same.jpg"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let files: Vec<PathBuf> = ["1_edit.png", "10 clean.jpg", "10 clean v2.jpg", "COVER-nowm.webp", "notes.png", "same_fixed.jpg"]
            .iter()
            .map(|f| PathBuf::from(format!("C:/v/{f}")))
            .collect();
        let plan = plan_bulk_versions(&originals, &files);
        let got: Vec<(&str, Vec<&str>)> = plan
            .matches
            .iter()
            .map(|m| (m.orig_name.as_str(), m.files.iter().map(|f| f.rsplit('/').next().unwrap()).collect()))
            .collect();
        assert_eq!(
            got,
            [
                ("1.jpg", vec!["1_edit.png"]),
                ("10.jpg", vec!["10 clean.jpg", "10 clean v2.jpg"]),
                ("Cover.png", vec!["COVER-nowm.webp"]),
            ]
        );
        assert_eq!(plan.missing, ["2.jpg", "Same.jpg", "same.jpg"]);
        assert_eq!(plan.unused, ["notes.png"]);
        // two pictures called "same" in different folders: not guessed
        assert_eq!(plan.unclear, ["same_fixed.jpg"]);
    }
}
