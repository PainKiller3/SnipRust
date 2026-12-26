//! Webcam capture and recording overlay.
//!
//! The camera is opened through Media Foundation (`IMFSourceReader`) on a
//! dedicated thread that continuously keeps the newest frame. The recorder
//! composites that frame into the captured desktop as an anti-aliased rounded
//! bubble in one of the four corners of the recording.

use crate::config::{WebcamCorner, WebcamSize};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFMediaSource, IMFSample, IMFSourceReader, MFCreateAttributes, MFCreateMediaType,
    MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources, MFMediaType_Video, MFVideoFormat_RGB32,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED};

/// One captured webcam frame, converted to top-down RGBA.
pub struct CameraFrame {
    pub seq: u64,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// A running webcam capture. Dropping it stops and joins the capture thread.
pub struct WebcamCapture {
    frame: Arc<Mutex<Option<Arc<CameraFrame>>>>,
    error: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl WebcamCapture {
    /// Open the first working webcam and start streaming frames.
    ///
    /// Waits briefly for the first frame so a recording normally starts with
    /// the webcam bubble already visible.
    pub fn start() -> Result<Self, String> {
        let frame: Arc<Mutex<Option<Arc<CameraFrame>>>> = Arc::new(Mutex::new(None));
        let error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();

        let t_frame = frame.clone();
        let t_error = error.clone();
        let t_stop = stop.clone();
        let join = std::thread::Builder::new()
            .name("sniprust-webcam".into())
            .spawn(move || {
                let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                let com_ok = com.is_ok();
                match unsafe { open_reader() } {
                    Ok((reader, fmt)) => {
                        let _ = init_tx.send(Ok(()));
                        read_loop(reader, fmt, &t_frame, &t_error, &t_stop);
                    }
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                    }
                }
                if com_ok {
                    unsafe { CoUninitialize() };
                }
            })
            .map_err(|e| format!("Could not start the webcam thread: {e}"))?;
        let mut join = Some(join);

        match init_rx.recv_timeout(Duration::from_secs(4)) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                if let Some(j) = join.take() {
                    let _ = j.join();
                }
                return Err(e);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                stop.store(true, Ordering::SeqCst);
                return Err("The webcam did not start in time".into());
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Some(j) = join.take() {
                    let _ = j.join();
                }
                return Err("The webcam stopped before it could start".into());
            }
        }

        // Give the camera a short moment to deliver its first frame.
        let deadline = Instant::now() + Duration::from_millis(1200);
        loop {
            if lock(&frame).is_some() {
                break;
            }
            if let Some(e) = lock(&error).clone() {
                stop.store(true, Ordering::SeqCst);
                if let Some(j) = join.take() {
                    let _ = j.join();
                }
                return Err(e);
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        Ok(Self { frame, error, stop, join })
    }

    /// The newest frame, if one has arrived yet.
    pub fn latest(&self) -> Option<Arc<CameraFrame>> {
        lock(&self.frame).clone()
    }

    /// A fatal capture error, if the stream has stopped.
    pub fn error(&self) -> Option<String> {
        lock(&self.error).clone()
    }
}

impl Drop for WebcamCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

fn set_error(error: &Arc<Mutex<Option<String>>>, msg: String) {
    let mut e = lock(error);
    if e.is_none() {
        *e = Some(msg);
    }
}

struct ReaderFormat {
    w: u32,
    h: u32,
    stride: i32,
}

fn cam_err<E: std::fmt::Display>(e: E) -> String {
    format!("webcam: {e}")
}

/// Enumerate video capture devices with Media Foundation.
unsafe fn enumerate_cameras() -> Result<Vec<IMFActivate>, String> {
    let mut attrs: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut attrs, 1).map_err(cam_err)?;
    let attrs = attrs.ok_or_else(|| "webcam attributes unavailable".to_string())?;
    attrs
        .SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)
        .map_err(cam_err)?;

    let mut raw: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    if let Err(e) = MFEnumDeviceSources(&attrs, &mut raw, &mut count) {
        if !raw.is_null() {
            CoTaskMemFree(Some(raw as *const c_void));
        }
        return Err(format!("Could not list webcams: {e}"));
    }
    if raw.is_null() || count == 0 {
        if !raw.is_null() {
            CoTaskMemFree(Some(raw as *const c_void));
        }
        return Ok(Vec::new());
    }
    let mut devices = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let slot = &*raw.add(i);
        if let Some(a) = slot {
            devices.push(a.clone());
        }
    }
    CoTaskMemFree(Some(raw as *const c_void));
    Ok(devices)
}

