//! Local AI image models with ONNX Runtime (nothing leaves the PC).
//! Each model is downloaded once into <app_data>/models/:
//!
//! * LaMa (~200 MB) - object remover, works on a 512x512 window. Also fills the new
//!   border of the Expand tool (outpaint_lama).
//! * Real-ESRGAN general x4v3 (~5 MB) - 4x upscaling for the resize tool.
//!   Runs in tiles so any image size fits in memory.
//! * IS-Net general-use (~178 MB) - cutout tool, one 1024x1024 pass gives the alpha mask.

use image::imageops::FilterType;
use image::{GrayImage, RgbaImage};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};

/// LaMa input size (fixed by the export).
const LAMA_NET: u32 = 512;
/// IS-Net input size (the export uses [1,3,1024,1024]).
const ISNET_NET: u32 = 1024;

/* ---- model registry --------------------------------------------------- */

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Model {
    Lama,
    Esrgan,
    Isnet,
    /// Depth Anything V2 Small: how near everything in a picture is (the viewer's holo).
    Depth,
    /// Stable Diffusion 1.5 inpainting (ONNX fp16, several files), Expand's HQ fill.
    Sd15,
}

/// One file of a model that comes in several (Sd15).
pub struct Part {
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

/// SD 1.5 inpainting, exported to ONNX fp16 for MiColl (unet, vae encoder/decoder and the
/// fixed prompt's embeddings, see diffusion.rs). Published by MiColl, pinned to its release tag.
/// CreativeML OpenRAIL-M.
const SD15_PARTS: &[Part] = &[
    Part {
        file: "unet.onnx",
        url: "https://github.com/araxos/MiColl/releases/download/models-sd15-inpaint-v1/unet.onnx",
        sha256: "4de4173edd531d8cd834d74688f1df15dec95e2aa5100bf7a8681c88aa9c7d2c",
        bytes: 1_720_072_366,
    },
    Part {
        file: "vae_encoder.onnx",
        url: "https://github.com/araxos/MiColl/releases/download/models-sd15-inpaint-v1/vae_encoder.onnx",
        sha256: "cf472391a7e3b64655cf0cf10a46c4587bf8b5ac93be13601fb9db22cbaceb72",
        bytes: 68_427_527,
    },
    Part {
        file: "vae_decoder.onnx",
        url: "https://github.com/araxos/MiColl/releases/download/models-sd15-inpaint-v1/vae_decoder.onnx",
        sha256: "32d8b6866d0435e0d7d62bc9001c9f4a0416983eb0d68be8846d33c540a5042a",
        bytes: 99_094_067,
    },
    Part {
        file: "prompt_embeds.bin",
        url: "https://github.com/araxos/MiColl/releases/download/models-sd15-inpaint-v1/prompt_embeds.bin",
        sha256: "8f2ace4ba3985cac5410cd82c34792995b16f003d9eab16adc24396bcc1c46c9",
        bytes: 236_544,
    },
];

impl Model {
    pub fn from_id(id: &str) -> Result<Model, String> {
        match id {
            "lama" => Ok(Model::Lama),
            "esrgan" => Ok(Model::Esrgan),
            "isnet" => Ok(Model::Isnet),
            "depth" => Ok(Model::Depth),
            "sd15" => Ok(Model::Sd15),
            other => Err(format!("unknown AI model '{other}'")),
        }
    }
    pub fn file(self) -> &'static str {
        match self {
            // LaMa fp32 ONNX (512x512) from Hugging Face.
            Model::Lama => "lama_fp32.onnx",
            // realesr-general-x4v3: small official Real-ESRGAN model, fast on CPU, good for
            // art.
            Model::Esrgan => "realesr-general-x4v3.onnx",
            // IS-Net general-use, best cutout model in rembg. Apache-2.0 (RMBG-1.4 is
            // non-commercial).
            Model::Isnet => "isnet-general-use.onnx",
            // only the Small one is Apache-2.0, the bigger ones are non-commercial
            Model::Depth => "depth-anything-v2-small.onnx",
            // a folder, the files are in SD15_PARTS
            Model::Sd15 => "sd15-inpaint",
        }
    }
    /// Several files (only Sd15), each checked on its own.
    pub fn parts(self) -> Option<&'static [Part]> {
        match self {
            Model::Sd15 => Some(SD15_PARTS),
            _ => None,
        }
    }
    pub fn url(self) -> &'static str {
        match self {
            // all links are pinned (commit or release tag) so the file behind them can't change
            Model::Lama => "https://huggingface.co/Carve/LaMa-ONNX/resolve/c3c0c9e468934d62e79c329e35d82dd09ff8c444/lama_fp32.onnx",
            Model::Esrgan => "https://huggingface.co/OwlMaster/AllFilesRope/resolve/d783e61585b3d83a85c91ca8a3b299e8ade94d72/realesr-general-x4v3.onnx",
            // rembg's own release asset
            Model::Isnet => "https://github.com/danielgatis/rembg/releases/download/v0.0.0/isnet-general-use.onnx",
            Model::Depth => "https://huggingface.co/onnx-community/depth-anything-v2-small/resolve/4472b7362082ad9968fee890ca0f1e5aca36b93d/onnx/model.onnx",
            // the release page, the files are in SD15_PARTS
            Model::Sd15 => "https://github.com/araxos/MiColl/releases/tag/models-sd15-inpaint-v1",
        }
    }
    /// SHA-256 of the real file. A download that doesn't match gets thrown away.
    /// LaMa + ESRGAN + Depth: from Hugging Face, IS-Net: md5 checked against rembg's own value.
    fn sha256(self) -> &'static str {
        match self {
            Model::Lama => "1faef5301d78db7dda502fe59966957ec4b79dd64e16f03ed96913c7a4eb68d6",
            Model::Esrgan => "09b757accd747d7e423c1d352b3e8f23e77cc5742d04bae958d4eb8082b76fa4",
            Model::Isnet => "60920e99c45464f2ba57bee2ad08c919a52bbf852739e96947fbb4358c0d964a",
            Model::Depth => "afb6a5c28f3b6bf1618c6e43f02073ef9dfdc70e937502d51603e57b0a1df10c",
            Model::Sd15 => "",
        }
    }
    /// anything smaller is a broken download
    fn min_bytes(self) -> u64 {
        match self {
            Model::Lama => 50_000_000,
            Model::Esrgan => 2_000_000,
            Model::Isnet => 150_000_000,
            Model::Depth => 90_000_000,
            Model::Sd15 => 0,
        }
    }
    fn id(self) -> &'static str {
        match self {
            Model::Lama => "lama",
            Model::Esrgan => "esrgan",
            Model::Isnet => "isnet",
            Model::Depth => "depth",
            Model::Sd15 => "sd15",
        }
    }
}

/// Model path: <app_data>/models/<file>.
pub fn model_path(app_data: &Path, model: Model) -> PathBuf {
    app_data.join("models").join(model.file())
}

/// Is the model file there? (Several files: all of them, at their exact size.)
pub fn model_ready(app_data: &Path, model: Model) -> bool {
    if let Some(parts) = model.parts() {
        let dir = model_path(app_data, model);
        return parts.iter().all(|p| {
            std::fs::metadata(dir.join(p.file)).map(|m| m.len() == p.bytes).unwrap_or(false)
        });
    }
    std::fs::metadata(model_path(app_data, model))
        .map(|m| m.is_file() && m.len() >= model.min_bytes())
        .unwrap_or(false)
}

/// Size on disk once downloaded (bytes), for the download dialog.
pub fn model_bytes(app_data: &Path, model: Model) -> Option<u64> {
    match model.parts() {
        Some(parts) => Some(parts.iter().map(|p| p.bytes).sum()),
        None => std::fs::metadata(model_path(app_data, model)).ok().map(|m| m.len()),
    }
}

fn downloading() -> &'static Mutex<HashSet<&'static str>> {
    static D: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    D.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Download a model (streamed to a .part file, then renamed) with progress(done, total).
/// Does nothing if it already exists. Only one download per model at a time.
pub fn download_model(
    app_data: &Path,
    model: Model,
    mut progress: impl FnMut(u64, u64),
) -> Result<(), String> {
    if model_ready(app_data, model) {
        return Ok(());
    }
    if !downloading().lock().map_err(|e| e.to_string())?.insert(model.id()) {
        return Err("This model is already being downloaded.".into());
    }
    let result = if let Some(parts) = model.parts() {
        download_parts(app_data, model, parts, &mut progress)
    } else {
        download_single(app_data, model, &mut progress)
    };
    downloading().lock().map_err(|e| e.to_string())?.remove(model.id());
    result
}

/// A model in several files: each one streamed + checked like a single model, the
/// progress counts over all of them. Files already there (right size) are kept, so a
/// broken download picks up at the file it stopped in.
fn download_parts(
    app_data: &Path,
    model: Model,
    parts: &[Part],
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    let dir = model_path(app_data, model);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create models dir: {e}"))?;
    let total: u64 = parts.iter().map(|p| p.bytes).sum();
    let mut before: u64 = 0;
    for p in parts {
        let dest = dir.join(p.file);
        if std::fs::metadata(&dest).map(|m| m.len() == p.bytes).unwrap_or(false) {
            before += p.bytes;
            progress(before, total);
            continue;
        }
        let part = dir.join(format!("{}.part", p.file));
        let resp = ureq::get(p.url)
            .timeout(std::time::Duration::from_secs(2 * 60 * 60))
            .call()
            .map_err(|e| format!("download failed: {e}"))?;
        let mut reader = resp.into_reader();
        let mut file =
            std::fs::File::create(&part).map_err(|e| format!("create temp file: {e}"))?;
        let mut buf = vec![0u8; 1 << 20];
        let mut done: u64 = 0;
        let mut hash = Sha256::new();
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("download read: {e}"))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| format!("write model: {e}"))?;
            hash.update(&buf[..n]);
            done += n as u64;
            progress(before + done, total);
        }
        file.sync_all().ok();
        drop(file);
        if done != p.bytes || format!("{:x}", hash.finalize()) != p.sha256 {
            let _ = std::fs::remove_file(&part);
            return Err(
                "The downloaded model isn't the expected file (size or checksum), so it wasn't used. Please try again later."
                    .into(),
            );
        }
        std::fs::rename(&part, &dest).map_err(|e| format!("finish download: {e}"))?;
        before += p.bytes;
    }
    Ok(())
}

