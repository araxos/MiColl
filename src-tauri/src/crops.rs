//! Which picture a cropped cover was cut from. A crop is a file of its own in the covers
//! folder; its original is noted when it's made (cover_crops), so whatever goes for the
//! picture goes for the crop too (a holo card).
//!
//! Crops from before that are matched once in the background: the crop is looked for in
//! the pictures of its reward, month or creator. Crops up to 2048 px were saved in the
//! original's own pixels, so the size it must have in there is known; else it's tried at
//! every size. Only a close match counts, anything else stays unknown.

use std::collections::HashSet;
use std::path::Path;

use image::imageops::{crop_imm, resize, FilterType};
use image::RgbImage;
use rusqlite::{params, Connection, OptionalExtension};

pub fn ensure_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS cover_crops (
            -- the crop's file name (they're all in the covers folder)
            name      TEXT PRIMARY KEY,
            -- NULL = looked for and not found
            orig_path TEXT
        );",
    )
}

/// Note what a crop was cut from. An edited version stands for its original.
pub fn made(conn: &Connection, crop: &Path, from: &str) -> rusqlite::Result<()> {
    let orig: Option<String> = conn
        .query_row("SELECT orig_path FROM image_versions WHERE file_path = ?1 LIMIT 1", params![from], |r| r.get(0))
        .optional()?;
    note(conn, crop, Some(orig.as_deref().unwrap_or(from)))
}

fn note(conn: &Connection, crop: &Path, orig: Option<&str>) -> rusqlite::Result<()> {
    if let Some(name) = crop.file_name().and_then(|n| n.to_str()) {
        conn.execute("INSERT OR REPLACE INTO cover_crops(name, orig_path) VALUES(?1, ?2)", params![name, orig])?;
    }
    Ok(())
}

/// The crop's file is gone.
pub fn forget(conn: &Connection, name: &str) {
    let _ = conn.execute("DELETE FROM cover_crops WHERE name = ?1", params![name]);
}

/* ---- finding a crop in a picture --------------------------------------------- */

/// The first look at every picture is this small (long side), then the best ones are
/// looked at bigger, from the few sizes that fitted best.
const COARSE: u32 = 56;
const STARTS: usize = 4;
/// Pictures the second look is taken at.
const SECOND_LOOK: usize = 16;
/// How far the crop may be from the spot it's found at (mean difference per colour,
/// 0..255). The same picture is around 1-3, a small edit (a watermark gone) a bit more,
/// another one 20 and up.
const MAX_DIFF: f32 = 7.0;
/// ... and how alike the light and dark parts have to be (1 = the same). The same picture
/// has over 0.98, the best other one of hundreds around 0.9.
const MIN_ALIKE: f32 = 0.96;

/// Where a crop fits best in a picture: its width there (share of the picture's), place
/// and how well it fits.
#[derive(Clone, Copy, Debug)]
struct Fit {
    share: f32,
    x: u32,
    y: u32,
    alike: f32,
}

fn long_side(img: &RgbImage, side: u32) -> RgbImage {
    let k = side as f32 / img.width().max(img.height()) as f32;
    let at = |v: u32| ((v as f32 * k).round() as u32).max(1);
    resize(img, at(img.width()), at(img.height()), FilterType::Triangle)
}

fn gray(img: &RgbImage) -> Vec<f32> {
    img.pixels().map(|p| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32).collect()
}

/// The crop as it would be in a picture this wide, None when it doesn't fit in there.
fn sized(crop: &RgbImage, img: &RgbImage, share: f32) -> Option<RgbImage> {
    let w = (share * img.width() as f32).round() as u32;
    let h = (share * img.width() as f32 * crop.height() as f32 / crop.width() as f32).round() as u32;
    // (a pixel over is only rounding)
    if w < 6 || h < 6 || w > img.width() + 1 || h > img.height() + 1 {
        return None;
    }
    Some(resize(crop, w.min(img.width()), h.min(img.height()), FilterType::Triangle))
}

