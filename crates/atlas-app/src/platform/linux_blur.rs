//! Native Wayland background blur via `ext-background-effect-v1` (GNOME 51+ / Mutter,
//! KDE Plasma 6.7+, Niri, etc.) with automatic fallback to `org_kde_kwin_blur` for older
//! KDE KWin sessions.
//!
//! Connects to winit's existing `wl_display` using a dedicated Wayland `EventQueue` so it
//! never interferes with winit's own event dispatch, and uses `ObjectId::from_ptr` so
//! dropping the proxy never destroys winit's `wl_surface`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use rust_glass::winit::raw_window_handle::{
    HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use rust_glass::winit::window::Window;
use rust_glass::{Corner, vec2};

#[cfg(target_os = "linux")]
use wayland_backend::client::{Backend, ObjectId};
#[cfg(target_os = "linux")]
use wayland_client::protocol::wl_compositor::WlCompositor;
#[cfg(target_os = "linux")]
use wayland_client::protocol::wl_region::WlRegion;
#[cfg(target_os = "linux")]
use wayland_client::protocol::wl_registry::{self, WlRegistry};
#[cfg(target_os = "linux")]
use wayland_client::protocol::wl_surface::WlSurface;
#[cfg(target_os = "linux")]
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
#[cfg(target_os = "linux")]
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::{
    self, Capability, ExtBackgroundEffectManagerV1,
};
#[cfg(target_os = "linux")]
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1;
#[cfg(target_os = "linux")]
use wayland_protocols_plasma::blur::client::org_kde_kwin_blur::OrgKdeKwinBlur;
#[cfg(target_os = "linux")]
use wayland_protocols_plasma::blur::client::org_kde_kwin_blur_manager::OrgKdeKwinBlurManager;

/// Corner shape used to match the compositor blur mask to the rendered window outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurCorner {
    #[cfg_attr(not(test), allow(dead_code))]
    None,
    Circular(i32),
    Squircle(i32),
}

