//! Thumbnail cache.
//! Grids show small covers, so we make a small JPEG once and cache it, keyed by
//! path + mtime + size (edits make a new one). The viewer still loads originals.

use crate::crypto;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/* ---- generation gate --------------------------------------------------- */
// A fast scroll can ask for many thumbnails at once, each decodes a big image.
// So only a few are made at the same time (cached ones aren't limited).
// The newest request goes first, that's what's on screen now.
// The viewer's picture (priority) doesn't queue behind grid thumbnails: it has its own
// few slots on top, otherwise opening a big picture waited for a whole round of thumbs.

struct Gate {
    state: Mutex<GateState>,
    cv: Condvar,
    max: usize,
}

struct GateState {
    running: usize,
    /// priority jobs running (their own slots, not counted in `running`)
    prio_running: usize,
    /// tickets of the waiting threads, higher = asked later
    waiting: Vec<u64>,
    next: u64,
}

impl Gate {
    fn new(max: usize) -> Gate {
        Gate {
            state: Mutex::new(GateState { running: 0, prio_running: 0, waiting: Vec::new(), next: 0 }),
            cv: Condvar::new(),
            max,
        }
    }

    fn acquire(&self, prio: bool) -> GatePass<'_> {
        let mut s = self.state.lock().expect("thumb gate");
        if prio {
            while s.prio_running >= PRIO_SLOTS {
                s = self.cv.wait(s).expect("thumb gate");
            }
            s.prio_running += 1;
            return GatePass(self, true);
        }
        let ticket = s.next;
        s.next += 1;
        s.waiting.push(ticket);
        while s.running >= self.max || s.waiting.iter().max() != Some(&ticket) {
            s = self.cv.wait(s).expect("thumb gate");
        }
        s.waiting.retain(|&t| t != ticket);
        s.running += 1;
        // a slot may still be free for the next one
        self.cv.notify_all();
        GatePass(self, false)
    }
}

fn gate() -> &'static Gate {
    static G: OnceLock<Gate> = OnceLock::new();
    G.get_or_init(|| Gate::new(max_concurrent()))
}

/// Viewer pictures at the same time (the shown one + a preloaded neighbour).
const PRIO_SLOTS: usize = 2;

fn max_concurrent() -> usize {
    std::thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(2, 6))
        .unwrap_or(3)
}

/// A running job; the bool says which slots it took (priority or normal).
struct GatePass<'a>(&'a Gate, bool);
impl Drop for GatePass<'_> {
    fn drop(&mut self) {
        let mut s = self.0.state.lock().expect("thumb gate");
        if self.1 {
            s.prio_running -= 1;
        } else {
            s.running -= 1;
        }
        drop(s);
        self.0.cv.notify_all();
    }
}

/* ---- one job per file ---------------------------------------------------- */
// The same picture is often asked for twice at once (the viewer's frame and its
// preload). The second waits for the first and then reads the cache, instead of
// decoding the same big image again.

fn in_flight() -> &'static (Mutex<std::collections::HashSet<std::path::PathBuf>>, Condvar) {
    static F: OnceLock<(Mutex<std::collections::HashSet<std::path::PathBuf>>, Condvar)> = OnceLock::new();
    F.get_or_init(|| (Mutex::new(std::collections::HashSet::new()), Condvar::new()))
}

/// Holds a cache file as "being made" until dropped.
struct Making(std::path::PathBuf);
impl Making {
    /// Waits while another thread makes the same file, then claims it.
    fn claim(out: &Path) -> Making {
        let (set, cv) = in_flight();
        let mut s = set.lock().expect("thumb in-flight");
        while s.contains(out) {
            s = cv.wait(s).expect("thumb in-flight");
        }
        s.insert(out.to_path_buf());
        Making(out.to_path_buf())
    }
}
impl Drop for Making {
    fn drop(&mut self) {
        let (set, cv) = in_flight();
        set.lock().expect("thumb in-flight").remove(&self.0);
        cv.notify_all();
    }
}

fn cache_key(src: &str, mtime: u64, size: u32) -> String {
    let mut h = DefaultHasher::new();
    src.hash(&mut h);
    mtime.hash(&mut h);
    size.hash(&mut h);
    format!("{:016x}.jpg", h.finish())
}

/// Read a file, decrypting it if needed. key = session key (None if off/locked).
fn read_source(src: &str, key: Option<[u8; 32]>) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(src).map_err(|e| format!("read {src}: {e}"))?;
    if crypto::is_encrypted(&bytes) {
        let k = key.ok_or("locked: cannot decrypt this file")?;
        crypto::Dek::from_bytes(k).decrypt_bytes(&bytes)
    } else {
        Ok(bytes)
    }
}

/// Big enough that the viewer gets a reduced preview with "Optimize large images":
/// over 3000 px on the long side and over 6 MP. It used to need both sides over 3000,
/// so a 3000×4500 page (13.5 MP) was served full size and froze fast scrolling.
/// Same rule as OPTIMIZE in ImageViewer.tsx.
pub fn worth_a_preview(w: u32, h: u32) -> bool {
    w.max(h) > 3000 && u64::from(w) * u64::from(h) > 6_000_000
}

/// The viewer's preview size (previewUrl in tauri.ts asks for this edge).
const PREVIEW_EDGE: u32 = 2560;