/// Open the first camera that can deliver RGB32 video and return a configured
/// source reader plus its output geometry.
unsafe fn open_reader() -> Result<(IMFSourceReader, ReaderFormat), String> {
    let devices = enumerate_cameras()?;
    if devices.is_empty() {
        return Err("No webcam was found".into());
    }

    let first_video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let all_streams = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
    let mut last_err = String::new();

    for activate in devices {
        let source: IMFMediaSource = match activate.ActivateObject() {
            Ok(s) => s,
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };

        let mut r_attrs: Option<IMFAttributes> = None;
        if let Err(e) = MFCreateAttributes(&mut r_attrs, 2) {
            last_err = e.to_string();
            continue;
        }
        let Some(r_attrs) = r_attrs else {
            last_err = "source reader attributes unavailable".into();
            continue;
        };
        // Let Media Foundation insert its video processor so cameras that
        // output NV12/YUY2/MJPG can be consumed as RGB32.
        let _ = r_attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);

        let reader = match MFCreateSourceReaderFromMediaSource(&source, &r_attrs) {
            Ok(r) => r,
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };
        let _ = reader.SetStreamSelection(all_streams, false);
        if let Err(e) = reader.SetStreamSelection(first_video, true) {
            last_err = e.to_string();
            continue;
        }

        let media_type = match MFCreateMediaType() {
            Ok(m) => m,
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };
        if let Err(e) = media_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .and_then(|_| media_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32))
        {
            last_err = e.to_string();
            continue;
        }
        if let Err(e) = reader.SetCurrentMediaType(first_video, None, &media_type) {
            last_err = format!("camera does not support RGB32 video ({e})");
            continue;
        }

        let current = match reader.GetCurrentMediaType(first_video) {
            Ok(t) => t,
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };
        let size = match current.GetUINT64(&MF_MT_FRAME_SIZE) {
            Ok(v) => v,
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };
        let w = (size >> 32) as u32;
        let h = (size & 0xffff_ffff) as u32;
        if w == 0 || h == 0 || w > 8192 || h > 8192 {
            last_err = "camera reported an invalid frame size".into();
            continue;
        }
        let row_bytes = (w * 4) as i32;
        let mut stride = current
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map(|v| v as i32)
            .unwrap_or(row_bytes);
        if stride == 0 || stride.unsigned_abs() < row_bytes as u32 {
            stride = row_bytes;
        }
        return Ok((reader, ReaderFormat { w, h, stride }));
    }

    if last_err.is_empty() {
        Err("No usable webcam was found".into())
    } else {
        Err(format!("Webcam could not be opened: {last_err}"))
    }
}

fn read_loop(
    reader: IMFSourceReader,
    fmt: ReaderFormat,
    frame: &Arc<Mutex<Option<Arc<CameraFrame>>>>,
    error: &Arc<Mutex<Option<String>>>,
    stop: &AtomicBool,
) {
    let first_video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let mut seq = 0u64;
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let mut flags = 0u32;
        let mut sample: Option<IMFSample> = None;
        let res = unsafe {
            reader.ReadSample(
                first_video,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            )
        };
        if let Err(e) = res {
            if !stop.load(Ordering::Relaxed) {
                set_error(error, format!("Webcam stream error: {e}"));
            }
            break;
        }
        if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            if !stop.load(Ordering::Relaxed) {
                set_error(error, "Webcam stream error".into());
            }
            break;
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            if !stop.load(Ordering::Relaxed) {
                set_error(error, "The webcam stopped sending video".into());
            }
            break;
        }
        let Some(sample) = sample else { continue };
        match unsafe { sample_rgba(&sample, &fmt) } {
            Ok(rgba) => {
                seq += 1;
                let f = Arc::new(CameraFrame { seq, w: fmt.w, h: fmt.h, rgba });
                *lock(frame) = Some(f);
            }
            Err(e) => {
                set_error(error, format!("Webcam frame error: {e}"));
                break;
            }
        }
    }
}

