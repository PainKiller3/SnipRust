//! Annotation model + high quality offline renderer.
//!
//! The editor draws a live preview with `tiny-skia` / `ab_glyph` using the
//! exact same code path as the exported PNG, so what you see is what gets
//! saved or copied to the clipboard.

use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use image::{Rgba, RgbaImage};
use std::sync::OnceLock;
use tiny_skia::{
    BlendMode, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, PixmapRef,
    PremultipliedColorU8, Rect as SkRect, Stroke as SkStroke, Transform,
};

pub const PALETTE: [[u8; 3]; 6] = [
    [0xff, 0x5a, 0x3c],
    [0xff, 0xb0, 0x20],
    [0xff, 0xe1, 0x4d],
    [0x3d, 0xdc, 0x84],
    [0x4c, 0xc2, 0xff],
    [0xff, 0xff, 0xff],
];

pub const SIZES: [f32; 3] = [3.0, 5.0, 8.0];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShapeKind {
    Arrow,
    Rect,
    Ellipse,
    Line,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 4] = [ShapeKind::Arrow, ShapeKind::Rect, ShapeKind::Ellipse, ShapeKind::Line];
    pub fn label(self) -> &'static str {
        match self {
            ShapeKind::Arrow => "Arrow",
            ShapeKind::Rect => "Rectangle",
            ShapeKind::Ellipse => "Ellipse",
            ShapeKind::Line => "Line",
        }
    }
}

#[derive(Clone, Debug)]
pub enum Annot {
    Stroke { color: [u8; 4], width: f32, pts: Vec<(f32, f32)> },
    Marker { color: [u8; 4], width: f32, pts: Vec<(f32, f32)> },
    Erase { width: f32, pts: Vec<(f32, f32)> },
    Shape { kind: ShapeKind, color: [u8; 4], width: f32, a: (f32, f32), b: (f32, f32) },
    Text { pos: (f32, f32), text: String, color: [u8; 4], size: f32 },
}

/// Non-destructive crop in original image pixel coordinates.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ViewRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl ViewRect {
    pub fn full(w: u32, h: u32) -> Self {
        Self { x: 0, y: 0, w: w as i32, h: h as i32 }
    }
}

fn font(mono_bold: bool) -> Option<&'static FontArc> {
    static REG: OnceLock<Option<FontArc>> = OnceLock::new();
    static BOLD: OnceLock<Option<FontArc>> = OnceLock::new();
    let cell = if mono_bold { &BOLD } else { &REG };
    cell.get_or_init(|| {
        let name = if mono_bold { "segoeuib.ttf" } else { "segoeui.ttf" };
        std::fs::read(format!("C:/Windows/Fonts/{name}"))
            .ok()
            .and_then(|b| FontArc::try_from_vec(b).ok())
    })
    .as_ref()
}

/// Width of a text run in pixels at the given em size.
pub fn text_width(text: &str, size: f32, bold: bool) -> f32 {
    let Some(f) = font(bold) else { return text.chars().count() as f32 * size * 0.55 };
    let sf = f.as_scaled(PxScale::from(size));
    text.chars().map(|c| sf.h_advance(f.glyph_id(c))).sum()
}

fn rgba(c: [u8; 4]) -> [u8; 4] {
    [c[0], c[1], c[2], c[3]]
}

fn col_u8(rgb: [u8; 3], alpha: u8) -> [u8; 4] {
    [rgb[0], rgb[1], rgb[2], alpha]
}

fn smooth_path(pts: &[(f32, f32)]) -> Option<tiny_skia::Path> {
    if pts.is_empty() {
        return None;
    }
    let mut pb = PathBuilder::new();
    if pts.len() == 1 {
        pb.push_circle(pts[0].0, pts[0].1, 0.6);
        return pb.finish();
    }
    pb.move_to(pts[0].0, pts[0].1);
    if pts.len() == 2 {
        pb.line_to(pts[1].0, pts[1].1);
    } else {
        // quadratic curves through midpoints for smooth freehand strokes
        for i in 1..pts.len() - 1 {
            let (x0, y0) = pts[i];
            let (x1, y1) = pts[i + 1];
            let mx = (x0 + x1) * 0.5;
            let my = (y0 + y1) * 0.5;
            pb.quad_to(x0, y0, mx, my);
        }
        let last = pts[pts.len() - 1];
        pb.line_to(last.0, last.1);
    }
    pb.finish()
}

fn paint_fill(color: [u8; 4]) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(color[0], color[1], color[2], color[3]);
    p.anti_alias = true;
    p
}