/// The viewer's cached preview of `src`, if there is one. Thumbnails live in
/// <cache>/thumbs and previews in <cache>/previews, same file names.
fn cached_preview(cache_dir: &Path, src: &str, mtime: u64, key: Option<[u8; 32]>) -> Option<Vec<u8>> {
    if cache_dir.file_name()? != "thumbs" {
        return None;
    }
    let file = cache_dir.parent()?.join("previews").join(cache_key(src, mtime, PREVIEW_EDGE));
    let bytes = std::fs::read(file).ok()?;
    if crypto::is_encrypted(&bytes) {
        crypto::Dek::from_bytes(key?).decrypt_bytes(&bytes).ok()
    } else {
        Some(bytes)
    }
}

/// A JPEG decoded straight at the smallest of 1/1, 1/2, 1/4, 1/8 whose long side is still
/// at least `size` (the decoder skips the detail that would be averaged away anyway):
/// a 128 px thumbnail of a 6000×9000 picture only computes 1/64 of the pixels. None for
/// anything else (not a JPEG, CMYK, 16 bit), the normal decoder takes those.
fn decode_jpeg_at_least(bytes: &[u8], size: u32) -> Option<image::DynamicImage> {
    if !bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return None;
    }
    let mut dec = jpeg_decoder::Decoder::new(std::io::Cursor::new(bytes));
    dec.read_info().ok()?;
    let want = size.clamp(1, u32::from(u16::MAX)) as u16;
    dec.scale(want, want).ok()?;
    let pixels = dec.decode().ok()?;
    let info = dec.info()?;
    let (w, h) = (u32::from(info.width), u32::from(info.height));
    match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => {
            image::RgbImage::from_raw(w, h, pixels).map(image::DynamicImage::ImageRgb8)
        }
        jpeg_decoder::PixelFormat::L8 => {
            image::GrayImage::from_raw(w, h, pixels).map(image::DynamicImage::ImageLuma8)
        }
        _ => None,
    }
}

/// Shrink to fit size × size (keeps the ratio). Big ones are first averaged down by a
/// whole factor (k × k pixels into one), then `thumbnail` does the rest: about 2× faster
/// for a 2560 preview of a 6000×9000 picture and 5× for a small thumbnail.
fn shrink_rgb(img: image::DynamicImage, size: u32) -> image::RgbImage {
    let rgb = img.into_rgb8();
    let k = rgb.width().max(rgb.height()) / size.max(1);
    let pre = if k >= 2 { box_down(&rgb, k) } else { rgb };
    image::DynamicImage::ImageRgb8(pre).thumbnail(size, size).into_rgb8()
}

/// Average every k × k block into one pixel (the edge rest that doesn't fill a block is
/// dropped, at most k-1 px of a picture thousands of px wide).
fn box_down(src: &image::RgbImage, k: u32) -> image::RgbImage {
    let (w, h) = ((src.width() / k).max(1), (src.height() / k).max(1));
    let k = k as usize;
    let sw = src.width() as usize;
    let raw = src.as_raw();
    let mut out = vec![0u8; w as usize * h as usize * 3];
    let mut acc = vec![0u32; w as usize * 3];
    let div = (k * k) as u32;
    for y in 0..h as usize {
        acc.iter_mut().for_each(|a| *a = 0);
        for dy in 0..k {
            let row = &raw[(y * k + dy) * sw * 3..];
            for x in 0..w as usize {
                let base = x * k * 3;
                let a = &mut acc[x * 3..x * 3 + 3];
                for dx in 0..k {
                    let p = base + dx * 3;
                    a[0] += u32::from(row[p]);
                    a[1] += u32::from(row[p + 1]);
                    a[2] += u32::from(row[p + 2]);
                }
            }
        }
        let o = &mut out[y * w as usize * 3..(y + 1) * w as usize * 3];
        for (o, a) in o.iter_mut().zip(&acc) {
            *o = (a / div) as u8;
        }
    }
    image::RgbImage::from_raw(w, h, out).expect("box_down buffer size")
}

/// Make (or reuse) a thumbnail, returns the JPEG bytes.
/// The disk cache is encrypted when encryption is on.
pub fn thumb_jpeg(cache_dir: &Path, src: &str, size: u32, key: Option<[u8; 32]>) -> Result<Vec<u8>, String> {
    make_jpeg(cache_dir, src, size, key, false)
}

/// Same as thumb_jpeg for the picture the viewer shows: doesn't wait behind thumbnails.
pub fn preview_jpeg(cache_dir: &Path, src: &str, size: u32, key: Option<[u8; 32]>) -> Result<Vec<u8>, String> {
    make_jpeg(cache_dir, src, size, key, true)
}

