//! Native Windows Shell app enumeration (`shell:AppsFolder`) and on-demand high-DPI
//! icon extraction on a dedicated COM STA worker thread (`IShellItemImageFactory` +
//! `SHGetImageList`, zero shortcut overlay arrows).

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItemImageFactory,
    KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHFILEINFOW, SHGFI_SYSICONINDEX,
    SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SHGetImageList, SHGetKnownFolderItem, SHIL_EXTRALARGE,
    SHIL_LARGE, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
    SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::{Interface, PCWSTR, PWSTR};

#[derive(Clone)]
pub struct IconPixels {
    pub width: u32,
    pub height: u32,
    /// Straight (non-premultiplied) RGBA8 pixels ready for `rust_glass::Context::add_image`.
    pub rgba: Vec<u8>,
}

#[derive(Clone)]
pub struct ShellAppRecord {
    pub name: String,
    pub launch_target: String,
    pub file_path: Option<String>,
    pub category: String,
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

unsafe fn take_pwstr(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let s = unsafe { p.to_string().ok() };
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

/// Converts a 32-bit Windows HBITMAP (BGRA, possibly premultiplied) into straight RGBA8.
unsafe fn hbitmap_to_rgba(hbmp: HBITMAP, mask_hbmp: Option<HBITMAP>) -> Option<IconPixels> {
    let mut bmp = BITMAP::default();
    let got = unsafe {
        GetObjectW(
            hbmp,
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut _ as *mut _),
        )
    };
    if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
        return None;
    }
    let w = bmp.bmWidth as u32;
    let h = bmp.bmHeight as u32;
    let mut bgra = vec![0u8; (w * h * 4) as usize];

    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bmp.bmWidth,
            biHeight: -bmp.bmHeight,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let hdc = unsafe { GetDC(None) };
    let scanlines = unsafe {
        GetDIBits(
            hdc,
            hbmp,
            0,
            h,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };

    let any_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
    let mut mask_bgra: Option<Vec<u8>> = None;
    if !any_alpha && let Some(mask) = mask_hbmp {
        let mut mbuf = vec![0u8; (w * h * 4) as usize];
        let mut mbmi = bmi;
        let mlines = unsafe {
            GetDIBits(
                hdc,
                mask,
                0,
                h,
                Some(mbuf.as_mut_ptr() as *mut _),
                &mut mbmi,
                DIB_RGB_COLORS,
            )
        };
        if mlines > 0 {
            mask_bgra = Some(mbuf);
        }
    }
    unsafe { ReleaseDC(None, hdc) };

    if scanlines == 0 {
        return None;
    }

    let is_premul = any_alpha
        && bgra
            .chunks_exact(4)
            .all(|px| px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);

    let mut rgba = Vec::with_capacity(bgra.len());
    for (idx, px) in bgra.chunks_exact(4).enumerate() {
        let (mut r, mut g, mut b, mut a) = (px[2], px[1], px[0], px[3]);
        if !any_alpha {
            if let Some(m) = &mask_bgra {
                a = 255u8.saturating_sub(m[idx * 4]);
            } else {
                a = if r != 0 || g != 0 || b != 0 { 255 } else { 0 };
            }
        } else if is_premul && a > 0 && a < 255 {
            let af = a as u32;
            r = ((r as u32 * 255 + af / 2) / af).min(255) as u8;
            g = ((g as u32 * 255 + af / 2) / af).min(255) as u8;
            b = ((b as u32 * 255 + af / 2) / af).min(255) as u8;
        }
        rgba.push(r);
        rgba.push(g);
        rgba.push(b);
        rgba.push(a);
    }

    if !rgba.chunks_exact(4).any(|px| px[3] > 8) {
        return None;
    }

    Some(IconPixels { width: w, height: h, rgba })
}

unsafe fn hicon_to_rgba(hicon: HICON) -> Option<IconPixels> {
    let mut info = ICONINFO::default();
    if unsafe { GetIconInfo(hicon, &mut info) }.is_err() {
        return None;
    }
    let result = if !info.hbmColor.is_invalid() {
        let mask = (!info.hbmMask.is_invalid()).then_some(info.hbmMask);
        unsafe { hbitmap_to_rgba(info.hbmColor, mask) }
    } else {
        None
    };
    if !info.hbmColor.is_invalid() {
        let _ = unsafe { DeleteObject(info.hbmColor) };
    }
    if !info.hbmMask.is_invalid() {
        let _ = unsafe { DeleteObject(info.hbmMask) };
    }
    result
}

unsafe fn extract_shell_item_icon(item: &IShellItem, size: i32) -> Option<IconPixels> {
    let factory: IShellItemImageFactory = item.cast().ok()?;
    let hbmp = unsafe {
        factory
            .GetImage(SIZE { cx: size, cy: size }, SIIGBF_RESIZETOFIT | SIIGBF_ICONONLY)
            .ok()?
    };
    let pixels = unsafe { hbitmap_to_rgba(hbmp, None) };
    let _ = unsafe { DeleteObject(hbmp) };
    pixels
}

fn categorize_app(name: &str, path_hint: &str) -> String {
    let n = name.to_ascii_lowercase();
    let p = path_hint.to_ascii_lowercase();
    if n.contains("code")
        || n.contains("studio")
        || n.contains("terminal")
        || n.contains("powershell")
        || n.contains("git")
        || n.contains("docker")
        || n.contains("cursor")
        || n.contains("antigravity")
        || n.contains("t3 code")
        || n.contains("python")
        || n.contains("postman")
        || n.contains("nsight")
        || p.contains("code.exe")
        || p.contains("wt.exe")
    {
        return "Developer".into();
    }
    if n.contains("chrome")
        || n.contains("brave")
        || n.contains("edge")
        || n.contains("firefox")
        || n.contains("zen")
        || n.contains("arc")
        || n.contains("opera")
    {
        return "Browser".into();
    }
    if n.contains("photoshop")
        || n.contains("after effects")
        || n.contains("premiere")
        || n.contains("illustrator")
        || n.contains("figma")
        || n.contains("blender")
        || n.contains("paint")
    {
        return "Design".into();
    }
    if n.contains("settings") || n.contains("control panel") || n.contains("task manager") {
        return "System".into();
    }
    "Application".into()
}

/// Fast (< 30ms) enumeration of all native Windows applications from `shell:AppsFolder`
/// without blocking on icon extraction.
pub fn scan_shell_apps_fast() -> Vec<ShellAppRecord> {
    let mut apps = Vec::new();
    let mut seen = HashSet::new();

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let folder: Result<IShellItem, _> =
            SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None);
        if let Ok(folder) = folder
            && let Ok(enumerator) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems)
        {
            loop {
                let mut batch: [Option<IShellItem>; 32] = Default::default();
                let mut fetched = 0u32;
                if enumerator.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                    break;
                }
                for item in batch.into_iter().take(fetched as usize).flatten() {
                    let Some(name) = item
                        .GetDisplayName(SIGDN_NORMALDISPLAY)
                        .ok()
                        .and_then(|p| take_pwstr(p))
                    else {
                        continue;
                    };
                    let lower = name.to_ascii_lowercase();
                    if name.trim().is_empty()
                        || lower.contains("uninstall")
                        || lower.contains("readme")
                        || lower.contains("manual")
                        || lower.contains("documentation")
                        || lower.contains("website")
                        || lower.contains("release notes")
                        || lower.contains("license")
                        || !seen.insert(lower)
                    {
                        continue;
                    }

                    let aumid = item
                        .GetDisplayName(SIGDN_PARENTRELATIVEPARSING)
                        .ok()
                        .and_then(|p| take_pwstr(p));
                    let file_path = item
                        .GetDisplayName(SIGDN_FILESYSPATH)
                        .ok()
                        .and_then(|p| take_pwstr(p));

                    let launch_target = if let Some(id) = aumid {
                        format!("shell:AppsFolder\\{id}")
                    } else if let Some(fp) = &file_path {
                        fp.clone()
                    } else {
                        continue;
                    };

                    let category = categorize_app(&name, file_path.as_deref().unwrap_or(&launch_target));
                    apps.push(ShellAppRecord {
                        name,
                        launch_target,
                        file_path,
                        category,
                    });
                }
            }
        }
        CoUninitialize();
    }

    apps
}