/// Computes horizontal `(x, y, width, height)` strips in surface-local coordinates
/// approximating the window's rounded or continuous-curvature squircle outline.
/// Adjacent rows with identical horizontal insets are merged to minimize Wayland messages.
pub fn build_blur_region_rects(w: i32, h: i32, corner: BlurCorner) -> Vec<(i32, i32, i32, i32)> {
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let (rx, ry, power) = match corner {
        BlurCorner::None => return vec![(0, 0, w, h)],
        BlurCorner::Circular(r) => {
            let clamped = r.max(0).min(w / 2).min(h / 2) as f32;
            if clamped < 1.0 {
                return vec![(0, 0, w, h)];
            }
            (clamped, clamped, 2.0_f32)
        }
        BlurCorner::Squircle(r) => {
            let clamped = r.max(0);
            if clamped < 1 {
                return vec![(0, 0, w, h)];
            }
            let (rad, p) = Corner::Radius(clamped as f32).resolve(vec2(w as f32, h as f32));
            (rad.x, rad.y, p)
        }
    };

    let corner_rows = (ry.ceil() as i32).min(h / 2);
    if corner_rows <= 0 {
        return vec![(0, 0, w, h)];
    }

    let mut rects = Vec::with_capacity((corner_rows as usize) * 2 + 1);
    let mut top_insets = Vec::with_capacity(corner_rows as usize);

    for row in 0..corner_rows {
        // Sample at the vertical center of the row, inset slightly by 0.5px so the
        // compositor blur never bleeds outside anti-aliased transparent window corners.
        let y_from_edge = row as f32 + 0.5;
        let u_y = ((ry - y_from_edge) / ry).clamp(0.0, 1.0);
        let x_curve = if u_y >= 1.0 {
            0.0
        } else {
            (1.0 - u_y.powf(power)).max(0.0).powf(1.0 / power)
        };
        let inset = ((rx * (1.0 - x_curve)).ceil() as i32).clamp(0, w / 2);
        top_insets.push(inset);
    }

    // Merge consecutive top rows with identical inset.
    let mut y = 0;
    while y < top_insets.len() {
        let inset = top_insets[y];
        let mut end = y + 1;
        while end < top_insets.len() && top_insets[end] == inset {
            end += 1;
        }
        let rw = w - inset * 2;
        if rw > 0 {
            rects.push((inset, y as i32, rw, (end - y) as i32));
        }
        y = end;
    }

    // Full-width center band.
    let mid_h = h - corner_rows * 2;
    if mid_h > 0 {
        rects.push((0, corner_rows, w, mid_h));
    }

    // Mirror bottom rows symmetrically.
    let mut by = 0;
    while by < top_insets.len() {
        let inset = top_insets[top_insets.len() - 1 - by];
        let mut end = by + 1;
        while end < top_insets.len() && top_insets[top_insets.len() - 1 - end] == inset {
            end += 1;
        }
        let rw = w - inset * 2;
        if rw > 0 {
            rects.push((inset, h - corner_rows + by as i32, rw, (end - by) as i32));
        }
        by = end;
    }

    rects
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AppliedBlurKey {
    enabled: bool,
    w: i32,
    h: i32,
    corner: BlurCorner,
}

#[cfg(target_os = "linux")]
struct RegistryState {
    compositor: Option<WlCompositor>,
    ext_manager: Option<ExtBackgroundEffectManagerV1>,
    ext_blur_capable: bool,
    kde_manager: Option<OrgKdeKwinBlurManager>,
}

#[cfg(target_os = "linux")]
impl Dispatch<WlRegistry, ()> for RegistryState {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" if state.compositor.is_none() => {
                    state.compositor =
                        Some(registry.bind::<WlCompositor, _, _>(name, version.min(6), qh, ()));
                }
                "ext_background_effect_manager_v1" if state.ext_manager.is_none() => {
                    state.ext_manager = Some(registry.bind::<ExtBackgroundEffectManagerV1, _, _>(
                        name,
                        version.min(1),
                        qh,
                        (),
                    ));
                }
                "org_kde_kwin_blur_manager" if state.kde_manager.is_none() => {
                    state.kde_manager = Some(registry.bind::<OrgKdeKwinBlurManager, _, _>(
                        name,
                        version.min(1),
                        qh,
                        (),
                    ));
                }
                _ => {}
            }
        }
    }
}