fn make_jpeg(cache_dir: &Path, src: &str, size: u32, key: Option<[u8; 32]>, prio: bool) -> Result<Vec<u8>, String> {
    let meta = match std::fs::metadata(src) {
        Ok(m) => m,
        Err(e) => {
            // source not reachable (e.g. on an unplugged MiSD disk): use the saved MiSD
            // preview,
            // otherwise the tile shows its gradient
            return sd_preview_jpeg(cache_dir, src, key).ok_or_else(|| format!("stat {src}: {e}"));
        }
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    let out = cache_dir.join(cache_key(src, mtime, size));
    let read_cache = || -> Option<Vec<u8>> {
        let cached = std::fs::read(&out).ok()?;
        if crypto::is_encrypted(&cached) {
            // encrypted cache but no key -> make it again
            crypto::Dek::from_bytes(key?).decrypt_bytes(&cached).ok()
        } else {
            Some(cached)
        }
    };
    if let Some(cached) = read_cache() {
        mark_used(&out);
        return Ok(cached);
    }

    // not cached -> decode. Wait while someone else makes the same file, then for a
    // slot, then check the cache again (it may have been made while we waited)
    let _making = Making::claim(&out);
    if let Some(cached) = read_cache() {
        return Ok(cached);
    }
    let _pass = gate().acquire(prio);
    if let Some(cached) = read_cache() {
        return Ok(cached);
    }

    // a small thumbnail of a big picture the viewer already made a preview of: shrink
    // the preview (about 2560 px) instead of decoding the whole original again
    let preview = if size <= PREVIEW_EDGE / 2 { cached_preview(cache_dir, src, mtime, key) } else { None };
    let src_bytes = match preview {
        Some(b) => b,
        None => read_source(src, key)?,
    };
    // JPEGs come out of the decoder already at 1/2, 1/4 or 1/8 size when that's enough
    let img = match decode_jpeg_at_least(&src_bytes, size) {
        Some(img) => img,
        None => image::load_from_memory(&src_bytes).map_err(|e| format!("decode {src}: {e}"))?,
    };
    // keeps the ratio, JPEG has no alpha
    let thumb = shrink_rgb(img, size);
    let mut jpeg = Vec::new();
    image::DynamicImage::ImageRgb8(thumb)
        .write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
        .map_err(|e| format!("encode thumb: {e}"))?;

    // write the cache (encrypted with a key)
    let to_cache = match key {
        Some(k) => crypto::Dek::from_bytes(k).encrypt_bytes(&jpeg),
        None => jpeg.clone(),
    };
    if std::fs::write(&out, &to_cache).is_ok() {
        note_written(cache_dir, to_cache.len() as u64);
    }
    Ok(jpeg)
}

/* ---- subject masks and depth (the viewer's holo) ----------------------------------- */

/// What a mask says about its picture, first letter of its file name.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MaskKind {
    Subject,
    Depth,
    /// not a mask: the holo at rest, as a JPEG (`ratio` = which foil, how strong)
    Still,
}

/// Where a mask of `src` is kept: in the previews cache, so the same limit goes for it.
/// `ratio` = width * 1000 / height of the picture as it's shown.
fn mask_file(cache_dir: &Path, kind: MaskKind, src: &str, ratio: u32) -> Result<PathBuf, String> {
    let mtime = std::fs::metadata(src)
        .map_err(|e| format!("stat {src}: {e}"))?
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let letter = match kind {
        MaskKind::Subject => 'm',
        MaskKind::Depth => 'd',
        MaskKind::Still => 's',
    };
    Ok(cache_dir.join(format!("{letter}{}", cache_key(src, mtime, ratio)).replace(".jpg", ".png")))
}

/// The kept mask (PNG), None when it isn't made yet or can't be read (locked).
pub fn cached_mask(
    cache_dir: &Path,
    kind: MaskKind,
    src: &str,
    ratio: u32,
    key: Option<[u8; 32]>,
) -> Result<Option<Vec<u8>>, String> {
    let file = mask_file(cache_dir, kind, src, ratio)?;
    let Ok(cached) = std::fs::read(&file) else { return Ok(None) };
    mark_used(&file);
    if !crypto::is_encrypted(&cached) {
        return Ok(Some(cached));
    }
    Ok(key.and_then(|k| crypto::Dek::from_bytes(k).decrypt_bytes(&cached).ok()))
}

/// Keep a mask (encrypted with a key), returns it as PNG.
pub fn keep_mask(
    cache_dir: &Path,
    kind: MaskKind,
    src: &str,
    ratio: u32,
    key: Option<[u8; 32]>,
    mask: image::GrayImage,
) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    image::DynamicImage::ImageLuma8(mask)
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| format!("encode mask: {e}"))?;
    keep_bytes(cache_dir, kind, src, ratio, key, &png)?;
    Ok(png)
}

/// Keep a finished file next to the masks (encrypted with a key).
pub fn keep_bytes(
    cache_dir: &Path,
    kind: MaskKind,
    src: &str,
    ratio: u32,
    key: Option<[u8; 32]>,
    bytes: &[u8],
) -> Result<(), String> {
    let to_cache = match key {
        Some(k) => crypto::Dek::from_bytes(k).encrypt_bytes(bytes),
        None => bytes.to_vec(),
    };
    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    if std::fs::write(mask_file(cache_dir, kind, src, ratio)?, &to_cache).is_ok() {
        note_written(cache_dir, to_cache.len() as u64);
    }
    Ok(())
}

/* ---- animated covers ---------------------------------------------------- */
// The webview decodes a GIF at full size on every frame, even in a small tile.
// So we also cache a small re-encoded version of the animation.

/// Max size of an animated cover (covers are 150-400px wide).
const GIF_MAX_EDGE: u32 = 512;

/// Max frames (the encoder writes full frames, long GIFs would get huge).
const GIF_MAX_FRAMES: usize = 150;

