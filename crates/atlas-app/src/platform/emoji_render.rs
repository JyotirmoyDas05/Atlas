//! Native Windows 11 3D Fluent Color Emoji & Unicode Symbol rasterizer using Direct2D + DirectWrite + WIC.
//! Zero bundled image assets — renders lazily on a dedicated STA thread directly from system `Segoe UI Emoji`
//! and `Segoe UI Symbol` fonts into straight-alpha RGBA8 bitmaps.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use crate::sync::MutexExt;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1CreateFactory, ID2D1Factory, ID2D1RenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::core::{PCWSTR, Result as WinResult};

const EMOJI_TEX_SIZE: u32 = 96;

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
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            let engine = unsafe { DWriteEmojiEngine::new().ok() };

            while let Ok(first) = rx.recv() {
                // Drain queued batch so we wake the UI once per visible grid page
                let mut batch = vec![first];
                while let Ok(next) = rx.try_recv() {
                    batch.push(next);
                    if batch.len() >= 48 {
                        break;
                    }
                }
                let mut results = Vec::with_capacity(batch.len());
                for req in batch {
                    let bmp = engine
                        .as_ref()
                        .and_then(|e| unsafe { e.rasterize(&req.glyph, req.is_symbol) });
                    results.push((req.key, bmp));
                }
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

            unsafe {
                CoUninitialize();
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

struct DWriteEmojiEngine {
    wic_bmp: IWICBitmap,
    rt: ID2D1RenderTarget,
    emoji_fmt: IDWriteTextFormat,
    symbol_fmt: IDWriteTextFormat,
    white_brush: windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
}

impl DWriteEmojiEngine {
    unsafe fn new() -> WinResult<Self> {
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        let wic_bmp = unsafe {
            wic.CreateBitmap(
                EMOJI_TEX_SIZE,
                EMOJI_TEX_SIZE,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )?
        };
        let d2d: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: Default::default(),
        };
        let rt = unsafe { d2d.CreateWicBitmapRenderTarget(&wic_bmp, &rt_props)? };
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let locale = to_wide("en-US");
        let emoji_font = to_wide("Segoe UI Emoji");
        let emoji_fmt = unsafe {
            dwrite.CreateTextFormat(
                PCWSTR(emoji_font.as_ptr()),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                56.0,
                PCWSTR(locale.as_ptr()),
            )?
        };
        unsafe {
            let _ = emoji_fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = emoji_fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        }

        let symbol_font = to_wide("Segoe UI Symbol");
        let symbol_fmt = unsafe {
            dwrite.CreateTextFormat(
                PCWSTR(symbol_font.as_ptr()),
                None,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                48.0,
                PCWSTR(locale.as_ptr()),
            )?
        };
        unsafe {
            let _ = symbol_fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = symbol_fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        }

        let white_brush = unsafe {
            rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                None,
            )?
        };

        Ok(Self {
            wic_bmp,
            rt,
            emoji_fmt,
            symbol_fmt,
            white_brush,
        })
    }

    unsafe fn rasterize(&self, glyph: &str, is_symbol: bool) -> Option<EmojiBitmap> {
        let utf16: Vec<u16> = glyph.encode_utf16().collect();
        if utf16.is_empty() {
            return None;
        }
        let s = EMOJI_TEX_SIZE as f32;
        let layout_rect = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: s,
            bottom: s,
        };
        let (fmt, opts) = if is_symbol {
            (&self.symbol_fmt, D2D1_DRAW_TEXT_OPTIONS_NONE)
        } else {
            (&self.emoji_fmt, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT)
        };

        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            self.rt.DrawText(
                &utf16,
                fmt,
                &layout_rect,
                &self.white_brush,
                opts,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            if self.rt.EndDraw(None, None).is_err() {
                return None;
            }
        }

        let stride = EMOJI_TEX_SIZE * 4;
        let mut pbgra = vec![0u8; (stride * EMOJI_TEX_SIZE) as usize];
        unsafe {
            if self.wic_bmp.CopyPixels(std::ptr::null(), stride, &mut pbgra).is_err() {
                return None;
            }
        }

        // Convert premultiplied BGRA -> straight RGBA and track visual bounds for optical centering
        let n = (EMOJI_TEX_SIZE * EMOJI_TEX_SIZE) as usize;
        let mut rgba = vec![0u8; n * 4];
        let mut min_x = EMOJI_TEX_SIZE;
        let mut min_y = EMOJI_TEX_SIZE;
        let mut max_x = 0u32;
        let mut max_y = 0u32;

        for y in 0..EMOJI_TEX_SIZE {
            for x in 0..EMOJI_TEX_SIZE {
                let idx = ((y * EMOJI_TEX_SIZE + x) * 4) as usize;
                let a = pbgra[idx + 3];
                if a == 0 {
                    continue;
                }
                if a > 12 {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
                let (r, g, b) = if a == 255 {
                    (pbgra[idx + 2], pbgra[idx + 1], pbgra[idx])
                } else {
                    let af = a as f32 / 255.0;
                    (
                        ((pbgra[idx + 2] as f32 / af).round().clamp(0.0, 255.0)) as u8,
                        ((pbgra[idx + 1] as f32 / af).round().clamp(0.0, 255.0)) as u8,
                        ((pbgra[idx] as f32 / af).round().clamp(0.0, 255.0)) as u8,
                    )
                };
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = a;
            }
        }

        if max_x < min_x || max_y < min_y {
            return None;
        }

        // Optically center the rasterized glyph within the 96x96 canvas
        let cx = (min_x + max_x) as i32 / 2;
        let cy = (min_y + max_y) as i32 / 2;
        let target = (EMOJI_TEX_SIZE as i32) / 2;
        let dx = target - cx;
        let dy = target - cy;

        let final_rgba = if dx.abs() <= 1 && dy.abs() <= 1 {
            rgba
        } else {
            let mut shifted = vec![0u8; n * 4];
            let sz = EMOJI_TEX_SIZE as i32;
            for y in 0..sz {
                let ny = y + dy;
                if !(0..sz).contains(&ny) {
                    continue;
                }
                for x in 0..sz {
                    let nx = x + dx;
                    if !(0..sz).contains(&nx) {
                        continue;
                    }
                    let src = ((y * sz + x) * 4) as usize;
                    let dst = ((ny * sz + nx) * 4) as usize;
                    shifted[dst..dst + 4].copy_from_slice(&rgba[src..src + 4]);
                }
            }
            shifted
        };

        Some(EmojiBitmap {
            width: EMOJI_TEX_SIZE,
            height: EMOJI_TEX_SIZE,
            rgba: final_rgba,
        })
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}