unsafe fn extract_app_icon_sta(launch_target: &str, file_path: Option<&str>) -> Option<IconPixels> {
    // Prefer real target `.exe` first when available (zero shortcut overlays), then `shell:AppsFolder\<AUMID>`
    if let Some(fp) = file_path {
        let wide = to_wide(fp);
        if let Ok(item) = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None) }
            && let Some(px) = unsafe { extract_shell_item_icon(&item, 64) }
        {
            return Some(px);
        }
    }
    let wide = to_wide(launch_target);
    if let Ok(item) = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None) }
        && let Some(px) = unsafe { extract_shell_item_icon(&item, 64) }
    {
        return Some(px);
    }
    None
}

unsafe fn extract_file_icon_sta(path: &str, is_dir: bool) -> Option<IconPixels> {
    if !is_dir && Path::new(path).exists() {
        let ext = Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());
        if matches!(ext.as_deref(), Some("exe" | "ico" | "png" | "jpg" | "jpeg" | "webp")) {
            let wide = to_wide(path);
            if let Ok(item) = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None) }
                && let Some(px) = unsafe { extract_shell_item_icon(&item, 48) }
            {
                return Some(px);
            }
        }
    }

    let dummy = if is_dir {
        "folder".to_string()
    } else {
        let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext.is_empty() {
            "file".to_string()
        } else {
            format!("dummy.{ext}")
        }
    };
    let wide = to_wide(&dummy);
    let attrs = if is_dir {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    let mut sfi = SHFILEINFOW::default();
    let ok = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            attrs,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if ok == 0 {
        return None;
    }

    let img_list: IImageList = unsafe {
        SHGetImageList(SHIL_EXTRALARGE as i32)
            .or_else(|_| SHGetImageList(SHIL_LARGE as i32))
            .ok()?
    };
    let hicon = unsafe { img_list.GetIcon(sfi.iIcon, ILD_TRANSPARENT.0).ok()? };
    let pixels = unsafe { hicon_to_rgba(hicon) };
    let _ = unsafe { DestroyIcon(hicon) };
    pixels
}