/// Copy an RGB32 (BGRX) Media Foundation sample into top-down RGBA.
unsafe fn sample_rgba(sample: &IMFSample, fmt: &ReaderFormat) -> Result<Vec<u8>, String> {
    let buf = sample.ConvertToContiguousBuffer().map_err(|e| e.to_string())?;
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut len = 0u32;
    buf.Lock(&mut ptr, None, Some(&mut len)).map_err(|e| e.to_string())?;
    let result = convert_bgrx(ptr, len as usize, fmt);
    let _ = buf.Unlock();
    result
}

unsafe fn convert_bgrx(ptr: *const u8, len: usize, fmt: &ReaderFormat) -> Result<Vec<u8>, String> {
    let w = fmt.w as usize;
    let h = fmt.h as usize;
    let row_bytes = w.checked_mul(4).ok_or_else(|| "webcam frame is too large".to_string())?;
    let abs_stride = fmt.stride.unsigned_abs() as usize;
    if abs_stride < row_bytes {
        return Err(format!("unexpected webcam stride {} for width {w}", fmt.stride));
    }
    let needed = abs_stride
        .checked_mul(h.saturating_sub(1))
        .and_then(|v| v.checked_add(row_bytes))
        .ok_or_else(|| "webcam frame is too large".to_string())?;
    if ptr.is_null() || len < needed {
        return Err("webcam frame buffer is smaller than expected".into());
    }
    let src = std::slice::from_raw_parts(ptr, len);
    let mut out = vec![0u8; row_bytes * h];
    for y in 0..h {
        let sy = if fmt.stride < 0 { h - 1 - y } else { y };
        let srow = &src[sy * abs_stride..sy * abs_stride + row_bytes];
        let drow = &mut out[y * row_bytes..(y + 1) * row_bytes];
        for (sp, dp) in srow.chunks_exact(4).zip(drow.chunks_exact_mut(4)) {
            dp[0] = sp[2];
            dp[1] = sp[1];
            dp[2] = sp[0];
            dp[3] = 255;
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Recording overlay compositor
// ---------------------------------------------------------------------------

/// Outer bounds of the webcam bubble in recorded-frame pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BubbleRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Compute the bubble rectangle for the given recorded-frame and camera sizes.
pub fn overlay_bubble(
    frame_w: u32,
    frame_h: u32,
    cam_w: u32,
    cam_h: u32,
    corner: WebcamCorner,
    size: WebcamSize,
) -> Option<BubbleRect> {
    if frame_w == 0 || frame_h == 0 || cam_w == 0 || cam_h == 0 {
        return None;
    }
    let short = frame_w.min(frame_h) as f32;
    let margin = ((short * 0.03).round().clamp(4.0, 40.0) as u32)
        .min(frame_w / 4)
        .min(frame_h / 4);
    let avail_w = frame_w.saturating_sub(margin * 2).max(1);
    let avail_h = frame_h.saturating_sub(margin * 2).max(1);
    let frac = size.frame_fraction();
    let max_w = ((short * frac).round() as u32).clamp(1, avail_w);
    let max_h = ((short * frac * 1.25).round() as u32).clamp(1, avail_h);
    let scale = (max_w as f32 / cam_w as f32).min(max_h as f32 / cam_h as f32);
    let w = ((cam_w as f32 * scale).round() as u32).clamp(1, max_w);
    let h = ((cam_h as f32 * scale).round() as u32).clamp(1, max_h);
    let x = match corner {
        WebcamCorner::TopLeft | WebcamCorner::BottomLeft => margin,
        WebcamCorner::TopRight | WebcamCorner::BottomRight => frame_w - margin - w,
    };
    let y = match corner {
        WebcamCorner::TopLeft | WebcamCorner::TopRight => margin,
        WebcamCorner::BottomLeft | WebcamCorner::BottomRight => frame_h - margin - h,
    };
    Some(BubbleRect { x, y, w, h })
}

struct BubbleStyle {
    radius: f32,
    border: f32,
    shadow_r: f32,
    shadow_off: f32,
    pad: u32,
}

fn bubble_style(w: u32, h: u32) -> BubbleStyle {
    let short = w.min(h) as f32;
    let radius = (short * 0.13).clamp(4.0, 72.0).min(short * 0.5);
    let border = (short * 0.012).clamp(1.2, 4.0).min(short * 0.25);
    let shadow_r = (short * 0.06).clamp(3.0, 18.0);
    let shadow_off = (short * 0.025).clamp(1.0, 7.0);
    let pad = (shadow_r + shadow_off).ceil() as u32 + 1;
    BubbleStyle { radius, border, shadow_r, shadow_off, pad }
}

fn rounded_sdf(px: f32, py: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = px.abs() - (hw - r);
    let qy = py.abs() - (hh - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

fn coverage(sdf: f32) -> f32 {
    (0.5 - sdf).clamp(0.0, 1.0)
}

struct CachedOverlay {
    seq: u64,
    cam_w: u32,
    cam_h: u32,
    bubble: BubbleRect,
    pad: u32,
    layer_w: u32,
    layer_h: u32,
    /// Premultiplied RGBA covering the bubble plus its shadow padding.
    layer: Vec<u8>,
}

/// Caches a rendered webcam bubble and blends it into captured BGRX frames.
pub struct WebcamOverlay {
    frame_w: u32,
    frame_h: u32,
    corner: WebcamCorner,
    size: WebcamSize,
    cached: Option<CachedOverlay>,
}

impl WebcamOverlay {
    pub fn new(frame_w: u32, frame_h: u32, corner: WebcamCorner, size: WebcamSize) -> Self {
        Self { frame_w, frame_h, corner, size, cached: None }
    }

    /// Composite the latest camera image onto an opaque top-down BGRX frame.
    pub fn composite(&mut self, cam: &CameraFrame, bgra: &mut [u8], frame_w: u32, frame_h: u32) {
        if frame_w != self.frame_w || frame_h != self.frame_h {
            self.frame_w = frame_w;
            self.frame_h = frame_h;
            self.cached = None;
        }
        let Some(bubble) = overlay_bubble(frame_w, frame_h, cam.w, cam.h, self.corner, self.size) else {
            return;
        };
        if cam.rgba.len() < (cam.w as usize) * (cam.h as usize) * 4 {
            return;
        }
        let rebuild = match &self.cached {
            Some(c) => {
                c.seq != cam.seq
                    || c.cam_w != cam.w
                    || c.cam_h != cam.h
                    || c.bubble != bubble
            }
            None => true,
        };
        if rebuild {
            self.cached = build_overlay(cam, bubble);
        }
        let Some(c) = &self.cached else { return };

        let fw = frame_w as usize;
        let fh = frame_h as usize;
        if bgra.len() < fw * fh * 4 {
            return;
        }
        let ox = c.bubble.x as i64 - c.pad as i64;
        let oy = c.bubble.y as i64 - c.pad as i64;
        let lw = c.layer_w as usize;
        for ly in 0..c.layer_h as usize {
            let dy = oy + ly as i64;
            if dy < 0 || dy >= fh as i64 {
                continue;
            }
            let lx0 = (-ox).max(0) as usize;
            let lx1 = (fw as i64 - ox).min(lw as i64).max(0) as usize;
            if lx1 <= lx0 {
                continue;
            }
            let lrow = &c.layer[ly * lw * 4..];
            let drow = &mut bgra[dy as usize * fw * 4..(dy as usize + 1) * fw * 4];
            for lx in lx0..lx1 {
                let dx = (ox + lx as i64) as usize;
                let li = lx * 4;
                let a = lrow[li + 3] as u32;
                if a == 0 {
                    continue;
                }
                let inv = 255 - a;
                let di = dx * 4;
                drow[di] = (lrow[li + 2] as u32 + (drow[di] as u32 * inv + 127) / 255).min(255) as u8;
                drow[di + 1] = (lrow[li + 1] as u32 + (drow[di + 1] as u32 * inv + 127) / 255).min(255) as u8;
                drow[di + 2] = (lrow[li] as u32 + (drow[di + 2] as u32 * inv + 127) / 255).min(255) as u8;
                drow[di + 3] = 255;
            }
        }
    }
}

fn build_overlay(cam: &CameraFrame, bubble: BubbleRect) -> Option<CachedOverlay> {
    let style = bubble_style(bubble.w, bubble.h);
    let pad = style.pad;
    let layer_w = bubble.w + pad * 2;
    let layer_h = bubble.h + pad * 2;
    let bw = bubble.w as f32;
    let bh = bubble.h as f32;
    let hw = bw * 0.5;
    let hh = bh * 0.5;
    let inner_hw = (hw - style.border).max(0.0);
    let inner_hh = (hh - style.border).max(0.0);
    let inner_r = (style.radius - style.border).max(0.0);
    let cx = pad as f32 + hw;
    let cy = pad as f32 + hh;
    let cam_w = cam.w as f32;
    let cam_h = cam.h as f32;
    let cw_max = (cam.w - 1) as f32;
    let ch_max = (cam.h - 1) as f32;
    if cam.w == 0 || cam.h == 0 {
        return None;
    }

    let mut layer = vec![0u8; (layer_w as usize) * (layer_h as usize) * 4];
    // A soft, slightly off-white ring frames the video.
    const BORDER: [f32; 3] = [0xf4 as f32, 0xf8 as f32, 0xfc as f32];
    let mut out_i = 0usize;
    for ly in 0..layer_h {
        let py = ly as f32 + 0.5;
        let v = py - cy;
        let sv = py - (cy + style.shadow_off);
        for lx in 0..layer_w {
            let px = lx as f32 + 0.5;
            let u = px - cx;
            let outer = rounded_sdf(u, v, hw, hh, style.radius);
            let cov_outer = coverage(outer);
            let shadow_sdf = rounded_sdf(u, sv, hw, hh, style.radius);
            let shadow_a = if shadow_sdf < style.shadow_r {
                0.38 * (1.0 - (shadow_sdf / style.shadow_r).clamp(0.0, 1.0)).powi(2)
            } else {
                0.0
            };
            let alpha = cov_outer + shadow_a * (1.0 - cov_outer);
            if cov_outer > 0.0 {
                let inner = rounded_sdf(u, v, inner_hw, inner_hh, inner_r);
                let cov_inner = coverage(inner);
                let ring = (cov_outer - cov_inner).max(0.0);

                // Bilinear sample from the camera into the bubble's outer rect.
                let bx = px - pad as f32;
                let by = py - pad as f32;
                let tx = ((bx / bw) * cam_w - 0.5).clamp(0.0, cw_max);
                let ty = ((by / bh) * cam_h - 0.5).clamp(0.0, ch_max);
                let x0 = tx.floor() as usize;
                let y0 = ty.floor() as usize;
                let x1 = (x0 + 1).min(cam.w as usize - 1);
                let y1 = (y0 + 1).min(cam.h as usize - 1);
                let fx = tx - x0 as f32;
                let fy = ty - y0 as f32;
                let idx = |x: usize, y: usize| (y * cam.w as usize + x) * 4;
                let i00 = idx(x0, y0);
                let i10 = idx(x1, y0);
                let i01 = idx(x0, y1);
                let i11 = idx(x1, y1);
                let w00 = (1.0 - fx) * (1.0 - fy);
                let w10 = fx * (1.0 - fy);
                let w01 = (1.0 - fx) * fy;
                let w11 = fx * fy;
                for ch in 0..3 {
                    let c = cam.rgba[i00 + ch] as f32 * w00
                        + cam.rgba[i10 + ch] as f32 * w10
                        + cam.rgba[i01 + ch] as f32 * w01
                        + cam.rgba[i11 + ch] as f32 * w11;
                    let mixed = c * cov_inner + BORDER[ch] * ring;
                    layer[out_i + ch] = mixed.round().clamp(0.0, 255.0) as u8;
                }
            }
            layer[out_i + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            out_i += 4;
        }
    }

    Some(CachedOverlay {
        seq: cam.seq,
        cam_w: cam.w,
        cam_h: cam.h,
        bubble,
        pad,
        layer_w,
        layer_h,
        layer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Media::MediaFoundation::{MFStartup, MFSTARTUP_FULL, MF_VERSION};

    fn solid(w: u32, h: u32, rgba: [u8; 4]) -> CameraFrame {
        let mut pixels = Vec::with_capacity((w * h) as usize * 4);
        for _ in 0..w * h {
            pixels.extend_from_slice(&rgba);
        }
        CameraFrame { seq: 1, w, h, rgba: pixels }
    }

    fn bgr_frame(w: u32, h: u32, bgr: [u8; 3]) -> Vec<u8> {
        let mut px = Vec::with_capacity((w * h) as usize * 4);
        for _ in 0..w * h {
            px.extend_from_slice(&[bgr[0], bgr[1], bgr[2], 255]);
        }
        px
    }

    fn pixel(buf: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    #[test]
    fn bubble_is_placed_in_the_selected_corner_and_keeps_camera_aspect() {
        let cam = (640, 480);
        for corner in WebcamCorner::ALL {
            let b = overlay_bubble(1920, 1080, cam.0, cam.1, corner, WebcamSize::Medium).unwrap();
            let margin = ((1080.0f32 * 0.03).round() as u32).clamp(4, 40);
            match corner {
                WebcamCorner::TopLeft => assert_eq!((b.x, b.y), (margin, margin)),
                WebcamCorner::TopRight => {
                    assert_eq!(b.y, margin);
                    assert_eq!(b.x + b.w + margin, 1920);
                }
                WebcamCorner::BottomLeft => {
                    assert_eq!(b.x, margin);
                    assert_eq!(b.y + b.h + margin, 1080);
                }
                WebcamCorner::BottomRight => {
                    assert_eq!(b.x + b.w + margin, 1920);
                    assert_eq!(b.y + b.h + margin, 1080);
                }
            }
            let ratio = b.w as f32 / b.h as f32;
            assert!((ratio - 4.0 / 3.0).abs() < 0.03, "aspect ratio drifted: {ratio}");
        }

        let small = overlay_bubble(1920, 1080, cam.0, cam.1, WebcamCorner::BottomLeft, WebcamSize::Small).unwrap();
        let medium = overlay_bubble(1920, 1080, cam.0, cam.1, WebcamCorner::BottomLeft, WebcamSize::Medium).unwrap();
        let large = overlay_bubble(1920, 1080, cam.0, cam.1, WebcamCorner::BottomLeft, WebcamSize::Large).unwrap();
        assert!(small.w < medium.w && medium.w < large.w);
        // Height stays bounded for portrait cameras.
        let portrait = overlay_bubble(1920, 1080, 480, 640, WebcamCorner::TopRight, WebcamSize::Medium).unwrap();
        assert!(portrait.h <= 1080 / 2);
        assert!((portrait.w as f32 / portrait.h as f32 - 0.75).abs() < 0.04);
        assert!(overlay_bubble(0, 1080, 640, 480, WebcamCorner::TopLeft, WebcamSize::Small).is_none());
    }

    #[test]
    fn composite_draws_rounded_bubble_with_border_and_leaves_background_alone() {
        let (fw, fh) = (640u32, 360u32);
        let cam = solid(160, 120, [220, 40, 40, 255]); // red camera image
        let mut frame = bgr_frame(fw, fh, [20, 40, 60]);
        let mut ov = WebcamOverlay::new(fw, fh, WebcamCorner::BottomRight, WebcamSize::Medium);
        ov.composite(&cam, &mut frame, fw, fh);

        let b = overlay_bubble(fw, fh, cam.w, cam.h, WebcamCorner::BottomRight, WebcamSize::Medium).unwrap();
        // Far from the bubble the frame is untouched.
        assert_eq!(pixel(&frame, fw, 2, 2), [20, 40, 60, 255]);

        // Center is the camera's red (written as BGR into the desktop frame).
        let center = pixel(&frame, fw, b.x + b.w / 2, b.y + b.h / 2);
        assert!(center[0] < 60 && center[1] < 70 && center[2] > 190, "center was not camera red: {center:?}");

        // The rounded outer corner pixel is mostly untouched (no hard square).
        let corner = pixel(&frame, fw, b.x, b.y);
        assert!(corner[0] < 90 && corner[1] < 100 && corner[2] < 130, "bubble corner should be rounded: {corner:?}");

        // The top edge centre is covered by the light border ring.
        let border = pixel(&frame, fw, b.x + b.w / 2, b.y);
        assert!(border[0] > 150 && border[1] > 150 && border[2] > 150, "border missing: {border:?}");

        // A shadow falls just outside the lower edge; the frame darkens rather than turning red.
        let below_y = (b.y + b.h + 2).min(fh - 1);
        let shadow = pixel(&frame, fw, b.x + b.w / 2, below_y);
        assert!(shadow[0] <= 20 && shadow[2] <= 60);
        assert!(shadow[0] < 19 || shadow[2] < 58, "expected soft shadow below bubble, got {shadow:?}");

        // An updated camera frame replaces the cached bubble.
        let cam2 = CameraFrame { seq: 2, ..solid(160, 120, [40, 200, 60, 255]) };
        ov.composite(&cam2, &mut frame, fw, fh);
        let center2 = pixel(&frame, fw, b.x + b.w / 2, b.y + b.h / 2);
        assert!(center2[1] > 170 && center2[2] < 90, "new camera frame not composited: {center2:?}");
    }

    #[test]
    fn downward_and_upward_frames_convert_the_same_orientation() {
        let (w, h) = (2u32, 2u32);
        let top_down = [
            0, 0, 255, 0, // top-left: red
            0, 255, 0, 0, // top-right: green
            255, 0, 0, 0, // bottom-left: blue
            255, 255, 255, 0, // bottom-right: white
        ];
        let fmt_down = ReaderFormat { w, h, stride: 8 };
        let rgba_down = unsafe { convert_bgrx(top_down.as_ptr(), top_down.len(), &fmt_down) }.unwrap();
        assert_eq!(&rgba_down[0..4], &[255, 0, 0, 255]);
        assert_eq!(&rgba_down[4..8], &[0, 255, 0, 255]);
        assert_eq!(&rgba_down[8..12], &[0, 0, 255, 255]);
        assert_eq!(&rgba_down[12..16], &[255, 255, 255, 255]);

        let up = [
            255, 0, 0, 0, // first row in memory: bottom row of image (blue)
            255, 255, 255, 0,
            0, 0, 255, 0,
            0, 255, 0, 0, // last row in memory: top row of image (green)
        ];
        let fmt_up = ReaderFormat { w, h, stride: -8 };
        let rgba_up = unsafe { convert_bgrx(up.as_ptr(), up.len(), &fmt_up) }.unwrap();
        assert_eq!(&rgba_up[0..4], &[255, 0, 0, 255]);
        assert_eq!(&rgba_up[4..8], &[0, 255, 0, 255]);
        assert_eq!(&rgba_up[8..12], &[0, 0, 255, 255]);
        assert_eq!(&rgba_up[12..16], &[255, 255, 255, 255]);

        assert!(unsafe { convert_bgrx(top_down.as_ptr(), 4, &fmt_down) }.is_err());
    }

    #[test]
    #[ignore = "requires a physical webcam"]
    fn opens_webcam_and_receives_video() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _ = MFStartup(MF_VERSION, MFSTARTUP_FULL).expect("Media Foundation startup");
        }
        let cam = WebcamCapture::start().expect("webcam should open");
        let deadline = Instant::now() + Duration::from_secs(4);
        let frame = loop {
            if let Some(f) = cam.latest() {
                break f;
            }
            assert!(Instant::now() < deadline, "no webcam frame arrived");
            std::thread::sleep(Duration::from_millis(20));
        };
        eprintln!("Webcam frame: {}x{} ({} bytes)", frame.w, frame.h, frame.rgba.len());
        assert!(frame.w >= 16 && frame.h >= 16);
        assert_eq!(frame.rgba.len(), (frame.w * frame.h * 4) as usize);
        drop(cam);
    }
}