/// Re-encode src as a GIF that fits size x size, cached like a thumbnail.
/// Ok(None) = not worth it (already small or no frames), then the original is used.
pub fn gif_thumb(
    cache_dir: &Path,
    src: &str,
    size: u32,
    key: Option<[u8; 32]>,
) -> Result<Option<Vec<u8>>, String> {
    let size = size.clamp(64, GIF_MAX_EDGE);
    let meta = std::fs::metadata(src).map_err(|e| format!("stat {src}: {e}"))?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    let out_path = cache_dir.join(gif_cache_key(src, mtime, size));
    let read_cache = || -> Option<Vec<u8>> {
        let cached = std::fs::read(&out_path).ok()?;
        if crypto::is_encrypted(&cached) {
            crypto::Dek::from_bytes(key?).decrypt_bytes(&cached).ok()
        } else {
            Some(cached)
        }
    };
    if let Some(cached) = read_cache() {
        mark_used(&out_path);
        return Ok(Some(cached));
    }

    // cheap check from the header first
    if let Some((w, h)) = dimensions(src, key) {
        // already close to the target size, re-encoding would only lose quality
        if w * 4 <= size * 5 && h * 4 <= size * 5 {
            return Ok(None);
        }
    }

    // the heaviest thing here, so it uses the same gate (and checks the cache again)
    let _pass = gate().acquire(false);
    if let Some(cached) = read_cache() {
        return Ok(Some(cached));
    }

    let src_bytes = read_source(src, key)?;
    let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(src_bytes))
        .map_err(|e| format!("decode {src}: {e}"))?;

    let mut out: Vec<u8> = Vec::new();
    let mut frames = 0usize;
    {
        // speed 10 of 30, the best quality is wasted at this size
        let mut enc = image::codecs::gif::GifEncoder::new_with_speed(&mut out, 10);
        enc.set_repeat(image::codecs::gif::Repeat::Infinite)
            .map_err(|e| format!("encode gif: {e}"))?;
        // frame by frame, holding all frames would use a lot of memory
        for frame in image::AnimationDecoder::into_frames(decoder) {
            let frame = frame.map_err(|e| format!("decode {src}: {e}"))?;
            let delay = frame.delay();
            let buf = frame.into_buffer();
            let (w, h) = fit_within(buf.width(), buf.height(), size);
            let small = image::imageops::thumbnail(&buf, w, h);
            enc.encode_frame(image::Frame::from_parts(small, 0, 0, delay))
                .map_err(|e| format!("encode gif: {e}"))?;
            frames += 1;
            if frames >= GIF_MAX_FRAMES {
                break;
            }
        }
    }
    if frames == 0 {
        return Ok(None);
    }

    let to_cache = match key {
        Some(k) => crypto::Dek::from_bytes(k).encrypt_bytes(&out),
        None => out.clone(),
    };
    if std::fs::write(&out_path, &to_cache).is_ok() {
        note_written(cache_dir, to_cache.len() as u64);
    }
    Ok(Some(out))
}

/// longest edge = edge, keeps the ratio, never bigger
fn fit_within(w: u32, h: u32, edge: u32) -> (u32, u32) {
    let long = w.max(h).max(1);
    if long <= edge {
        return (w.max(1), h.max(1));
    }
    let scale = edge as f64 / long as f64;
    (
        ((w as f64 * scale).round() as u32).max(1),
        ((h as f64 * scale).round() as u32).max(1),
    )
}

fn gif_cache_key(src: &str, mtime: u64, size: u32) -> String {
    let mut h = DefaultHasher::new();
    src.hash(&mut h);
    mtime.hash(&mut h);
    size.hash(&mut h);
    // different key than the still cache
    "animated".hash(&mut h);
    format!("{:016x}.gif", h.finish())
}

/* ---- size limit --------------------------------------------------------- */
// The thumbnails (<cache>/thumbs) and the viewer previews (<cache>/previews) can all be
// made again, so they get a size limit (Settings > Performance). Over it, the files
// used longest ago go first. "Used" = the file's mtime: a cache hit moves it to now
// (at most once a day per file, so scrolling a grid doesn't write all the time).
// The MiSD previews in <cache>/thumbs/sd are NOT part of it: their originals may be on
// an unplugged disk, they couldn't be made again.

/// The limit in bytes, 0 = unlimited. Set from the setting at startup.
static LIMIT: AtomicU64 = AtomicU64::new(0);
/// Bytes written since the last trim.
static WRITTEN: AtomicU64 = AtomicU64::new(0);
/// A trim is running (in the background).
static TRIMMING: AtomicBool = AtomicBool::new(false);

/// Setting key: the limit in MB, "0" = unlimited.
pub const LIMIT_KEY: &str = "thumb_cache_limit_mb";
/// Without the setting.
pub const DEFAULT_LIMIT_MB: u64 = 1024;
/// A trim goes down to this share of the limit, so the next one isn't right away.
const TRIM_TO_PERCENT: u64 = 90;
/// A cache hit moves the file's mtime only when it's older than this.
const MARK_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// The limit in MB from the setting's value (missing or junk = the default).
pub fn limit_mb_from(value: Option<&str>) -> u64 {
    value.and_then(|v| v.trim().parse().ok()).unwrap_or(DEFAULT_LIMIT_MB)
}

pub fn limit_bytes() -> u64 {
    LIMIT.load(Ordering::Relaxed)
}

pub fn set_limit_mb(mb: u64) {
    LIMIT.store(mb.saturating_mul(1024 * 1024), Ordering::Relaxed);
}

