//! Screen capture primitives built on xcap, plus cropping, freeform masking
//! and clipboard export helpers.

use image::RgbaImage;

#[derive(Clone, Debug)]
pub struct MonitorInfo {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    pub primary: bool,
    pub name: String,
}

pub fn monitors() -> Vec<MonitorInfo> {
    let mut out = Vec::new();
    if let Ok(ms) = xcap::Monitor::all() {
        for m in ms {
            let (Ok(x), Ok(y), Ok(w), Ok(h)) = (m.x(), m.y(), m.width(), m.height()) else { continue };
            out.push(MonitorInfo {
                x,
                y,
                w: w as i32,
                h: h as i32,
                scale: m.scale_factor().unwrap_or(1.0).max(0.5),
                primary: m.is_primary().unwrap_or(false),
                name: m.name().unwrap_or_default(),
            });
        }
    }
    out
}

pub fn primary_monitor() -> MonitorInfo {
    let ms = monitors();
    ms.iter().find(|m| m.primary).cloned().or_else(|| ms.first().cloned()).unwrap_or(MonitorInfo {
        x: 0,
        y: 0,
        w: 1280,
        h: 800,
        scale: 1.0,
        primary: true,
        name: String::new(),
    })
}

/// Monitor containing a physical screen point (falls back to primary).
pub fn monitor_at(px: i32, py: i32) -> MonitorInfo {
    let ms = monitors();
    ms.iter()
        .find(|m| px >= m.x && px < m.x + m.w && py >= m.y && py < m.y + m.h)
        .cloned()
        .or_else(|| ms.iter().find(|m| m.primary).cloned())
        .or_else(|| ms.first().cloned())
        .unwrap_or_else(primary_monitor)
}

/// Freeze the monitor into an RGBA image (physical pixels).
pub fn capture_monitor(m: &MonitorInfo) -> Result<RgbaImage, String> {
    let ms = xcap::Monitor::all().map_err(|e| e.to_string())?;
    let mon = ms
        .into_iter()
        .find(|c| {
            c.x().ok() == Some(m.x) && c.y().ok() == Some(m.y) && c.width().ok() == Some(m.w as u32) && c.height().ok() == Some(m.h as u32)
        })
        .ok_or_else(|| "Monitor is no longer available".to_string())?;
    mon.capture_image().map_err(|e| format!("Screen capture failed: {e}"))
}

/// Capture every display and stitch them into one virtual-screen image
/// (in physical pixels, origin at the top-left-most monitor).
pub fn capture_all() -> Result<RgbaImage, String> {
    let ms = xcap::Monitor::all().map_err(|e| e.to_string())?;
    if ms.is_empty() {
        return Err("No displays found".into());
    }
    let mut metas = Vec::new();
    let mut imgs = Vec::new();
    for m in &ms {
        let (Ok(x), Ok(y), Ok(w), Ok(h)) = (m.x(), m.y(), m.width(), m.height()) else { continue };
        let img = m.capture_image().map_err(|e| format!("Screen capture failed: {e}"))?;
        metas.push((x, y, w as i32, h as i32));
        imgs.push(img);
    }
    if imgs.is_empty() {
        return Err("No displays found".into());
    }
    if imgs.len() == 1 {
        return Ok(imgs.remove(0));
    }
    let min_x = metas.iter().map(|m| m.0).min().unwrap_or(0);
    let min_y = metas.iter().map(|m| m.1).min().unwrap_or(0);
    let max_x = metas.iter().map(|m| m.0 + m.2).max().unwrap_or(0);
    let max_y = metas.iter().map(|m| m.1 + m.3).max().unwrap_or(0);
    let mut canvas = RgbaImage::from_pixel((max_x - min_x).max(1) as u32, (max_y - min_y).max(1) as u32, image::Rgba([10, 10, 14, 255]));
    for ((x, y, _, _), img) in metas.iter().zip(imgs.iter()) {
        image::imageops::overlay(&mut canvas, img, (x - min_x) as i64, (y - min_y) as i64);
    }
    Ok(canvas)
}