fn download_single(
    app_data: &Path,
    model: Model,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    (|| -> Result<(), String> {
        let dest = model_path(app_data, model);
        let dir = dest.parent().ok_or("bad model path")?;
        std::fs::create_dir_all(dir).map_err(|e| format!("create models dir: {e}"))?;
        let part = dest.with_extension("onnx.part");

        let resp = ureq::get(model.url())
            .timeout(std::time::Duration::from_secs(30 * 60))
            .call()
            .map_err(|e| format!("download failed: {e}"))?;
        let total: u64 = resp
            .header("Content-Length")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);

        let mut reader = resp.into_reader();
        let mut file =
            std::fs::File::create(&part).map_err(|e| format!("create temp file: {e}"))?;
        let mut buf = vec![0u8; 1 << 20]; // 1 MB chunks
        let mut done: u64 = 0;
        // hash while downloading, so there's no second pass over 200 MB
        let mut hash = Sha256::new();
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("download read: {e}"))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| format!("write model: {e}"))?;
            hash.update(&buf[..n]);
            done += n as u64;
            progress(done, total);
        }
        file.sync_all().ok();
        drop(file);
        if done < model.min_bytes() {
            let _ = std::fs::remove_file(&part);
            return Err("Download ended too early — please try again.".into());
        }
        if format!("{:x}", hash.finalize()) != model.sha256() {
            let _ = std::fs::remove_file(&part);
            return Err(
                "The downloaded model isn't the expected file (checksum mismatch), so it wasn't used. Please try again later."
                    .into(),
            );
        }
        std::fs::rename(&part, &dest).map_err(|e| format!("finish download: {e}"))?;
        Ok(())
    })()
}

/* ---- cached ONNX sessions --------------------------------------------- */

/// A model nobody used for this long is let go (together they hold up to 2 GB). Not much
/// shorter: loading takes about 2 s, and batches pause between their pictures.
const KEEP_FOR: Duration = Duration::from_secs(60);
/// A run is going on when the sweeper comes: it looks again after this.
const BUSY_AGAIN: Duration = Duration::from_secs(1);

/// The loaded models with the end of their last run. Generic for the tests.
struct Kept<T> {
    list: HashMap<&'static str, (T, Instant)>,
    keep_for: Duration,
    /// A sweeper is there. It says goodbye under the lock, so a model that's loaded at that
    /// moment either is seen by it or gets a new one.
    sweeping: bool,
}

impl<T> Kept<T> {
    fn new(keep_for: Duration) -> Self {
        Kept { list: HashMap::new(), keep_for, sweeping: false }
    }

    /// Let go what's due at `now`. Returns how long until the next one is, None = nothing
    /// is loaded any more.
    fn sweep(&mut self, now: Instant) -> Option<Duration> {
        let keep_for = self.keep_for;
        self.list.retain(|_, (_, used)| !is_due(*used, now, keep_for));
        self.list.values().map(|(_, used)| keep_for.saturating_sub(now.saturating_duration_since(*used))).min()
    }
}

/// Last used at `used`: is it let go at `now`?
fn is_due(used: Instant, now: Instant, keep_for: Duration) -> bool {
    now.saturating_duration_since(used) >= keep_for
}

fn sessions() -> &'static Mutex<Kept<Session>> {
    static S: OnceLock<Mutex<Kept<Session>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Kept::new(KEEP_FOR)))
}

/// Run f with the kept `id`, made by `load` when it isn't there. The lock is held for the
/// whole run, so nothing is let go meanwhile. Its time starts anew at the end of the run,
/// also when that failed.
fn with_kept<T: Send + 'static, R>(
    kept: &'static Mutex<Kept<T>>,
    id: &'static str,
    load: impl FnOnce() -> Result<T, String>,
    f: impl FnOnce(&mut T) -> Result<R, String>,
) -> Result<R, String> {
    let mut guard = kept.lock().map_err(|e| e.to_string())?;
    if !guard.list.contains_key(id) {
        let made = load()?;
        guard.list.insert(id, (made, Instant::now()));
    }
    if !guard.sweeping {
        let sweeper = std::thread::Builder::new().name("ai-sweeper".into()).spawn(move || sweeper(kept));
        // (no thread to be had: the next run tries again)
        guard.sweeping = sweeper.is_ok();
    }
    let (it, used) = guard.list.get_mut(id).expect("just inserted");
    let out = f(it);
    *used = Instant::now();
    out
}

/// Lets models go when they're due, ends when none is left.
fn sweeper<T>(kept: &Mutex<Kept<T>>) {
    loop {
        let wait = match kept.try_lock() {
            Err(TryLockError::WouldBlock) => BUSY_AGAIN,
            other => {
                // (after a crashed run there's still something to let go)
                let mut guard = match other {
                    Ok(g) => g,
                    Err(TryLockError::Poisoned(p)) => p.into_inner(),
                    Err(TryLockError::WouldBlock) => unreachable!(),
                };
                match guard.sweep(Instant::now()) {
                    Some(wait) => wait,
                    None => {
                        guard.sweeping = false;
                        return;
                    }
                }
            }
        };
        std::thread::sleep(wait);
    }
}

/// Upscale (ESRGAN) and cut-out (IS-Net) run on the graphics card through DirectML (it
/// ships with Windows, like Stable Diffusion's in diffusion.rs). Without a usable card
/// ONNX Runtime falls back to the CPU by itself; a session the card can't build at all is
/// made for the CPU. LaMa (eraser, watermarks, expand) stays on the CPU: DirectML fails
/// on its Fourier layers ("The parameter is incorrect" in a MatMul, measured).
/// MICOLL_AI_CPU=1 keeps everything on the CPU.
fn load_session(path: &Path, gpu: bool) -> Result<Session, String> {
    if gpu && gpu_wanted() {
        match gpu_session(path) {
            Ok(s) => return Ok(s),
            Err(e) => crate::elog!("micoll: AI on the graphics card failed, using the CPU: {e}"),
        }
    }
    cpu_session(path)
}

fn gpu_wanted() -> bool {
    std::env::var_os("MICOLL_AI_CPU").is_none()
}

fn gpu_session(path: &Path) -> Result<Session, String> {
    Session::builder()
        .map_err(|e| format!("onnx init: {e}"))?
        .with_execution_providers([ort::ep::DirectML::default().build()])
        .map_err(|e| format!("onnx gpu: {e}"))?
        // DirectML wants these two off
        .with_memory_pattern(false)
        .map_err(|e| format!("onnx opt: {e}"))?
        .with_parallel_execution(false)
        .map_err(|e| format!("onnx opt: {e}"))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| format!("onnx opt: {e}"))?
        // (the parts the card can't do run here)
        .with_intra_threads(num_threads())
        .map_err(|e| format!("onnx threads: {e}"))?
        .commit_from_file(path)
        .map_err(|e| format!("load model: {e}"))
}

fn cpu_session(path: &Path) -> Result<Session, String> {
    Session::builder()
        .map_err(|e| format!("onnx init: {e}"))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| format!("onnx opt: {e}"))?
        .with_intra_threads(num_threads())
        .map_err(|e| format!("onnx threads: {e}"))?
        .commit_from_file(path)
        .map_err(|e| format!("load model: {e}"))
}

/// Load the model's session now (no-op when it's loaded already). The editor calls it
/// before an AI step so a run that has to load it (the first one, or after a pause, see
/// KEEP_FOR) can say "Loading AI model…" instead of sitting silent for seconds. Several-file models (Sd15) load per run.
pub fn warm(app_data: &Path, model: Model) -> Result<(), String> {
    if model.parts().is_some() {
        return Ok(());
    }
    with_session(app_data, model, |_| Ok(()))
}

/// Run f with the cached session for model (loads it when it isn't there).
fn with_session<R>(
    app_data: &Path,
    model: Model,
    f: impl FnOnce(&mut Session) -> Result<R, String>,
) -> Result<R, String> {
    if !model_ready(app_data, model) {
        return Err("The AI model isn't downloaded yet.".into());
    }
    let load = || load_session(&model_path(app_data, model), !matches!(model, Model::Lama));
    with_kept(sessions(), model.id(), load, f)
}

fn num_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get().min(8)).unwrap_or(4)
}

/* ---- LaMa object remover ---------------------------------------------- */

