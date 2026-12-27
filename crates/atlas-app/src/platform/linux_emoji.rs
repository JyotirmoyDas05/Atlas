//! Linux color emoji & Unicode symbol rasterizer backed by system fonts via `pango-view`
//! (e.g. `Noto Color Emoji` + `Noto Sans`), decoded into optically centered 96x96 straight-alpha
//! RGBA8 bitmaps. Gracefully returns `None` if `pango-view` is unavailable so the UI falls back
//! to `rust-glass`'s `cosmic-text` renderer. Mirrors the exact public API of `emoji_render.rs`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};

use image::imageops::FilterType;
use crate::sync::MutexExt;

const EMOJI_TEX_SIZE: u32 = 96;
const MAX_GLYPH_SPAN: u32 = 84;
const BATCH_LIMIT: usize = 16;
const WORKER_PARALLELISM: usize = 4;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
static PANGO_AVAILABLE: OnceLock<bool> = OnceLock::new();
static EMOJI_FONT_SPEC: OnceLock<String> = OnceLock::new();
static SYMBOL_FONT_SPEC: OnceLock<String> = OnceLock::new();

#[derive(Clone)]
pub struct EmojiBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct RenderReq {
    key: String,
    glyph: String,
    is_symbol: bool,
}

#[derive(Clone)]
pub struct EmojiRasterCache {
    cache: Arc<Mutex<HashMap<String, Option<EmojiBitmap>>>>,
    pending: Arc<Mutex<HashSet<String>>>,
    tx: Sender<RenderReq>,
}

impl EmojiRasterCache {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let cache: Arc<Mutex<HashMap<String, Option<EmojiBitmap>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let pending: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
        let (tx, rx) = mpsc::channel::<RenderReq>();

        let cache_bg = cache.clone();
        let pending_bg = pending.clone();
        std::thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                let mut batch = vec![first];
                while batch.len() < BATCH_LIMIT {
                    match rx.try_recv() {
                        Ok(next) => batch.push(next),
                        Err(_) => break,
                    }
                }

                let results: Vec<(String, Option<EmojiBitmap>)> = if has_pango_view() {
                    rasterize_batch(&batch)
                } else {
                    batch.into_iter().map(|r| (r.key, None)).collect()
                };

                {
                    let mut c = cache_bg.lock_ok();
                    let mut p = pending_bg.lock_ok();
                    for (k, bmp) in results {
                        p.remove(&k);
                        c.insert(k, bmp);
                    }
                }
                wake();
            }
        });

        Self { cache, pending, tx }
    }

    pub fn cache_key(glyph: &str, is_symbol: bool) -> String {
        if is_symbol {
            format!("sym:{glyph}")
        } else {
            format!("emj:{glyph}")
        }
    }

    /// Returns cached RGBA bitmap if ready, or schedules background rendering on first request.
    pub fn request(&self, glyph: &str, is_symbol: bool) -> Option<EmojiBitmap> {
        let key = Self::cache_key(glyph, is_symbol);
        if let Some(found) = self.cache.lock_ok().get(&key) {
            return found.clone();
        }
        let mut pend = self.pending.lock_ok();
        if pend.insert(key.clone()) {
            let _ = self.tx.send(RenderReq {
                key,
                glyph: glyph.to_string(),
                is_symbol,
            });
        }
        None
    }
}

fn command_exists(name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| dir.join(name).is_file())
}

fn has_pango_view() -> bool {
    *PANGO_AVAILABLE.get_or_init(|| command_exists("pango-view"))
}

fn fc_match_family(pattern: &str, fallback: &str) -> String {
    if let Ok(out) = Command::new("fc-match")
        .args(["-f", "%{family}\n", pattern])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        && out.status.success()
    {
        let fam = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if !fam.is_empty() {
            return fam;
        }
    }
    fallback.to_string()
}

fn emoji_font_spec() -> &'static str {
    EMOJI_FONT_SPEC.get_or_init(|| {
        let fam = fc_match_family("emoji", "Noto Color Emoji");
        format!("{fam} 56")
    })
}

