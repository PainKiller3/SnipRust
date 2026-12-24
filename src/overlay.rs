//! Full-screen region selection overlay (rectangle, freeform, window and
//! recording-area modes). The overlay shows a frozen screenshot of the
//! monitor, dims everything outside the selection and draws the accent frame,
//! rule-of-thirds grid, handles and size badge from the approved mockup.

use crate::capture::MonitorInfo;
use crate::platform;
use crate::{theme, widgets};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, Key, Order, Painter, PointerButton, Pos2, Rect, Stroke,
    StrokeKind, TextureHandle, ViewportBuilder, ViewportId,
};
use image::RgbaImage;
use std::sync::Arc;

pub fn overlay_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("sniprust-overlay")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OverlayKind {
    Snip,
    Window,
    Free,
    Record,
}

pub enum OverlayOutcome {
    /// Finish a screenshot. `rect` is in image pixels; freeform carries the
    /// lasso polygon in absolute image pixel coordinates.
    Accept { rect: (i32, i32, i32, i32), save: bool, freeform: Option<Vec<(f32, f32)>> },
    /// Start a recording of the given region (image pixel coordinates).
    StartRecord { rect: (i32, i32, i32, i32) },
    Cancel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Handle {
    Nw,
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DragKind {
    New,
    Move,
    Resize(Handle),
}

#[derive(Clone, Copy, Debug)]
struct DragState {
    kind: DragKind,
    start_pt: Pos2,
    start_sel: Rect,
}

pub struct OverlayState {
    pub kind: OverlayKind,
    pub mon: MonitorInfo,
    pub image: Arc<RgbaImage>,
    pub tex: TextureHandle,
    /// Selection in overlay points (relative to the overlay window).
    pub sel: Option<Rect>,
    drag: Option<DragState>,
    free_pts: Vec<Pos2>,
    free_done: Option<Vec<Pos2>>,
    /// Cursor position in overlay points (for the quick magnifier).
    pub cursor: Pos2,
    pub screen_size: [f32; 2],
    pub magnifier: bool,
}

impl OverlayState {
    pub fn new(kind: OverlayKind, mon: MonitorInfo, image: Arc<RgbaImage>, tex: TextureHandle, magnifier: bool) -> Self {
        let screen_size = [mon.w as f32 / mon.scale, mon.h as f32 / mon.scale];
        Self {
            kind,
            mon,
            image,
            tex,
            sel: None,
            drag: None,
            free_pts: Vec::new(),
            free_done: None,
            cursor: Pos2::ZERO,
            screen_size,
            magnifier,
        }
    }

    pub fn builder(&self) -> ViewportBuilder {
        let pos = [self.mon.x as f32 / self.mon.scale, self.mon.y as f32 / self.mon.scale];
        let size = self.screen_size;
        ViewportBuilder::default()
            .with_title("SnipRust Capture")
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_position(pos)
            .with_inner_size(size)
            .with_min_inner_size(size)
            .with_max_inner_size(size)
            .with_active(true)
            .with_window_level(egui::WindowLevel::AlwaysOnTop)
    }
}

// ---------------------------------------------------------------------------
// Hint bars & badges (shared with the recording HUD via pub(crate))
// ---------------------------------------------------------------------------

pub enum Part<'a> {
    /// Regular text (light gray) — `true` makes it bold white.
    Text(&'a str, bool),
    Kbd(&'a str),
    Sep,
}

pub fn hint_bar(p: &Painter, screen: Rect, top_y: Option<f32>, bottom_y: Option<f32>, parts: &[Part]) -> Rect {
    let gap = 8.0;
    let mut widths = Vec::with_capacity(parts.len());
    for part in parts {
        match part {
            Part::Text(t, bold) => {
                let font = if *bold { theme::semi(13.0) } else { theme::regular(12.5) };
                widths.push(p.layout_no_wrap((*t).to_string(), font, Color32::WHITE).size().x);
            }
            Part::Kbd(k) => widths.push(widgets::kbd_size(p, k).x),
            Part::Sep => widths.push(1.0),
        }
    }
    let content: f32 = widths.iter().sum::<f32>() + gap * (parts.len().saturating_sub(1)) as f32;
    let h = 34.0;
    let w = content + 16.0 + 15.0;
    let x = (screen.center().x - w / 2.0).round();
    let y = match top_y {
        Some(y) => y,
        None => bottom_y.unwrap_or(screen.bottom() - 36.0) - h,
    };
    let rect = Rect::from_min_size(pos2(x, y), vec2(w, h));
    widgets::shadow(p, rect, 17, [0, 8], 20, 0.38);
    p.rect(
        rect,
        CornerRadius::same(17),
        Color32::from_rgba_unmultiplied(17, 18, 24, 228),
        Stroke::new(1.0_f32, theme::white(0.13)),
        StrokeKind::Inside,
    );
    let mut cx = x + 16.0;
    for (part, w) in parts.iter().zip(widths.iter()) {
        let cy = rect.center().y;
        match part {
            Part::Text(t, bold) => {
                let (font, color) = if *bold {
                    (theme::semi(13.0), Color32::WHITE)
                } else {
                    (theme::regular(12.5), Color32::from_rgb(0xc9, 0xcd, 0xd8))
                };
                p.text(pos2(cx, cy), Align2::LEFT_CENTER, *t, font, color);
            }
            Part::Kbd(k) => {
                widgets::kbd_at(p, pos2(cx, cy - 10.5), k);
            }
            Part::Sep => {
                p.line_segment([pos2(cx + 0.5, cy - 8.0), pos2(cx + 0.5, cy + 8.0)], Stroke::new(1.0_f32, theme::white(0.16)));
            }
        }
        cx += w + gap;
    }
    rect
}

fn size_badge(p: &Painter, screen: Rect, anchor_x: f32, above_y: f32, below_y: f32, main: &str, suffix: &str) {
    let f1 = theme::semi(12.0);
    let f2 = theme::regular(11.0);
    let g1 = p.layout_no_wrap(main.to_string(), f1.clone(), Color32::WHITE);
    let g2 = p.layout_no_wrap(suffix.to_string(), f2.clone(), Color32::from_rgb(0x8a, 0x94, 0xa8));
    let w = 10.0 + g1.size().x + 4.0 + g2.size().x + 10.0;
    let h = 26.0;
    let mut x = anchor_x - w / 2.0;
    x = x.clamp(screen.left() + 6.0, (screen.right() - w - 6.0).max(screen.left() + 6.0));
    let mut y = above_y - h;
    if y < 8.0 {
        y = below_y;
    }
    let rect = Rect::from_min_size(pos2(x.round(), y.round()), vec2(w, h));
    widgets::shadow(p, rect, 7, [0, 5], 12, 0.4);
    p.rect(rect, CornerRadius::same(7), theme::DARK_PILL, Stroke::new(1.0_f32, theme::white(0.18)), StrokeKind::Inside);
    p.text(pos2(rect.left() + 10.0, rect.center().y - 0.5), Align2::LEFT_CENTER, main, f1, Color32::WHITE);
    p.text(
        pos2(rect.left() + 10.0 + g1.size().x + 4.0, rect.center().y),
        Align2::LEFT_CENTER,
        suffix,
        f2,
        Color32::from_rgb(0x8a, 0x94, 0xa8),
    );
}

// ---------------------------------------------------------------------------
// Selection helpers
// ---------------------------------------------------------------------------

fn handle_positions(r: Rect) -> [(Handle, Pos2); 8] {
    use Handle::*;
    [
        (Nw, r.left_top()),
        (N, pos2(r.center().x, r.top())),
        (Ne, r.right_top()),
        (E, pos2(r.right(), r.center().y)),
        (Se, r.right_bottom()),
        (S, pos2(r.center().x, r.bottom())),
        (Sw, r.left_bottom()),
        (W, pos2(r.left(), r.center().y)),
    ]
}

fn hit_handle(sel: Rect, ptr: Pos2) -> Option<Handle> {
    let mut best: Option<(Handle, f32)> = None;
    for (h, p) in handle_positions(sel) {
        let d = p.distance(ptr);
        if d <= 9.0 && best.map(|b| d < b.1).unwrap_or(true) {
            best = Some((h, d));
        }
    }
    best.map(|b| b.0)
}

fn handle_cursor(h: Handle) -> CursorIcon {
    match h {
        Handle::Nw | Handle::Se => CursorIcon::ResizeNwSe,
        Handle::Ne | Handle::Sw => CursorIcon::ResizeNeSw,
        Handle::N | Handle::S => CursorIcon::ResizeVertical,
        Handle::E | Handle::W => CursorIcon::ResizeHorizontal,
    }
}

fn clamp_rect(r: Rect, screen: Rect, min_size: f32) -> Rect {
    let mut l = r.left();
    let mut t = r.top();
    let mut rr = r.right();
    let mut b = r.bottom();
    let w = (rr - l).max(min_size);
    let h = (b - t).max(min_size);
    rr = l + w;
    b = t + h;
    if l < screen.left() {
        l = screen.left();
        rr = l + w;
    }
    if t < screen.top() {
        t = screen.top();
        b = t + h;
    }
    if rr > screen.right() {
        rr = screen.right();
        l = rr - w;
    }
    if b > screen.bottom() {
        b = screen.bottom();
        t = b - h;
    }
    Rect::from_min_max(pos2(l, t), pos2(rr, b))
}

fn resize_rect(start: Rect, h: Handle, ptr: Pos2, screen: Rect, min_size: f32) -> Rect {
    let mut l = start.left();
    let mut t = start.top();
    let mut r = start.right();
    let mut b = start.bottom();
    match h {
        Handle::Nw => {
            l = ptr.x;
            t = ptr.y;
        }
        Handle::N => t = ptr.y,
        Handle::Ne => {
            r = ptr.x;
            t = ptr.y;
        }
        Handle::E => r = ptr.x,
        Handle::Se => {
            r = ptr.x;
            b = ptr.y;
        }
        Handle::S => b = ptr.y,
        Handle::Sw => {
            l = ptr.x;
            b = ptr.y;
        }
        Handle::W => l = ptr.x,
    }
    if r - l < min_size {
        match h {
            Handle::Nw | Handle::Sw | Handle::W => l = r - min_size,
            _ => r = l + min_size,
        }
    }
    if b - t < min_size {
        match h {
            Handle::Nw | Handle::Ne | Handle::N => t = b - min_size,
            _ => b = t + min_size,
        }
    }
    clamp_rect(Rect::from_min_max(pos2(l, t), pos2(r, b)), screen, min_size)
}

fn paint_dim(p: &Painter, screen: Rect, hole: Option<Rect>, alpha: f32) {
    let c = Color32::from_rgba_unmultiplied(6, 8, 14, (alpha.clamp(0.0, 1.0) * 255.0).round() as u8);
    match hole {
        None => {
            p.rect_filled(screen, 0, c);
        }
        Some(h) => {
            let h = h.intersect(screen);
            if h.top() > screen.top() {
                p.rect_filled(Rect::from_min_max(screen.left_top(), pos2(screen.right(), h.top())), 0, c);
            }
            if h.bottom() < screen.bottom() {
                p.rect_filled(Rect::from_min_max(pos2(screen.left(), h.bottom()), screen.right_bottom()), 0, c);
            }
            if h.left() > screen.left() {
                p.rect_filled(Rect::from_min_max(pos2(screen.left(), h.top()), pos2(h.left(), h.bottom())), 0, c);
            }
            if h.right() < screen.right() {
                p.rect_filled(Rect::from_min_max(pos2(h.right(), h.top()), pos2(screen.right(), h.bottom())), 0, c);
            }
        }
    }
}

fn paint_frame(p: &Painter, sel: Rect, accent: Color32, grid: bool, handles: bool) {
    if grid {
        let clip = p.with_clip_rect(sel);
        for i in 1..3 {
            let fx = sel.left() + sel.width() * i as f32 / 3.0;
            let fy = sel.top() + sel.height() * i as f32 / 3.0;
            clip.line_segment([pos2(fx, sel.top()), pos2(fx, sel.bottom())], Stroke::new(1.0_f32, theme::white(0.24)));
            clip.line_segment([pos2(sel.left(), fy), pos2(sel.right(), fy)], Stroke::new(1.0_f32, theme::white(0.24)));
        }
    }
    // accent frame just outside the selection like the mockup (2px)
    let frame = sel.expand(1.0);
    p.rect_stroke(frame, CornerRadius::same(2), Stroke::new(2.0_f32, accent), StrokeKind::Middle);
    // soft outer glow ring
    p.rect_stroke(sel.expand(4.0), CornerRadius::same(4), Stroke::new(3.0_f32, theme::fade(accent, 0.16)), StrokeKind::Inside);
    if handles {
        for (_, hp) in handle_positions(sel) {
            p.circle_filled(pos2(hp.x, hp.y + 1.0), 6.0, theme::black(0.35));
            p.circle_filled(hp, 5.0, Color32::from_rgb(0xf8, 0xf9, 0xfc));
        }
    }
}

/// Small pixel zoom lens that follows the cursor (11x11 source pixels, 5x zoom).
#[allow(dead_code)]
fn paint_magnifier(p: &Painter, screen: Rect, img_tex: egui::TextureId, img: &RgbaImage, ptr: Pos2, zoom_hint: bool) {
    const SRC: i32 = 11;
    const DST: f32 = 99.0;
    let kx = img.width() as f32 / screen.width();
    let ky = img.height() as f32 / screen.height();
    let cx = (ptr.x * kx).floor() as i32;
    let cy = (ptr.y * ky).floor() as i32;
    let x0 = (cx - SRC / 2).clamp(0, (img.width() as i32 - SRC).max(0));
    let y0 = (cy - SRC / 2).clamp(0, (img.height() as i32 - SRC).max(0));
    let iw = img.width() as f32;
    let ih = img.height() as f32;
    let uv = Rect::from_min_max(pos2(x0 as f32 / iw, y0 as f32 / ih), pos2((x0 + SRC) as f32 / iw, (y0 + SRC) as f32 / ih));
    // place the lens on the opposite side of the cursor so it doesn't hide the selection
    let mut pos = pos2(ptr.x + 22.0, ptr.y + 22.0);
    if pos.x + DST + 8.0 > screen.right() {
        pos.x = ptr.x - 22.0 - DST;
    }
    if pos.y + DST + 8.0 > screen.bottom() {
        pos.y = ptr.y - 22.0 - DST;
    }
    let rect = Rect::from_min_size(pos, vec2(DST, DST));
    widgets::shadow(p, rect, 10, [0, 8], 20, 0.5);
    p.rect(rect, CornerRadius::same(10), Color32::from_rgb(20, 21, 27), Stroke::new(1.0_f32, theme::white(0.22)), StrokeKind::Inside);
    let inner = rect.shrink(4.0);
    p.image(img_tex, inner, uv, Color32::WHITE);
    // grid + center crosshair
    let clip = p.with_clip_rect(inner);
    let step = inner.width() / SRC as f32;
    for i in 1..SRC {
        let t = inner.left() + step * i as f32;
        clip.line_segment([pos2(t, inner.top()), pos2(t, inner.bottom())], Stroke::new(1.0_f32, theme::white(0.10)));
        let ty = inner.top() + step * i as f32;
        clip.line_segment([pos2(inner.left(), ty), pos2(inner.right(), ty)], Stroke::new(1.0_f32, theme::white(0.10)));
    }
    let c = inner.center();
    p.rect_stroke(Rect::from_center_size(c, vec2(step, step)), 0, Stroke::new(1.4_f32, theme::ACCENT), StrokeKind::Middle);
    let _ = zoom_hint;
}

fn freeform_bbox(pts: &[Pos2], screen: Rect) -> Option<Rect> {
    if pts.len() < 3 {
        return None;
    }
    let mut min = pts[0];
    let mut max = pts[0];
    for p in pts {
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
    }
    Some(Rect::from_min_max(min, max).intersect(screen))
}

// ---------------------------------------------------------------------------
// Frame UI
// ---------------------------------------------------------------------------

pub fn ui(ctx: &egui::Context, ov: &mut OverlayState) -> Option<OverlayOutcome> {
    ctx.request_repaint(); // keep hover tracking / cursor effects live
    let screen = ctx.screen_rect();
    let bg = ctx.layer_painter(egui::LayerId::new(Order::Background, egui::Id::new("sr-overlay-bg")));
    bg.image(ov.tex.id(), screen, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    let p = ctx.layer_painter(egui::LayerId::new(Order::Foreground, egui::Id::new("sr-overlay-fg")));
    let kx = ov.image.width() as f32 / screen.width();
    let ky = ov.image.height() as f32 / screen.height();

    let (ptr, pressed, released, down, secondary, dbl, esc, enter, shift, win_closed) = ctx.input(|i| {
        (
            i.pointer.hover_pos().or(i.pointer.interact_pos()).unwrap_or(Pos2::ZERO),
            i.pointer.primary_pressed(),
            i.pointer.primary_released(),
            i.pointer.primary_down(),
            i.pointer.button_pressed(PointerButton::Secondary),
            i.pointer.button_double_clicked(PointerButton::Primary),
            i.key_pressed(Key::Escape),
            i.key_pressed(Key::Enter),
            i.modifiers.shift,
            i.viewport().close_requested(),
        )
    });
    ov.cursor = ptr;

    if esc || win_closed {
        return Some(OverlayOutcome::Cancel);
    }

    const ACCENT: Color32 = theme::ACCENT;
    const RED: Color32 = theme::RED;

    match ov.kind {
        OverlayKind::Snip => {
            let mut outcome = None;
            let mut cursor = CursorIcon::Crosshair;

            if dbl {
                if let Some(sel) = ov.sel {
                    if sel.contains(ptr) && hit_handle(sel, ptr).is_none() && sel.width() >= 4.0 && sel.height() >= 4.0 {
                        outcome = Some(OverlayOutcome::Accept {
                            rect: ((sel.left() * kx).round() as i32, (sel.top() * ky).round() as i32, (sel.width() * kx).round() as i32, (sel.height() * ky).round() as i32),
                            save: shift,
                            freeform: None,
                        });
                    }
                }
            }

            if outcome.is_none() {
                if pressed {
                    if let Some(sel) = ov.sel {
                        if let Some(h) = hit_handle(sel, ptr) {
                            ov.drag = Some(DragState { kind: DragKind::Resize(h), start_pt: ptr, start_sel: sel });
                        } else if sel.contains(ptr) {
                            ov.drag = Some(DragState { kind: DragKind::Move, start_pt: ptr, start_sel: sel });
                        } else {
                            ov.drag = Some(DragState { kind: DragKind::New, start_pt: ptr, start_sel: Rect::ZERO });
                            ov.sel = None;
                        }
                    } else {
                        ov.drag = Some(DragState { kind: DragKind::New, start_pt: ptr, start_sel: Rect::ZERO });
                        ov.sel = Some(Rect::from_min_max(ptr, ptr));
                    }
                }
                if down {
                    if let Some(d) = ov.drag {
                        match d.kind {
                            DragKind::New => {
                                let r = Rect::from_two_pos(d.start_pt, ptr).intersect(screen);
                                ov.sel = Some(r);
                            }
                            DragKind::Move => {
                                let delta = ptr - d.start_pt;
                                let s = d.start_sel;
                                let dx = delta.x.clamp(screen.left() - s.left(), screen.right() - s.right());
                                let dy = delta.y.clamp(screen.top() - s.top(), screen.bottom() - s.bottom());
                                ov.sel = Some(s.translate(vec2(dx, dy)));
                            }
                            DragKind::Resize(h) => {
                                ov.sel = Some(resize_rect(d.start_sel, h, ptr, screen, 8.0));
                            }
                        }
                    }
                }
                if released {
                    if let Some(d) = ov.drag.take() {
                        if d.kind == DragKind::New {
                            if let Some(s) = ov.sel {
                                if s.width() < 4.0 || s.height() < 4.0 {
                                    ov.sel = None;
                                }
                            }
                        }
                    }
                }
                if secondary {
                    if ov.sel.is_some() {
                        ov.sel = None;
                        ov.drag = None;
                    } else {
                        outcome = Some(OverlayOutcome::Cancel);
                    }
                }
                if enter {
                    if let Some(sel) = ov.sel {
                        if sel.width() >= 4.0 && sel.height() >= 4.0 {
                            outcome = Some(OverlayOutcome::Accept {
                                rect: (
                                    (sel.left() * kx).round() as i32,
                                    (sel.top() * ky).round() as i32,
                                    (sel.width() * kx).round() as i32,
                                    (sel.height() * ky).round() as i32,
                                ),
                                save: shift,
                                freeform: None,
                            });
                        }
                    }
                }
            }

            if outcome.is_some() {
                return outcome;
            }

            // Cursor feedback
            if let Some(d) = ov.drag {
                cursor = match d.kind {
                    DragKind::New => CursorIcon::Crosshair,
                    DragKind::Move => CursorIcon::Grabbing,
                    DragKind::Resize(h) => handle_cursor(h),
                };
            } else if let Some(sel) = ov.sel {
                if let Some(h) = hit_handle(sel, ptr) {
                    cursor = handle_cursor(h);
                } else if sel.contains(ptr) {
                    cursor = CursorIcon::Move;
                }
            }
            ctx.set_cursor_icon(cursor);

            // Paint
            let sel = ov.sel.filter(|s| s.width() >= 1.0 && s.height() >= 1.0);
            match sel {
                Some(s) => {
                    paint_dim(&p, screen, Some(s), 0.58);
                    paint_frame(&p, s, ACCENT, true, true);
                    let pw = (s.width() * kx).round().max(0.0) as i32;
                    let ph = (s.height() * ky).round().max(0.0) as i32;
                    size_badge(&p, screen, s.center().x, s.top() - 10.0, s.bottom() + 12.0, &format!("{pw} × {ph}"), "px");
                    hint_bar(
                        &p,
                        screen,
                        None,
                        None,
                        &[
                            Part::Text("Drag handles to resize", true),
                            Part::Sep,
                            Part::Kbd("Enter"),
                            Part::Text("Copy", false),
                            Part::Sep,
                            Part::Kbd("Shift"),
                            Part::Text("+", false),
                            Part::Kbd("Enter"),
                            Part::Text("Save", false),
                        ],
                    );
                    hint_bar(
                        &p,
                        screen,
                        Some(20.0),
                        None,
                        &[Part::Text("Drag to select an area", false), Part::Sep, Part::Kbd("Esc"), Part::Text("Cancel", false)],
                    );
                    if ov.magnifier && ov.drag.is_none() && !ov.sel.map(|s| s.contains(ptr)).unwrap_or(false) {
                        // magnifier only while picking a fresh area
                    }
                }
                None => {
                    paint_dim(&p, screen, None, 0.28);
                    hint_bar(
                        &p,
                        screen,
                        Some(20.0),
                        None,
                        &[Part::Text("Drag to select an area", false), Part::Sep, Part::Kbd("Esc"), Part::Text("Cancel", false)],
                    );
                    hint_bar(
                        &p,
                        screen,
                        None,
                        Some(screen.bottom() - 34.0),
                        &[
                            Part::Text("Drag", true),
                            Part::Text("a region", false),
                            Part::Sep,
                            Part::Kbd("Enter"),
                            Part::Text("Copy", false),
                            Part::Sep,
                            Part::Kbd("Shift"),
                            Part::Text("+", false),
                            Part::Kbd("Enter"),
                            Part::Text("Save", false),
                        ],
                    );
                    if ov.magnifier {
                        // show live pixel readout near the cursor before dragging starts
                        let mx = (ptr.x * kx).round() as i32;
                        let my = (ptr.y * ky).round() as i32;
                        size_badge(&p, screen, ptr.x, ptr.y - 14.0, ptr.y + 18.0, &format!("{mx}, {my}"), "");
                    }
                }
            }
            None
        }

        OverlayKind::Record => {
            let mut outcome = None;
            if pressed {
                ov.drag = Some(DragState { kind: DragKind::New, start_pt: ptr, start_sel: Rect::ZERO });
                ov.sel = Some(Rect::from_min_max(ptr, ptr));
            }
            if down && ov.drag.is_some() {
                let s = ov.drag.unwrap().start_pt;
                ov.sel = Some(Rect::from_two_pos(s, ptr).intersect(screen));
            }
            if released {
                ov.drag = None;
                if let Some(s) = ov.sel {
                    if s.width() >= 12.0 && s.height() >= 12.0 {
                        outcome = Some(OverlayOutcome::StartRecord {
                            rect: (
                                (s.left() * kx).round() as i32,
                                (s.top() * ky).round() as i32,
                                (s.width() * kx).round() as i32,
                                (s.height() * ky).round() as i32,
                            ),
                        });
                    } else {
                        ov.sel = None;
                    }
                }
            }
            if secondary {
                outcome = Some(OverlayOutcome::Cancel);
            }
            if outcome.is_some() {
                return outcome;
            }
            ctx.set_cursor_icon(CursorIcon::Crosshair);
            let sel = ov.sel.filter(|s| s.width() >= 1.0 && s.height() >= 1.0);
            match sel {
                Some(s) => {
                    paint_dim(&p, screen, Some(s), 0.50);
                    p.rect_stroke(s.expand(1.0), CornerRadius::same(2), Stroke::new(2.0_f32, RED), StrokeKind::Middle);
                    // corner brackets
                    let len = 18.0;
                    let c = Color32::from_rgb(0xff, 0x6b, 0x62);
                    let st = Stroke::new(3.0_f32, c);
                    let o = 5.0;
                    for (cx, cy, sx, sy) in [
                        (s.left() - o, s.top() - o, 1.0, 1.0),
                        (s.right() + o, s.top() - o, -1.0, 1.0),
                        (s.left() - o, s.bottom() + o, 1.0, -1.0),
                        (s.right() + o, s.bottom() + o, -1.0, -1.0),
                    ] {
                        p.line_segment([pos2(cx, cy), pos2(cx + sx * len, cy)], st);
                        p.line_segment([pos2(cx, cy), pos2(cx, cy + sy * len)], st);
                    }
                    // recording tag
                    let pw = (s.width() * kx).round().max(0.0) as i32;
                    let ph = (s.height() * ky).round().max(0.0) as i32;
                    let label = format!("Recording  ·  {pw} × {ph}");
                    let font = theme::semi(11.5);
                    let g = p.layout_no_wrap(label.clone(), font.clone(), Color32::WHITE);
                    let tag = Rect::from_min_size(pos2(s.left() + 10.0, s.top() + 10.0), vec2(g.size().x + 44.0, 27.0));
                    p.rect(tag, CornerRadius::same(8), Color32::from_rgba_unmultiplied(15, 16, 22, 214), Stroke::new(1.0_f32, theme::white(0.14)), StrokeKind::Inside);
                    p.circle_filled(pos2(tag.left() + 14.0, tag.center().y), 3.5, RED);
                    p.text(pos2(tag.left() + 24.0, tag.center().y), Align2::LEFT_CENTER, label, font, Color32::WHITE);
                    size_badge(&p, screen, s.center().x, s.top() - 10.0, s.bottom() + 12.0, &format!("{pw} × {ph}"), "px");
                    hint_bar(
                        &p,
                        screen,
                        None,
                        None,
                        &[Part::Text("Release to start recording", true), Part::Sep, Part::Kbd("Esc"), Part::Text("Cancel", false)],
                    );
                }
                None => {
                    paint_dim(&p, screen, None, 0.36);
                    hint_bar(
                        &p,
                        screen,
                        Some(20.0),
                        None,
                        &[Part::Text("Drag to choose a recording area", false), Part::Sep, Part::Kbd("Esc"), Part::Text("Cancel", false)],
                    );
                    hint_bar(
                        &p,
                        screen,
                        None,
                        None,
                        &[
                            Part::Text("Recording", false),
                            Part::Text("· microphone + system audio", false),
                            Part::Sep,
                            Part::Kbd("Esc"),
                            Part::Text("Cancel", false),
                        ],
                    );
                }
            }
            None
        }

        OverlayKind::Free => {
            let mut outcome = None;
            let mut cursor = CursorIcon::Crosshair;

            if dbl && ov.free_done.is_some() {
                if let Some(pts) = ov.free_done.clone() {
                    outcome = finish_free(&pts, screen, kx, ky, shift);
                }
            }
            if outcome.is_none() {
                if pressed {
                    if ov.free_done.is_some() {
                        // start a new lasso
                        ov.free_done = None;
                        ov.free_pts.clear();
                    }
                    ov.free_pts.clear();
                    ov.free_pts.push(ptr);
                }
                if down && !ov.free_pts.is_empty() {
                    if let Some(last) = ov.free_pts.last() {
                        if last.distance(ptr) >= 2.0 {
                            ov.free_pts.push(ptr);
                        }
                    }
                }
                if released && !ov.free_pts.is_empty() {
                    if ov.free_pts.len() >= 5 {
                        ov.free_done = Some(std::mem::take(&mut ov.free_pts));
                    } else {
                        ov.free_pts.clear();
                    }
                }
                if enter {
                    if let Some(pts) = ov.free_done.clone() {
                        outcome = finish_free(&pts, screen, kx, ky, shift);
                    }
                }
                if secondary {
                    if ov.free_done.is_some() || !ov.free_pts.is_empty() {
                        ov.free_done = None;
                        ov.free_pts.clear();
                    } else {
                        outcome = Some(OverlayOutcome::Cancel);
                    }
                }
            }
            if outcome.is_some() {
                return outcome;
            }
            ctx.set_cursor_icon(cursor);

            let accent = ACCENT;
            if let Some(pts) = ov.free_done.clone() {
                if let Some(bb) = freeform_bbox(&pts, screen) {
                    paint_dim(&p, screen, Some(bb.expand(2.0)), 0.55);
                    let _clip = p.with_clip_rect(screen);
                    // (a translucent fill under an arbitrary lasso path would need concave
                    // triangulation; the accent outline reads cleanly on its own)
                    p.add(egui::Shape::closed_line(pts.clone(), Stroke::new(2.2_f32, accent)));
                    // handles aren't meaningful for freeform; show vertex dots at extremes
                    let bb2 = bb.expand(1.0);
                    p.rect_stroke(bb2, 0, Stroke::new(1.0_f32, theme::white(0.25)), StrokeKind::Inside);
                    let pw = (bb.width() * kx).round() as i32;
                    let ph = (bb.height() * ky).round() as i32;
                    size_badge(&p, screen, bb.center().x, bb.top() - 10.0, bb.bottom() + 12.0, &format!("{pw} × {ph}"), "px");
                    hint_bar(
                        &p,
                        screen,
                        None,
                        None,
                        &[
                            Part::Text("Enter", true),
                            Part::Text("Copy", false),
                            Part::Sep,
                            Part::Text("Shift+Enter", true),
                            Part::Text("Save", false),
                            Part::Sep,
                            Part::Kbd("Esc"),
                            Part::Text("Cancel", false),
                        ],
                    );
                }
            } else if !ov.free_pts.is_empty() {
                let mut pts = ov.free_pts.clone();
                pts.push(ptr);
                p.add(egui::Shape::closed_line(pts.clone(), Stroke::new(2.2_f32, accent)));
                paint_dim_outline(&p, screen, 0.18);
            } else {
                paint_dim(&p, screen, None, 0.28);
                hint_bar(
                    &p,
                    screen,
                    Some(20.0),
                    None,
                    &[Part::Text("Draw around the area you want to snip", false), Part::Sep, Part::Kbd("Esc"), Part::Text("Cancel", false)],
                );
            }
            cursor = if ov.free_done.is_some() { CursorIcon::Default } else { CursorIcon::Crosshair };
            ctx.set_cursor_icon(cursor);
            None
        }

        OverlayKind::Window => {
            let mut cursor = CursorIcon::PointingHand;
            let phys_x = ov.mon.x + (ptr.x * kx).round() as i32;
            let phys_y = ov.mon.y + (ptr.y * ky).round() as i32;
            let hit = platform::window_under_point(phys_x, phys_y);
            let rect_pts = hit.as_ref().and_then(|h| {
                let l = (h.x - ov.mon.x) as f32 / kx;
                let t = (h.y - ov.mon.y) as f32 / ky;
                let r = (h.x + h.w - ov.mon.x) as f32 / kx;
                let b = (h.y + h.h - ov.mon.y) as f32 / ky;
                let rr = Rect::from_min_max(pos2(l, t), pos2(r, b)).intersect(screen);
                if rr.width() >= 8.0 && rr.height() >= 8.0 {
                    Some(rr)
                } else {
                    None
                }
            });
            let accept = |hit: &platform::WindowHit, save: bool| -> OverlayOutcome {
                let rx = ((hit.x - ov.mon.x) as f32 * kx).round() as i32;
                let ry = ((hit.y - ov.mon.y) as f32 * ky).round() as i32;
                let rw = (hit.w as f32 * kx).round() as i32;
                let rh = (hit.h as f32 * ky).round() as i32;
                OverlayOutcome::Accept { rect: (rx, ry, rw, rh), save, freeform: None }
            };
            if esc {
                return Some(OverlayOutcome::Cancel);
            }
            if secondary || win_closed {
                return Some(OverlayOutcome::Cancel);
            }
            if released || (enter) {
                if let Some(h) = &hit {
                    if rect_pts.is_some() {
                        return Some(accept(h, shift));
                    }
                }
            }
            if hit.is_none() {
                cursor = CursorIcon::Crosshair;
            }
            ctx.set_cursor_icon(cursor);
            match (&hit, rect_pts) {
                (Some(h), Some(r)) => {
                    paint_dim(&p, screen, Some(r), 0.50);
                    paint_frame(&p, r, ACCENT, false, false);
                    let title = h.title.clone();
                    if !title.is_empty() {
                        let font = theme::semi(12.0);
                        let t = widgets::truncate(&p, &title, font.clone(), 360.0);
                        let g = p.layout_no_wrap(t.clone(), font.clone(), Color32::WHITE);
                        let tag = Rect::from_min_size(pos2(r.left() + 8.0, (r.top() + 8.0).min(r.bottom() - 26.0)), vec2(g.size().x + 20.0, 24.0));
                        p.rect(tag, CornerRadius::same(7), Color32::from_rgba_unmultiplied(15, 16, 22, 210), Stroke::new(1.0_f32, theme::white(0.14)), StrokeKind::Inside);
                        p.text(pos2(tag.left() + 10.0, tag.center().y), Align2::LEFT_CENTER, t, font, Color32::WHITE);
                    }
                    size_badge(&p, screen, r.center().x, r.top() - 8.0, r.bottom() + 10.0, &format!("{} × {}", h.w, h.h), "px");
                }
                _ => paint_dim(&p, screen, None, 0.28),
            }
            hint_bar(
                &p,
                screen,
                Some(20.0),
                None,
                &[Part::Text("Click a window to snip", false), Part::Sep, Part::Kbd("Esc"), Part::Text("Cancel", false)],
            );
            hint_bar(
                &p,
                screen,
                None,
                None,
                &[Part::Text("Window", true), Part::Text("· hover to highlight, click to capture", false)],
            );
            None
        }
    }
}

fn paint_dim_outline(p: &Painter, screen: Rect, alpha: f32) {
    p.rect_stroke(screen.shrink(1.0), 0, Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(6, 8, 14, (alpha * 255.0) as u8)), StrokeKind::Inside);
}

fn finish_free(pts: &[Pos2], screen: Rect, kx: f32, ky: f32, save: bool) -> Option<OverlayOutcome> {
    let bb = freeform_bbox(pts, screen)?;
    if bb.width() < 6.0 || bb.height() < 6.0 {
        return None;
    }
    let poly: Vec<(f32, f32)> = pts.iter().map(|p| (p.x * kx, p.y * ky)).collect();
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    for &(x, y) in &poly {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    let bx = min_x.floor() as i32;
    let by = min_y.floor() as i32;
    let bw = (max_x.ceil() as i32 - bx).max(1);
    let bh = (max_y.ceil() as i32 - by).max(1);
    Some(OverlayOutcome::Accept { rect: (bx, by, bw, bh), save, freeform: Some(poly) })
}