/// The best place of the crop at this share, inside x and y (normalised correlation).
fn best_place(
    crop: &RgbImage,
    img: &RgbImage,
    share: f32,
    (xs, ys): (std::ops::RangeInclusive<u32>, std::ops::RangeInclusive<u32>),
) -> Option<Fit> {
    let small = sized(crop, img, share)?;
    let (w, h) = (small.width() as usize, small.height() as usize);
    let iw = img.width() as usize;
    let mut t = gray(&small);
    let n = t.len() as f32;
    let mean = t.iter().sum::<f32>() / n;
    t.iter_mut().for_each(|v| *v -= mean);
    let norm = t.iter().map(|v| v * v).sum::<f32>().sqrt();
    // one flat colour could be anywhere
    if norm / n.sqrt() < 4.0 {
        return None;
    }
    let g = gray(img);
    let mut best: Option<Fit> = None;
    for y in *ys.start()..=(*ys.end()).min(img.height() - small.height()) {
        for x in *xs.start()..=(*xs.end()).min(img.width() - small.width()) {
            let (mut sum, mut sq, mut dot) = (0f32, 0f32, 0f32);
            for row in 0..h {
                let from = (y as usize + row) * iw + x as usize;
                for (a, b) in g[from..from + w].iter().zip(&t[row * w..(row + 1) * w]) {
                    sum += a;
                    sq += a * a;
                    dot += a * b;
                }
            }
            let there = (sq - sum * sum / n).max(0.0).sqrt();
            let alike = if there < 1.0 { 0.0 } else { dot / (there * norm) };
            if best.is_none_or(|b| alike > b.alike) {
                best = Some(Fit { share, x, y, alike });
            }
        }
    }
    best
}

/// The mean difference of the crop to the spot it was found at.
fn difference(crop: &RgbImage, img: &RgbImage, fit: Fit) -> Option<f32> {
    let small = sized(crop, img, fit.share)?;
    let spot = crop_imm(img, fit.x, fit.y, small.width(), small.height()).to_image();
    let sum: u64 =
        small.as_raw().iter().zip(spot.as_raw()).map(|(a, b)| a.abs_diff(*b) as u64).sum();
    Some(sum as f32 / small.as_raw().len() as f32)
}

/// Which sizes a crop can have in a picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Scale {
    /// the picture's own pixels
    Own,
    /// it was shrunk: that big or bigger
    Shrunk,
    /// anything (cut from an upscaled version)
    Any,
}

/// The sizes (share of the picture's width) to try. `crop` = its size in the file, `img`
/// = the picture's.
fn shares(crop: (u32, u32), img: (u32, u32), scale: Scale) -> Vec<f32> {
    let exact = crop.0 as f32 / img.0 as f32;
    if scale == Scale::Own {
        return if crop.0 <= img.0 + 1 && crop.1 <= img.1 + 1 { vec![exact] } else { Vec::new() };
    }
    let top = (img.1 as f32 * crop.0 as f32 / (crop.1 as f32 * img.0 as f32)).min(1.0);
    let exact = if scale == Scale::Any { 0.15 } else { exact };
    let mut out = Vec::new();
    let mut s = exact;
    while s < top {
        out.push(s);
        s *= 1.06;
    }
    if exact <= top * 1.01 {
        out.push(top);
    }
    out
}

/// A picture the crop may be from: its path, its real size and a small copy (about 512).
pub struct Candidate {
    pub path: String,
    pub size: (u32, u32),
    pub small: RgbImage,
}

/// Looks for one crop in pictures given one by one, keeps only the best few.
pub struct Search {
    crop: RgbImage,
    /// a small one for the first look
    tiny: RgbImage,
    size: (u32, u32),
    scale: Scale,
    best: Vec<(Vec<Fit>, Candidate)>,
}

impl Search {
    pub fn new(crop: &RgbImage, scale: Scale) -> Self {
        let small = long_side(crop, 512);
        Search { size: crop.dimensions(), tiny: long_side(&small, COARSE * 2), crop: small, scale, best: Vec::new() }
    }

    pub fn look_at(&mut self, c: Candidate) {
        let img = long_side(&c.small, COARSE);
        let mut fits: Vec<Fit> = shares(self.size, c.size, self.scale)
            .into_iter()
            .filter_map(|s| best_place(&self.tiny, &img, s, (0..=COARSE, 0..=COARSE)))
            .collect();
        fits.sort_by(|a, b| b.alike.total_cmp(&a.alike));
        fits.truncate(STARTS);
        if fits.first().is_none_or(|f| f.alike < 0.6) {
            return;
        }
        self.best.push((fits, c));
        if self.best.len() > SECOND_LOOK {
            self.best.sort_by(|a, b| b.0[0].alike.total_cmp(&a.0[0].alike));
            self.best.truncate(SECOND_LOOK);
        }
    }

