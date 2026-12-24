//! SnipRust visual theme: dark Fluent-like palette, typography and the
//! signature background gradient from the approved mockups.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, TextureHandle, TextureOptions};
use std::sync::Arc;

pub const WIN: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x24);
pub const SURFACE: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x32);
pub const SURFACE2: Color32 = Color32::from_rgb(0x34, 0x34, 0x3d);
pub const TEXT: Color32 = Color32::from_rgb(0xf4, 0xf4, 0xf6);
pub const TEXT2: Color32 = Color32::from_rgb(0xa9, 0xa9, 0xb5);
pub const TEXT3: Color32 = Color32::from_rgb(0x75, 0x75, 0x7f);
pub const ACCENT: Color32 = Color32::from_rgb(0x4c, 0xc2, 0xff);
pub const RED: Color32 = Color32::from_rgb(0xff, 0x5f, 0x57);
pub const RED_SOFT_BG: Color32 = Color32::from_rgb(0x2c, 0x20, 0x24);
pub const GREEN: Color32 = Color32::from_rgb(0x3d, 0xdc, 0x84);
pub const WORKSPACE_BG: Color32 = Color32::from_rgb(0x16, 0x16, 0x1a);
pub const DARK_PILL: Color32 = Color32::from_rgb(0x14, 0x15, 0x1b);

/// White with the given alpha (0..=1).
pub fn white(a: f32) -> Color32 {
    Color32::from_white_alpha((a.clamp(0.0, 1.0) * 255.0).round() as u8)
}
/// Black with the given alpha (0..=1).
pub fn black(a: f32) -> Color32 {
    Color32::from_black_alpha((a.clamp(0.0, 1.0) * 255.0).round() as u8)
}
/// Accent with the given alpha.
pub fn accent_a(a: f32) -> Color32 {
    let c = ACCENT;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}
/// Red with the given alpha.
pub fn red_a(a: f32) -> Color32 {
    let c = RED;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}
/// Any color with an alpha multiplier.
pub fn fade(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}
/// Mix two colors (t=0 → a, t=1 → b).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

pub const BORDER_A: f32 = 0.08;
pub const BORDER2_A: f32 = 0.14;

pub fn border() -> Color32 {
    white(BORDER_A)
}
pub fn border2() -> Color32 {
    white(BORDER2_A)
}

// ---------------------------------------------------------------------------
// Typography
// ---------------------------------------------------------------------------

fn sb_family() -> FontFamily {
    FontFamily::Name("sb".into())
}
fn bold_family() -> FontFamily {
    FontFamily::Name("b".into())
}
/// Regular (Segoe UI).
pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
/// Semibold (Segoe UI Semibold) — the main heading weight of the design.
pub fn semi(size: f32) -> FontId {
    FontId::new(size, sb_family())
}
/// Bold (Segoe UI Bold).
pub fn bold(size: f32) -> FontId {
    FontId::new(size, bold_family())
}
/// Monospace (Consolas).
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn install(ctx: &egui::Context) {
    let dir = std::path::Path::new("C:/Windows/Fonts");
    let read = |name: &str| std::fs::read(dir.join(name)).ok();

    let mut fonts = FontDefinitions::default();
    let mut have_regular = false;
    if let Some(b) = read("segoeui.ttf") {
        fonts.font_data.insert("sr-regular".into(), Arc::new(FontData::from_owned(b)));
        have_regular = true;
    }
    let mut have_sb = false;
    if let Some(b) = read("seguisb.ttf") {
        fonts.font_data.insert("sr-semibold".into(), Arc::new(FontData::from_owned(b)));
        have_sb = true;
    }
    let mut have_bold = false;
    if let Some(b) = read("segoeuib.ttf") {
        fonts.font_data.insert("sr-bold".into(), Arc::new(FontData::from_owned(b)));
        have_bold = true;
    }
    if let Some(b) = read("consola.ttf") {
        fonts.font_data.insert("sr-mono".into(), Arc::new(FontData::from_owned(b)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "sr-mono".into());
    }
    if have_regular {
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "sr-regular".into());
    }
    let base = if have_regular { vec!["sr-regular".to_string()] } else { vec![] };
    let mut sb = Vec::new();
    if have_sb {
        sb.push("sr-semibold".to_string());
    }
    sb.extend(base.clone());
    fonts.families.insert(sb_family(), sb);
    let mut bd = Vec::new();
    if have_bold {
        bd.push("sr-bold".to_string());
    }
    if have_sb {
        bd.push("sr-semibold".to_string());
    }
    bd.extend(base);
    fonts.families.insert(bold_family(), bd);

    // Fallback icon font so any glyphs we use from Segoe Fluent Icons render.
    if let Some(b) = read("SegoeIcons.ttf") {
        fonts.font_data.insert("sr-icons".into(), Arc::new(FontData::from_owned(b)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .push("sr-icons".into());
    }
    ctx.set_fonts(fonts);
}

/// Configure egui's global style so default widgets blend with the theme.
pub fn setup_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = Color32::TRANSPARENT;
    visuals.extreme_bg_color = SURFACE;
    visuals.selection.bg_fill = accent_a(0.35);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, ACCENT);
    ctx.set_visuals(visuals);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.interaction.tooltip_delay = 0.35;
    ctx.set_style(style);
}

