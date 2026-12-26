//! Screen recorder: GDI frame grab → NV12 → Media Foundation H.264/AAC MP4
//! (`IMFSinkWriter`), with WASAPI microphone + system loopback audio.
//!
//! The recorder runs on a background thread. The UI polls `RecorderShared`
//! for elapsed time, audio levels and the final result.

use crate::config::{WebcamCorner, WebcamSize};
use crate::webcam::{WebcamCapture, WebcamOverlay};
use image::{Rgba, RgbaImage};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wasapi::{AudioCaptureClient, AudioClient, Direction, SampleType, StreamMode, WaveFormat};
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, ROP_CODE, SRCCOPY,
};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFByteStream, IMFMediaType, IMFSinkWriter, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL, MFStartup, MFVideoFormat_H264, MFVideoFormat_NV12,
    MFVideoInterlace_Progressive, MFMediaType_Audio, MFMediaType_Video, MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MFSTARTUP_FULL,
    MF_VERSION,
};

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: u16 = 2;

#[derive(Clone, Copy, Debug)]
pub struct WebcamSpec {
    pub corner: WebcamCorner,
    pub size: WebcamSize,
}

#[derive(Clone, Debug)]
pub struct RecordingSpec {
    /// Physical screen rectangle (virtual-screen coordinates).
    pub x: i32,
    pub y: i32,
    /// Even dimensions required by NV12 / H.264.
    pub w: u32,
    pub h: u32,
    pub fps: u32,
    pub mic: bool,
    pub system: bool,
    /// Composite a webcam bubble into the recording when enabled.
    pub webcam: Option<WebcamSpec>,
    pub out_path: PathBuf,
    pub poster_path: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecState {
    Starting,
    Recording,
    Paused,
    Finishing,
    Done,
}

#[derive(Clone, Debug)]
pub struct RecDone {
    pub path: PathBuf,
    pub poster: Option<PathBuf>,
    pub w: u32,
    pub h: u32,
    pub duration: f64,
    pub cancelled: bool,
    pub error: Option<String>,
}

pub struct RecorderShared {
    pub state: RecState,
    pub elapsed: f64,
    pub mic_level: f32,
    pub sys_level: f32,
    pub done: Option<RecDone>,
    pub audio_note: String,
    /// True while a webcam overlay is active for this recording.
    pub webcam_on: bool,
    /// Why the webcam overlay is unavailable, if it could not start.
    pub webcam_note: String,
}

pub enum RecCmd {
    Pause,
    Resume,
    Stop,
    Cancel,
}

pub struct RecorderHandle {
    pub shared: Arc<Mutex<RecorderShared>>,
    tx: Sender<RecCmd>,
    join: Option<JoinHandle<()>>,
}

impl RecorderHandle {
    pub fn start(spec: RecordingSpec) -> Self {
        let shared = Arc::new(Mutex::new(RecorderShared {
            state: RecState::Starting,
            elapsed: 0.0,
            mic_level: 0.0,
            sys_level: 0.0,
            done: None,
            audio_note: String::new(),
            webcam_on: false,
            webcam_note: String::new(),
        }));
        let (tx, rx) = channel::<RecCmd>();
        let sh = shared.clone();
        let join = std::thread::Builder::new()
            .name("sniprust-recorder".into())
            .spawn(move || {
                let result = run_recorder(&spec, &sh, &rx);
                if let Err(e) = result {
                    let mut s = sh.lock().unwrap();
                    s.done = Some(RecDone {
                        path: spec.out_path.clone(),
                        poster: spec.poster_path.clone(),
                        w: spec.w,
                        h: spec.h,
                        duration: 0.0,
                        cancelled: false,
                        error: Some(e),
                    });
                    s.state = RecState::Done;
                }
            })
            .ok();
        Self { shared, tx, join }
    }