    /// The picture it was cut from, with how far off it is.
    pub fn found(self) -> Option<(String, f32)> {
        self.matches()
            .into_iter()
            .filter(|(_, alike, diff)| *alike >= MIN_ALIKE && *diff <= MAX_DIFF)
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(p, _, d)| (p, d))
    }

    /// The best pictures, each with how alike its spot is and the difference.
    fn matches(&self) -> Vec<(String, f32, f32)> {
        let mut out = Vec::new();
        for (rough, c) in &self.best {
            let mut fits = rough.clone();
            // closer in two steps, twice the size each time
            for (side, steps) in [(COARSE * 2, [0.0, -0.02, 0.02, -0.04, 0.04]), (COARSE * 4, [0.0, -0.005, 0.005, -0.01, 0.01])] {
                let img = long_side(&c.small, side);
                let near = |v: u32| (v * 2).saturating_sub(3)..=(v * 2 + 3);
                // (its own size is known, but not to the pixel this small)
                let steps = if self.scale == Scale::Own && side == COARSE * 2 { &steps[..1] } else { &steps[..] };
                fits = fits
                    .iter()
                    .filter_map(|f| {
                        steps
                            .iter()
                            .filter_map(|s| best_place(&self.crop, &img, f.share * (1.0 + s), (near(f.x), near(f.y))))
                            .max_by(|a, b| a.alike.total_cmp(&b.alike))
                    })
                    .collect();
            }
            let img = long_side(&c.small, COARSE * 4);
            let best = fits.into_iter().max_by(|a, b| a.alike.total_cmp(&b.alike));
            if let Some((fit, d)) = best.and_then(|f| difference(&self.crop, &img, f).map(|d| (f, d))) {
                out.push((c.path.clone(), fit.alike, d));
            }
        }
        out
    }
}

/* ---- the old ones ------------------------------------------------------------ */

/// A crop nobody knows the picture of, and the pictures to look at (its reward's, month's
/// or creator's first, then the creator's other ones).
#[derive(Debug, PartialEq, Eq)]
pub struct Lost {
    pub crop: String,
    pub near: Vec<String>,
    pub rest: Vec<String>,
}

/// The crops in use that no picture is noted for.
pub fn lost(conn: &Connection, covers: &Path) -> rusqlite::Result<Vec<Lost>> {
    let pictures = |sql: &str, id: i64| -> rusqlite::Result<Vec<String>> {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(params![id], |r| r.get::<_, String>(0))?;
        rows.filter(|p| p.as_ref().map_or(true, |p| crate::cards::is_card_picture(p))).collect()
    };
    const ALL: &str = "SELECT DISTINCT i.file_path FROM images i JOIN rewards r ON r.id = i.reward_id
                         JOIN periods p ON p.id = r.period_id WHERE ";
    let mut out: Vec<Lost> = Vec::new();
    let mut seen = HashSet::new();
    for (sql, own) in [
        ("SELECT cover_image, r.id, p.artist_id FROM rewards r JOIN periods p ON p.id = r.period_id WHERE cover_image IS NOT NULL", "r.id = ?1"),
        ("SELECT preview_image, id, artist_id FROM periods WHERE preview_image IS NOT NULL", "p.id = ?1"),
        ("SELECT preview_image, id, id FROM artists WHERE preview_image IS NOT NULL", "p.artist_id = ?1"),
    ] {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))?;
        for row in rows {
            let (cover, id, creator) = row?;
            let path = Path::new(&cover);
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
            // (the paths of the app folder are written the same way everywhere)
            let ours = path.parent().is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(covers.as_os_str()));
            if !ours || !name.starts_with("cover_") || !seen.insert(name.to_string()) {
                continue;
            }
            let known: bool =
                conn.query_row("SELECT EXISTS(SELECT 1 FROM cover_crops WHERE name = ?1)", params![name], |r| r.get(0))?;
            if known {
                continue;
            }
            let near = pictures(&format!("{ALL}{own}"), id)?;
            let first: HashSet<&String> = near.iter().collect();
            let rest =
                pictures(&format!("{ALL}p.artist_id = ?1"), creator)?.into_iter().filter(|p| !first.contains(p)).collect();
            out.push(Lost { crop: cover.clone(), near, rest });
        }
    }
    Ok(out)
}