// ---------------------------------------------------------------------------
// Background gradient (rendered once to a texture)
// ---------------------------------------------------------------------------

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Reproduces the mockup background:
/// radial-gradient(900px 520px at 10% -10%, rgba(76,194,255,.11), transparent 62%),
/// radial-gradient(760px 520px at 104% 112%, rgba(142,110,255,.10), transparent 62%),
/// linear-gradient(160deg, #22222a 0%, #1d1d24 46%, #191a20 100%)
pub fn make_background(w: usize, h: usize) -> egui::ColorImage {
    let mut px = vec![0u8; w * h * 4];
    let wf = w as f32;
    let hf = h as f32;
    let theta = 160.0f32.to_radians();
    let (sin_t, cos_t) = theta.sin_cos();
    // CSS angle: 0deg points up; positive rotates clockwise.
    let dir = (sin_t, -cos_t);
    let line_len = (wf * sin_t).abs() + (hf * cos_t).abs();
    let c0 = [0x22 as f32, 0x22 as f32, 0x2a as f32];
    let c1 = [0x1d as f32, 0x1d as f32, 0x24 as f32];
    let c2 = [0x19 as f32, 0x1a as f32, 0x20 as f32];

    // glow 1: center (10%, -10%), radii 900x520
    let g1 = (0.10 * wf, -0.10 * hf, 900.0 * wf / 1280.0, 520.0 * hf / 800.0, [76.0, 194.0, 255.0], 0.11f32);
    // glow 2: center (104%, 112%), radii 760x520
    let g2 = (1.04 * wf, 1.12 * hf, 760.0 * wf / 1280.0, 520.0 * hf / 800.0, [142.0, 110.0, 255.0], 0.10f32);

    for y in 0..h {
        for x in 0..w {
            let xf = x as f32 + 0.5;
            let yf = y as f32 + 0.5;
            let pos = ((xf - wf / 2.0) * dir.0 + (yf - hf / 2.0) * dir.1) / line_len + 0.5;
            let mut col = if pos < 0.46 {
                lerp3(c0, c1, pos / 0.46)
            } else {
                lerp3(c1, c2, (pos - 0.46) / 0.54)
            };
            for g in [g1, g2] {
                let dx = (xf - g.0) / g.2;
                let dy = (yf - g.1) / g.3;
                let d = (dx * dx + dy * dy).sqrt();
                if d < 1.0 {
                    let a = g.5 * (1.0 - d);
                    col = lerp3(col, g.4, a);
                }
            }
            let i = (y * w + x) * 4;
            px[i] = col[0].round().clamp(0.0, 255.0) as u8;
            px[i + 1] = col[1].round().clamp(0.0, 255.0) as u8;
            px[i + 2] = col[2].round().clamp(0.0, 255.0) as u8;
            px[i + 3] = 255;
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([w, h], &px)
}

pub fn make_bg_texture(ctx: &egui::Context) -> TextureHandle {
    let img = make_background(1280, 800);
    ctx.load_texture("sr-bg", img, TextureOptions::LINEAR)
}

/// Workspace dot-grid background texture for the editor.
pub fn make_dotgrid(w: usize, h: usize) -> egui::ColorImage {
    let w = w.max(1);
    let h = h.max(1);
    let mut px = vec![0u8; w * h * 4];
    // #16161a base with a radial dot every 22px.
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            px[i] = 0x16;
            px[i + 1] = 0x16;
            px[i + 2] = 0x1a;
            px[i + 3] = 255;
        }
    }
    let step = 22usize;
    let r = 1.15f32;
    let mut gy = 11usize;
    while gy < h {
        let mut gx = 11usize;
        while gx < w {
            let cx = gx as f32 + 0.5;
            let cy = gy as f32 + 0.5;
            let x0 = (gx as i32 - 2).max(0) as usize;
            let x1 = (gx as i32 + 3).min(w as i32) as usize;
            let y0 = (gy as i32 - 2).max(0) as usize;
            let y1 = (gy as i32 + 3).min(h as i32) as usize;
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let dx = xx as f32 + 0.5 - cx;
                    let dy = yy as f32 + 0.5 - cy;
                    let a = (r - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) * 0.055;
                    let i = (yy * w + xx) * 4;
                    let add = |base: u8, t: f32| -> u8 { blend(base, 255, t) };
                    px[i] = add(px[i], a);
                    px[i + 1] = add(px[i + 1], a);
                    px[i + 2] = add(px[i + 2], a);
                }
            }
            gx += step;
        }
        gy += step;
    }
    egui::ColorImage::from_rgba_unmultiplied([w, h], &px)
}

pub fn blend(base: u8, top: u8, t: f32) -> u8 {
    (base as f32 + (top as f32 - base as f32) * t.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8
}