/// Run LaMa on the masked area of img (255 in mask = remove), writes the result into img.
pub fn inpaint_lama(app_data: &Path, img: &mut RgbaImage, mask: &GrayImage) -> Result<(), String> {
    // square window around the mask with some margin (LaMa works better with more context)
    let (bx0, by0, bx1, by1) =
        crate::edit::mask_bbox(mask).ok_or("The selection is empty.")?;
    let (iw, ih) = (img.width(), img.height());
    let hole_dim = (bx1 - bx0 + 1).max(by1 - by0 + 1);
    let want = (hole_dim * 3).clamp(LAMA_NET, 2048).min(iw.max(ih));
    let (cx0, cy0, cw, ch) = square_window(bx0, by0, bx1, by1, want, iw, ih);

    // crop -> resize to 512
    let net = LAMA_NET;
    let crop = image::imageops::crop_imm(img, cx0, cy0, cw, ch).to_image();
    let small = image::imageops::resize(&crop, net, net, FilterType::CatmullRom);
    let mask_crop = image::imageops::crop_imm(mask, cx0, cy0, cw, ch).to_image();
    let mask_small = image::imageops::resize(&mask_crop, net, net, FilterType::Triangle);

    let out_img = lama_pass(app_data, &small, &mask_small)?;

    // resize back and only paste the masked pixels (1px soft edge)
    let restored = image::imageops::resize(&out_img, cw, ch, FilterType::CatmullRom);
    let rim = crate::edit::dilate_mask(mask, 1);
    for y in 0..ch {
        for x in 0..cw {
            let gx = cx0 + x;
            let gy = cy0 + y;
            let m = mask.get_pixel(gx, gy)[0];
            let r = rim.get_pixel(gx, gy)[0];
            if m == 0 && r == 0 {
                continue;
            }
            let src = restored.get_pixel(x, y);
            let dst = *img.get_pixel(gx, gy);
            let blend = if m > 0 { 1.0f32 } else { 0.5 }; // soft 1px transition
            let mix = |a: u8, b: u8| -> u8 {
                (a as f32 * blend + b as f32 * (1.0 - blend)).round() as u8
            };
            img.put_pixel(
                gx,
                gy,
                image::Rgba([mix(src[0], dst[0]), mix(src[1], dst[1]), mix(src[2], dst[2]), dst[3]]),
            );
        }
    }
    Ok(())
}

/// LaMa on the window around `paste` (the part to fill now), with everything masked in
/// that window counted as hole, and only `paste` written back. For a long watermark in
/// pieces: the letters still to come aren't shown to the model as context, so it can't
/// draw them back in.
pub fn inpaint_lama_part(
    app_data: &Path,
    img: &mut RgbaImage,
    mask: &GrayImage,
    paste: &GrayImage,
) -> Result<(), String> {
    let (bx0, by0, bx1, by1) = crate::edit::mask_bbox(paste).ok_or("The selection is empty.")?;
    let (iw, ih) = (img.width(), img.height());
    let hole_dim = (bx1 - bx0 + 1).max(by1 - by0 + 1);
    let want = (hole_dim * 3).clamp(LAMA_NET, 2048);
    // the window centred on the part, also where that's past the picture's edge: what's
    // outside is the picture mirrored (the mask too). A hole at the window's edge gets
    // specks there from the model; this way it has context on every side.
    let cx0 = (((bx0 + bx1) / 2) as i64 - want as i64 / 2).min(bx0 as i64);
    let cy0 = (((by0 + by1) / 2) as i64 - want as i64 / 2).min(by0 as i64);
    let cw = want.max((bx1 as i64 - cx0 + 1) as u32);
    let ch = want.max((by1 as i64 - cy0 + 1) as u32);
    let mirror = |v: i64, n: u32| -> u32 {
        let n = n as i64;
        let v = if v < 0 { -v - 1 } else { v };
        let v = if v >= n { 2 * n - v - 1 } else { v };
        v.clamp(0, n - 1) as u32
    };
    let at = |x: u32, y: u32| (mirror(cx0 + x as i64, iw), mirror(cy0 + y as i64, ih));
    let net = LAMA_NET;
    let crop = RgbaImage::from_fn(cw, ch, |x, y| {
        let (gx, gy) = at(x, y);
        *img.get_pixel(gx, gy)
    });
    let small = image::imageops::resize(&crop, net, net, FilterType::CatmullRom);
    let mask_crop = GrayImage::from_fn(cw, ch, |x, y| {
        let (gx, gy) = at(x, y);
        *mask.get_pixel(gx, gy)
    });
    let mask_small = image::imageops::resize(&mask_crop, net, net, FilterType::Triangle);
    let out_img = lama_pass(app_data, &small, &mask_small)?;
    let restored = image::imageops::resize(&out_img, cw, ch, FilterType::CatmullRom);
    let rim = crate::edit::dilate_mask(paste, 1);
    for y in 0..ch {
        for x in 0..cw {
            let (gx, gy) = (cx0 + x as i64, cy0 + y as i64);
            if gx < 0 || gy < 0 || gx >= iw as i64 || gy >= ih as i64 {
                continue;
            }
            let (gx, gy) = (gx as u32, gy as u32);
            let m = paste.get_pixel(gx, gy)[0];
            if m == 0 && rim.get_pixel(gx, gy)[0] == 0 {
                continue;
            }
            let src = restored.get_pixel(x, y);
            let dst = *img.get_pixel(gx, gy);
            let blend = if m > 0 { 1.0f32 } else { 0.5 };
            let mix = |a: u8, b: u8| -> u8 { (a as f32 * blend + b as f32 * (1.0 - blend)).round() as u8 };
            img.put_pixel(gx, gy, image::Rgba([mix(src[0], dst[0]), mix(src[1], dst[1]), mix(src[2], dst[2]), dst[3]]));
        }
    }
    Ok(())
}

/// One LaMa pass on a 512x512 window: small = the picture, mask_small = what to fill
/// (anything above 8 counts, grown a bit). Returns the filled 512x512 picture.
fn lama_pass(app_data: &Path, small: &RgbaImage, mask_small: &GrayImage) -> Result<RgbaImage, String> {
    let net = LAMA_NET;
    // CHW float tensors. Everything the mask touches counts as hole, grown a bit.
    let mut image_in = vec![0f32; (3 * net * net) as usize];
    for (x, y, p) in small.enumerate_pixels() {
        let i = (y * net + x) as usize;
        image_in[i] = p[0] as f32 / 255.0;
        image_in[(net * net) as usize + i] = p[1] as f32 / 255.0;
        image_in[(2 * net * net) as usize + i] = p[2] as f32 / 255.0;
    }
    let mut hole = GrayImage::new(net, net);
    for (x, y, p) in mask_small.enumerate_pixels() {
        if p[0] > 8 {
            hole.put_pixel(x, y, image::Luma([255]));
        }
    }
    let hole = crate::edit::dilate_mask(&hole, 3);
    let mask_in: Vec<f32> =
        hole.pixels().map(|p| if p[0] > 0 { 1.0f32 } else { 0.0 }).collect();

    // run the model (cached session)
    let out_chw: Vec<f32> = with_session(app_data, Model::Lama, |session| {
        let image_t = Tensor::from_array(([1usize, 3, net as usize, net as usize], image_in))
            .map_err(|e| format!("image tensor: {e}"))?;
        let mask_t = Tensor::from_array(([1usize, 1, net as usize, net as usize], mask_in))
            .map_err(|e| format!("mask tensor: {e}"))?;
        let outputs = session
            .run(ort::inputs!["image" => image_t, "mask" => mask_t])
            .map_err(|e| format!("inference: {e}"))?;
        let (_, data) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("read output: {e}"))?;
        Ok(data.to_vec())
    })?;

    // some exports output 0..255, older ones 0..1 (the whole output: a dark picture's
    // first rows can stay under 1.5 on a 0..255 export)
    let scale = if out_chw.iter().fold(0f32, |m, v| m.max(*v)) <= 1.5 {
        255.0
    } else {
        1.0
    };
    let mut out_img = RgbaImage::new(net, net);
    for y in 0..net {
        for x in 0..net {
            let i = (y * net + x) as usize;
            let r = (out_chw[i] * scale).round().clamp(0.0, 255.0) as u8;
            let g = (out_chw[(net * net) as usize + i] * scale).round().clamp(0.0, 255.0) as u8;
            let b = (out_chw[(2 * net * net) as usize + i] * scale).round().clamp(0.0, 255.0) as u8;
            out_img.put_pixel(x, y, image::Rgba([r, g, b, 255]));
        }
    }
    Ok(out_img)
}

/* ---- LaMa outpainting (Expand tool) ----------------------------------- */

/// Put img on a width x height canvas at (ox, oy) and let LaMa fill the new border.
/// Only one axis grows (the canvas keeps the image's height or width).
///
/// It grows outwards in narrow strips, ~13% of the window per pass, each pass seeing what
/// the last one made: one big pass smears and fogs, the strips keep trees, folds and
/// light going (compared on test images cut out of real wallpapers).
/// progress(done, total) is called after every strip.
/// "Stop" in the editor while an expand runs: the strips and denoising steps check it and
/// end with the error STOPPED. Only set while an expand runs (see edit_expand).
pub static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub const STOPPED: &str = "stopped";

pub fn check_stop() -> Result<(), String> {
    if STOP.load(std::sync::atomic::Ordering::Relaxed) {
        Err(STOPPED.into())
    } else {
        Ok(())
    }
}

pub fn outpaint_lama(
    app_data: &Path,
    img: &RgbaImage,
    width: u32,
    height: u32,
    ox: u32,
    oy: u32,
    progress: &dyn Fn(u32, u32),
) -> Result<RgbaImage, String> {
    let (iw, ih) = img.dimensions();
    if width < iw || height < ih || ox + iw > width || oy + ih > height {
        return Err("The image doesn't fit on that canvas.".into());
    }
    if width > iw && height > ih {
        return Err("Expand grows one direction at a time.".into());
    }
    if height > ih {
        // a taller canvas is the wider case turned on its side
        let out = outpaint_x(app_data, &transpose(img), height, oy, progress)?;
        return Ok(transpose(&out));
    }
    if width > iw {
        return outpaint_x(app_data, img, width, ox, progress);
    }
    Ok(img.clone())
}

fn transpose(img: &RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    let mut out = RgbaImage::new(h, w);
    for (x, y, p) in img.enumerate_pixels() {
        out.put_pixel(y, x, *p);
    }
    out
}

