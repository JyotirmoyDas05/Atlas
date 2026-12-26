//! In-preview Video & Audio playback engine powered by `ffmpeg`/`ffprobe` + `rodio` (WASAPI / ALSA / PipeWire).
//! Supports Play/Pause, live Seek, Volume/Mute, and Playback Speed (0.5x..2.0x) with clean teardown.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::buffer::SamplesBuffer;
use rodio::{OutputStream, Sink};
use rust_glass::Waker;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const VIDEO_FPS: f64 = 24.0;
const AUDIO_RATE: u32 = 44_100;
const AUDIO_CHANNELS: u16 = 2;

pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub seq: u64,
}

pub struct MediaMeta {
    pub duration_secs: f64,
    pub width: u32,
    pub height: u32,
}

/// Active playback session for a single video or audio file.
pub struct InlineMediaPlayer {
    path: String,
    is_video: bool,
    meta: Arc<Mutex<MediaMeta>>,
    latest_frame: Arc<Mutex<Option<VideoFrame>>>,
    playing: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    speed_x100: Arc<AtomicU32>,
    /// Current playback position in milliseconds.
    position_ms: Arc<AtomicU64>,
    /// Incremented on every stop/seek/speed-change so old worker threads exit immediately.
    generation: Arc<AtomicU64>,
    waker_slot: Arc<Mutex<Option<Waker>>>,
    children: Arc<Mutex<Vec<Child>>>,
}