/// A cache hit: the file counts as just used (see above).
fn mark_used(file: &Path) {
    let now = SystemTime::now();
    let old = std::fs::metadata(file)
        .and_then(|m| m.modified())
        .is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > MARK_AFTER));
    if old {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(file) {
            let _ = f.set_modified(now);
        }
    }
}

/// <cache> for a thumbs/previews folder, None for anything else (tests use temp
/// folders, a trim must never walk those).
fn cache_root(dir: &Path) -> Option<&Path> {
    let name = dir.file_name()?.to_str()?;
    if name == "thumbs" || name == "previews" {
        dir.parent()
    } else {
        None
    }
}

/// After writing to the cache: once about a 20th of the limit has been written, trim
/// in the background.
fn note_written(cache_dir: &Path, bytes: u64) {
    let limit = LIMIT.load(Ordering::Relaxed);
    if limit == 0 {
        return;
    }
    let written = WRITTEN.fetch_add(bytes, Ordering::Relaxed) + bytes;
    if written < (limit / 20).max(8 * 1024 * 1024) {
        return;
    }
    let Some(root) = cache_root(cache_dir) else { return };
    if TRIMMING.swap(true, Ordering::AcqRel) {
        return;
    }
    WRITTEN.store(0, Ordering::Relaxed);
    let root = root.to_path_buf();
    std::thread::spawn(move || {
        trim(&root, LIMIT.load(Ordering::Relaxed));
        TRIMMING.store(false, Ordering::Release);
    });
}

/// The cache files that count toward the limit: (path, bytes, last used).
fn cache_files(root: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut out = Vec::new();
    for sub in ["thumbs", "previews"] {
        let Ok(dir) = std::fs::read_dir(root.join(sub)) else { continue };
        for e in dir.flatten() {
            // only files directly inside, so thumbs/sd stays out
            let Ok(meta) = e.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            out.push((e.path(), meta.len(), meta.modified().unwrap_or(UNIX_EPOCH)));
        }
    }
    out
}

/// How much the limited part of the cache takes now, in bytes.
pub fn cache_size(root: &Path) -> u64 {
    cache_files(root).iter().map(|f| f.1).sum()
}

/// Delete the files used longest ago until the cache is under the limit (to 90% of it).
/// limit 0 = unlimited. Returns the size afterwards.
pub fn trim(root: &Path, limit: u64) -> u64 {
    let mut files = cache_files(root);
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if limit == 0 || total <= limit {
        return total;
    }
    let target = limit / 100 * TRIM_TO_PERCENT;
    files.sort_by_key(|f| f.2);
    let mut removed = 0usize;
    for (path, bytes, _) in files {
        if total <= target {
            break;
        }
        // one that's open right now just stays, the next trim gets it
        if std::fs::remove_file(&path).is_ok() {
            total -= bytes;
            removed += 1;
        }
    }
    if removed > 0 {
        eprintln!("micoll: thumbnail cache over its limit, removed {removed} old file(s)");
    }
    total
}

/* ---- MiSD persistent previews ------------------------------------------ */
// Rewards on the MiSD disk still need a cover while it's unplugged. The normal
// cache needs the mtime, so the transport saves one extra thumbnail per path
// (keyed by path only) under <cache>/sd/.

fn sd_preview_path(cache_dir: &Path, src: &str) -> std::path::PathBuf {
    let mut h = DefaultHasher::new();
    src.hash(&mut h);
    cache_dir.join("sd").join(format!("{:016x}.jpg", h.finish()))
}

/// Save the MiSD preview for src (call while the file is still local). Encrypted with a
/// key.
pub fn persist_sd_preview(cache_dir: &Path, src: &str, key: Option<[u8; 32]>) -> Result<(), String> {
    let out = sd_preview_path(cache_dir, src);
    if out.exists() {
        return Ok(());
    }
    let jpeg = thumb_jpeg(cache_dir, src, 512, key)?;
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let to_store = match key {
        Some(k) => crypto::Dek::from_bytes(k).encrypt_bytes(&jpeg),
        None => jpeg,
    };
    std::fs::write(&out, to_store).map_err(|e| e.to_string())
}

/// Make the preview for from also work for to. The transport changes the paths
/// right after, and the lookup uses the new path. Copies the bytes as they are
/// (so it works while locked).
pub fn alias_sd_preview(cache_dir: &Path, from: &str, to: &str) -> Result<(), String> {
    let src = sd_preview_path(cache_dir, from);
    let dst = sd_preview_path(cache_dir, to);
    if src == dst || dst.exists() {
        return Ok(());
    }
    if !src.exists() {
        return Err(format!("no stored preview for {from}"));
    }
    if let Some(dir) = dst.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::copy(&src, &dst).map(|_| ()).map_err(|e| e.to_string())
}

/// Is there a MiSD preview for src?
pub fn has_sd_preview(cache_dir: &Path, src: &str) -> bool {
    sd_preview_path(cache_dir, src).exists()
}

/// The MiSD preview for src, decrypted.
pub fn sd_preview_jpeg(cache_dir: &Path, src: &str, key: Option<[u8; 32]>) -> Option<Vec<u8>> {
    let bytes = std::fs::read(sd_preview_path(cache_dir, src)).ok()?;
    if crypto::is_encrypted(&bytes) {
        crypto::Dek::from_bytes(key?).decrypt_bytes(&bytes).ok()
    } else {
        Some(bytes)
    }
}