/// The wider case: columns [ox, ox + image width) are known, both sides get filled.
fn outpaint_x(
    app_data: &Path,
    img: &RgbaImage,
    width: u32,
    ox: u32,
    progress: &dyn Fn(u32, u32),
) -> Result<RgbaImage, String> {
    let (iw, h) = img.dimensions();
    let mut canvas = RgbaImage::from_pixel(width, h, image::Rgba([0, 0, 0, 255]));
    image::imageops::replace(&mut canvas, img, i64::from(ox), 0);
    // fully opaque, the new border has no alpha to carry on
    for p in canvas.pixels_mut() {
        p[3] = 255;
    }
    // square windows: as tall as the canvas, or as wide as it when that's narrower
    // (then they're stacked top to bottom)
    let side = h.min(width);
    let step = ((side as f32 * 0.13).round() as u32).max(16);
    // LaMa also repaints a thin band inside the picture's edge, blended back at the end:
    // the colours never match exactly at a hard edge, that left a visible seam
    let band = ((side as f32 * 0.01).round() as u32).clamp(4, 24).min(iw / 4);
    let left_band = if ox > 0 { band } else { 0 };
    let right_band = if ox + iw < width { band } else { 0 };
    let mut known = vec![false; (width * h) as usize];
    for y in 0..h {
        for x in ox + left_band..ox + iw - right_band {
            known[(y * width + x) as usize] = true;
        }
    }
    let (mut lx, mut rx) = (ox + left_band, ox + iw - right_band);
    let total = lx.div_ceil(step) + (width - rx).div_ceil(step);
    let mut done = 0;
    while lx > 0 || rx < width {
        if lx > 0 {
            let nl = lx.saturating_sub(step);
            let wx = nl.min(width - side);
            fill_column_band(app_data, &mut canvas, &mut known, wx, side, nl, lx)?;
            lx = nl;
            done += 1;
            progress(done, total);
            check_stop()?;
        }
        if rx < width {
            let nr = (rx + step).min(width);
            let wx = nr.saturating_sub(side);
            fill_column_band(app_data, &mut canvas, &mut known, wx, side, rx, nr)?;
            rx = nr;
            done += 1;
            progress(done, total);
            check_stop()?;
        }
    }
    hold_edge_colour_x(&mut canvas, img, ox, side, 0, false);
    // the band: the picture again, fading from the inside (full) to its edge (LaMa)
    for y in 0..h {
        for i in 0..left_band {
            let t = (i as f32 + 0.5) / left_band as f32; // 0 at the edge -> 1 inside
            blend_px(&mut canvas, img, ox + i, y, i, t);
        }
        for i in 0..right_band {
            let t = (i as f32 + 0.5) / right_band as f32;
            let ix = iw - 1 - i;
            blend_px(&mut canvas, img, ox + ix, y, ix, t);
        }
    }
    Ok(canvas)
}

/// hold_edge_colour: how far (share of the edge's brightness, per colour channel, plus a
/// little) the new border's broad colour may stray from the picture's edge before it's pulled
/// back, and from where on it's pulled all the way. Tight: on a dark backdrop 3 levels in one
/// channel already read as a different colour (grey next to purple-black).
const EDGE_TOLERANCE: f32 = 0.01;
const EDGE_FULL: f32 = 0.03;
/// hold_edge_colour: an edge this busy (luminance std dev) isn't a plain background, the
/// pull fades out towards it.
const EDGE_BUSY: f32 = 30.0;

/// LaMa darkens a dark, plain background a little with every strip, and every strip
/// builds on the last: a studio photo's dark grey ran into black within a few hundred
/// pixels, and SD then ended it in a hard black cut (and tinted its windows next to the
/// picture). Where the picture's edge is plain, the border's broad colour (a wide blur)
/// is pulled back to the edge colour of the same rows (columns for a taller canvas); the
/// texture on top stays. Busy edges (trees, a hand reaching out) are left alone: there a
/// different border can be real. img sits at (ox, oy) on the canvas. band: how far the
/// fill was blended into the picture (SD's band), the pull fades out across it.
/// Also gives a plain border the picture's grain (see GRAIN_HP), LaMa and SD draw it smooth.
pub fn hold_edge_colour(canvas: &mut RgbaImage, img: &RgbaImage, ox: u32, oy: u32, band: u32) {
    let (w, h) = canvas.dimensions();
    if w > img.width() {
        hold_edge_colour_x(canvas, img, ox, h.min(w), band, true);
    } else if h > img.height() {
        let mut t = transpose(canvas);
        hold_edge_colour_x(&mut t, &transpose(img), oy, w.min(h), band, true);
        *canvas = transpose(&t);
    }
}

/// hold_edge_colour's grain: the std dev of a pixel's luminance minus its 3 x 3 mean is
/// this share of the std dev of white noise.
const GRAIN_HP: f32 = 0.943;
/// hold_edge_colour's grain: rounding the noisy pixels back to whole levels adds a grain of
/// its own (that share of the variance), left out of the noise (a dark studio photo's
/// border came out grainier than the picture without it).
const GRAIN_ROUNDING: f32 = 0.025;