impl InlineMediaPlayer {
    pub fn open(path: &str, is_video: bool, waker_slot: Arc<Mutex<Option<Waker>>>) -> Self {
        let meta = Arc::new(Mutex::new(MediaMeta {
            duration_secs: 0.0,
            width: 1280,
            height: 720,
        }));
        let player = Self {
            path: path.to_string(),
            is_video,
            meta: meta.clone(),
            latest_frame: Arc::new(Mutex::new(None)),
            playing: Arc::new(AtomicBool::new(false)),
            muted: Arc::new(AtomicBool::new(false)),
            speed_x100: Arc::new(AtomicU32::new(100)),
            position_ms: Arc::new(AtomicU64::new(0)),
            generation: Arc::new(AtomicU64::new(1)),
            waker_slot: waker_slot.clone(),
            children: Arc::new(Mutex::new(Vec::new())),
        };
        let p = path.to_string();
        std::thread::spawn(move || {
            if let Some(m) = probe_media(&p) {
                *meta.lock().unwrap() = m;
                if let Some(w) = waker_slot.lock().unwrap().as_ref() {
                    w.wake();
                }
            }
        });
        player
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn is_video(&self) -> bool {
        self.is_video
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Acquire)
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Acquire)
    }

    pub fn speed(&self) -> f32 {
        self.speed_x100.load(Ordering::Acquire) as f32 / 100.0
    }

    pub fn duration_secs(&self) -> f64 {
        self.meta.lock().unwrap().duration_secs
    }

    pub fn position_secs(&self) -> f64 {
        self.position_ms.load(Ordering::Acquire) as f64 / 1000.0
    }

    pub fn take_new_frame(&self, last_seq: u64) -> Option<(u64, u32, u32, Vec<u8>)> {
        let guard = self.latest_frame.lock().unwrap();
        let f = guard.as_ref()?;
        if f.seq > last_seq {
            Some((f.seq, f.width, f.height, f.rgba.clone()))
        } else {
            None
        }
    }

    pub fn toggle_play(&self) {
        if self.is_playing() {
            self.pause();
        } else {
            let pos = self.position_secs();
            let dur = self.duration_secs();
            let start = if dur > 0.5 && pos >= dur - 0.25 { 0.0 } else { pos };
            self.start_at(start);
        }
    }

    pub fn pause(&self) {
        self.playing.store(false, Ordering::Release);
        self.bump_generation_and_kill();
    }

    pub fn seek(&self, secs: f64) {
        let dur = self.duration_secs();
        let clamped = if dur > 0.0 { secs.clamp(0.0, dur) } else { secs.max(0.0) };
        self.position_ms
            .store((clamped * 1000.0) as u64, Ordering::Release);
        if self.is_playing() {
            self.start_at(clamped);
        }
    }

    pub fn toggle_mute(&self) {
        let prev = self.muted.load(Ordering::Acquire);
        self.muted.store(!prev, Ordering::Release);
    }

    pub fn set_speed(&self, speed: f32) {
        let x100 = (speed * 100.0).round().clamp(50.0, 200.0) as u32;
        self.speed_x100.store(x100, Ordering::Release);
        if self.is_playing() {
            self.start_at(self.position_secs());
        }
    }

    pub fn stop(&self) {
        self.playing.store(false, Ordering::Release);
        self.bump_generation_and_kill();
    }

    fn bump_generation_and_kill(&self) -> u64 {
        let epoch = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let mut kids = self.children.lock().unwrap();
        for mut c in kids.drain(..) {
            let _ = c.kill();
            let _ = c.wait();
        }
        epoch
    }

    fn start_at(&self, start_secs: f64) {
        let epoch = self.bump_generation_and_kill();
        self.playing.store(true, Ordering::Release);
        self.position_ms
            .store((start_secs * 1000.0) as u64, Ordering::Release);

        let speed = self.speed() as f64;
        let path = self.path.clone();

        // Spawn audio pipeline (works for both video-with-audio and pure audio files)
        {
            let p = path.clone();
            let gen_ref = self.generation.clone();
            let playing_ref = self.playing.clone();
            let muted_ref = self.muted.clone();
            let pos_ref = self.position_ms.clone();
            let kids_ref = self.children.clone();
            let waker_ref = self.waker_slot.clone();
            let is_video = self.is_video;
            let dur = self.duration_secs();

            std::thread::spawn(move || {
                run_audio_stream(
                    &p,
                    start_secs,
                    speed,
                    epoch,
                    gen_ref,
                    playing_ref,
                    muted_ref,
                    pos_ref,
                    kids_ref,
                    waker_ref,
                    !is_video,
                    dur,
                );
            });
        }

        // Spawn video RGBA frame stream at crisp 720p HD (never downscaled to blurry 480x300)
        if self.is_video {
            let (vw, vh) = {
                let m = self.meta.lock().unwrap();
                fit_even_dims(m.width, m.height, 1280, 720)
            };
            let gen_ref = self.generation.clone();
            let playing_ref = self.playing.clone();
            let pos_ref = self.position_ms.clone();
            let frame_ref = self.latest_frame.clone();
            let kids_ref = self.children.clone();
            let waker_ref = self.waker_slot.clone();
            let dur = self.duration_secs();

            std::thread::spawn(move || {
                run_video_stream(
                    &path,
                    start_secs,
                    speed,
                    vw,
                    vh,
                    epoch,
                    gen_ref,
                    playing_ref,
                    pos_ref,
                    frame_ref,
                    kids_ref,
                    waker_ref,
                    dur,
                );
            });
        }
    }
}

impl Drop for InlineMediaPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn fit_even_dims(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (1280, 720);
    }
    let scale = (max_w as f32 / w as f32).min(max_h as f32 / h as f32).min(1.0);
    let tw = ((w as f32 * scale) as u32).max(16) & !1;
    let th = ((h as f32 * scale) as u32).max(16) & !1;
    (tw.max(2), th.max(2))
}