    pub fn pause(&self) {
        let _ = self.tx.send(RecCmd::Pause);
    }
    pub fn resume(&self) {
        let _ = self.tx.send(RecCmd::Resume);
    }
    pub fn stop(&self) {
        let _ = self.tx.send(RecCmd::Stop);
    }
    pub fn cancel(&self) {
        let _ = self.tx.send(RecCmd::Cancel);
    }
    pub fn join(&mut self) {
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for RecorderHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(RecCmd::Cancel);
        // The thread is detached if the app is exiting; it owns its resources.
    }
}

// ---------------------------------------------------------------------------
// GDI capture
// ---------------------------------------------------------------------------

struct GdiCapture {
    screen: HDC,
    mem: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
    stride: usize,
}

impl GdiCapture {
    fn new(w: i32, h: i32) -> Result<Self, String> {
        unsafe {
            let screen = GetDC(None);
            if screen.0.is_null() {
                return Err("Could not open the screen device context".into());
            }
            let mem = CreateCompatibleDC(Some(screen));
            if mem.0.is_null() {
                ReleaseDC(None, screen);
                return Err("Could not create a capture device context".into());
            }
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bmp = match CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok().filter(|_| !bits.is_null()) {
                Some(b) => b,
                _ => {
                    let _ = DeleteDC(mem);
                    ReleaseDC(None, screen);
                    return Err("Could not allocate the capture bitmap".into());
                }
            };
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            Ok(Self { screen, mem, bmp, old, bits: bits as *mut u8, w, h, stride: (w as usize) * 4 })
        }
    }

    fn capture(&self, x: i32, y: i32) -> Result<(), String> {
        unsafe {
            BitBlt(self.mem, 0, 0, self.w, self.h, Some(self.screen), x, y, ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0))
                .map_err(|e| format!("Screen capture failed: {e}"))
        }
    }

    fn bgra(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.bits, self.stride * self.h as usize) }
    }

    fn bgra_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.stride * self.h as usize) }
    }
}

impl Drop for GdiCapture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.mem);
            ReleaseDC(None, self.screen);
        }
    }
}

fn save_poster(bgra: &[u8], w: usize, h: usize, path: &Path) -> Result<(), String> {
    let mut img = RgbaImage::new(w as u32, h as u32);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            if i + 3 < bgra.len() {
                img.put_pixel(x as u32, y as u32, Rgba([bgra[i + 2], bgra[i + 1], bgra[i], 255]));
            }
        }
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    img.save_with_format(path, image::ImageFormat::Png).map_err(|e| format!("poster: {e}"))
}

/// BGRA (top-down) → NV12 (BT.601 limited range, chroma averaged over 2x2).
fn bgra_to_nv12(bgra: &[u8], w: usize, h: usize, out: &mut [u8]) {
    let ysize = w * h;
    let (yplane, uvplane) = out.split_at_mut(ysize);
    for row in 0..h {
        let src = &bgra[row * w * 4..(row + 1) * w * 4];
        let dst = &mut yplane[row * w..(row + 1) * w];
        for col in 0..w {
            let i = col * 4;
            let b = src[i] as i32;
            let g = src[i + 1] as i32;
            let r = src[i + 2] as i32;
            let y = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
            dst[col] = y.clamp(16, 235) as u8;
        }
    }
    let cw = w / 2;
    for row in (0..h).step_by(2) {
        let r0 = &bgra[row * w * 4..(row + 1) * w * 4];
        let r1 = &bgra[(row + 1) * w * 4..(row + 2) * w * 4];
        for col in (0..w).step_by(2) {
            let i0 = col * 4;
            let i1 = (col + 1) * 4;
            let mut bs = 0i32;
            let mut gs = 0i32;
            let mut rs = 0i32;
            for buf in [r0, r1] {
                bs += buf[i0] as i32 + buf[i1] as i32;
                gs += buf[i0 + 1] as i32 + buf[i1 + 1] as i32;
                rs += buf[i0 + 2] as i32 + buf[i1 + 2] as i32;
            }
            let b = bs >> 2;
            let g = gs >> 2;
            let r = rs >> 2;
            let u = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
            let v = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
            let ci = ((row / 2) * cw + (col / 2)) * 2;
            uvplane[ci] = u;
            uvplane[ci + 1] = v;
        }
    }
}

// ---------------------------------------------------------------------------
// WASAPI audio capture
// ---------------------------------------------------------------------------

struct AudioStream {
    client: AudioClient,
    capture: AudioCaptureClient,
    bytes: VecDeque<u8>,
    /// Interleaved stereo f32 samples ready for mixing.
    queue: VecDeque<f32>,
    level: f32,
    dead: bool,
}