#[cfg(target_os = "linux")]
impl Dispatch<WlCompositor, ()> for RegistryState {
    fn event(
        _: &mut Self,
        _: &WlCompositor,
        _: <WlCompositor as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(target_os = "linux")]
impl Dispatch<WlRegion, ()> for RegistryState {
    fn event(
        _: &mut Self,
        _: &WlRegion,
        _: <WlRegion as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(target_os = "linux")]
impl Dispatch<ExtBackgroundEffectManagerV1, ()> for RegistryState {
    fn event(
        state: &mut Self,
        _: &ExtBackgroundEffectManagerV1,
        event: ext_background_effect_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_background_effect_manager_v1::Event::Capabilities { flags } = event {
            state.ext_blur_capable = match flags {
                WEnum::Value(caps) => caps.contains(Capability::Blur),
                WEnum::Unknown(bits) => (bits & 1) != 0,
            };
        }
    }
}

#[cfg(target_os = "linux")]
impl Dispatch<ExtBackgroundEffectSurfaceV1, ()> for RegistryState {
    fn event(
        _: &mut Self,
        _: &ExtBackgroundEffectSurfaceV1,
        _: <ExtBackgroundEffectSurfaceV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(target_os = "linux")]
impl Dispatch<OrgKdeKwinBlurManager, ()> for RegistryState {
    fn event(
        _: &mut Self,
        _: &OrgKdeKwinBlurManager,
        _: <OrgKdeKwinBlurManager as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(target_os = "linux")]
impl Dispatch<OrgKdeKwinBlur, ()> for RegistryState {
    fn event(
        _: &mut Self,
        _: &OrgKdeKwinBlur,
        _: <OrgKdeKwinBlur as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(target_os = "linux")]
enum BlurHandle {
    Ext(ExtBackgroundEffectSurfaceV1),
    Kde(OrgKdeKwinBlur),
    Unsupported,
}

#[cfg(target_os = "linux")]
struct SurfaceBlurEntry {
    conn: Connection,
    queue: EventQueue<RegistryState>,
    state: RegistryState,
    surface: WlSurface,
    handle: BlurHandle,
    last_applied: Option<AppliedBlurKey>,
}

// `SurfaceBlurEntry` holds Wayland client handles tied to winit's display; access is
// strictly serialized behind the global `Mutex` and only called from the main UI thread.
#[cfg(target_os = "linux")]
unsafe impl Send for SurfaceBlurEntry {}

#[cfg(target_os = "linux")]
fn blur_map() -> &'static Mutex<HashMap<usize, SurfaceBlurEntry>> {
    static MAP: OnceLock<Mutex<HashMap<usize, SurfaceBlurEntry>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(target_os = "linux")]
fn init_surface_blur(
    display_ptr: *mut std::ffi::c_void,
    surface_ptr: *mut std::ffi::c_void,
) -> Option<SurfaceBlurEntry> {
    // Safety: `display_ptr` and `surface_ptr` come from winit's live `RawDisplayHandle::Wayland`
    // and `RawWindowHandle::Wayland`. `from_foreign_display` creates its own queue and does not
    // take ownership of the display. `ObjectId::from_ptr` does not take ownership of the surface.
    let backend = unsafe { Backend::from_foreign_display(display_ptr.cast()) };
    let conn = Connection::from_backend(backend);
    let surface_id =
        unsafe { ObjectId::from_ptr(WlSurface::interface(), surface_ptr.cast()) }.ok()?;
    let surface = WlSurface::from_id(&conn, surface_id).ok()?;

    let mut queue = conn.new_event_queue::<RegistryState>();
    let qh = queue.handle();
    let _registry = conn.display().get_registry(&qh, ());

    let mut state = RegistryState {
        compositor: None,
        ext_manager: None,
        ext_blur_capable: false,
        kde_manager: None,
    };

    // First roundtrip receives globals; second receives initial `capabilities` event after bind.
    if let Err(e) = queue.roundtrip(&mut state) {
        log::warn!("Wayland blur registry roundtrip failed: {e}");
        return None;
    }
    if state.ext_manager.is_some()
        && let Err(e) = queue.roundtrip(&mut state)
    {
        log::warn!("Wayland ext_background_effect capabilities roundtrip failed: {e}");
    }

    let handle = if let Some(ref ext) = state.ext_manager {
        if state.ext_blur_capable {
            log::info!("Enabling native Wayland background blur via ext-background-effect-v1");
        } else {
            log::info!(
                "ext-background-effect-v1 advertised without initial blur capability; registering surface for future updates"
            );
        }
        BlurHandle::Ext(ext.get_background_effect(&surface, &qh, ()))
    } else if let Some(ref kde) = state.kde_manager {
        log::info!("Enabling native Wayland background blur via org_kde_kwin_blur fallback");
        BlurHandle::Kde(kde.create(&surface, &qh, ()))
    } else {
        log::info!(
            "Wayland compositor does not advertise ext-background-effect-v1 or org_kde_kwin_blur"
        );
        BlurHandle::Unsupported
    };

    Some(SurfaceBlurEntry {
        conn,
        queue,
        state,
        surface,
        handle,
        last_applied: None,
    })
}

/// Applies or clears native Wayland background blur for `window`.
/// Safe no-op on X11, non-Linux Unix, or Wayland compositors without blur protocol support.
///
/// Because `ext-background-effect-v1` blur regions are double-buffered, the updated region is
/// flushed immediately and committed atomically on the next `wl_surface.commit` (when wgpu
/// presents the frame). Passing `commit_now = true` also triggers an explicit commit right away
/// (useful when toggling blur without resizing).
#[cfg(target_os = "linux")]
pub fn apply_window_blur(window: &Window, enabled: bool, corner: BlurCorner, commit_now: bool) {
    let Ok(display_h) = window.display_handle() else {
        return;
    };
    let Ok(window_h) = window.window_handle() else {
        return;
    };
    let (RawDisplayHandle::Wayland(dh), RawWindowHandle::Wayland(wh)) =
        (display_h.as_raw(), window_h.as_raw())
    else {
        return;
    };

    let scale = window.scale_factor().max(0.1);
    let inner = window.inner_size();
    let w = (inner.width as f64 / scale).round() as i32;
    let h = (inner.height as f64 / scale).round() as i32;
    if w <= 0 || h <= 0 {
        return;
    }

    let key = AppliedBlurKey {
        enabled,
        w,
        h,
        corner,
    };
    let surface_key = wh.surface.as_ptr() as usize;

    let Ok(mut map) = blur_map().lock() else {
        return;
    };
    let entry = match map.get_mut(&surface_key) {
        Some(e) => e,
        None => {
            let Some(new_entry) = init_surface_blur(dh.display.as_ptr(), wh.surface.as_ptr())
            else {
                return;
            };
            map.entry(surface_key).or_insert(new_entry)
        }
    };

    // Process any pending compositor capability updates without blocking.
    let _ = entry.queue.dispatch_pending(&mut entry.state);

    if entry.last_applied == Some(key) {
        return;
    }

    let Some(ref compositor) = entry.state.compositor else {
        return;
    };

    match &entry.handle {
        BlurHandle::Ext(ext_surface) => {
            if enabled && entry.state.ext_blur_capable {
                let qh = entry.queue.handle();
                let region = compositor.create_region(&qh, ());
                for (rx, ry, rw, rh) in build_blur_region_rects(w, h, corner) {
                    region.add(rx, ry, rw, rh);
                }
                ext_surface.set_blur_region(Some(&region));
                region.destroy();
            } else {
                ext_surface.set_blur_region(None);
            }
            if commit_now {
                entry.surface.commit();
            }
            let _ = entry.conn.flush();
            entry.last_applied = Some(key);
        }
        BlurHandle::Kde(kde_blur) => {
            if enabled {
                let qh = entry.queue.handle();
                let region = compositor.create_region(&qh, ());
                for (rx, ry, rw, rh) in build_blur_region_rects(w, h, corner) {
                    region.add(rx, ry, rw, rh);
                }
                kde_blur.set_region(Some(&region));
                region.destroy();
            } else {
                kde_blur.set_region(None);
            }
            kde_blur.commit();
            if commit_now {
                entry.surface.commit();
            }
            let _ = entry.conn.flush();
            entry.last_applied = Some(key);
        }
        BlurHandle::Unsupported => {
            entry.last_applied = Some(key);
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn apply_window_blur(_window: &Window, _enabled: bool, _corner: BlurCorner, _commit_now: bool) {
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_corner_returns_single_rect() {
        assert_eq!(
            build_blur_region_rects(750, 475, BlurCorner::None),
            vec![(0, 0, 750, 475)]
        );
    }

    #[test]
    fn empty_size_returns_no_rects() {
        assert!(build_blur_region_rects(0, 100, BlurCorner::Squircle(24)).is_empty());
        assert!(build_blur_region_rects(100, -5, BlurCorner::Circular(12)).is_empty());
    }

    #[test]
    fn rounded_region_covers_height_and_insets_corners() {
        let rects = build_blur_region_rects(750, 475, BlurCorner::Squircle(24));
        assert!(!rects.is_empty());
        let total_rows: i32 = rects.iter().map(|r| r.3).sum();
        assert_eq!(total_rows, 475);
        // Top and bottom corner strips are narrower than the center band.
        let top = rects.first().unwrap();
        let bottom = rects.last().unwrap();
        assert!(top.0 > 0 && top.2 < 750);
        assert_eq!(top.0, bottom.0);
        assert_eq!(top.2, bottom.2);
        // Center band spans the full width.
        assert!(rects.iter().any(|r| r.0 == 0 && r.2 == 750));
    }

    #[test]
    fn circular_region_is_symmetric() {
        let rects = build_blur_region_rects(750, 60, BlurCorner::Circular(12));
        let total_rows: i32 = rects.iter().map(|r| r.3).sum();
        assert_eq!(total_rows, 60);
        let top = rects.first().unwrap();
        let bottom = rects.last().unwrap();
        assert_eq!((top.0, top.2), (bottom.0, bottom.2));
    }
}