fn probe_media(path: &str) -> Option<MediaMeta> {
    let mut cmd = Command::new("ffprobe");
    cmd.args([
        "-v",
        "error",
        "-show_entries",
        "format=duration:stream=width,height",
        "-of",
        "default=noprint_wrappers=1",
        "-i",
        path,
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut duration_secs = 0.0;
    let mut width = 0u32;
    let mut height = 0u32;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("duration=") {
            if let Ok(d) = v.trim().parse::<f64>() {
                duration_secs = d;
            }
        } else if let Some(v) = line.strip_prefix("width=") {
            if width == 0
                && let Ok(w) = v.trim().parse::<u32>()
            {
                width = w;
            }
        } else if let Some(v) = line.strip_prefix("height=")
            && height == 0
            && let Ok(h) = v.trim().parse::<u32>()
        {
            height = h;
        }
    }
    Some(MediaMeta {
        duration_secs,
        width: if width == 0 { 1280 } else { width },
        height: if height == 0 { 720 } else { height },
    })
}

#[allow(clippy::too_many_arguments)]
fn run_video_stream(
    path: &str,
    start_secs: f64,
    speed: f64,
    width: u32,
    height: u32,
    epoch: u64,
    gen_ref: Arc<AtomicU64>,
    playing_ref: Arc<AtomicBool>,
    pos_ref: Arc<AtomicU64>,
    frame_ref: Arc<Mutex<Option<VideoFrame>>>,
    kids_ref: Arc<Mutex<Vec<Child>>>,
    waker_ref: Arc<Mutex<Option<Waker>>>,
    dur: f64,
) {
    if gen_ref.load(Ordering::Acquire) != epoch {
        return;
    }
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-v",
        "error",
        "-ss",
        &format!("{start_secs:.3}"),
        "-i",
        path,
        "-an",
        "-vf",
        &format!("fps={VIDEO_FPS},scale={width}:{height}:flags=lanczos"),
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let Ok(mut child) = cmd.spawn() else {
        if gen_ref.load(Ordering::Acquire) == epoch {
            playing_ref.store(false, Ordering::Release);
            if let Some(w) = waker_ref.lock().unwrap().as_ref() {
                w.wake();
            }
        }
        return;
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        if gen_ref.load(Ordering::Acquire) == epoch {
            playing_ref.store(false, Ordering::Release);
            if let Some(w) = waker_ref.lock().unwrap().as_ref() {
                w.wake();
            }
        }
        return;
    };
    {
        let mut kids = kids_ref.lock().unwrap();
        if gen_ref.load(Ordering::Acquire) != epoch {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        kids.push(child);
    }

    let frame_bytes = (width * height * 4) as usize;
    let mut buf = vec![0u8; frame_bytes];
    let started = Instant::now();
    let mut frame_idx = 0u64;

    while gen_ref.load(Ordering::Acquire) == epoch {
        if stdout.read_exact(&mut buf).is_err() {
            break;
        }
        if gen_ref.load(Ordering::Acquire) != epoch {
            break;
        }
        let media_offset = frame_idx as f64 / VIDEO_FPS;
        let target_wall = Duration::from_secs_f64(media_offset / speed.max(0.25));
        let elapsed = started.elapsed();
        if target_wall > elapsed {
            std::thread::sleep(target_wall - elapsed);
        }
        if gen_ref.load(Ordering::Acquire) != epoch {
            break;
        }
        let cur_ms = ((start_secs + media_offset) * 1000.0) as u64;
        pos_ref.store(cur_ms, Ordering::Release);
        {
            let mut slot = frame_ref.lock().unwrap();
            let seq = slot.as_ref().map(|f| f.seq + 1).unwrap_or(1);
            *slot = Some(VideoFrame {
                width,
                height,
                rgba: buf.clone(),
                seq,
            });
        }
        if let Some(w) = waker_ref.lock().unwrap().as_ref() {
            w.wake();
        }
        frame_idx += 1;
    }

    if gen_ref.load(Ordering::Acquire) == epoch {
        if dur > 0.0 {
            pos_ref.store((dur * 1000.0) as u64, Ordering::Release);
        }
        playing_ref.store(false, Ordering::Release);
        if let Some(w) = waker_ref.lock().unwrap().as_ref() {
            w.wake();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_audio_stream(
    path: &str,
    start_secs: f64,
    speed: f64,
    epoch: u64,
    gen_ref: Arc<AtomicU64>,
    playing_ref: Arc<AtomicBool>,
    muted_ref: Arc<AtomicBool>,
    pos_ref: Arc<AtomicU64>,
    kids_ref: Arc<Mutex<Vec<Child>>>,
    waker_ref: Arc<Mutex<Option<Waker>>>,
    drive_clock: bool,
    dur: f64,
) {
    let stop_clock_if_current = || {
        if drive_clock && gen_ref.load(Ordering::Acquire) == epoch {
            playing_ref.store(false, Ordering::Release);
            if let Some(w) = waker_ref.lock().unwrap().as_ref() {
                w.wake();
            }
        }
    };
    if gen_ref.load(Ordering::Acquire) != epoch {
        return;
    }
    let Ok((_stream, handle)) = OutputStream::try_default() else {
        stop_clock_if_current();
        return;
    };
    let Ok(sink) = Sink::try_new(&handle) else {
        stop_clock_if_current();
        return;
    };
    if gen_ref.load(Ordering::Acquire) != epoch {
        return;
    }

    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-v",
        "error",
        "-ss",
        &format!("{start_secs:.3}"),
        "-i",
        path,
        "-vn",
        "-filter:a",
        &format!("atempo={speed:.2}"),
        "-f",
        "s16le",
        "-ac",
        &AUDIO_CHANNELS.to_string(),
        "-ar",
        &AUDIO_RATE.to_string(),
        "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let Ok(mut child) = cmd.spawn() else {
        stop_clock_if_current();
        return;
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        stop_clock_if_current();
        return;
    };
    {
        let mut kids = kids_ref.lock().unwrap();
        if gen_ref.load(Ordering::Acquire) != epoch {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        kids.push(child);
    }

    // ~100ms chunks of stereo s16le PCM
    let chunk_bytes = (AUDIO_RATE as usize / 10) * AUDIO_CHANNELS as usize * 2;
    let mut raw = vec![0u8; chunk_bytes];
    let started = Instant::now();

    while gen_ref.load(Ordering::Acquire) == epoch {
        sink.set_volume(if muted_ref.load(Ordering::Acquire) { 0.0 } else { 1.0 });
        // Backpressure so ffmpeg doesn't buffer minutes ahead
        while sink.len() > 6 && gen_ref.load(Ordering::Acquire) == epoch {
            sink.set_volume(if muted_ref.load(Ordering::Acquire) { 0.0 } else { 1.0 });
            if drive_clock {
                let cur = start_secs + started.elapsed().as_secs_f64() * speed;
                pos_ref.store((cur * 1000.0) as u64, Ordering::Release);
                if let Some(w) = waker_ref.lock().unwrap().as_ref() {
                    w.wake();
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        if gen_ref.load(Ordering::Acquire) != epoch {
            break;
        }
        let n = match stdout.read(&mut raw) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let samples: Vec<i16> = raw[..n - (n % 2)]
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        if !samples.is_empty() {
            sink.append(SamplesBuffer::new(AUDIO_CHANNELS, AUDIO_RATE, samples));
        }
        if drive_clock {
            let cur = start_secs + started.elapsed().as_secs_f64() * speed;
            pos_ref.store((cur * 1000.0) as u64, Ordering::Release);
            if let Some(w) = waker_ref.lock().unwrap().as_ref() {
                w.wake();
            }
        }
    }

    // Drain remaining buffered audio if playback wasn't cancelled
    while gen_ref.load(Ordering::Acquire) == epoch && !sink.empty() {
        sink.set_volume(if muted_ref.load(Ordering::Acquire) { 0.0 } else { 1.0 });
        if drive_clock {
            let cur = start_secs + started.elapsed().as_secs_f64() * speed;
            pos_ref.store((cur * 1000.0) as u64, Ordering::Release);
            if let Some(w) = waker_ref.lock().unwrap().as_ref() {
                w.wake();
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }

    sink.stop();
    if drive_clock && gen_ref.load(Ordering::Acquire) == epoch {
        if dur > 0.0 {
            pos_ref.store((dur * 1000.0) as u64, Ordering::Release);
        }
        playing_ref.store(false, Ordering::Release);
        if let Some(w) = waker_ref.lock().unwrap().as_ref() {
            w.wake();
        }
    }
}

pub fn format_duration(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}
