//! Recent snips gallery: scans the SnipRust folders, builds thumbnail
//! textures and keeps the metadata index for recordings.

use crate::config::{self, Paths};
use crate::theme;
use chrono::{DateTime, Local};
use eframe::egui::{self, Color32, TextureHandle, TextureOptions};
use image::RgbaImage;
use std::collections::HashMap;
use std::time::SystemTime;

pub const THUMB_W: u32 = 380;
pub const THUMB_H: u32 = 122;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SnipKind {
    Screenshot,
    Recording,
}

pub struct SnipItem {
    pub kind: SnipKind,
    pub path: std::path::PathBuf,
    pub stem: String,
    pub title: String,
    pub meta: String,
    pub dims: Option<(u32, u32)>,
    pub duration: Option<f64>,
    pub size_bytes: u64,
    pub modified: DateTime<Local>,
    pub thumb: Option<TextureHandle>,
}

pub struct Gallery {
    pub items: Vec<SnipItem>,
    pub total_bytes: u64,
}

impl Gallery {
    pub fn empty() -> Self {
        Self { items: Vec::new(), total_bytes: 0 }
    }
}

pub fn format_duration(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn to_local(t: SystemTime) -> DateTime<Local> {
    DateTime::<Local>::from(t)
}

// ---------------------------------------------------------------------------
// Thumbnails
// ---------------------------------------------------------------------------

fn rounded_top_mask(img: &mut RgbaImage, radius: f32) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let r = radius.min(h as f32 * 0.5).min(w as f32 * 0.5);
    let ri = r.ceil() as i32;
    for y in 0..ri.min(h) {
        for x in 0..ri.min(w) {
            // top-left
            let dx = (x as f32 + 0.5) - r;
            let dy = (y as f32 + 0.5) - r;
            if dx < 0.0 && dy < 0.0 {
                let d = (dx * dx + dy * dy).sqrt();
                let cov = (r - d + 0.5).clamp(0.0, 1.0);
                let p = img.get_pixel_mut(x as u32, y as u32);
                p[3] = (p[3] as f32 * cov).round() as u8;
            }
            // top-right
            let xr = w - 1 - x;
            let dx = (xr as f32 + 0.5) - r;
            if dx < 0.0 && dy < 0.0 {
                let d = (dx * dx + dy * dy).sqrt();
                let cov = (r - d + 0.5).clamp(0.0, 1.0);
                let p = img.get_pixel_mut(xr as u32, y as u32);
                p[3] = (p[3] as f32 * cov).round() as u8;
            }
        }
    }
}

/// Center-crop `src` to cover 380x122, round the top corners and flatten any
/// transparency over the card's thumb background.
pub fn make_thumb(src: &RgbaImage) -> RgbaImage {
    let (tw, th) = (THUMB_W, THUMB_H);
    let mut canvas = RgbaImage::from_pixel(tw, th, image::Rgba([0x14, 0x15, 0x1b, 255]));
    if src.width() > 0 && src.height() > 0 {
        let sw = src.width() as f32;
        let sh = src.height() as f32;
        let scale = (tw as f32 / sw).max(th as f32 / sh);
        let rw = ((sw * scale).ceil() as u32).max(1);
        let rh = ((sh * scale).ceil() as u32).max(1);
        let resized = image::imageops::resize(src, rw, rh, image::imageops::FilterType::Triangle);
        let ox = (rw.saturating_sub(tw)) / 2;
        let oy = (rh.saturating_sub(th)) / 2;
        for y in 0..th {
            for x in 0..tw {
                let sx = ox + x;
                let sy = oy + y;
                if sx >= rw || sy >= rh {
                    continue;
                }
                let p = resized.get_pixel(sx, sy);
                let a = p[3] as f32 / 255.0;
                let bx = 0x14 as f32;
                let bg = 0x15 as f32;
                let bb = 0x1b as f32;
                let r = (p[0] as f32 * a + bx * (1.0 - a)).round() as u8;
                let g = (p[1] as f32 * a + bg * (1.0 - a)).round() as u8;
                let b = (p[2] as f32 * a + bb * (1.0 - a)).round() as u8;
                canvas.put_pixel(x, y, image::Rgba([r, g, b, 255]));
            }
        }
    }
    rounded_top_mask(&mut canvas, 11.0);
    canvas
}