enum IconRequest {
    App {
        key: String,
        launch_target: String,
        file_path: Option<String>,
    },
    File {
        key: String,
        path: String,
        is_dir: bool,
    },
}

/// On-demand native Windows Shell icon cache backed by a single COM STA worker thread.
#[derive(Clone)]
pub struct ShellIconCache {
    map: Arc<Mutex<HashMap<String, Option<IconPixels>>>>,
    pending: Arc<Mutex<HashSet<String>>>,
    tx: Sender<IconRequest>,
}

impl ShellIconCache {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let map = Arc::new(Mutex::new(HashMap::new()));
        let pending = Arc::new(Mutex::new(HashSet::new()));
        let (tx, rx) = mpsc::channel::<IconRequest>();

        let map_w = map.clone();
        let pending_w = pending.clone();
        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            while let Ok(req) = rx.recv() {
                let (key, px) = match req {
                    IconRequest::App {
                        key,
                        launch_target,
                        file_path,
                    } => {
                        let px = extract_app_icon_sta(&launch_target, file_path.as_deref());
                        (key, px)
                    }
                    IconRequest::File { key, path, is_dir } => {
                        let px = extract_file_icon_sta(&path, is_dir);
                        (key, px)
                    }
                };
                map_w.lock().unwrap().insert(key.clone(), px);
                pending_w.lock().unwrap().remove(&key);
                wake();
            }
            CoUninitialize();
        });

        Self { map, pending, tx }
    }

    pub fn key_for_file(path: &str, is_dir: bool) -> String {
        if is_dir {
            return "folder".into();
        }
        let ext = Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "exe" | "ico") {
            format!("file:{}", path.to_ascii_lowercase())
        } else if ext.is_empty() {
            "ext:none".into()
        } else {
            format!("ext:{ext}")
        }
    }

    pub fn get_or_request_app(
        &self,
        key: &str,
        launch_target: &str,
        file_path: Option<&str>,
    ) -> Option<IconPixels> {
        if let Some(cached) = self.map.lock().unwrap().get(key) {
            return cached.clone();
        }
        if self.pending.lock().unwrap().insert(key.to_string()) {
            let _ = self.tx.send(IconRequest::App {
                key: key.to_string(),
                launch_target: launch_target.to_string(),
                file_path: file_path.map(str::to_string),
            });
        }
        None
    }

    pub fn get_or_request_file(&self, path: &str, is_dir: bool) -> Option<IconPixels> {
        let key = Self::key_for_file(path, is_dir);
        if let Some(cached) = self.map.lock().unwrap().get(&key) {
            return cached.clone();
        }
        if self.pending.lock().unwrap().insert(key.clone()) {
            let _ = self.tx.send(IconRequest::File {
                key,
                path: path.to_string(),
                is_dir,
            });
        }
        None
    }
}