fn symbol_font_spec() -> &'static str {
    SYMBOL_FONT_SPEC.get_or_init(|| {
        let fam = fc_match_family("sans-serif", "Sans");
        format!("{fam} 48")
    })
}

fn temp_png_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    base.join(format!("atlas-emoji-{}-{seq}.png", std::process::id()))
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn rasterize_batch(batch: &[RenderReq]) -> Vec<(String, Option<EmojiBitmap>)> {
    if batch.len() <= 1 {
        return batch
            .iter()
            .map(|r| (r.key.clone(), rasterize_one(&r.glyph, r.is_symbol)))
            .collect();
    }
    let chunk_size = batch.len().div_ceil(WORKER_PARALLELISM).max(1);
    std::thread::scope(|scope| {
        let handles: Vec<_> = batch
            .chunks(chunk_size)
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|r| (r.key.clone(), rasterize_one(&r.glyph, r.is_symbol)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut out = Vec::with_capacity(batch.len());
        for h in handles {
            if let Ok(mut part) = h.join() {
                out.append(&mut part);
            }
        }
        out
    })
}

fn rasterize_one(glyph: &str, is_symbol: bool) -> Option<EmojiBitmap> {
    if glyph.is_empty() {
        return None;
    }
    let tmp = temp_png_path();
    let _guard = TempFileGuard(tmp.clone());

    let font = if is_symbol {
        symbol_font_spec()
    } else {
        emoji_font_spec()
    };
    let text_arg = format!("--text={glyph}");
    let out_arg = format!("--output={}", tmp.to_string_lossy());

    let status = Command::new("pango-view")
        .args([
            "-q",
            "--backend=cairo",
            "--background=transparent",
            "--foreground=#ffffff",
            "--pixels",
            "--margin=6",
            &format!("--font={font}"),
            &text_arg,
            &out_arg,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    if !status.success() {
        return None;
    }

    decode_and_center(&tmp)
}

fn decode_and_center(path: &Path) -> Option<EmojiBitmap> {
    let bytes = fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    let src_rgba = img.to_rgba8();
    let (sw, sh) = src_rgba.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }

    // Crop tight to visible pixels so large margins never shrink the glyph
    let mut min_x = sw;
    let mut min_y = sh;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    for y in 0..sh {
        for x in 0..sw {
            if src_rgba.get_pixel(x, y)[3] > 12 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if max_x < min_x || max_y < min_y {
        return None;
    }

    let crop_w = max_x - min_x + 1;
    let crop_h = max_y - min_y + 1;
    let cropped = image::imageops::crop_imm(&src_rgba, min_x, min_y, crop_w, crop_h).to_image();
    let fitted = if crop_w > MAX_GLYPH_SPAN || crop_h > MAX_GLYPH_SPAN {
        image::DynamicImage::ImageRgba8(cropped)
            .resize(MAX_GLYPH_SPAN, MAX_GLYPH_SPAN, FilterType::Lanczos3)
            .to_rgba8()
    } else {
        cropped
    };

    let (fw, fh) = fitted.dimensions();
    let mut canvas = vec![0u8; (EMOJI_TEX_SIZE * EMOJI_TEX_SIZE * 4) as usize];
    let ox = ((EMOJI_TEX_SIZE.saturating_sub(fw)) / 2) as usize;
    let oy = ((EMOJI_TEX_SIZE.saturating_sub(fh)) / 2) as usize;
    let dst_stride = EMOJI_TEX_SIZE as usize * 4;
    let src_stride = fw as usize * 4;
    let raw = fitted.into_raw();

    for row in 0..fh as usize {
        let dy = oy + row;
        if dy >= EMOJI_TEX_SIZE as usize {
            break;
        }
        let copy_len = src_stride.min((EMOJI_TEX_SIZE as usize - ox) * 4);
        let dst_start = dy * dst_stride + ox * 4;
        let src_start = row * src_stride;
        canvas[dst_start..dst_start + copy_len].copy_from_slice(&raw[src_start..src_start + copy_len]);
    }

    Some(EmojiBitmap {
        width: EMOJI_TEX_SIZE,
        height: EMOJI_TEX_SIZE,
        rgba: canvas,
    })
}