/// Attractive fallback art for a recording with no saved poster frame.
pub fn video_placeholder() -> RgbaImage {
    let (w, h) = (THUMB_W, THUMB_H);
    let mut img = RgbaImage::new(w, h);
    let c0 = [0x18, 0x2a, 0x62u8];
    for y in 0..h {
        for x in 0..w {
            let t = (x as f32 / w as f32 + y as f32 / h as f32) * 0.5;
            let (a, b, k) = if t < 0.55 { (c0, [0x4a, 0x2e, 0x7c], t / 0.55) } else { ([0x4a, 0x2e, 0x7c], [0x10, 0x5a, 0x6c], (t - 0.55) / 0.45) };
            let r = (a[0] as f32 + (b[0] as f32 - a[0] as f32) * k).round() as u8;
            let g = (a[1] as f32 + (b[1] as f32 - a[1] as f32) * k).round() as u8;
            let bl = (a[2] as f32 + (b[2] as f32 - a[2] as f32) * k).round() as u8;
            img.put_pixel(x, y, image::Rgba([r, g, bl, 255]));
        }
    }
    // soft glass blobs
    for (cx, cy, rad, col, alpha) in [
        (320.0f32, 18.0f32, 70.0f32, [0x4c, 0xc2, 0xff], 0.18f32),
        (40.0, 112.0, 60.0, [0xb0, 0x6c, 0xff], 0.20),
    ] {
        for y in 0..h {
            for x in 0..w {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                if d < rad {
                    let a = alpha * (1.0 - d / rad).powf(1.2);
                    let p = img.get_pixel(x, y);
                    let r = (p[0] as f32 * (1.0 - a) + col[0] as f32 * a).round() as u8;
                    let g = (p[1] as f32 * (1.0 - a) + col[1] as f32 * a).round() as u8;
                    let b = (p[2] as f32 * (1.0 - a) + col[2] as f32 * a).round() as u8;
                    img.put_pixel(x, y, image::Rgba([r, g, b, 255]));
                }
            }
        }
    }
    // mock app windows
    let mut rect = |x: u32, y: u32, ww: u32, hh: u32, col: [u8; 4]| {
        for yy in y..(y + hh).min(h) {
            for xx in x..(x + ww).min(w) {
                let p = img.get_pixel(xx, yy);
                let a = col[3] as f32 / 255.0;
                img.put_pixel(
                    xx,
                    yy,
                    image::Rgba([
                        (p[0] as f32 * (1.0 - a) + col[0] as f32 * a) as u8,
                        (p[1] as f32 * (1.0 - a) + col[1] as f32 * a) as u8,
                        (p[2] as f32 * (1.0 - a) + col[2] as f32 * a) as u8,
                        255,
                    ]),
                );
            }
        }
    };
    rect(60, 30, 150, 72, [14, 20, 40, 210]);
    rect(60, 30, 150, 14, [27, 36, 64, 255]);
    rect(70, 54, 56, 5, [74, 86, 128, 255]);
    rect(70, 66, 86, 5, [51, 62, 99, 255]);
    rect(70, 78, 70, 5, [51, 62, 99, 255]);
    rect(226, 22, 104, 80, [233, 238, 251, 240]);
    rect(238, 36, 48, 7, [59, 74, 110, 255]);
    rect(238, 52, 80, 5, [176, 188, 210, 255]);
    rect(238, 62, 64, 5, [190, 200, 220, 255]);
    rect(238, 78, 44, 12, [76, 194, 255, 255]);
    rounded_top_mask(&mut img, 11.0);
    img
}

fn load_thumb(ctx: &egui::Context, key: &str, rgba: RgbaImage) -> TextureHandle {
    let size = [rgba.width() as usize, rgba.height() as usize];
    let img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    ctx.load_texture(key, img, TextureOptions::LINEAR)
}

// ---------------------------------------------------------------------------
// Recording metadata index
// ---------------------------------------------------------------------------

pub fn read_recordings_index(paths: &Paths) -> HashMap<String, (u32, u32, f64)> {
    let mut map = HashMap::new();
    let Ok(text) = std::fs::read_to_string(paths.recordings_index()) else { return map };
    for line in text.lines() {
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() < 4 {
            continue;
        }
        let w: u32 = parts[1].trim().parse().unwrap_or(0);
        let h: u32 = parts[2].trim().parse().unwrap_or(0);
        let ms: f64 = parts[3].trim().parse().unwrap_or(0.0);
        map.insert(parts[0].trim().to_string(), (w, h, ms / 1000.0));
    }
    map
}

