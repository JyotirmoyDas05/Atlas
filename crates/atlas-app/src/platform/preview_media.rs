//! Async File Search media preview loader:
//! - Static images (PNG, JPEG, WebP, BMP) decoded & resized cleanly via `image`
//! - Animated GIFs decoded into timed RGBA frames via `image::codecs::gif`
//! - Videos & PDFs rendered via Windows `IShellItemImageFactory` high-res thumbnails

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use image::AnimationDecoder;
use image::codecs::gif::GifDecoder;
use image::imageops::FilterType;
use rust_glass::Waker;

const MAX_PREVIEW_W: u32 = 1920;
const MAX_PREVIEW_H: u32 = 1200;
const MAX_GIF_W: u32 = 960;
const MAX_GIF_H: u32 = 600;
const MAX_GIF_FRAMES: usize = 60;

#[derive(Clone)]
pub struct PreviewFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub delay: Duration,
    pub has_transparency: bool,
}

#[derive(Clone)]
pub enum PreviewMedia {
    Static(PreviewFrame),
    Animated(Vec<PreviewFrame>),
    VideoPoster(PreviewFrame),
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Svg,
    Gif,
    Video,
    Audio,
    DocumentThumb,
}

pub fn classify_media(path: &str, is_dir: bool) -> Option<MediaKind> {
    if is_dir {
        return None;
    }
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "svg" => Some(MediaKind::Svg),
        "gif" => Some(MediaKind::Gif),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" => Some(MediaKind::Image),
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" => Some(MediaKind::Video),
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "opus" | "wma" | "aiff" => {
            Some(MediaKind::Audio)
        }
        "pdf" | "docx" | "pptx" | "xlsx" => Some(MediaKind::DocumentThumb),
        _ => None,
    }
}

pub struct MediaPreviewCache {
    loaded: Arc<Mutex<HashMap<String, PreviewMedia>>>,
    inflight: Arc<Mutex<HashSet<String>>>,
    tx: Sender<(String, MediaKind)>,
}

impl MediaPreviewCache {
    pub fn new(waker_slot: Arc<Mutex<Option<Waker>>>) -> Self {
        let loaded: Arc<Mutex<HashMap<String, PreviewMedia>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let inflight: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
        let (tx, rx) = mpsc::channel::<(String, MediaKind)>();

        let loaded_bg = loaded.clone();
        let inflight_bg = inflight.clone();
        std::thread::spawn(move || {
            #[cfg(windows)]
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(
                    None,
                    windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
                );
            }
            while let Ok((path, kind)) = rx.recv() {
                let media = load_media(&path, kind);
                {
                    let mut map = loaded_bg.lock().unwrap();
                    // Keep cache bounded to ~24 recent previews
                    if map.len() > 24 {
                        map.clear();
                    }
                    map.insert(path.clone(), media);
                }
                inflight_bg.lock().unwrap().remove(&path);
                if let Some(w) = waker_slot.lock().unwrap().as_ref() {
                    w.wake();
                }
            }
            #[cfg(windows)]
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        });

        Self { loaded, inflight, tx }
    }

    pub fn get_or_request(&self, path: &str, kind: MediaKind) -> Option<PreviewMedia> {
        if let Some(m) = self.loaded.lock().unwrap().get(path) {
            return Some(m.clone());
        }
        let mut set = self.inflight.lock().unwrap();
        if set.insert(path.to_string()) {
            let _ = self.tx.send((path.to_string(), kind));
        }
        None
    }
}

fn load_media(path: &str, kind: MediaKind) -> PreviewMedia {
    match kind {
        MediaKind::Image => decode_static_image(path)
            .map(PreviewMedia::Static)
            .unwrap_or(PreviewMedia::None),
        MediaKind::Svg => decode_svg(path)
            .map(PreviewMedia::Static)
            .unwrap_or(PreviewMedia::None),
        MediaKind::Gif => decode_gif(path)
            .map(|frames| {
                if frames.len() <= 1 {
                    frames
                        .into_iter()
                        .next()
                        .map(PreviewMedia::Static)
                        .unwrap_or(PreviewMedia::None)
                } else {
                    PreviewMedia::Animated(frames)
                }
            })
            .unwrap_or(PreviewMedia::None),
        MediaKind::Video => extract_shell_thumbnail(path)
            .map(PreviewMedia::VideoPoster)
            .unwrap_or(PreviewMedia::None),
        MediaKind::Audio => PreviewMedia::None,
        MediaKind::DocumentThumb => extract_shell_thumbnail(path)
            .map(PreviewMedia::Static)
            .unwrap_or(PreviewMedia::None),
    }
}