/// Thumbnail as a base64 data URL.
pub fn thumb_data_url(cache_dir: &Path, src: &str, size: u32, key: Option<[u8; 32]>) -> Result<String, String> {
    let jpeg = thumb_jpeg(cache_dir, src, size, key)?;
    Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg)))
}

/// Image size, decrypting if needed. For normal files only the header is read.
/// Used to decide if an image needs a smaller preview. None if unreadable.
pub fn dimensions(src: &str, key: Option<[u8; 32]>) -> Option<(u32, u32)> {
    if crypto::file_is_encrypted(Path::new(src)) {
        let bytes = read_source(src, key).ok()?;
        let img = image::load_from_memory(&bytes).ok()?;
        Some((img.width(), img.height()))
    } else {
        image::image_dimensions(src).ok()
    }
}

pub fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        Some("avif") => "image/avif",
        _ => "image/jpeg",
    }
}

/// Shrink an inline data URL image to fit size x size as JPEG.
/// Template covers used to be full size (58 MB of images in one template).
/// None = leave it (can't decode, or already small enough).
pub fn shrink_data_url(data_url: &str, size: u32) -> Option<String> {
    let payload = data_url.split(";base64,").nth(1)?;
    let bytes = STANDARD.decode(payload.trim()).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    if img.width() <= size && img.height() <= size {
        return None;
    }
    let small = img.thumbnail(size, size).to_rgb8();
    let mut jpeg = Vec::new();
    image::DynamicImage::ImageRgb8(small)
        .write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
        .ok()?;
    Some(format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg)))
}