/// Integer crop (clamped). Returns an error for empty results.
pub fn crop_rect(img: &RgbaImage, x: i32, y: i32, w: i32, h: i32) -> Result<RgbaImage, String> {
    let x0 = x.clamp(0, img.width() as i32);
    let y0 = y.clamp(0, img.height() as i32);
    let x1 = (x + w).clamp(0, img.width() as i32);
    let y1 = (y + h).clamp(0, img.height() as i32);
    if x1 - x0 < 1 || y1 - y0 < 1 {
        return Err("Selection is empty".into());
    }
    Ok(image::imageops::crop_imm(img, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image())
}

/// Scanline polygon mask crop. `poly` points are in image pixel coordinates
/// (absolute, relative to `img`). `bbox` = (x, y, w, h) in pixels.
pub fn crop_freeform(img: &RgbaImage, bbox: (i32, i32, i32, i32), poly: &[(f32, f32)]) -> Result<RgbaImage, String> {
    let (bx, by, bw, bh) = bbox;
    let x0 = bx.clamp(0, img.width() as i32) as u32;
    let y0 = by.clamp(0, img.height() as i32) as u32;
    let x1 = (bx + bw).clamp(0, img.width() as i32) as u32;
    let y1 = (by + bh).clamp(0, img.height() as i32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return Err("Selection is empty".into());
    }
    let w = x1 - x0;
    let h = y1 - y0;
    let mut out = RgbaImage::from_pixel(w, h, image::Rgba([0, 0, 0, 0]));
    if poly.len() < 3 {
        return Ok(out);
    }
    // Precompute edges.
    let n = poly.len();
    let mut cover = vec![0u8; w as usize];
    const SUB: usize = 4;
    for row in 0..h {
        cover.iter_mut().for_each(|c| *c = 0);
        for s in 0..SUB {
            let sy = (y0 + row) as f32 + (s as f32 + 0.5) / SUB as f32;
            let mut xs: Vec<f32> = Vec::new();
            for i in 0..n {
                let (x_a, y_a) = poly[i];
                let (x_b, y_b) = poly[(i + 1) % n];
                // half-open rule to avoid double counting vertices
                if (y_a <= sy && y_b > sy) || (y_b <= sy && y_a > sy) {
                    let t = (sy - y_a) / (y_b - y_a);
                    xs.push(x_a + t * (x_b - x_a));
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let mut k = 0;
            while k + 1 < xs.len() {
                let xa = xs[k] - x0 as f32;
                let xb = xs[k + 1] - x0 as f32;
                let px0 = xa.floor().max(-1.0) as i32 + 1;
                let px1 = xb.ceil().min(w as f32) as i32;
                for px in px0..px1 {
                    if px < 0 || px >= w as i32 {
                        continue;
                    }
                    let left = (px as f32).max(xa);
                    let right = (px as f32 + 1.0).min(xb);
                    let c = (right - left).clamp(0.0, 1.0);
                    if c > 0.0 {
                        cover[px as usize] = cover[px as usize].saturating_add((c * 255.0 / SUB as f32).round() as u8);
                    }
                }
                k += 2;
            }
        }
        let sy = y0 + row;
        for col in 0..w {
            let a = cover[col as usize];
            if a == 0 {
                continue;
            }
            let src = img.get_pixel(x0 + col, sy);
            out.put_pixel(col, row, image::Rgba([src[0], src[1], src[2], ((src[3] as u16 * a as u16) / 255) as u8]));
        }
    }
    Ok(out)
}

pub fn copy_image_to_clipboard(img: &RgbaImage) -> Result<(), String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| format!("Clipboard unavailable: {e}"))?;
    cb.set_image(arboard::ImageData {
        width: img.width() as usize,
        height: img.height() as usize,
        bytes: std::borrow::Cow::Borrowed(img.as_raw()),
    })
    .map_err(|e| format!("Could not copy image: {e}"))
}