impl AudioStream {
    fn open(loopback: bool) -> Result<Self, String> {
        let want = if loopback { Direction::Render } else { Direction::Capture };
        let mut client = AudioClient::new_default_device_client(want).map_err(|e| format!("audio device: {e}"))?;
        let (def_time, _) = client.get_device_period().unwrap_or((100_000, 0));
        let fmt = WaveFormat::new(32, 32, SampleType::Float, SAMPLE_RATE as usize, CHANNELS as usize, None);
        let mode = StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: def_time.max(100_000) };
        // For loopback the client is opened on the render endpoint but initialized as capture.
        client.initialize_client(&fmt, Direction::Capture, mode, None).map_err(|e| format!("audio init: {e}"))?;
        let capture = client.get_audiocaptureclient().map_err(|e| format!("audio capture: {e}"))?;
        client.start_stream().map_err(|e| format!("audio start: {e}"))?;
        Ok(Self { client, capture, bytes: VecDeque::with_capacity(16384), queue: VecDeque::with_capacity(16384), level: 0.0, dead: false })
    }

    fn poll(&mut self) {
        if self.dead {
            return;
        }
        for _ in 0..64 {
            let n = match self.capture.get_next_packet_size() {
                Ok(Some(n)) => n,
                Ok(None) => 0,
                Err(_) => {
                    self.dead = true;
                    return;
                }
            };
            if n == 0 {
                break;
            }
            // read_from_device_to_deque reads the next available packet.
            if self.capture.read_from_device_to_deque(&mut self.bytes).is_err() {
                self.dead = true;
                return;
            }
        }
        // Convert complete stereo f32 frames.
        let mut peak = 0.0f32;
        while self.bytes.len() >= 8 {
            let mut frame = [0u8; 8];
            for b in &mut frame {
                *b = self.bytes.pop_front().unwrap_or(0);
            }
            let l = f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]);
            let r = f32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]);
            let l = if l.is_finite() { l.clamp(-1.0, 1.0) } else { 0.0 };
            let r = if r.is_finite() { r.clamp(-1.0, 1.0) } else { 0.0 };
            peak = peak.max(l.abs()).max(r.abs());
            self.queue.push_back(l);
            self.queue.push_back(r);
        }
        // Keep at most ~1.2 s of audio queued so latency/clock drift stays bounded.
        let max_len = (SAMPLE_RATE as usize) * 2 * 6 / 5;
        while self.queue.len() > max_len {
            self.queue.pop_front();
        }
        // Smooth meter with fast attack, slower release.
        let target = (peak * 1.35).clamp(0.0, 1.0);
        let a = if target > self.level { 0.55 } else { 0.12 };
        self.level += (target - self.level) * a;
    }

    fn clear(&mut self) {
        self.queue.clear();
        self.level *= 0.8;
    }
}

impl Drop for AudioStream {
    fn drop(&mut self) {
        let _ = self.client.stop_stream();
    }
}

// ---------------------------------------------------------------------------
// Media Foundation helpers
// ---------------------------------------------------------------------------

unsafe fn set_media_type_video(out_t: &IMFMediaType, w: u32, h: u32, fps: u32, h264: bool, bitrate: u32) -> Result<(), String> {
    out_t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(mf_err)?;
    if h264 {
        out_t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(mf_err)?;
        out_t.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).map_err(mf_err)?;
        out_t.SetUINT32(&MF_MT_MPEG2_PROFILE, 77).map_err(mf_err)?;
    } else {
        out_t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).map_err(mf_err)?;
    }
    out_t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(mf_err)?;
    out_t.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | h as u64).map_err(mf_err)?;
    out_t.SetUINT64(&MF_MT_FRAME_RATE, ((fps as u64) << 32) | 1).map_err(mf_err)?;
    out_t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1).map_err(mf_err)?;
    Ok(())
}

unsafe fn make_video_types(w: u32, h: u32, fps: u32) -> Result<(IMFMediaType, IMFMediaType), String> {
    let pixels = (w as u64) * (h as u64);
    let bitrate: u32 = if pixels >= 1920 * 1080 {
        10_000_000
    } else if pixels >= 1280 * 720 {
        6_000_000
    } else {
        4_000_000
    };
    let out_t = MFCreateMediaType().map_err(mf_err)?;
    set_media_type_video(&out_t, w, h, fps, true, bitrate)?;
    let in_t = MFCreateMediaType().map_err(mf_err)?;
    set_media_type_video(&in_t, w, h, fps, false, bitrate)?;
    Ok((out_t, in_t))
}