fn decode_svg(path: &str) -> Option<PreviewFrame> {
    let data = std::fs::read(path).ok()?;
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(&data, &opt).ok()?;
    let sz = tree.size();
    let sw = sz.width().max(1.0);
    let sh = sz.height().max(1.0);
    // Keep a small transparent breathing margin so strokes touching the viewBox never clip
    let pad = 24.0_f32;
    let max_inner_w = 1280.0 - pad * 2.0;
    let max_inner_h = 800.0 - pad * 2.0;
    let scale = (max_inner_w / sw).min(max_inner_h / sh);
    let inner_w = (sw * scale).round().max(32.0);
    let inner_h = (sh * scale).round().max(32.0);
    let pw = ((inner_w + pad * 2.0) as u32).clamp(32, 1280);
    let ph = ((inner_h + pad * 2.0) as u32).clamp(32, 800);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph)?;
    let sx = inner_w / sw;
    let sy = inner_h / sh;
    let tx = (pw as f32 - inner_w) * 0.5;
    let ty = (ph as f32 - inner_h) * 0.5;
    let tf = resvg::tiny_skia::Transform::from_scale(sx, sy).post_translate(tx, ty);
    resvg::render(&tree, tf, &mut pixmap.as_mut());
    // tiny_skia produces premultiplied RGBA; convert back to straight RGBA for wgpu upload
    let mut rgba = pixmap.take();
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            px[0] = ((px[0] as u32 * 255) / a).min(255) as u8;
            px[1] = ((px[1] as u32 * 255) / a).min(255) as u8;
            px[2] = ((px[2] as u32 * 255) / a).min(255) as u8;
        }
    }
    Some(PreviewFrame {
        width: pw,
        height: ph,
        rgba,
        delay: Duration::ZERO,
        has_transparency: true,
    })
}

fn decode_static_image(path: &str) -> Option<PreviewFrame> {
    let img = image::open(path).ok()?;
    let resized = if img.width() > MAX_PREVIEW_W || img.height() > MAX_PREVIEW_H {
        img.resize(MAX_PREVIEW_W, MAX_PREVIEW_H, FilterType::Lanczos3)
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let raw = rgba.into_raw();
    let has_transparency = raw.chunks_exact(4).any(|px| px[3] < 245);
    Some(PreviewFrame {
        width: w,
        height: h,
        rgba: raw,
        delay: Duration::ZERO,
        has_transparency,
    })
}

fn decode_gif(path: &str) -> Option<Vec<PreviewFrame>> {
    let file = File::open(path).ok()?;
    let decoder = GifDecoder::new(BufReader::new(file)).ok()?;
    let mut frames = Vec::new();
    for frame in decoder.into_frames().take(MAX_GIF_FRAMES).flatten() {
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = num.checked_div(den).map(|v| v.max(25)).unwrap_or(80);
        let dyn_img = image::DynamicImage::ImageRgba8(frame.into_buffer());
        let resized = if dyn_img.width() > MAX_GIF_W || dyn_img.height() > MAX_GIF_H {
            dyn_img.resize(MAX_GIF_W, MAX_GIF_H, FilterType::CatmullRom)
        } else {
            dyn_img
        };
        let rgba = resized.to_rgba8();
        let (w, h) = rgba.dimensions();
        if w > 0 && h > 0 {
            let raw = rgba.into_raw();
            let has_transparency = raw.chunks_exact(4).any(|px| px[3] < 245);
            frames.push(PreviewFrame {
                width: w,
                height: h,
                rgba: raw,
                delay: Duration::from_millis(ms as u64),
                has_transparency,
            });
        }
    }
    if frames.is_empty() { None } else { Some(frames) }
}

#[cfg(windows)]
fn extract_shell_thumbnail(path: &str) -> Option<PreviewFrame> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GetDIBits, GetObjectW, HBITMAP, HGDIOBJ,
    };
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_RESIZETOFIT,
        SIIGBF_THUMBNAILONLY,
    };
    use windows::core::PCWSTR;

    let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let hbmp: HBITMAP = factory
            .GetImage(
                SIZE { cx: MAX_PREVIEW_W as i32, cy: MAX_PREVIEW_H as i32 },
                SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT,
            )
            .ok()?;

        let mut bm = BITMAP::default();
        if GetObjectW(
            HGDIOBJ(hbmp.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut _),
        ) == 0
        {
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
            return None;
        }
        let w = bm.bmWidth.max(0) as u32;
        let h = bm.bmHeight.max(0) as u32;
        if w == 0 || h == 0 {
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
            return None;
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let hdc = CreateCompatibleDC(None);
        let lines = GetDIBits(
            hdc,
            hbmp,
            0,
            h,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(hdc);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        if lines == 0 {
            return None;
        }

        // Convert BGRA -> RGBA (force opaque alpha if Shell returned 0-alpha thumbnail)
        let mut any_alpha = false;
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
            if px[3] != 0 {
                any_alpha = true;
            }
        }
        if !any_alpha {
            for px in bgra.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }
        Some(PreviewFrame {
            width: w,
            height: h,
            rgba: bgra,
            delay: Duration::ZERO,
            has_transparency: false,
        })
    }
}

#[cfg(not(windows))]
fn extract_shell_thumbnail(_path: &str) -> Option<PreviewFrame> {
    None
}