/// Read an original image (decrypting if needed) -> data URL for the viewer.
pub fn image_data_url(src: &str, key: Option<[u8; 32]>) -> Result<String, String> {
    let bytes = read_source(src, key)?;
    Ok(format!("data:{};base64,{}", mime_for(src), STANDARD.encode(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Over the limit the files used longest ago go, down to 90%; the MiSD previews and
    /// anything outside thumbs/previews stay.
    #[test]
    fn trim_removes_the_least_recently_used_first() {
        let root = std::env::temp_dir().join(format!("micoll_trim_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["thumbs/sd", "previews", "extracted"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let day = Duration::from_secs(24 * 60 * 60);
        let now = SystemTime::now();
        // 10 files of 100 bytes, file i last used i days ago
        let mut files = Vec::new();
        for i in 0..10u32 {
            let dir = if i % 2 == 0 { "thumbs" } else { "previews" };
            let f = root.join(dir).join(format!("{i}.jpg"));
            std::fs::write(&f, [0u8; 100]).unwrap();
            let fh = std::fs::OpenOptions::new().write(true).open(&f).unwrap();
            fh.set_modified(now - day * i).unwrap();
            files.push(f);
        }
        let sd = root.join("thumbs/sd/keep.jpg");
        let other = root.join("extracted/keep.bin");
        std::fs::write(&sd, [0u8; 5000]).unwrap();
        std::fs::write(&other, [0u8; 5000]).unwrap();

        assert_eq!(cache_size(&root), 1000);
        // unlimited and under the limit: nothing goes
        assert_eq!(trim(&root, 0), 1000);
        assert_eq!(trim(&root, 1000), 1000);
        // limit 800 -> down to 720, so the 3 oldest go
        assert_eq!(trim(&root, 800), 700);
        for (i, f) in files.iter().enumerate() {
            assert_eq!(f.exists(), i < 7, "file {i}");
        }
        assert!(sd.exists() && other.exists());

        // a cache hit makes an old file the newest
        mark_used(&files[6]);
        assert_eq!(trim(&root, 600), 500);
        assert!(files[6].exists() && !files[5].exists() && !files[4].exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn limit_setting_defaults_to_1_gb() {
        assert_eq!(limit_mb_from(None), DEFAULT_LIMIT_MB);
        assert_eq!(limit_mb_from(Some("junk")), DEFAULT_LIMIT_MB);
        assert_eq!(limit_mb_from(Some("0")), 0);
        assert_eq!(limit_mb_from(Some("250")), 250);
    }

    /// must shrink big ones and leave small ones alone
    #[test]
    fn shrink_data_url_resizes_only_what_is_too_big() {
        let png = |w: u32, h: u32| {
            let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| {
                image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
            }));
            let mut buf = Vec::new();
            img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png).unwrap();
            format!("data:image/png;base64,{}", STANDARD.encode(buf))
        };

        let big = png(1056, 1056);
        let out = shrink_data_url(&big, 512).expect("an oversized cover must be re-encoded");
        assert!(out.starts_with("data:image/jpeg;base64,"), "re-encoded as JPEG");
        // check the size, not the bytes (a smooth gradient compresses better as PNG)
        let bytes = STANDARD.decode(out.split(";base64,").nth(1).unwrap()).unwrap();
        let img = image::load_from_memory(&bytes).unwrap();
        assert_eq!((img.width(), img.height()), (512, 512));

        assert!(shrink_data_url(&png(400, 400), 512).is_none(), "already within budget");
        assert!(shrink_data_url("data:image/png;base64,not-an-image", 512).is_none());
    }

    #[test]
    fn sd_preview_survives_a_missing_source() {
        let base = std::env::temp_dir().join(format!("micoll_sdthumb_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let src = base.join("img.png");
        image::RgbImage::from_pixel(32, 32, image::Rgb([200, 80, 40]))
            .save(&src)
            .unwrap();
        let src_s = src.to_string_lossy().into_owned();
        let cache = base.join("thumbs");

        // a missing source is an error before saving
        assert!(thumb_jpeg(&cache, &format!("{src_s}.gone"), 256, None).is_err());

        persist_sd_preview(&cache, &src_s, None).unwrap();
        std::fs::remove_file(&src).unwrap(); // "unplug the disk"

        let jpeg = thumb_jpeg(&cache, &src_s, 256, None).expect("persisted preview serves offline");
        assert!(image::load_from_memory(&jpeg).is_ok());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// a mask is found again for the same picture only, and never lies open with a key
    #[test]
    fn a_mask_is_kept_per_picture_and_encrypted() {
        use MaskKind::{Depth, Subject};
        let base = std::env::temp_dir().join(format!("micoll_mask_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let src = base.join("a.jpg");
        std::fs::write(&src, b"x").unwrap();
        let src = src.to_string_lossy().into_owned();
        let cache = base.join("previews");
        let mask = image::GrayImage::from_pixel(8, 8, image::Luma([200]));
        let key = Some([7u8; 32]);

        assert_eq!(cached_mask(&cache, Subject, &src, 700, key).unwrap(), None);
        let png = keep_mask(&cache, Subject, &src, 700, key, mask).unwrap();
        assert_eq!(cached_mask(&cache, Subject, &src, 700, key).unwrap(), Some(png));
        // the depth is something else, and so is the same file locked or in another shape
        assert_eq!(cached_mask(&cache, Depth, &src, 700, key).unwrap(), None);
        assert_eq!(cached_mask(&cache, Subject, &src, 700, None).unwrap(), None);
        assert_eq!(cached_mask(&cache, Subject, &src, 1400, key).unwrap(), None);
        let file = std::fs::read_dir(&cache).unwrap().flatten().next().unwrap().path();
        assert!(crypto::is_encrypted(&std::fs::read(file).unwrap()));
        assert!(cached_mask(&cache, Subject, &format!("{src}.gone"), 700, key).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// the animated cover must keep every frame and timing, and small GIFs stay as they are
    #[test]
    fn animated_cover_shrinks_the_frames_and_keeps_them() {
        let base = std::env::temp_dir().join(format!("micoll_gif_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let write_gif = |name: &str, w: u32, h: u32, n: u32| -> String {
            let path = base.join(name);
            let file = std::fs::File::create(&path).unwrap();
            let mut enc = image::codecs::gif::GifEncoder::new_with_speed(file, 30);
            enc.set_repeat(image::codecs::gif::Repeat::Infinite).unwrap();
            for i in 0..n {
                let img = image::RgbaImage::from_fn(w, h, |x, y| {
                    image::Rgba([((x + i * 40) % 256) as u8, (y % 256) as u8, 90, 255])
                });
                enc.encode_frame(image::Frame::from_parts(
                    img,
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(80, 1),
                ))
                .unwrap();
            }
            drop(enc);
            path.to_string_lossy().into_owned()
        };

        let cache = base.join("thumbs");
        let big = write_gif("big.gif", 900, 1200, 4);

        let out = gif_thumb(&cache, &big, 256, None)
            .unwrap()
            .expect("an oversized cover is re-encoded");
        let frames = image::AnimationDecoder::into_frames(
            image::codecs::gif::GifDecoder::new(Cursor::new(out.clone())).unwrap(),
        )
        .collect_frames()
        .unwrap();
        assert_eq!(frames.len(), 4, "every frame survives");
        let buf = frames[0].buffer();
        assert!(
            buf.width() <= 256 && buf.height() <= 256,
            "got {}x{}",
            buf.width(),
            buf.height()
        );
        assert_eq!(
            frames[0].delay().numer_denom_ms(),
            (80, 1),
            "the timing stays the file's own"
        );

        // second call comes from the cache
        assert_eq!(gif_thumb(&cache, &big, 256, None).unwrap().unwrap(), out);

        // already small, the original is used
        let small = write_gif("small.gif", 240, 240, 2);
        assert!(gif_thumb(&cache, &small, 256, None).unwrap().is_none());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn generates_and_caches_thumbnail() {
        // make a test image in temp, bigger than the thumb size
        let base = std::env::temp_dir().join(format!("micoll_thumbs_src_{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let path = base.join("01a.jpg");
        image::RgbImage::from_fn(800, 600, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, 128]))
            .save(&path)
            .unwrap();
        let src = path.to_str().unwrap();
        let cache = std::env::temp_dir().join("micoll_thumbs_test");
        let _ = std::fs::remove_dir_all(&cache);

        let jpeg = thumb_jpeg(&cache, src, 256, None).unwrap();
        assert!(!jpeg.is_empty());
        let img = image::load_from_memory(&jpeg).unwrap();
        assert!(img.width() <= 256 && img.height() <= 256, "got {}x{}", img.width(), img.height());

        // second call hits the cache
        let jpeg2 = thumb_jpeg(&cache, src, 256, None).unwrap();
        assert_eq!(jpeg, jpeg2);
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod gate_tests {
    use super::{Gate, Making};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// with the gate full the last request goes first
    #[test]
    fn the_newest_request_goes_first() {
        let gate = Arc::new(Gate::new(1));
        let order = Arc::new(Mutex::new(Vec::new()));
        let held = gate.acquire(false);
        let mut threads = Vec::new();
        for i in 0..4 {
            let (gate, order) = (gate.clone(), order.clone());
            threads.push(std::thread::spawn(move || {
                let _pass = gate.acquire(false);
                order.lock().unwrap().push(i);
                std::thread::sleep(Duration::from_millis(20));
            }));
            // let each one reach the queue first
            std::thread::sleep(Duration::from_millis(60));
        }
        drop(held);
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(*order.lock().unwrap(), vec![3, 2, 1, 0]);
    }

    /// shrinking keeps the ratio and the colour of flat areas
    #[test]
    fn shrink_keeps_ratio_and_colour() {
        use super::shrink_rgb;
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(3000, 4500, image::Rgb([200, 40, 90])));
        let out = shrink_rgb(img, 128);
        assert_eq!((out.width(), out.height()), (85, 128));
        assert_eq!(out.get_pixel(40, 60).0, [200, 40, 90]);
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(6000, 9000, image::Rgb([10, 20, 30])));
        let out = shrink_rgb(img, 2560);
        assert_eq!(out.height(), 2560);
        assert_eq!(out.get_pixel(5, 5).0, [10, 20, 30]);
    }

    /// big JPEGs decode at a fraction, never under the asked size, same picture
    #[test]
    fn jpeg_scaled_decode() {
        use super::{decode_jpeg_at_least, shrink_rgb};
        let src = image::RgbImage::from_fn(1600, 2400, |x, y| image::Rgb([(x / 7) as u8, (y / 10) as u8, 120]));
        let mut jpg = Vec::new();
        image::DynamicImage::ImageRgb8(src)
            .write_to(&mut std::io::Cursor::new(&mut jpg), image::ImageFormat::Jpeg)
            .unwrap();
        // 128 px: 1/8 is still 200×300
        let small = decode_jpeg_at_least(&jpg, 128).unwrap();
        assert_eq!((small.width(), small.height()), (200, 300));
        // 1000 px: 1/2 (800×1200), 1/4 would be too small
        let mid = decode_jpeg_at_least(&jpg, 1000).unwrap();
        assert_eq!((mid.width(), mid.height()), (800, 1200));
        // the shrunk result matches the full decode closely
        let full = shrink_rgb(image::load_from_memory(&jpg).unwrap(), 128);
        let fast = shrink_rgb(small, 128);
        assert_eq!(full.dimensions(), fast.dimensions());
        let diff: u64 = full.as_raw().iter().zip(fast.as_raw()).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
        assert!(diff / (full.as_raw().len() as u64) < 4, "too different: {}", diff / (full.as_raw().len() as u64));
        // not a JPEG: left to the normal decoder
        assert!(decode_jpeg_at_least(&[0x89, b'P', b'N', b'G', 0, 0, 0, 0], 128).is_none());
    }

    /// which images get the viewer's reduced preview
    #[test]
    fn preview_rule() {
        use super::worth_a_preview;
        assert!(worth_a_preview(3000, 4500)); // the page size that froze
        assert!(worth_a_preview(6000, 9000));
        assert!(worth_a_preview(4500, 3000));
        assert!(!worth_a_preview(2000, 3000)); // 6 MP, fine as it is
        assert!(!worth_a_preview(3500, 1000)); // long but small
        assert!(!worth_a_preview(2560, 2560));
    }

    /// the viewer's picture doesn't wait for the thumbnails holding every slot
    #[test]
    fn priority_skips_the_full_queue() {
        let gate = Arc::new(Gate::new(1));
        let held = gate.acquire(false);
        let (tx, rx) = std::sync::mpsc::channel();
        let g = gate.clone();
        let t = std::thread::spawn(move || {
            let _pass = g.acquire(true);
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_ok(), "priority waited for the thumbnails");
        t.join().unwrap();
        drop(held);
    }

    /// the same file is made once: the second caller waits for the first
    #[test]
    fn same_file_waits_for_the_first_maker() {
        let out = std::env::temp_dir().join(format!("micoll-inflight-{}.jpg", std::process::id()));
        let first = Making::claim(&out);
        let done = Arc::new(Mutex::new(false));
        let (o, d) = (out.clone(), done.clone());
        let t = std::thread::spawn(move || {
            let _second = Making::claim(&o);
            assert!(*d.lock().unwrap(), "claimed while the first was still making it");
        });
        std::thread::sleep(Duration::from_millis(80));
        *done.lock().unwrap() = true;
        drop(first);
        t.join().unwrap();
    }

    /// all free slots get used
    #[test]
    fn free_slots_are_not_left_idle() {
        let gate = Arc::new(Gate::new(2));
        let a = gate.acquire(false);
        let b = gate.acquire(false);
        let running = Arc::new(Mutex::new(0usize));
        let peak = Arc::new(Mutex::new(0usize));
        let mut threads = Vec::new();
        for _ in 0..2 {
            let (gate, running, peak) = (gate.clone(), running.clone(), peak.clone());
            threads.push(std::thread::spawn(move || {
                let _pass = gate.acquire(false);
                let now = {
                    let mut r = running.lock().unwrap();
                    *r += 1;
                    *r
                };
                let mut p = peak.lock().unwrap();
                *p = (*p).max(now);
                drop(p);
                std::thread::sleep(Duration::from_millis(150));
                *running.lock().unwrap() -= 1;
            }));
            std::thread::sleep(Duration::from_millis(40));
        }
        drop(a);
        drop(b);
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(*peak.lock().unwrap(), 2);
    }
}