/// A picture's size (only its header is decoded, also of an encrypted one).
fn dimensions(path: &str, key: Option<[u8; 32]>) -> Option<(u32, u32)> {
    if !crate::crypto::file_is_encrypted(Path::new(path)) {
        return image::image_dimensions(path).ok();
    }
    let plain = crate::crypto::read_plaintext(&crate::crypto::Dek::from_bytes(key?), Path::new(path)).ok()?;
    image::ImageReader::new(std::io::Cursor::new(plain)).with_guessed_format().ok()?.into_dimensions().ok()
}

/// Look for the picture of one old crop and note it. False when some pictures couldn't be
/// read and none matched (it's tried again at the next start).
pub fn rescue(
    db: &crate::db::Db,
    lost: &Lost,
    thumbs: &Path,
    key: Option<[u8; 32]>,
    max: u32,
) -> bool {
    use crate::db::DbLock;
    let Ok(raw) = std::fs::read(&lost.crop) else { return false };
    let plain = match key {
        Some(k) if crate::crypto::is_encrypted(&raw) => crate::crypto::Dek::from_bytes(k).decrypt_bytes(&raw).ok(),
        _ => Some(raw),
    };
    let Some(crop) = plain.and_then(|b| image::load_from_memory(&b).ok()) else { return false };
    let crop = crop.to_rgb8();
    let mut all_read = true;
    let scale = if crop.width().max(crop.height()) < max { Scale::Own } else { Scale::Shrunk };
    // the near ones and the likely size first; every size takes longer
    for (list, scale) in
        [(&lost.near, scale), (&lost.rest, scale), (&lost.near, Scale::Any), (&lost.rest, Scale::Any)]
    {
        let mut search = Search::new(&crop, scale);
        for path in list {
            // the same small copies the tiles use
            let small = crate::thumbs::thumb_jpeg(thumbs, path, 512, key)
                .ok()
                .and_then(|b| image::load_from_memory(&b).ok())
                .map(|i| i.to_rgb8());
            match (small, dimensions(path, key)) {
                (Some(small), Some(size)) => search.look_at(Candidate { path: path.clone(), size, small }),
                _ => all_read = false,
            }
        }
        if let Some((orig, _)) = search.found() {
            return note(&db.conn(), Path::new(&lost.crop), Some(&orig)).is_ok();
        }
    }
    if all_read {
        let _ = note(&db.conn(), Path::new(&lost.crop), None);
    }
    all_read
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A picture that looks like one: big shapes and small ones, different for every seed.
    fn picture(seed: u32, w: u32, h: u32) -> RgbImage {
        use rand::{Rng, SeedableRng};
        let mut rng = rand::rngs::StdRng::seed_from_u64(seed as u64);
        let mut layer = |n: u32| {
            let grid = RgbImage::from_fn(n, n * h / w + 1, |_, _| image::Rgb([rng.gen(), rng.gen(), rng.gen()]));
            resize(&grid, w, h, FilterType::Triangle)
        };
        let (big, mid, small) = (layer(4), layer(13), layer(40));
        RgbImage::from_fn(w, h, |x, y| {
            let at = |l: &RgbImage, i: usize| l.get_pixel(x, y)[i] as f32;
            image::Rgb([0, 1, 2].map(|i| (at(&big, i) * 0.5 + at(&mid, i) * 0.3 + at(&small, i) * 0.2) as u8))
        })
    }

    fn cut(img: &RgbImage, x: u32, y: u32, w: u32, h: u32) -> RgbImage {
        crop_imm(img, x, y, w, h).to_image()
    }

    /// Look for a crop in PICTURES.
    fn find(crop: &RgbImage, scale: Scale) -> Option<String> {
        static SMALL: std::sync::OnceLock<Vec<RgbImage>> = std::sync::OnceLock::new();
        let small = SMALL.get_or_init(|| PICTURES.map(|(seed, w, h)| long_side(&picture(seed, w, h), 512)).to_vec());
        let mut s = Search::new(crop, scale);
        for ((seed, w, h), small) in PICTURES.iter().zip(small) {
            s.look_at(Candidate { path: seed.to_string(), size: (*w, *h), small: small.clone() });
        }
        s.found().map(|f| f.0)
    }

    const PICTURES: [(u32, u32, u32); 6] =
        [(1, 1200, 1700), (2, 1200, 1700), (3, 1700, 1100), (4, 1200, 1700), (5, 1000, 1500), (6, 1600, 900)];

    #[test]
    fn a_crop_finds_its_picture() {
        for (seed, w, h) in PICTURES {
            let img = picture(seed, w, h);
            let crop = cut(&img, w / 5, h / 6, w / 2, h / 2);
            assert_eq!(find(&crop, Scale::Own), Some(seed.to_string()), "own size");
            // a shrunk one (as if the picture was big)
            let small = resize(&crop, crop.width() * 2 / 3, crop.height() * 2 / 3, FilterType::Lanczos3);
            assert_eq!(find(&small, Scale::Shrunk), Some(seed.to_string()), "shrunk");
            // cut from a version four times as big
            let big = resize(&crop, crop.width() * 3, crop.height() * 3, FilterType::Triangle);
            assert_eq!(find(&big, Scale::Any), Some(seed.to_string()), "upscaled");
        }
    }

    #[test]
    fn a_strange_picture_is_not_forced_onto_one() {
        for seed in 10..16 {
            let crop = cut(&picture(seed, 1200, 1700), 200, 300, 600, 900);
            for scale in [Scale::Own, Scale::Any] {
                assert_eq!(find(&crop, scale), None, "seed {seed} {scale:?}");
            }
        }
        // one flat colour could be anywhere
        assert_eq!(find(&RgbImage::from_pixel(400, 600, image::Rgb([9, 9, 9])), Scale::Own), None);
    }

    #[test]
    fn old_crops_get_their_picture_back() {
        let dir: PathBuf = std::env::temp_dir().join(format!("micoll_crops_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let covers = dir.join("covers");
        std::fs::create_dir_all(&covers).unwrap();
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO artists(id, name) VALUES(1, 'Nora');
             INSERT INTO periods(id, artist_id, label, folder_path) VALUES(1, 1, 'p', 'k');
             INSERT INTO rewards(id, period_id, title, folder_path) VALUES(1, 1, 'a', 'a'), (2, 1, 'b', 'b');",
        )
        .unwrap();
        let mut paths = Vec::new();
        for (seed, w, h) in PICTURES {
            let p = dir.join(format!("{seed}.jpg"));
            picture(seed, w, h).save(&p).unwrap();
            conn.execute(
                "INSERT INTO images(reward_id, file_path) VALUES(?1, ?2)",
                params![1 + (seed > 3) as i64, p.to_string_lossy()],
            )
            .unwrap();
            paths.push(p.to_string_lossy().into_owned());
        }
        // encrypted, like in an encrypted library
        let key = [7u8; 32];
        let save = |name: &str, img: &RgbImage| {
            let mut bytes = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(img).unwrap();
            let p = covers.join(name);
            std::fs::write(&p, crate::crypto::Dek::from_bytes(key).encrypt_bytes(&bytes)).unwrap();
            p.to_string_lossy().into_owned()
        };
        // the creator's from picture 5, a reward's from one of another reward (2), and one
        // that's from nowhere
        let creator = save("cover_1.jpg", &cut(&picture(5, 1000, 1500), 100, 200, 700, 1050));
        let reward = save("cover_2.jpg", &cut(&picture(2, 1200, 1700), 300, 100, 600, 900));
        let foreign = save("cover_3.jpg", &cut(&picture(12, 1200, 1700), 300, 100, 600, 900));
        conn.execute("UPDATE artists SET preview_image = ?1", params![creator]).unwrap();
        conn.execute("UPDATE rewards SET cover_image = ?1 WHERE id = 2", params![reward]).unwrap();
        conn.execute("UPDATE periods SET preview_image = ?1", params![foreign]).unwrap();

        let todo = lost(&conn, &covers).unwrap();
        assert_eq!(todo.len(), 3);
        assert_eq!(todo.iter().find(|l| l.crop == reward).map(|l| (l.near.len(), l.rest.len())), Some((3, 3)));
        let db = std::sync::Mutex::new(conn);
        for l in &todo {
            assert!(rescue(&db, l, &dir.join("thumbs"), Some(key), 2048));
        }
        let conn = db.into_inner().unwrap();
        let orig = |name: &str| -> Option<String> {
            conn.query_row("SELECT orig_path FROM cover_crops WHERE name = ?1", params![name], |r| r.get(0)).unwrap()
        };
        assert_eq!(orig("cover_1.jpg").as_ref(), Some(&paths[4]));
        assert_eq!(orig("cover_2.jpg").as_ref(), Some(&paths[1]));
        assert_eq!(orig("cover_3.jpg"), None);
        assert!(lost(&conn, &covers).unwrap().is_empty(), "looked for only once");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