/// hold_edge_colour for a wider canvas (side: outpaint_x's window size). grain: add the
/// picture's grain to the border (only once, at the end: LaMa would build on it).
fn hold_edge_colour_x(canvas: &mut RgbaImage, img: &RgbaImage, ox: u32, side: u32, band: u32, grain: bool) {
    let (width, h) = canvas.dimensions();
    let iw = img.width();
    let lum = |c: [f32; 3]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    // the picture's edge: colour and how busy it is, per row (over a few rows)
    let k = ((side as f32 * 0.02).round() as u32).clamp(4, 48).min(iw);
    let rv = ((h as f32 * 0.03).round() as u32).max(4);
    // per row: the mean colour and the luminance std dev
    type Edge = Vec<([f32; 3], f32)>;
    let edge = |x0: u32| -> Edge {
        let rows: Vec<([f32; 3], f32, f32)> = (0..h)
            .map(|y| {
                let mut c = [0f32; 3];
                let (mut l, mut l2) = (0f32, 0f32);
                for x in x0..x0 + k {
                    let p = img.get_pixel(x, y);
                    let v = [p[0] as f32, p[1] as f32, p[2] as f32];
                    for i in 0..3 {
                        c[i] += v[i];
                    }
                    let lv = lum(v);
                    l += lv;
                    l2 += lv * lv;
                }
                (c, l, l2)
            })
            .collect();
        (0..h)
            .map(|y| {
                let (a, b) = (y.saturating_sub(rv), (y + rv + 1).min(h));
                let n = ((b - a) * k) as f32;
                let mut c = [0f32; 3];
                let (mut l, mut l2) = (0f32, 0f32);
                for r in &rows[a as usize..b as usize] {
                    for (ci, ri) in c.iter_mut().zip(r.0) {
                        *ci += ri;
                    }
                    l += r.1;
                    l2 += r.2;
                }
                let mean = l / n;
                let std = (l2 / n - mean * mean).max(0.0).sqrt();
                ([c[0] / n, c[1] / n, c[2] / n], std)
            })
            .collect()
    };
    let band = band.min(iw / 2);
    // per side: the columns pulled (the border plus the band inside the picture) and
    // how strongly at a column (1 outside, fading to 0 across the band)
    type Weight = Box<dyn Fn(u32) -> f32>;
    let fade = move |d: u32| 1.0 - (d as f32 + 0.5) / band.max(1) as f32;
    // also per side: the border's own columns and the picture's grain next to them
    type Side = (u32, u32, (u32, u32), Edge, Vec<f32>, Weight);
    let sides: Vec<Side> = [
        (ox > 0).then(|| {
            let w: Weight = Box::new(move |x| if x < ox { 1.0 } else { fade(x - ox) });
            (0, ox + band, (0, ox), edge(0), grain_rows(img, 0, k, rv), w)
        }),
        (ox + iw < width).then(|| {
            let end = ox + iw;
            let w: Weight = Box::new(move |x| if x >= end { 1.0 } else { fade(end - 1 - x) });
            (end - band, width, (end, width), edge(iw - k), grain_rows(img, iw - k, iw, rv), w)
        }),
    ]
    .into_iter()
    .flatten()
    .collect();
    let r = ((side as f32 * 0.04).round() as u32).max(8);
    for (x0, x1, (f0, f1), edge, edge_grain, weight) in sides {
        // blurred on its own: the picture next to it would pull the broad colour towards
        // the edge colour right at the seam and leave a stripe of the old colour there
        let rw = x1 - x0;
        let low = box_blur(&image::imageops::crop_imm(canvas, x0, 0, rw, h).to_image(), r);
        // the shift towards the edge colour, per pixel. Worked out row by row it changes
        // from one row to the next wherever the edge does (a busy-ish backdrop): applied
        // like that it drew the edge out sideways as horizontal stripes over the whole
        // border. So it's smoothed top to bottom first.
        let mut shift = vec![[0f32; 3]; (rw * h) as usize];
        for y in 0..h {
            let (e, std) = edge[y as usize];
            let plain = (1.0 - std / EDGE_BUSY).clamp(0.0, 1.0);
            if plain <= 0.0 {
                continue;
            }
            let le = lum(e);
            let tol = le * EDGE_TOLERANCE + 0.3;
            let full = le * EDGE_FULL + 1.0;
            for x in x0..x1 {
                let at = (y * rw + x - x0) as usize;
                let l = low[at];
                let off = (0..3).map(|i| (l[i] - e[i]).abs()).fold(0f32, f32::max);
                if off <= tol {
                    continue;
                }
                // none within the tolerance, all the way to the edge colour from full on
                let s = ((off - tol) / (full - tol)).clamp(0.0, 1.0) * plain * weight(x);
                for i in 0..3 {
                    shift[at][i] = s * (e[i] - l[i]);
                }
            }
        }
        // twice: a soft (triangle) falloff instead of a box's steps
        let rs = (r * 2).max((h as f32 * 0.04).round() as u32);
        for _ in 0..2 {
            blur_columns(&mut shift, rw as usize, h as usize, rs as usize);
        }
        for y in 0..h {
            for x in x0..x1 {
                let d = shift[(y * rw + x - x0) as usize];
                let p = canvas.get_pixel_mut(x, y);
                for i in 0..3 {
                    p[i] = (p[i] as f32 + d[i]).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        if !grain {
            continue;
        }
        // the grain the border lacks, as luminance noise (the same on every channel, a
        // photo's grain is mostly brightness), on plain rows only: on busy ones the
        // measure is the detail, not the grain
        let fill_grain = grain_rows(canvas, f0, f1, rv);
        // how much grain per row, smoothed top to bottom like the colour (no rows of
        // grainier and smoother border)
        let mut adds: Vec<[f32; 3]> = (0..h as usize)
            .map(|y| {
                let plain = (1.0 - edge[y].1 / EDGE_BUSY).clamp(0.0, 1.0);
                let (g, f) = (edge_grain[y], fill_grain[y]);
                let a = (g * g - f * f - GRAIN_ROUNDING).max(0.0).sqrt() / GRAIN_HP * plain;
                [a, 0.0, 0.0]
            })
            .collect();
        blur_columns(&mut adds, 1, h as usize, rs as usize);
        for y in 0..h {
            let add = adds[y as usize][0];
            if add < 0.05 {
                continue;
            }
            for x in f0..f1 {
                let n = add * noise(x, y);
                let p = canvas.get_pixel_mut(x, y);
                for i in 0..3 {
                    p[i] = (p[i] as f32 + n).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

/// Box blur of a w x h field, top to bottom only (radius r, clamped at the ends).
fn blur_columns(field: &mut [[f32; 3]], w: usize, h: usize, r: usize) {
    let mut sum = vec![[0f32; 3]; h + 1];
    let mut col = vec![[0f32; 3]; h];
    for x in 0..w {
        for y in 0..h {
            let v = field[y * w + x];
            for c in 0..3 {
                sum[y + 1][c] = sum[y][c] + v[c];
            }
        }
        for (y, out) in col.iter_mut().enumerate() {
            let (a, b) = (y.saturating_sub(r), (y + r + 1).min(h));
            let n = (b - a) as f32;
            for c in 0..3 {
                out[c] = (sum[b][c] - sum[a][c]) / n;
            }
        }
        for y in 0..h {
            field[y * w + x] = col[y];
        }
    }
}

/// Per row (over rows y - rv ..= y + rv): the std dev of the luminance minus its 3 x 3
/// mean in columns x0..x1, the fine grain.
fn grain_rows(img: &RgbaImage, x0: u32, x1: u32, rv: u32) -> Vec<f32> {
    let h = img.height();
    let lum = |c: [f32; 3]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    let part = image::imageops::crop_imm(img, x0, 0, x1 - x0, h).to_image();
    let mean = box_blur(&part, 1);
    let rows: Vec<(f32, f32)> = part
        .rows()
        .zip(mean.chunks((x1 - x0) as usize))
        .map(|(row, m)| {
            row.zip(m).fold((0f32, 0f32), |(s, s2), (p, m)| {
                let d = lum([p[0] as f32, p[1] as f32, p[2] as f32]) - lum(*m);
                (s + d, s2 + d * d)
            })
        })
        .collect();
    (0..h)
        .map(|y| {
            let (a, b) = (y.saturating_sub(rv) as usize, (y + rv + 1).min(h) as usize);
            let n = ((b - a) as u32 * (x1 - x0)) as f32;
            let (s, s2) = rows[a..b].iter().fold((0f32, 0f32), |(s, s2), r| (s + r.0, s2 + r.1));
            let mean = s / n;
            (s2 / n - mean * mean).max(0.0).sqrt()
        })
        .collect()
}

/// Fixed noise for pixel (x, y): roughly normal, mean 0, std dev 1 (the same every run).
fn noise(x: u32, y: u32) -> f32 {
    // splitmix64 of the position, three 21-bit uniforms summed
    let mut z = ((y as u64) << 32 | x as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let u = |s: u32| ((z >> s) & 0x1F_FFFF) as f32 / 0x1F_FFFF as f32 - 0.5;
    // three uniforms in [-0.5, 0.5] have variance 3 / 12
    (u(0) + u(21) + u(42)) * 2.0
}

/// Box blur (radius r, clamped at the borders) of the colour, as floats.
fn box_blur(img: &RgbaImage, r: u32) -> Vec<[f32; 3]> {
    let (w, h) = img.dimensions();
    let (w, h, r) = (w as usize, h as usize, r as usize);
    let pass = |src: &[[f32; 3]], len: usize, lines: usize, at: &dyn Fn(usize, usize) -> usize| {
        let mut out = vec![[0f32; 3]; src.len()];
        let mut sum = vec![[0f32; 3]; len + 1];
        for line in 0..lines {
            for i in 0..len {
                let v = src[at(line, i)];
                for c in 0..3 {
                    sum[i + 1][c] = sum[i][c] + v[c];
                }
            }
            for i in 0..len {
                let (a, b) = (i.saturating_sub(r), (i + r + 1).min(len));
                let n = (b - a) as f32;
                let o = &mut out[at(line, i)];
                for c in 0..3 {
                    o[c] = (sum[b][c] - sum[a][c]) / n;
                }
            }
        }
        out
    };
    let src: Vec<[f32; 3]> = img.pixels().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
    let rows = pass(&src, w, h, &|y, x| y * w + x);
    pass(&rows, h, w, &|x, y| y * w + x)
}

/// canvas(x, y) = t * picture(ix, y) + (1 - t) * what LaMa made there.
fn blend_px(canvas: &mut RgbaImage, img: &RgbaImage, x: u32, y: u32, ix: u32, t: f32) {
    let src = img.get_pixel(ix, y);
    let dst = canvas.get_pixel_mut(x, y);
    for c in 0..3 {
        dst[c] = (src[c] as f32 * t + dst[c] as f32 * (1.0 - t)).round() as u8;
    }
}

/// Fill the new columns [c0, c1) from the side-wide window at wx, in square windows down
/// the canvas (one window when the band is as tall as the canvas). LaMa gets every
/// unknown pixel of the window as hole, but only the strip is kept: the window also
/// grazes the far, still empty side, and what LaMa guesses there has no context. Kept,
/// it became fixed context for the next passes and grew into grey blobs.
#[allow(clippy::too_many_arguments)]
fn fill_column_band(
    app_data: &Path,
    canvas: &mut RgbaImage,
    known: &mut [bool],
    wx: u32,
    side: u32,
    c0: u32,
    c1: u32,
) -> Result<(), String> {
    let (width, h) = canvas.dimensions();
    let mut tops = vec![0u32];
    if h > side {
        // a quarter overlap, so each window sees the one above
        let stride = (side * 3 / 4).max(1);
        let mut y = stride;
        while y + side < h {
            tops.push(y);
            y += stride;
        }
        tops.push(h - side);
    }
    for wy in tops {
        let mut hole = GrayImage::new(side, side);
        let mut any = false;
        for y in 0..side {
            for x in 0..side {
                if !known[((wy + y) * width + wx + x) as usize] {
                    hole.put_pixel(x, y, image::Luma([255]));
                    any = true;
                }
            }
        }
        if !any {
            continue;
        }
        let win = image::imageops::crop_imm(canvas, wx, wy, side, side).to_image();
        let small = image::imageops::resize(&win, LAMA_NET, LAMA_NET, FilterType::CatmullRom);
        let hole_small = image::imageops::resize(&hole, LAMA_NET, LAMA_NET, FilterType::Triangle);
        let out = lama_pass(app_data, &small, &hole_small)?;
        let restored = image::imageops::resize(&out, side, side, FilterType::CatmullRom);
        for y in 0..side {
            for x in 0..side {
                let gx = wx + x;
                if hole.get_pixel(x, y)[0] > 0 && gx >= c0 && gx < c1 {
                    let mut p = *restored.get_pixel(x, y);
                    p[3] = 255;
                    canvas.put_pixel(gx, wy + y, p);
                    known[((wy + y) * width + gx) as usize] = true;
                }
            }
        }
    }
    Ok(())
}

/* ---- Real-ESRGAN upscaler --------------------------------------------- */

/// AI upscale img to exactly target_w x target_h: 4x model in overlapping tiles,
/// then Lanczos to the exact size. Alpha is resized normally.
pub fn upscale(
    app_data: &Path,
    img: &RgbaImage,
    target_w: u32,
    target_h: u32,
) -> Result<RgbaImage, String> {
    let up = with_session(app_data, Model::Esrgan, |session| {
        // read the model's input name, layout and tile size
        let input = session.inputs().first().ok_or("upscaler model has no inputs")?;
        let input_name = input.name().to_string();
        let dims: Vec<i64> = input
            .dtype()
            .tensor_shape()
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        // NCHW if channels are at index 1, NHWC if at index 3
        let nhwc = dims.len() == 4 && dims[3] == 3 && dims[1] != 3;
        let static_side = if dims.len() == 4 {
            let (h, w) = if nhwc { (dims[1], dims[2]) } else { (dims[2], dims[3]) };
            if h > 0 && h == w { Some(h as u32) } else { None }
        } else {
            None
        };
        let tile = static_side.unwrap_or(192).max(32);
        let pad = (tile / 16).clamp(4, 16);

        upscale_tiled(img, tile, pad, |tin| run_esrgan_tile(session, &input_name, nhwc, tin))
    })?;

    // exact size, then put the alpha back
    let mut fin = image::imageops::resize(&up, target_w, target_h, FilterType::Lanczos3);
    let alpha = image::imageops::resize(img, target_w, target_h, FilterType::Triangle);
    for (p, q) in fin.pixels_mut().zip(alpha.pixels()) {
        p[3] = q[3];
    }
    Ok(fin)
}

/// Run one square tile through the model (0..1 floats, 0..255 output is detected).
fn run_esrgan_tile(
    session: &mut Session,
    input_name: &str,
    nhwc: bool,
    tin: &RgbaImage,
) -> Result<RgbaImage, String> {
    let t = tin.width() as usize; // square
    let mut data = vec![0f32; 3 * t * t];
    if nhwc {
        for (x, y, p) in tin.enumerate_pixels() {
            let i = (y as usize * t + x as usize) * 3;
            data[i] = p[0] as f32 / 255.0;
            data[i + 1] = p[1] as f32 / 255.0;
            data[i + 2] = p[2] as f32 / 255.0;
        }
    } else {
        for (x, y, p) in tin.enumerate_pixels() {
            let i = y as usize * t + x as usize;
            data[i] = p[0] as f32 / 255.0;
            data[t * t + i] = p[1] as f32 / 255.0;
            data[2 * t * t + i] = p[2] as f32 / 255.0;
        }
    }
    let shape: Vec<usize> = if nhwc { vec![1, t, t, 3] } else { vec![1, 3, t, t] };
    let tensor = Tensor::from_array((shape, data)).map_err(|e| format!("tile tensor: {e}"))?;
    let outputs = session
        .run(ort::inputs![input_name => tensor])
        .map_err(|e| format!("upscale inference: {e}"))?;
    let (oshape, out) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|e| format!("read upscale output: {e}"))?;
    if oshape.len() != 4 {
        return Err(format!("unexpected upscaler output rank: {oshape:?}"));
    }
    let out_nhwc = oshape[3] == 3 && oshape[1] != 3;
    let (oh, ow) = if out_nhwc {
        (oshape[1] as usize, oshape[2] as usize)
    } else {
        (oshape[2] as usize, oshape[3] as usize)
    };
    // 0..255 output -> 0..1
    let norm = if out.iter().take(4096).fold(0f32, |m, v| m.max(*v)) > 1.5 {
        1.0 / 255.0
    } else {
        1.0
    };
    let mut img = RgbaImage::new(ow as u32, oh as u32);
    for y in 0..oh {
        for x in 0..ow {
            let (r, g, b) = if out_nhwc {
                let i = (y * ow + x) * 3;
                (out[i], out[i + 1], out[i + 2])
            } else {
                let i = y * ow + x;
                (out[i], out[oh * ow + i], out[2 * oh * ow + i])
            };
            let to8 = |v: f32| (v * norm * 255.0).round().clamp(0.0, 255.0) as u8;
            img.put_pixel(x as u32, y as u32, image::Rgba([to8(r), to8(g), to8(b), 255]));
        }
    }
    Ok(img)
}

/// Tiler: feed tile x tile windows (edges repeated) through run, keep only the
/// middle of each tile and stitch them. The scale comes from the first output.
fn upscale_tiled(
    src: &RgbaImage,
    tile: u32,
    pad: u32,
    mut run: impl FnMut(&RgbaImage) -> Result<RgbaImage, String>,
) -> Result<RgbaImage, String> {
    let w = src.width();
    let h = src.height();
    if w == 0 || h == 0 || tile <= pad * 2 {
        return Err("image too small to upscale".into());
    }
    let core = tile - 2 * pad;
    let mut out: Option<RgbaImage> = None;
    let mut scale = 0u32;

    let mut ty = 0u32;
    while ty < h {
        let th = core.min(h - ty);
        let mut tx = 0u32;
        while tx < w {
            let tw = core.min(w - tx);
            // build the padded input window (edges repeated)
            let mut tin = RgbaImage::new(tile, tile);
            for yy in 0..tile {
                let sy = (ty as i64 + yy as i64 - pad as i64).clamp(0, h as i64 - 1) as u32;
                for xx in 0..tile {
                    let sx = (tx as i64 + xx as i64 - pad as i64).clamp(0, w as i64 - 1) as u32;
                    tin.put_pixel(xx, yy, *src.get_pixel(sx, sy));
                }
            }
            let tout = run(&tin)?;
            if out.is_none() {
                if tout.width() < tile || tout.width() % tile != 0 || tout.width() != tout.height() {
                    return Err(format!(
                        "unexpected upscaler output: {}×{} for a {tile}px tile",
                        tout.width(),
                        tout.height()
                    ));
                }
                scale = tout.width() / tile;
                out = Some(RgbaImage::new(w * scale, h * scale));
            }
            let o = out.as_mut().expect("allocated above");
            for yy in 0..th * scale {
                for xx in 0..tw * scale {
                    let px = tout.get_pixel(pad * scale + xx, pad * scale + yy);
                    o.put_pixel(tx * scale + xx, ty * scale + yy, *px);
                }
            }
            tx += core;
        }
        ty += core;
    }
    out.ok_or_else(|| "empty image".into())
}

/* ---- IS-Net background removal ---------------------------------------- */

/// The subject's mask from IS-Net: white = subject. Always the network's own size
/// (1024x1024), so it's stretched when the picture isn't square.
pub fn matte(app_data: &Path, img: &RgbaImage) -> Result<GrayImage, String> {
    if img.width() == 0 || img.height() == 0 {
        return Err("empty image".into());
    }
    with_session(app_data, Model::Isnet, |session| {
        // read name and shape from the model instead of trusting it
        let input = session.inputs().first().ok_or("cutout model has no inputs")?;
        let input_name = input.name().to_string();
        let dims: Vec<i64> = input
            .dtype()
            .tensor_shape()
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let nhwc = dims.len() == 4 && dims[3] == 3 && dims[1] != 3;
        let net = if dims.len() == 4 {
            let (dh, dw) = if nhwc { (dims[1], dims[2]) } else { (dims[2], dims[3]) };
            if dh > 0 && dh == dw { dh as u32 } else { ISNET_NET }
        } else {
            ISNET_NET
        };

        let small = image::imageops::resize(img, net, net, FilterType::Lanczos3);
        let n = (net * net) as usize;
        let mut data = vec![0f32; 3 * n];
        // rembg preprocessing: 0..1, then mean 0.5 / std 1.0
        let norm = |v: u8| v as f32 / 255.0 - 0.5;
        if nhwc {
            for (x, y, p) in small.enumerate_pixels() {
                let i = (y as usize * net as usize + x as usize) * 3;
                data[i] = norm(p[0]);
                data[i + 1] = norm(p[1]);
                data[i + 2] = norm(p[2]);
            }
        } else {
            for (x, y, p) in small.enumerate_pixels() {
                let i = y as usize * net as usize + x as usize;
                data[i] = norm(p[0]);
                data[n + i] = norm(p[1]);
                data[2 * n + i] = norm(p[2]);
            }
        }
        let shape: Vec<usize> = if nhwc {
            vec![1, net as usize, net as usize, 3]
        } else {
            vec![1, 3, net as usize, net as usize]
        };
        let tensor = Tensor::from_array((shape, data)).map_err(|e| format!("cutout tensor: {e}"))?;
        let outputs = session
            .run(ort::inputs![input_name => tensor])
            .map_err(|e| format!("cutout inference: {e}"))?;
        // output 0 is the full size mask
        let (oshape, out) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("read cutout output: {e}"))?;
        let count: usize = oshape.iter().map(|d| *d as usize).product();
        if count < n {
            return Err(format!("unexpected cutout output shape: {oshape:?}"));
        }
        // logits, rembg normalizes min-max over the whole image
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for v in out.iter().take(n) {
            lo = lo.min(*v);
            hi = hi.max(*v);
        }
        let span = if hi - lo > 1e-6 { hi - lo } else { 1.0 };
        let mut m = GrayImage::new(net, net);
        for y in 0..net {
            for x in 0..net {
                let v = (out[(y * net + x) as usize] - lo) / span;
                m.put_pixel(x, y, image::Luma([(v * 255.0).round().clamp(0.0, 255.0) as u8]));
            }
        }
        Ok(m)
    })
}

/* ---- depth (the viewer's holo) ---------------------------------------- */

/// Depth Anything works in patches of 14 px, 518 is the size it was trained at.
const DEPTH_NET: u32 = 518;

/// How near everything in the picture is: white = near, black = far. Always
/// DEPTH_NET x DEPTH_NET, so it's stretched when the picture isn't square.
pub fn depth(app_data: &Path, img: &RgbaImage) -> Result<GrayImage, String> {
    if img.width() == 0 || img.height() == 0 {
        return Err("empty image".into());
    }
    with_session(app_data, Model::Depth, |session| {
        let input = session.inputs().first().ok_or("depth model has no inputs")?.name().to_string();
        let net = DEPTH_NET;
        let n = (net * net) as usize;
        let small = image::imageops::resize(img, net, net, FilterType::CatmullRom);
        // ImageNet mean/std
        const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
        const STD: [f32; 3] = [0.229, 0.224, 0.225];
        let mut data = vec![0f32; 3 * n];
        for (x, y, p) in small.enumerate_pixels() {
            for c in 0..3 {
                data[c * n + (y * net + x) as usize] = (p[c] as f32 / 255.0 - MEAN[c]) / STD[c];
            }
        }
        let tensor = Tensor::from_array((vec![1usize, 3, net as usize, net as usize], data))
            .map_err(|e| format!("depth tensor: {e}"))?;
        let outputs = session
            .run(ort::inputs![input => tensor])
            .map_err(|e| format!("depth inference: {e}"))?;
        let (shape, out) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("read depth output: {e}"))?;
        if out.len() != n {
            return Err(format!("unexpected depth output shape: {shape:?}"));
        }
        GrayImage::from_raw(net, net, spread(out)).ok_or_else(|| "depth image".to_string())
    })
}

/// Values to 0..255 over their whole range. The outermost percent on each side is cut off,
/// otherwise one odd spot takes the range away from everything else.
fn spread(values: &[f32]) -> Vec<u8> {
    let mut sorted: Vec<f32> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return vec![0; values.len()];
    }
    sorted.sort_unstable_by(f32::total_cmp);
    let at = |q: usize| sorted[(sorted.len() - 1) * q / 100];
    let (lo, hi) = (at(1), at(99));
    let span = if hi - lo > 1e-6 { hi - lo } else { 1.0 };
    values.iter().map(|v| ((v - lo) / span * 255.0).round().clamp(0.0, 255.0) as u8).collect()
}

/// Cut out the subject: its mask scaled back up is the alpha. feather softens the edge in
/// px (0 = raw). Only alpha changes, the colors stay.
pub fn cutout(app_data: &Path, img: &RgbaImage, feather: u32) -> Result<RgbaImage, String> {
    let (w, h) = (img.width(), img.height());
    let mut alpha = image::imageops::resize(&matte(app_data, img)?, w, h, FilterType::CatmullRom);
    if feather > 0 {
        alpha = crate::edit::feather_mask(&alpha, feather.min(64) as i32);
    }
    // multiply with the old alpha so it can only remove more, never bring pixels back
    let mut out = img.clone();
    for (x, y, p) in out.enumerate_pixels_mut() {
        let a = alpha.get_pixel(x, y)[0] as u32 * p[3] as u32;
        p[3] = (a / 255) as u8;
    }
    Ok(out)
}

/* ---- shared helpers ---------------------------------------------------- */

/// Square window of about want size around the bbox, inside the image. Returns (x, y, w,
/// h).
fn square_window(
    bx0: u32,
    by0: u32,
    bx1: u32,
    by1: u32,
    want: u32,
    iw: u32,
    ih: u32,
) -> (u32, u32, u32, u32) {
    let side_w = want.min(iw);
    let side_h = want.min(ih);
    let centre = |lo: u32, hi: u32, side: u32, max: u32| -> u32 {
        let c = (lo + hi) / 2;
        let half = side / 2;
        c.saturating_sub(half).min(max - side)
    };
    let x = centre(bx0, bx1, side_w, iw);
    let y = centre(by0, by1, side_h, ih);
    // make sure the bbox is inside
    let x = x.min(bx0);
    let y = y.min(by0);
    let w = side_w.max(bx1.saturating_sub(x) + 1).min(iw - x);
    let h = side_h.max(by1.saturating_sub(y) + 1).min(ih - y);
    (x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture 200 wide in a 600 wide canvas, the border filled grey.
    fn edge_case(colour: impl Fn(u32) -> [u8; 3]) -> (RgbaImage, RgbaImage) {
        let h = 400;
        let img = RgbaImage::from_fn(200, h, |_, y| {
            let c = colour(y);
            image::Rgba([c[0], c[1], c[2], 255])
        });
        let mut canvas = RgbaImage::from_pixel(600, h, image::Rgba([40, 40, 40, 255]));
        image::imageops::replace(&mut canvas, &img, 200, 0);
        (canvas, img)
    }

    #[test]
    fn a_plain_dark_backdrop_keeps_its_colour_in_the_border() {
        let (mut canvas, img) = edge_case(|_| [22, 12, 30]);
        hold_edge_colour(&mut canvas, &img, 200, 0, 0);
        for (x, y) in [(195, 200), (100, 200), (5, 30), (595, 370)] {
            let p = canvas.get_pixel(x, y);
            let off = [22i32, 12, 30].iter().zip(p.0).map(|(a, b)| (a - b as i32).abs()).max().unwrap();
            assert!(off <= 3, "({x}, {y}) is {:?}", p.0);
        }
    }

    #[test]
    fn an_edge_that_changes_by_row_leaves_no_stripes() {
        // bands of rows in two shades, plain within each: the border used to take them on
        // row by row as stripes over its whole width
        let (mut canvas, img) = edge_case(|y| if (y / 40) % 2 == 0 { [30, 20, 20] } else { [60, 45, 40] });
        hold_edge_colour(&mut canvas, &img, 200, 0, 0);
        // each row's mean over a side's border (the added grain averages out)
        let lum = |p: &image::Rgba<u8>| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
        let mut worst = 0f32;
        for xs in [0..200, 400..600] {
            let row = |y: u32| xs.clone().map(|x| lum(canvas.get_pixel(x, y))).sum::<f32>() / 200.0;
            for y in 1..400 {
                worst = worst.max((row(y) - row(y - 1)).abs());
            }
        }
        // a soft gradient between the shades now (it jumped by about 4 in one row)
        assert!(worst <= 1.5, "rows jump by {worst}");
    }

    #[test]
    fn window_is_square_inside_image_and_contains_bbox() {
        let (x, y, w, h) = square_window(100, 120, 160, 180, 512, 2000, 1500);
        assert_eq!((w, h), (512, 512));
        assert!(x <= 100 && y <= 120);
        assert!(x + w >= 161 && y + h >= 181);
        assert!(x + w <= 2000 && y + h <= 1500);
    }

    #[test]
    fn window_clamps_to_small_images() {
        let (x, y, w, h) = square_window(10, 10, 50, 50, 512, 300, 200);
        assert_eq!((x, y), (0, 0));
        assert_eq!((w, h), (300, 200));
    }

    #[test]
    fn window_handles_bbox_near_edges() {
        let (x, y, w, h) = square_window(1900, 10, 1990, 80, 512, 2000, 1000);
        assert!(x + w <= 2000 && y + h <= 1000);
        assert!(x <= 1900 && y <= 10);
        assert!(x + w >= 1991 && y + h >= 81);
    }

    #[test]
    fn model_ids_round_trip() {
        assert!(matches!(Model::from_id("lama"), Ok(Model::Lama)));
        assert!(matches!(Model::from_id("esrgan"), Ok(Model::Esrgan)));
        assert!(matches!(Model::from_id("isnet"), Ok(Model::Isnet)));
        assert!(matches!(Model::from_id("depth"), Ok(Model::Depth)));
        assert!(Model::from_id("nope").is_err());
    }

    #[test]
    fn depth_uses_the_whole_range_despite_outliers() {
        let mut v: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
        v.extend([900.0, f32::NAN]);
        let s = spread(&v);
        assert_eq!((s[0], s[1000], s.len()), (0, 255, 1002));
        assert!((120..136).contains(&s[500]), "the middle stays the middle: {}", s[500]);
        assert_eq!(spread(&[2.0; 5]), vec![0; 5]);
    }

    #[test]
    fn every_model_has_its_own_file_url_and_id() {
        // a copy-paste mistake in file() would make two models overwrite each other
        let all = [Model::Lama, Model::Esrgan, Model::Isnet, Model::Depth];
        for (i, a) in all.iter().enumerate() {
            for b in all.iter().skip(i + 1) {
                assert_ne!(a.file(), b.file());
                assert_ne!(a.url(), b.url());
                assert_ne!(a.id(), b.id());
            }
            assert!(matches!(Model::from_id(a.id()), Ok(m) if m == *a));
        }
    }

    #[test]
    fn tiler_stitches_exactly_like_a_whole_image_pass() {
        // fake x4 model (nearest neighbour) to test the tiling: must match a single full
        // pass
        let w = 50u32;
        let h = 37u32;
        let mut src = RgbaImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                src.put_pixel(
                    x,
                    y,
                    image::Rgba([(x * 5 % 256) as u8, (y * 7 % 256) as u8, ((x + y) % 256) as u8, 255]),
                );
            }
        }
        let fake = |tin: &RgbaImage| -> Result<RgbaImage, String> {
            let mut out = RgbaImage::new(tin.width() * 4, tin.height() * 4);
            for (x, y, p) in out.enumerate_pixels_mut() {
                *p = *tin.get_pixel(x / 4, y / 4);
            }
            Ok(out)
        };
        let up = upscale_tiled(&src, 16, 4, fake).unwrap();
        assert_eq!((up.width(), up.height()), (w * 4, h * 4));
        for y in 0..h * 4 {
            for x in 0..w * 4 {
                assert_eq!(
                    up.get_pixel(x, y),
                    src.get_pixel(x / 4, y / 4),
                    "mismatch at {x},{y}"
                );
            }
        }
    }
}

#[cfg(test)]
mod kept_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::sync::Arc;

    /// Stands for a model, counts how many are loaded.
    struct Fake(Arc<AtomicUsize>);
    impl Drop for Fake {
        fn drop(&mut self) {
            self.0.fetch_sub(1, SeqCst);
        }
    }
    struct Shelf {
        kept: &'static Mutex<Kept<Fake>>,
        there: Arc<AtomicUsize>,
        loads: AtomicUsize,
    }
    impl Shelf {
        fn new(keep_ms: u64) -> Shelf {
            let kept = Box::leak(Box::new(Mutex::new(Kept::new(Duration::from_millis(keep_ms)))));
            Shelf { kept, there: Arc::default(), loads: AtomicUsize::new(0) }
        }
        fn run<R>(&self, id: &'static str, f: impl FnOnce() -> Result<R, String>) -> Result<R, String> {
            let load = || {
                self.loads.fetch_add(1, SeqCst);
                self.there.fetch_add(1, SeqCst);
                Ok(Fake(self.there.clone()))
            };
            with_kept(self.kept, id, load, |_| f())
        }
        fn there(&self) -> usize {
            self.there.load(SeqCst)
        }
        fn used(&self, id: &str) -> Instant {
            self.kept.lock().unwrap().list[id].1
        }
        fn wait_until_empty(&self) {
            let t = Instant::now();
            while self.there() > 0 || self.kept.lock().unwrap().sweeping {
                assert!(t.elapsed() < Duration::from_secs(20), "never let go");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    #[test]
    fn a_model_is_due_after_a_minute() {
        let t = Instant::now();
        let s = Duration::from_secs;
        assert!(!is_due(t, t, KEEP_FOR));
        assert!(!is_due(t, t + s(59), KEEP_FOR));
        assert!(is_due(t, t + s(60), KEEP_FOR));
        // (used after the clock was read)
        assert!(!is_due(t + s(5), t, KEEP_FOR));
    }

    #[test]
    fn each_model_has_its_own_minute() {
        let t = Instant::now();
        let s = Duration::from_secs;
        let mut k = Kept::new(KEEP_FOR);
        k.list.insert("isnet", (1, t));
        k.list.insert("depth", (2, t + s(20)));
        assert_eq!(k.sweep(t + s(59)), Some(s(1)));
        assert_eq!(k.list.len(), 2);
        assert_eq!(k.sweep(t + s(60)), Some(s(20)));
        assert!(!k.list.contains_key("isnet") && k.list.contains_key("depth"));
        assert_eq!(k.sweep(t + s(80)), None);
        assert!(k.list.is_empty());
    }

    #[test]
    fn a_run_starts_the_time_anew_also_when_it_fails() {
        let shelf = Shelf::new(60_000);
        let pause = || std::thread::sleep(Duration::from_millis(30));
        shelf.run("a", || Ok(())).unwrap();
        let first = shelf.used("a");
        pause();
        let mut started = None;
        let failed: Result<(), String> = shelf.run("a", || {
            started = Some(Instant::now());
            pause();
            Err("broken".into())
        });
        assert_eq!(failed.unwrap_err(), "broken");
        // the end of the run counts, not its start
        assert!(shelf.used("a") > first && shelf.used("a") >= started.unwrap() + Duration::from_millis(30));
        assert_eq!(shelf.loads.load(SeqCst), 1);
    }

    #[test]
    fn nothing_goes_while_a_run_is_on() {
        let shelf = Shelf::new(40);
        shelf.run("other", || Ok(())).unwrap();
        // far over the time, and the sweeper comes by meanwhile
        shelf
            .run("a", || {
                std::thread::sleep(Duration::from_millis(1300));
                assert_eq!(shelf.there(), 2);
                Ok(())
            })
            .unwrap();
        shelf.wait_until_empty();
        // and it's loaded again when it's wanted
        assert_eq!(shelf.run("a", || Ok(7)).unwrap(), 7);
        assert_eq!(shelf.loads.load(SeqCst), 3);
        shelf.wait_until_empty();
    }

    #[test]
    fn a_failed_load_keeps_nothing() {
        let shelf = Shelf::new(20);
        let r = with_kept(shelf.kept, "a", || Err("no file".into()), |_: &mut Fake| Ok(()));
        assert_eq!(r.unwrap_err(), "no file");
        let k = shelf.kept.lock().unwrap();
        assert!(k.list.is_empty() && !k.sweeping);
    }

    /// Loads that fall on the moment the sweeper leaves, from several threads: whatever is
    /// loaded has a sweeper, and in the end nothing stays.
    #[test]
    fn no_model_stays_without_a_sweeper() {
        let shelf = Shelf::new(3);
        std::thread::scope(|s| {
            for (n, id) in ["a", "b", "c"].into_iter().enumerate() {
                let shelf = &shelf;
                s.spawn(move || {
                    for i in 0..150u64 {
                        shelf.run(id, || Ok(())).unwrap();
                        let k = shelf.kept.lock().unwrap();
                        assert!(k.list.is_empty() || k.sweeping);
                        drop(k);
                        std::thread::sleep(Duration::from_micros(2500 + (i * 37 + n as u64 * 211) % 1500));
                    }
                });
            }
        });
        shelf.wait_until_empty();
        assert!(shelf.loads.load(SeqCst) > 3, "it was never let go in between");
    }

    /// Load, run and let go again and again, on changing threads like in the app.
    /// AI_BENCH_DATA = folder with models/, AI_BENCH_ROUNDS = how often.
    #[test]
    #[ignore]
    fn models_come_and_go_many_times() {
        let Ok(data) = std::env::var("AI_BENCH_DATA") else { return };
        let data = PathBuf::from(data);
        let rounds: u32 = std::env::var("AI_BENCH_ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(20);
        let img = RgbaImage::from_fn(300, 400, |x, y| image::Rgba([(x / 2) as u8, (y / 3) as u8, ((x ^ y) & 255) as u8, 255]));
        for i in 0..rounds {
            let (d, p) = (data.clone(), img.clone());
            std::thread::spawn(move || matte(&d, &p).unwrap()).join().unwrap();
            let (d, p) = (data.clone(), img.clone());
            std::thread::spawn(move || depth(&d, &p).unwrap()).join().unwrap();
            let left = std::thread::spawn(|| sessions().lock().unwrap().sweep(Instant::now() + KEEP_FOR)).join().unwrap();
            assert_eq!(left, None);
            eprintln!("round {i}");
        }
    }

    /// The real models: let go, loaded again, the same result. AI_BENCH_DATA = folder with
    /// models/, AI_BENCH_PIC = a picture.
    #[test]
    #[ignore]
    fn a_model_that_was_let_go_gives_the_same_again() {
        let (Ok(data), Ok(pic)) = (std::env::var("AI_BENCH_DATA"), std::env::var("AI_BENCH_PIC")) else { return };
        let data = PathBuf::from(data);
        let img = image::imageops::thumbnail(&image::open(pic).unwrap().to_rgba8(), 400, 400);
        let hole = GrayImage::from_fn(400, 400, |x, y| image::Luma([if x > 50 && x < 120 && y > 300 && y < 340 { 255 } else { 0 }]));
        let all = || {
            let mut filled = img.clone();
            inpaint_lama(&data, &mut filled, &hole).unwrap();
            let up = upscale(&data, &img, 800, 800).unwrap();
            (filled, up, matte(&data, &img).unwrap(), depth(&data, &img).unwrap())
        };
        let before = all();
        let later = Instant::now() + KEEP_FOR;
        {
            let mut k = sessions().lock().unwrap();
            assert_eq!((k.list.len(), k.sweeping), (4, true));
            assert_eq!(k.sweep(later), None);
        }
        let after = all();
        assert!(before.0 == after.0, "lama");
        assert!(before.1 == after.1, "esrgan");
        assert!(before.2 == after.2, "isnet");
        assert!(before.3 == after.3, "depth");
    }
}

#[cfg(test)]
mod gpu_bench {
    /// CPU against the graphics card: AI_BENCH_DATA = folder with models/, AI_BENCH_PIC =
    /// a picture, AI_BENCH_OUT = where the results go (run once with MICOLL_AI_CPU=1).
    #[test]
    #[ignore]
    fn ai_tools_timed() {
        let (Ok(data), Ok(pic), Ok(out)) = (std::env::var("AI_BENCH_DATA"), std::env::var("AI_BENCH_PIC"), std::env::var("AI_BENCH_OUT")) else { return };
        let data = std::path::PathBuf::from(data);
        let out = std::path::PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        let tag = if super::gpu_wanted() { "gpu" } else { "cpu" };
        let img = image::open(&pic).unwrap().to_rgba8();
        let big = image::imageops::resize(&img, 1600, 1600 * img.height() / img.width(), image::imageops::FilterType::Triangle);
        let t = std::time::Instant::now();
        super::warm(&data, super::Model::Lama).unwrap();
        eprintln!("[{tag}] lama load {:?}", t.elapsed());
        // a band over the lower left (where a watermark sits)
        let (w, h) = big.dimensions();
        let mask = image::GrayImage::from_fn(w, h, |x, y| image::Luma([if x > w / 20 && x < w * 3 / 10 && y > h * 85 / 100 && y < h * 95 / 100 { 255 } else { 0 }]));
        for run in 0..3 {
            let mut a = big.clone();
            let t = std::time::Instant::now();
            super::inpaint_lama(&data, &mut a, &mask).unwrap();
            eprintln!("[{tag}] lama inpaint {run} {:?}", t.elapsed());
            if run == 0 {
                a.save(out.join(format!("lama_{tag}.png"))).unwrap();
            }
        }
        let small = image::imageops::resize(&img, 600, 600 * img.height() / img.width(), image::imageops::FilterType::Triangle);
        for run in 0..2 {
            let t = std::time::Instant::now();
            let up = super::upscale(&data, &small, small.width() * 4, small.height() * 4).unwrap();
            eprintln!("[{tag}] esrgan x4 {}x{} {run} {:?}", small.width(), small.height(), t.elapsed());
            if run == 0 {
                up.save(out.join(format!("esrgan_{tag}.png"))).unwrap();
            }
        }
        if super::model_ready(&data, super::Model::Isnet) {
            for run in 0..2 {
                let t = std::time::Instant::now();
                let c = super::cutout(&data, &big, 2).unwrap();
                eprintln!("[{tag}] isnet cutout {run} {:?}", t.elapsed());
                if run == 0 {
                    c.save(out.join(format!("isnet_{tag}.png"))).unwrap();
                }
            }
        }
    }
}