pub fn add_recording_index(paths: &Paths, stem: &str, w: u32, h: u32, secs: f64) {
    let mut map = read_recordings_index(paths);
    map.insert(stem.to_string(), (w, h, secs));
    let mut text = String::new();
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    for k in keys {
        if let Some((w, h, d)) = map.get(k) {
            text.push_str(&format!("{}|{}|{}|{}\n", k, w, h, (d * 1000.0).round() as i64));
        }
    }
    let _ = std::fs::write(paths.recordings_index(), text);
}

pub fn poster_path(paths: &Paths, stem: &str) -> std::path::PathBuf {
    paths.config.join("thumbs").join(format!("{stem}.png"))
}

// ---------------------------------------------------------------------------
// Scanning
// ---------------------------------------------------------------------------

fn friendly_title(stem: &str) -> String {
    // "Snip_2026-12-24_18-04-05" → "Snip 2026-12-24 18-04-05"
    stem.replace('_', " ")
}

pub fn scan(ctx: &egui::Context, paths: &Paths) -> Gallery {
    let mut items: Vec<SnipItem> = Vec::new();

    // Screenshots
    let mut pngs: Vec<(std::path::PathBuf, SystemTime, u64)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&paths.snips) {
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("png")).unwrap_or(false) {
                if let Ok(md) = e.metadata() {
                    if md.is_file() {
                        pngs.push((path, md.modified().unwrap_or(SystemTime::UNIX_EPOCH), md.len()));
                    }
                }
            }
        }
    }
    pngs.sort_by(|a, b| b.1.cmp(&a.1));
    for (path, modified, size) in pngs.into_iter().take(60) {
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let moddt = to_local(modified);
        let (dims, thumb) = match image::open(&path) {
            Ok(img) => {
                let rgb = img.to_rgba8();
                let dims = Some((rgb.width(), rgb.height()));
                let th = make_thumb(&rgb);
                (dims, Some(load_thumb(ctx, &format!("thumb-shot-{stem}-{}", moddt.timestamp()), th)))
            }
            Err(_) => (None, None),
        };
        let meta = match dims {
            Some((w, h)) => format!("{} · {} × {}", config::friendly_time(moddt), w, h),
            None => config::friendly_time(moddt),
        };
        items.push(SnipItem {
            kind: SnipKind::Screenshot,
            path,
            title: friendly_title(&stem),
            meta,
            dims,
            duration: None,
            size_bytes: size,
            modified: moddt,
            thumb,
            stem,
        });
    }

    // Recordings
    let index = read_recordings_index(paths);
    let mut vids: Vec<(std::path::PathBuf, SystemTime, u64)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&paths.recordings) {
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("mp4")).unwrap_or(false) {
                if let Ok(md) = e.metadata() {
                    if md.is_file() {
                        vids.push((path, md.modified().unwrap_or(SystemTime::UNIX_EPOCH), md.len()));
                    }
                }
            }
        }
    }
    vids.sort_by(|a, b| b.1.cmp(&a.1));
    for (path, modified, size) in vids.into_iter().take(60) {
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let moddt = to_local(modified);
        let meta_info = index.get(&stem).copied();
        let poster = poster_path(paths, &stem);
        let thumb_rgba = std::fs::read(&poster)
            .ok()
            .and_then(|b| image::load_from_memory(&b).ok())
            .map(|i| make_thumb(&i.to_rgba8()))
            .unwrap_or_else(video_placeholder);
        let thumb = Some(load_thumb(ctx, &format!("thumb-vid-{stem}-{}", moddt.timestamp()), thumb_rgba));
        let dims = meta_info.map(|(w, h, _)| (w, h));
        let dur = meta_info.map(|(_, _, d)| d);
        let meta = match (dims, dur) {
            (Some((w, h)), _) => format!("{} · {} × {}", config::friendly_time(moddt), w, h),
            _ => format!("{} · Screen recording", config::friendly_time(moddt)),
        };
        items.push(SnipItem {
            kind: SnipKind::Recording,
            path,
            title: friendly_title(&stem),
            meta,
            dims,
            duration: dur,
            size_bytes: size,
            modified: moddt,
            thumb,
            stem,
        });
    }

    items.sort_by(|a, b| b.modified.cmp(&a.modified));
    let total_bytes = items.iter().map(|i| i.size_bytes).sum();
    Gallery { items, total_bytes }
}

/// Draw a thumbnail texture with a rounded top (images already carry the mask).
pub fn thumb_placeholder_color() -> Color32 {
    theme::WORKSPACE_BG
}