unsafe fn make_audio_types() -> Result<(IMFMediaType, IMFMediaType), String> {
    let out_t = MFCreateMediaType().map_err(mf_err)?;
    out_t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(mf_err)?;
    out_t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC).map_err(mf_err)?;
    out_t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(mf_err)?;
    out_t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE).map_err(mf_err)?;
    out_t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32).map_err(mf_err)?;
    out_t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000).map_err(mf_err)?;
    out_t.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29).map_err(mf_err)?;

    let in_t = MFCreateMediaType().map_err(mf_err)?;
    in_t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(mf_err)?;
    in_t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).map_err(mf_err)?;
    in_t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(mf_err)?;
    in_t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE).map_err(mf_err)?;
    in_t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32).map_err(mf_err)?;
    in_t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4).map_err(mf_err)?;
    in_t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, SAMPLE_RATE * 4).map_err(mf_err)?;
    Ok((out_t, in_t))
}

fn mf_err<E: std::fmt::Display>(e: E) -> String {
    format!("Media Foundation error: {e}")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn create_writer(path: &Path, w: u32, h: u32, fps: u32, with_audio: bool) -> Result<(IMFSinkWriter, u32, Option<u32>), String> {
    let wp = wide(&path.to_string_lossy());
    let writer = MFCreateSinkWriterFromURL(
        PCWSTR(wp.as_ptr()),
        None::<&IMFByteStream>,
        None::<&IMFAttributes>,
    )
    .map_err(mf_err)?;
    let (out_v, in_v) = make_video_types(w, h, fps)?;
    let vidx = writer.AddStream(&out_v).map_err(mf_err)?;
    writer.SetInputMediaType(vidx, &in_v, None::<&IMFAttributes>).map_err(mf_err)?;
    let mut aidx = None;
    if with_audio {
        let (out_a, in_a) = make_audio_types()?;
        let ai = writer.AddStream(&out_a).map_err(mf_err)?;
        writer.SetInputMediaType(ai, &in_a, None::<&IMFAttributes>).map_err(mf_err)?;
        aidx = Some(ai);
    }
    Ok((writer, vidx, aidx))
}

unsafe fn write_sample(writer: &IMFSinkWriter, stream: u32, data: &[u8], pts: i64, dur: i64) -> Result<(), String> {
    let buf = MFCreateMemoryBuffer(data.len() as u32).map_err(mf_err)?;
    let mut ptr: *mut u8 = std::ptr::null_mut();
    buf.Lock(&mut ptr, None, None).map_err(mf_err)?;
    if !ptr.is_null() {
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
    }
    let unlock_res = buf.Unlock();
    unlock_res.map_err(mf_err)?;
    buf.SetCurrentLength(data.len() as u32).map_err(mf_err)?;
    let sample = MFCreateSample().map_err(mf_err)?;
    sample.AddBuffer(&buf).map_err(mf_err)?;
    sample.SetSampleTime(pts).map_err(mf_err)?;
    sample.SetSampleDuration(dur).map_err(mf_err)?;
    writer.WriteSample(stream, &sample).map_err(mf_err)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Recorder thread
// ---------------------------------------------------------------------------

fn lock_shared(shared: &Arc<Mutex<RecorderShared>>) -> std::sync::MutexGuard<'_, RecorderShared> {
    match shared.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

fn get_cmd(rx: &Receiver<RecCmd>) -> Option<RecCmd> {
    rx.try_recv().ok()
}

/// Blend the newest webcam frame into a captured desktop frame, if available,
/// and publish any fatal camera error so the HUD can explain the fallback.
fn composite_webcam(
    shared: &Arc<Mutex<RecorderShared>>,
    webcam: &Option<WebcamCapture>,
    overlay: &mut Option<WebcamOverlay>,
    bgra: &mut [u8],
    w: usize,
    h: usize,
) {
    let (Some(cam), Some(ov)) = (webcam.as_ref(), overlay.as_mut()) else {
        return;
    };
    if let Some(err) = cam.error() {
        let mut s = lock_shared(shared);
        if s.webcam_on || s.webcam_note != err {
            s.webcam_note = err;
            s.webcam_on = false;
        }
        // A disconnected camera must not leave a frozen bubble in the video.
        return;
    }
    if let Some(frame) = cam.latest() {
        ov.composite(&frame, bgra, w as u32, h as u32);
    }
}

fn run_recorder(spec: &RecordingSpec, shared: &Arc<Mutex<RecorderShared>>, rx: &Receiver<RecCmd>) -> Result<(), String> {
    if spec.w < 16 || spec.h < 16 {
        return Err("Recording area is too small".into());
    }
    let w = (spec.w & !1) as usize;
    let h = (spec.h & !1) as usize;
    let fps = spec.fps.clamp(10, 60);
    let _ = wasapi::initialize_mta();
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|e| format!("Media Foundation is unavailable: {e}"))?;
    }

    let want_audio = spec.mic || spec.system;
    let mut audio_enabled = want_audio;
    let created = unsafe {
        match create_writer(&spec.out_path, w as u32, h as u32, fps, want_audio) {
            Ok(v) => Ok(v),
            Err(e1) if want_audio => match create_writer(&spec.out_path, w as u32, h as u32, fps, false) {
                Ok(v) => {
                    audio_enabled = false;
                    lock_shared(shared).audio_note = format!("Audio disabled: {e1}");
                    Ok(v)
                }
                Err(e2) => Err(e2),
            },
            Err(e) => Err(e),
        }
    };
    let (writer, vidx, aidx) = created?;

    unsafe {
        writer.BeginWriting().map_err(mf_err)?;
    }

    let mut mic = if audio_enabled && spec.mic {
        match AudioStream::open(false) {
            Ok(s) => Some(s),
            Err(_) => None,
        }
    } else {
        None
    };
    let mut sys = if audio_enabled && spec.system {
        match AudioStream::open(true) {
            Ok(s) => Some(s),
            Err(_) => None,
        }
    } else {
        None
    };
    let _ = &mut mic;
    let _ = &mut sys;

    let mut gdi = GdiCapture::new(w as i32, h as i32)?;

    // Optional webcam overlay. A missing/busy camera must never abort the
    // recording: report it and keep capturing the screen.
    let mut webcam: Option<WebcamCapture> = None;
    let mut webcam_overlay: Option<WebcamOverlay> = None;
    if let Some(ws) = spec.webcam {
        match WebcamCapture::start() {
            Ok(cam) => {
                {
                    let mut s = lock_shared(shared);
                    s.webcam_on = true;
                    s.webcam_note.clear();
                }
                webcam_overlay = Some(WebcamOverlay::new(w as u32, h as u32, ws.corner, ws.size));
                webcam = Some(cam);
            }
            Err(e) => {
                lock_shared(shared).webcam_note = e;
            }
        }
    }

    let mut nv12 = vec![0u8; w * h * 3 / 2];
    let mut audio_written = false;
    let audio_frames = (SAMPLE_RATE as usize / fps as usize).max(1);
    let mut pcm = vec![0i16; audio_frames * 2];
    let mut pcm_bytes = vec![0u8; audio_frames * 2 * 2];
    let mut poster_saved = spec.poster_path.is_none();
    let mut first_frame_written = false;

    let frame_dur_ns: i64 = 1_000_000_000i64 / fps as i64;
    let mut frame_index: u64 = 0;
    let mut active_ns: i128 = 0;
    let mut seg_start = Instant::now();
    let mut paused = false;
    let mut cancelled = false;

    {
        let mut s = lock_shared(shared);
        s.state = RecState::Recording;
    }

    // Elapsed-time helper.
    let elapsed_ns = |active_ns: i128, seg_start: Instant, paused: bool| -> i128 {
        if paused {
            active_ns
        } else {
            active_ns + Instant::now().saturating_duration_since(seg_start).as_nanos() as i128
        }
    };

    loop {
        // Commands
        while let Some(cmd) = get_cmd(rx) {
            match cmd {
                RecCmd::Pause => {
                    if !paused {
                        active_ns = elapsed_ns(active_ns, seg_start, false);
                        paused = true;
                        lock_shared(shared).state = RecState::Paused;
                    }
                }
                RecCmd::Resume => {
                    if paused {
                        seg_start = Instant::now();
                        paused = false;
                        lock_shared(shared).state = RecState::Recording;
                    }
                }
                RecCmd::Stop => {
                    lock_shared(shared).state = RecState::Finishing;
                    // handled below via flag
                }
                RecCmd::Cancel => {
                    cancelled = true;
                }
            }
        }
        // Check for stop/cancel without consuming other commands: use a peek flag via a small external check.
        // (RecCmd::Stop sets state Finishing; Cancel is sticky.)
        let stopping = matches!(lock_shared(shared).state, RecState::Finishing) || cancelled;
        if stopping {
            break;
        }

        if let Some(m) = &mut mic {
            m.poll();
        }
        if let Some(s) = &mut sys {
            s.poll();
        }
        {
            let mut s = lock_shared(shared);
            s.mic_level = mic.as_ref().map(|m| m.level).unwrap_or(0.0);
            s.sys_level = sys.as_ref().map(|m| m.level).unwrap_or(0.0);
        }
        if paused {
            if let Some(m) = &mut mic {
                m.clear();
            }
            if let Some(s) = &mut sys {
                s.clear();
            }
            // If audio stream holds stale bytes, leave them; extremely minor.
            std::thread::sleep(Duration::from_millis(8));
            continue;
        }

        let en = elapsed_ns(active_ns, seg_start, paused);
        let next_target = ((frame_index + 1) as i128) * 1_000_000_000i128 / fps as i128;
        if en >= next_target {
            // Capture frame
            gdi.capture(spec.x, spec.y)?;
            let bgra = gdi.bgra_mut();
            composite_webcam(shared, &webcam, &mut webcam_overlay, bgra, w, h);
            bgra_to_nv12(bgra, w, h, &mut nv12);
            let pts = (frame_index as i64) * 1_000_000_000i64 / fps as i64;
            unsafe {
                write_sample(&writer, vidx, &nv12, pts, frame_dur_ns)?;
            }
            if !poster_saved {
                if let Some(pp) = &spec.poster_path {
                    if save_poster(bgra, w, h, pp).is_ok() {
                        poster_saved = true;
                    }
                }
            }
            first_frame_written = true;

            // Audio for this frame interval
            if let Some(ai) = aidx {
                let mut idx = 0usize;
                for _ in 0..audio_frames {
                    let a = mic.as_mut().and_then(|m| m.queue.pop_front()).unwrap_or(0.0);
                    let b = sys.as_mut().and_then(|s| s.queue.pop_front()).unwrap_or(0.0);
                    let v = ((a + b) * 0.9).clamp(-1.0, 1.0);
                    let s = (v * 32767.0).round() as i16;
                    pcm[idx] = s;
                    idx += 1;
                }
                let mut bi = 0usize;
                for s in &pcm {
                    let b = s.to_le_bytes();
                    pcm_bytes[bi] = b[0];
                    pcm_bytes[bi + 1] = b[1];
                    bi += 2;
                }
                let adur = (1_000_000_000i64 * audio_frames as i64) / SAMPLE_RATE as i64;
                let apts = (frame_index as i64) * 1_000_000_000i64 / fps as i64;
                unsafe {
                    if write_sample(&writer, ai, &pcm_bytes, apts, adur).is_ok() {
                        audio_written = true;
                    }
                }
            }
            frame_index += 1;
            let mut s = lock_shared(shared);
            s.elapsed = frame_index as f64 / fps as f64;
        } else {
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    // Make sure even an instantly-stopped recording has one valid frame.
    if !first_frame_written {
        let _ = gdi.capture(spec.x, spec.y);
        let bgra = gdi.bgra_mut();
        composite_webcam(shared, &webcam, &mut webcam_overlay, bgra, w, h);
        bgra_to_nv12(bgra, w, h, &mut nv12);
        if !poster_saved {
            if let Some(pp) = &spec.poster_path {
                let _ = save_poster(bgra, w, h, pp);
            }
        }
        unsafe {
            write_sample(&writer, vidx, &nv12, 0, frame_dur_ns)?;
            if let Some(ai) = aidx {
                let adur = (1_000_000_000i64 * audio_frames as i64) / SAMPLE_RATE as i64;
                let _ = write_sample(&writer, ai, &pcm_bytes, 0, adur);
            }
        }
        frame_index = 1;
    }
    let _ = audio_written;
    let duration = frame_index as f64 / fps as f64;
    // Release the camera before finalizing so the next recording can open it.
    drop(webcam);
    drop(webcam_overlay);
    drop(mic);
    drop(sys);

    if cancelled {
        drop(writer);
        let _ = std::fs::remove_file(&spec.out_path);
        let mut s = lock_shared(shared);
        s.elapsed = 0.0;
        s.done = Some(RecDone {
            path: spec.out_path.clone(),
            poster: spec.poster_path.clone(),
            w: w as u32,
            h: h as u32,
            duration: 0.0,
            cancelled: true,
            error: None,
        });
        s.state = RecState::Done;
        return Ok(());
    }

    unsafe {
        writer.Finalize().map_err(mf_err)?;
    }
    {
        let mut s = lock_shared(shared);
        s.elapsed = duration;
        s.mic_level = 0.0;
        s.sys_level = 0.0;
        s.done = Some(RecDone {
            path: spec.out_path.clone(),
            poster: spec.poster_path.clone(),
            w: w as u32,
            h: h as u32,
            duration,
            cancelled: false,
            error: None,
        });
        s.state = RecState::Done;
    }
    Ok(())
}