fn draw_stroke(layer: &mut Pixmap, pts: &[(f32, f32)], color: [u8; 4], width: f32, erase: bool, ox: f32, oy: f32) {
    let local: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x - ox, y - oy)).collect();
    if local.is_empty() {
        return;
    }
    let mut p = paint_fill(if erase { [0, 0, 0, 255] } else { color });
    if erase {
        p.blend_mode = BlendMode::Clear;
    }
    if local.len() == 1 {
        let mut pb = PathBuilder::new();
        pb.push_circle(local[0].0, local[0].1, (width * 0.5).max(0.8));
        if let Some(path) = pb.finish() {
            layer.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
        return;
    }
    // Dense input from the mouse can be smoothed; sparse points are connected directly.
    let path = smooth_path(&local);
    if let Some(path) = path {
        let stroke = SkStroke {
            width: width.max(0.8),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            miter_limit: 4.0,
            dash: None,
        };
        layer.stroke_path(&path, &p, &stroke, Transform::identity(), None);
    }
}

fn draw_shape(layer: &mut Pixmap, kind: ShapeKind, a: (f32, f32), b: (f32, f32), color: [u8; 4], width: f32, ox: f32, oy: f32) {
    let (ax, ay) = (a.0 - ox, a.1 - oy);
    let (bx, by) = (b.0 - ox, b.1 - oy);
    let paint = paint_fill(color);
    let stroke = SkStroke {
        width: width.max(1.0),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        miter_limit: 4.0,
        dash: None,
    };
    let mut pb = PathBuilder::new();
    match kind {
        ShapeKind::Line => {
            pb.move_to(ax, ay);
            pb.line_to(bx, by);
        }
        ShapeKind::Arrow => {
            pb.move_to(ax, ay);
            pb.line_to(bx, by);
            let (dx, dy) = (bx - ax, by - ay);
            let len = (dx * dx + dy * dy).sqrt();
            if len > 1.0 {
                let (ux, uy) = (dx / len, dy / len);
                let head = (width * 4.2).max(13.0).min(len * 0.7);
                let spread = 0.48f32;
                let (c, s) = spread.sin_cos();
                for sign in [1.0f32, -1.0] {
                    let rx = -(ux * c - uy * s * sign);
                    let ry = -(uy * c + ux * s * sign);
                    pb.move_to(bx, by);
                    pb.line_to(bx + rx * head, by + ry * head);
                }
            }
        }
        ShapeKind::Rect => {
            let x0 = ax.min(bx);
            let y0 = ay.min(by);
            let w = (ax - bx).abs();
            let h = (ay - by).abs();
            if let Some(r) = SkRect::from_xywh(x0, y0, w.max(1.0), h.max(1.0)) {
                pb.push_rect(r);
            }
        }
        ShapeKind::Ellipse => {
            let cx = (ax + bx) * 0.5;
            let cy = (ay + by) * 0.5;
            let rx = ((bx - ax).abs() * 0.5).max(0.5);
            let ry = ((by - ay).abs() * 0.5).max(0.5);
            let k = 0.5522848;
            pb.move_to(cx - rx, cy);
            pb.cubic_to(cx - rx, cy - ry * k, cx - rx * k, cy - ry, cx, cy - ry);
            pb.cubic_to(cx + rx * k, cy - ry, cx + rx, cy - ry * k, cx + rx, cy);
            pb.cubic_to(cx + rx, cy + ry * k, cx + rx * k, cy + ry, cx, cy + ry);
            pb.cubic_to(cx - rx * k, cy + ry, cx - rx, cy + ry * k, cx - rx, cy);
            pb.close();
        }
    }
    if let Some(path) = pb.finish() {
        layer.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn blend_pixel(pix: &mut PremultipliedColorU8, color: [u8; 4], cov: f32) {
    let a_s = (color[3] as f32 / 255.0) * cov.clamp(0.0, 1.0);
    if a_s <= 0.0 {
        return;
    }
    let s = [color[0] as f32 * a_s, color[1] as f32 * a_s, color[2] as f32 * a_s, 255.0 * a_s];
    let d = [pix.red() as f32, pix.green() as f32, pix.blue() as f32, pix.alpha() as f32];
    let inv = 1.0 - a_s;
    let out = [s[0] + d[0] * inv, s[1] + d[1] * inv, s[2] + d[2] * inv, s[3] + d[3] * inv];
    if let Some(p) = PremultipliedColorU8::from_rgba(
        out[0].round().clamp(0.0, 255.0) as u8,
        out[1].round().clamp(0.0, 255.0) as u8,
        out[2].round().clamp(0.0, 255.0) as u8,
        out[3].round().clamp(0.0, 255.0) as u8,
    ) {
        *pix = p;
    }
}

fn draw_text(layer: &mut Pixmap, text: &str, pos: (f32, f32), color: [u8; 4], size: f32, ox: f32, oy: f32) {
    let Some(f) = font(true) else { return };
    let scale = PxScale::from(size.max(6.0));
    let sf = f.as_scaled(scale);
    let baseline = pos.1 - oy + sf.ascent();
    let mut caret = pos.0 - ox;
    let (lw, lh) = (layer.width() as i32, layer.height() as i32);
    let pixels = layer.pixels_mut();
    for ch in text.chars() {
        if ch == '\n' || ch == '\r' {
            continue;
        }
        let gid = f.glyph_id(ch);
        let glyph = gid.with_scale_and_position(scale, ab_glyph::point(caret, baseline));
        if let Some(outlined) = f.outline_glyph(glyph) {
            let b = outlined.px_bounds();
            outlined.draw(|x, y, c| {
                let px = b.min.x as i32 + x as i32;
                let py = b.min.y as i32 + y as i32;
                if px < 0 || py < 0 || px >= lw || py >= lh {
                    return;
                }
                let idx = (py * lw + px) as usize;
                blend_pixel(&mut pixels[idx], color, c);
            });
        }
        caret += sf.h_advance(gid);
    }
}

fn draw_annot(layer: &mut Pixmap, a: &Annot, ox: f32, oy: f32) {
    match a {
        Annot::Stroke { color, width, pts } => draw_stroke(layer, pts, *color, *width, false, ox, oy),
        Annot::Marker { color, width, pts } => {
            let c = [color[0], color[1], color[2], (color[3] as f32 * 0.48) as u8];
            draw_stroke(layer, pts, c, *width, false, ox, oy)
        }
        Annot::Erase { width, pts } => draw_stroke(layer, pts, [0, 0, 0, 255], *width, true, ox, oy),
        Annot::Shape { kind, color, width, a, b } => draw_shape(layer, *kind, *a, *b, *color, *width, ox, oy),
        Annot::Text { pos, text, color, size } => draw_text(layer, text, *pos, *color, *size, ox, oy),
    }
}

fn crop_base(base: &RgbaImage, view: ViewRect) -> RgbaImage {
    let x = view.x.clamp(0, base.width() as i32) as u32;
    let y = view.y.clamp(0, base.height() as i32) as u32;
    let w = (view.w.max(1) as u32).min(base.width().saturating_sub(x)).max(1);
    let h = (view.h.max(1) as u32).min(base.height().saturating_sub(y)).max(1);
    image::imageops::crop_imm(base, x, y, w, h).to_image()
}

/// Compose the cropped screenshot with the annotation layer.
pub fn render(base: &RgbaImage, view: ViewRect, annots: &[Annot], pending: Option<&Annot>) -> RgbaImage {
    let cropped = crop_base(base, view);
    let (w, h) = (cropped.width(), cropped.height());
    let mut premul = Vec::with_capacity((w * h * 4) as usize);
    for p in cropped.pixels() {
        let a = p[3] as f32 / 255.0;
        premul.push((p[0] as f32 * a).round() as u8);
        premul.push((p[1] as f32 * a).round() as u8);
        premul.push((p[2] as f32 * a).round() as u8);
        premul.push(p[3]);
    }
    let size = match tiny_skia::IntSize::from_wh(w, h) {
        Some(s) => s,
        None => return cropped,
    };
    let mut layer = match Pixmap::new(w, h) {
        Some(p) => p,
        None => return cropped,
    };
    let ox = view.x as f32;
    let oy = view.y as f32;
    for a in annots {
        draw_annot(&mut layer, a, ox, oy);
    }
    if let Some(a) = pending {
        draw_annot(&mut layer, a, ox, oy);
    }
    // Fast path: no annotations at all avoids building the base pixmap.
    if annots.is_empty() && pending.is_none() {
        return cropped;
    }
    let mut base_pm = match Pixmap::from_vec(premul, size) {
        Some(p) => p,
        None => return cropped,
    };
    let layer_ref: PixmapRef = layer.as_ref();
    base_pm.draw_pixmap(
        0,
        0,
        layer_ref,
        &PixmapPaint { opacity: 1.0, blend_mode: BlendMode::SourceOver, quality: tiny_skia::FilterQuality::Nearest },
        Transform::identity(),
        None,
    );
    let mut out = RgbaImage::new(w, h);
    for (dst, src) in out.pixels_mut().zip(base_pm.pixels().iter()) {
        let a = src.alpha();
        if a == 0 {
            *dst = Rgba([0, 0, 0, 0]);
        } else if a == 255 {
            *dst = Rgba([src.red(), src.green(), src.blue(), 255]);
        } else {
            let f = 255.0 / a as f32;
            *dst = Rgba([
                (src.red() as f32 * f).round().clamp(0.0, 255.0) as u8,
                (src.green() as f32 * f).round().clamp(0.0, 255.0) as u8,
                (src.blue() as f32 * f).round().clamp(0.0, 255.0) as u8,
                a,
            ]);
        }
    }
    out
}

/// Fix base colour offset accidentally introduced by marker colour helper.
#[allow(dead_code)]
fn _marker_rgb(c: [u8; 3], a: u8) -> [u8; 4] {
    col_u8(c, a)
}

pub fn save_png(img: &RgbaImage, path: &std::path::Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    img.save_with_format(path, image::ImageFormat::Png)
        .map_err(|e| format!("Could not save image: {e}"))
}

pub fn color_rgba(rgb: [u8; 3]) -> [u8; 4] {
    rgba([rgb[0], rgb[1], rgb[2], 255])
}
