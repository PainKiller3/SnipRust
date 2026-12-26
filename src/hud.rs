//! Recording HUD windows: the red region frame (click-through), the floating
//! control bar (timer, pause/play, stop, audio meters, cancel) and the notice
//! toast shown at the start of a recording.

use crate::capture::MonitorInfo;
use crate::icons;
use crate::recorder::RecState;
use crate::theme;
use crate::widgets;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, LayerId, Order, Painter, Pos2, Rect, Stroke, StrokeKind,
    Vec2, ViewportBuilder, ViewportId,
};

pub const FRAME_TITLE: &str = "SnipRust Rec Frame";
pub const BAR_TITLE: &str = "SnipRust Rec Bar";
pub const TOAST_TITLE: &str = "SnipRust Rec Toast";

pub fn frame_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("sniprust-rec-frame")
}
pub fn bar_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("sniprust-rec-bar")
}
pub fn toast_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("sniprust-rec-toast")
}

// Bar pill geometry (relative to the bar viewport window).
const BAR_W: f32 = 377.0;
const BAR_H: f32 = 54.0;
const BAR_PAD_L: f32 = 20.0;
const BAR_PAD_R: f32 = 20.0;
const BAR_PAD_T: f32 = 16.0;
const BAR_PAD_B: f32 = 42.0;

// Toast geometry.
const TOAST_W: f32 = 312.0;
const TOAST_H: f32 = 64.0;
const TOAST_PAD_X: f32 = 18.0;
const TOAST_PAD_T: f32 = 16.0;
const TOAST_PAD_B: f32 = 40.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HudAction {
    Pause,
    Resume,
    Stop,
    Cancel,
    HideToast,
}

#[derive(Clone, Debug)]
pub struct HudInfo {
    pub state: RecState,
    /// True once stop/cancel was requested from the HUD.
    pub ending: bool,
    pub elapsed: f64,
    pub mic_level: f32,
    pub sys_level: f32,
    pub mic_on: bool,
    pub sys_on: bool,
    pub audio_note: String,
    pub webcam_on: bool,
    pub webcam_note: String,
    pub w: u32,
    pub h: u32,
    pub fps: u32,
}

impl HudInfo {
    pub fn paused(&self) -> bool {
        self.state == RecState::Paused
    }
    pub fn closing(&self) -> bool {
        self.ending || matches!(self.state, RecState::Finishing | RecState::Done)
    }
}

pub fn format_clock(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn mon_logical(mon: &MonitorInfo) -> Rect {
    let s = mon.scale.max(0.25);
    Rect::from_min_size(pos2(mon.x as f32 / s, mon.y as f32 / s), vec2(mon.w as f32 / s, mon.h as f32 / s))
}

// ---------------------------------------------------------------------------
// Window builders & positions
// ---------------------------------------------------------------------------

pub fn frame_builder(mon: &MonitorInfo) -> ViewportBuilder {
    let m = mon_logical(mon);
    let size = [m.width(), m.height()];
    let pos = [m.min.x, m.min.y];
    ViewportBuilder::default()
        .with_title(FRAME_TITLE)
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
        .with_position(pos)
        .with_inner_size(size)
        .with_min_inner_size(size)
        .with_max_inner_size(size)
        .with_active(false)
        .with_mouse_passthrough(true)
}

pub fn bar_window_size() -> [f32; 2] {
    [BAR_W + BAR_PAD_L + BAR_PAD_R, BAR_H + BAR_PAD_T + BAR_PAD_B]
}

/// Where the control-bar window should sit (absolute desktop points). It goes
/// below the recorded region when there is room, otherwise above it, and as a
/// last resort just inside the bottom edge of the region.
pub fn bar_window_pos(region: (i32, i32, u32, u32), mon: &MonitorInfo) -> [f32; 2] {
    let m = mon_logical(mon);
    let s = mon.scale.max(0.25);
    let rx = (region.0 - mon.x) as f32 / s;
    let ry = (region.1 - mon.y) as f32 / s;
    let rw = region.2 as f32 / s;
    let rh = region.3 as f32 / s;
    let win = bar_window_size();
    let gap = 14.0;

    let mut win_x = rx + rw * 0.5 - win[0] * 0.5;
    let min_x = m.left();
    let max_x = (m.right() - win[0]).max(min_x);
    win_x = win_x.clamp(min_x, max_x);

    let below_top = ry + rh + gap - BAR_PAD_T;
    let below_bottom = below_top + BAR_PAD_T + BAR_H;
    let above_top = ry - gap - BAR_H - BAR_PAD_T;
    let inside_top = ry + rh - gap - BAR_H - BAR_PAD_T;

    let win_y = if below_bottom <= m.bottom() - 6.0 {
        below_top
    } else if above_top + BAR_PAD_T >= m.top() + 6.0 {
        above_top
    } else {
        inside_top.clamp(m.top() + 6.0 - BAR_PAD_T, (m.bottom() - 6.0 - BAR_H - BAR_PAD_T).max(m.top() + 6.0 - BAR_PAD_T))
    };

    [m.left() + win_x, m.top() + win_y]
}

pub fn bar_builder(pos: [f32; 2]) -> ViewportBuilder {
    let size = bar_window_size();
    ViewportBuilder::default()
        .with_title(BAR_TITLE)
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
        .with_position(pos)
        .with_inner_size(size)
        .with_min_inner_size(size)
        .with_max_inner_size(size)
        .with_active(false)
}

pub fn toast_window_size() -> [f32; 2] {
    [TOAST_W + TOAST_PAD_X * 2.0, TOAST_H + TOAST_PAD_T + TOAST_PAD_B]
}

pub fn toast_window_pos(mon: &MonitorInfo) -> [f32; 2] {
    let m = mon_logical(mon);
    [
        m.right() - 16.0 - TOAST_W - TOAST_PAD_X,
        m.bottom() - 22.0 - TOAST_H - TOAST_PAD_T,
    ]
}

pub fn toast_builder(pos: [f32; 2]) -> ViewportBuilder {
    let size = toast_window_size();
    ViewportBuilder::default()
        .with_title(TOAST_TITLE)
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
        .with_position(pos)
        .with_inner_size(size)
        .with_min_inner_size(size)
        .with_max_inner_size(size)
        .with_active(false)
}

// ---------------------------------------------------------------------------
// Frame (dim outside + red region outline + recording tag)
// ---------------------------------------------------------------------------

pub fn frame_ui(ctx: &egui::Context, region: (i32, i32, u32, u32), mon: &MonitorInfo, paused: bool) {
    ctx.request_repaint();
    let screen = ctx.screen_rect();
    let p = ctx.layer_painter(LayerId::new(Order::Background, egui::Id::new("sr-rec-frame")));
    let kx = mon.w as f32 / screen.width().max(1.0);
    let ky = mon.h as f32 / screen.height().max(1.0);
    let r = Rect::from_min_size(
        pos2((region.0 - mon.x) as f32 / kx, (region.1 - mon.y) as f32 / ky),
        vec2(region.2 as f32 / kx, region.3 as f32 / ky),
    )
    .intersect(screen);

    // Dim everything outside the recording region.
    let dim = Color32::from_rgba_unmultiplied(6, 8, 14, 130);
    if r.top() > screen.top() {
        p.rect_filled(Rect::from_min_max(screen.left_top(), pos2(screen.right(), r.top())), 0, dim);
    }
    if r.bottom() < screen.bottom() {
        p.rect_filled(Rect::from_min_max(pos2(screen.left(), r.bottom()), screen.right_bottom()), 0, dim);
    }
    if r.left() > screen.left() {
        p.rect_filled(Rect::from_min_max(pos2(screen.left(), r.top()), pos2(r.left(), r.bottom())), 0, dim);
    }
    if r.right() < screen.right() {
        p.rect_filled(Rect::from_min_max(pos2(r.right(), r.top()), pos2(screen.right(), r.bottom())), 0, dim);
    }

    // Red outline drawn fully outside the region so it never lands in the clip.
    let red = theme::RED;
    p.rect_stroke(r.expand(2.0), CornerRadius::same(3), Stroke::new(2.0_f32, theme::red_a(0.15)), StrokeKind::Outside);
    p.rect_stroke(r, CornerRadius::same(2), Stroke::new(2.0_f32, red), StrokeKind::Outside);

    // Corner brackets.
    let len = 18.0;
    let off = 5.0;
    let st = Stroke::new(3.0_f32, Color32::from_rgb(0xff, 0x6b, 0x62));
    for (cx, cy, sx, sy) in [
        (r.left() - off, r.top() - off, 1.0, 1.0),
        (r.right() + off, r.top() - off, -1.0, 1.0),
        (r.left() - off, r.bottom() + off, 1.0, -1.0),
        (r.right() + off, r.bottom() + off, -1.0, -1.0),
    ] {
        p.line_segment([pos2(cx, cy), pos2(cx + sx * len, cy)], st);
        p.line_segment([pos2(cx, cy), pos2(cx, cy + sy * len)], st);
    }

    // Recording tag, placed outside the region (above → left → inside).
    let f_main = theme::semi(11.5);
    let f_dim = theme::regular(11.5);
    let rec = "Recording";
    let dims = format!("·  {} × {}", region.2, region.3);
    let w_rec = p.layout_no_wrap(rec.to_string(), f_main.clone(), Color32::WHITE).size().x;
    let w_dims = p.layout_no_wrap(dims.clone(), f_dim.clone(), Color32::from_rgb(0x9a, 0xa0, 0xb0)).size().x;
    let tag_w = 10.0 + 8.0 + 7.0 + w_rec + 7.0 + w_dims + 10.0;
    let tag_h = 27.0;
    let above_x = (r.left() + 10.0).clamp(screen.left() + 6.0, (screen.right() - tag_w - 6.0).max(screen.left() + 6.0));
    let above = Rect::from_min_size(pos2(above_x, r.top() - 8.0 - tag_h), vec2(tag_w, tag_h));
    let left = Rect::from_min_size(pos2(r.left() - 10.0 - tag_w, r.top() + 10.0), vec2(tag_w, tag_h));
    let inside = Rect::from_min_size(pos2(r.left() + 10.0, r.top() + 10.0), vec2(tag_w, tag_h));
    let tag = if above.top() >= screen.top() + 6.0 {
        above
    } else if left.left() >= screen.left() + 6.0 && left.bottom() <= screen.bottom() - 6.0 {
        left
    } else {
        inside
    };
    p.rect(tag, CornerRadius::same(8), Color32::from_rgba_unmultiplied(15, 16, 22, 218), Stroke::new(1.0_f32, theme::white(0.14)), StrokeKind::Inside);
    let dot_c = pos2(tag.left() + 14.0, tag.center().y);
    p.circle_filled(dot_c, 6.5, theme::red_a(if paused { 0.10 } else { 0.20 }));
    p.circle_filled(dot_c, 4.0, if paused { theme::fade(red, 0.55) } else { red });
    p.text(pos2(tag.left() + 25.0, tag.center().y - 0.5), Align2::LEFT_CENTER, rec, f_main, Color32::WHITE);
    p.text(
        pos2(tag.left() + 25.0 + w_rec + 7.0, tag.center().y - 0.5),
        Align2::LEFT_CENTER,
        dims,
        f_dim,
        Color32::from_rgb(0x9a, 0xa0, 0xb0),
    );

    // Paused pill (inside the region; never recorded while paused).
    if paused {
        let label = "Paused";
        let f = theme::semi(12.0);
        let tw = p.layout_no_wrap(label.to_string(), f.clone(), Color32::WHITE).size().x;
        let pw = 12.0 + 8.0 + 7.0 + tw + 12.0;
        let pill = Rect::from_center_size(pos2(r.center().x, r.top() + 26.0), vec2(pw, 28.0));
        widgets::shadow(&p, pill, 14, [0, 5], 14, 0.42);
        p.rect(pill, CornerRadius::same(14), Color32::from_rgba_unmultiplied(17, 18, 24, 236), Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 180, 84, 107)), StrokeKind::Inside);
        let amber = Color32::from_rgb(0xff, 0xb4, 0x54);
        p.circle_filled(pos2(pill.left() + 16.0, pill.center().y), 3.5, amber);
        p.text(pos2(pill.left() + 27.0, pill.center().y - 0.5), Align2::LEFT_CENTER, label, f, Color32::WHITE);
    }
}

// ---------------------------------------------------------------------------
// Control bar
// ---------------------------------------------------------------------------

fn draw_eq(p: &Painter, x0: f32, cy: f32, level: f32, enabled: bool, time: f32, seed: f32) {
    const FACTORS: [f32; 4] = [0.55, 1.0, 0.78, 0.92];
    let color = if enabled { theme::GREEN } else { Color32::from_rgb(0x5f, 0x62, 0x70) };
    let bottom = cy + 7.0;
    for (i, f) in FACTORS.iter().enumerate() {
        let h = if enabled {
            let energy = (level.clamp(0.0, 1.0) * 2.4).clamp(0.0, 1.0);
            let wobble = 0.10 + 0.07 * ((time * 5.2 + seed + i as f32 * 1.57).sin() * 0.5 + 0.5);
            3.5 + 10.5 * ((energy * 0.86 + wobble * 0.30).min(1.0) * f)
        } else {
            3.5 + 10.5 * 0.42 * f
        };
        let cx = x0 + i as f32 * 5.5 + 1.5;
        p.rect_filled(Rect::from_min_size(pos2(cx - 1.5, bottom - h), vec2(3.0, h)), CornerRadius::same(2), color);
    }
}

pub fn bar_ui(ctx: &egui::Context, info: &HudInfo) -> Option<HudAction> {
    ctx.request_repaint();
    let screen = ctx.screen_rect();
    let p = ctx.layer_painter(LayerId::new(Order::Foreground, egui::Id::new("sr-rec-bar")));
    let bar = Rect::from_min_size(pos2(screen.left() + BAR_PAD_L, screen.top() + BAR_PAD_T), vec2(BAR_W, BAR_H));
    let cy = bar.center().y;

    let ptr = ctx.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
    let pressed = ctx.input(|i| i.pointer.primary_pressed());
    let click = if pressed { ptr } else { None };
    let time = ctx.input(|i| i.time) as f32;
    let paused = info.paused();
    let closing = info.closing();

    let hover = |r: Rect| -> bool { ptr.map(|m| r.contains(m)).unwrap_or(false) };
    let pause_c = pos2(bar.left() + 108.0 + 18.0, cy);
    let stop_c = pos2(bar.left() + 155.0 + 18.0, cy);
    let ghost_c = pos2(bar.left() + 333.0 + 16.0, cy);
    let pause_r = Rect::from_center_size(pause_c, vec2(38.0, 38.0));
    let stop_r = Rect::from_center_size(stop_c, vec2(38.0, 38.0));
    let ghost_r = Rect::from_center_size(ghost_c, vec2(34.0, 34.0));
    let pause_h = hover(pause_r);
    let stop_h = hover(stop_r);
    let ghost_h = hover(ghost_r);

    // Shadow + pill.
    widgets::glow(&p, bar, 27, [0, 12], 28, theme::black(0.72));
    p.rect(
        bar,
        CornerRadius::same(27),
        Color32::from_rgba_unmultiplied(27, 28, 34, 248),
        Stroke::new(1.0_f32, theme::white(0.13)),
        StrokeKind::Inside,
    );
    // Subtle inner sheen at the top of the pill.
    p.rect(
        Rect::from_min_max(pos2(bar.left() + 16.0, bar.top() + 1.0), pos2(bar.right() - 16.0, bar.top() + 1.5)),
        CornerRadius::ZERO,
        theme::white(0.07),
        Stroke::NONE,
        StrokeKind::Inside,
    );

    // Recording dot.
    let dc = pos2(bar.left() + 23.0, cy);
    if paused {
        p.circle_filled(dc, 9.0, theme::red_a(0.10));
        p.circle_filled(dc, 5.0, theme::fade(theme::RED, 0.55));
    } else {
        let pulse = ((time * 0.85) % 1.0).clamp(0.0, 1.0);
        p.circle_filled(dc, 10.5, theme::red_a(0.11 * (1.0 - pulse)));
        p.circle_filled(dc, 9.0, theme::red_a(0.22));
        p.circle_filled(dc, 5.0, theme::RED);
    }

    // Timer.
    let t = format_clock(info.elapsed);
    p.text(pos2(bar.left() + 39.0, cy - 0.5), Align2::LEFT_CENTER, t, theme::semi(15.0), Color32::WHITE);

    // Separators.
    let sep = |x: f32| {
        p.line_segment([pos2(bar.left() + x + 0.5, cy - 12.0), pos2(bar.left() + x + 0.5, cy + 12.0)], Stroke::new(1.0_f32, theme::white(0.13)));
    };
    sep(96.0);
    sep(202.0);
    sep(322.0);

    // Pause / resume button.
    {
        let (fill, icon, icol) = if paused {
            let f = if pause_h { Color32::from_rgb(0x6c, 0xd2, 0xff) } else { theme::ACCENT };
            (f, "play", Color32::from_rgb(0x05, 0x22, 0x33))
        } else {
            (if pause_h { Color32::from_rgb(0x3d, 0x3e, 0x48) } else { Color32::from_rgb(0x33, 0x34, 0x3d) }, "pause", Color32::WHITE)
        };
        let fill = if closing { theme::fade(fill, 0.5) } else { fill };
        let icol = if closing { theme::fade(icol, 0.5) } else { icol };
        p.circle_filled(pause_c, 18.0, fill);
        p.circle_stroke(pause_c, 17.5, Stroke::new(1.0_f32, if paused { theme::white(0.20) } else { theme::white(0.12) }));
        let off = if icon == "play" { vec2(1.2, 0.0) } else { Vec2::ZERO };
        icons::draw_centered(&p, icon, pause_c + off, 16.0, icol, None);
    }

    // Stop button.
    {
        let (top, bottom) = if stop_h {
            (Color32::from_rgb(0xff, 0x7d, 0x75), Color32::from_rgb(0xf2, 0x57, 0x4e))
        } else {
            (Color32::from_rgb(0xff, 0x6b, 0x63), Color32::from_rgb(0xec, 0x4b, 0x43))
        };
        let (top, bottom) = if closing {
            (theme::fade(top, 0.45), theme::fade(bottom, 0.45))
        } else {
            widgets::glow(&p, Rect::from_center_size(stop_c, vec2(34.0, 34.0)), 17, [0, 6], 16, theme::red_a(0.55));
            (top, bottom)
        };
        let r = Rect::from_center_size(stop_c, vec2(36.0, 36.0));
        widgets::grad_rect(&p, r, 18.0, top, bottom);
        icons::draw_centered(&p, "stop", stop_c, 16.0, if closing { theme::fade(Color32::WHITE, 0.55) } else { Color32::WHITE }, None);
    }

    // Audio meters.
    let mic_c = pos2(bar.left() + 213.0 + 8.5, cy);
    icons::draw_centered(&p, "mic", mic_c, 17.0, if info.mic_on { Color32::from_rgb(0xe2, 0xe4, 0xec) } else { Color32::from_rgb(0x66, 0x6a, 0x78) }, None);
    draw_eq(&p, bar.left() + 213.0 + 24.0, cy, info.mic_level, info.mic_on, time, 0.0);

    let sys_c = pos2(bar.left() + 267.5 + 8.5, cy);
    icons::draw_centered(&p, "speaker", sys_c, 17.0, if info.sys_on { Color32::from_rgb(0xe2, 0xe4, 0xec) } else { Color32::from_rgb(0x66, 0x6a, 0x78) }, None);
    draw_eq(&p, bar.left() + 267.5 + 24.0, cy, info.sys_level, info.sys_on, time, 2.1);

    // Discard (ghost X).
    if ghost_h && !closing {
        p.circle_filled(ghost_c, 16.0, theme::white(0.08));
    }
    let ghost_col = if ghost_h && !closing { Color32::WHITE } else { theme::TEXT2 };
    icons::draw_centered(&p, "x", ghost_c, 16.0, if closing { theme::fade(ghost_col, 0.45) } else { ghost_col }, None);

    // Fallback notes if the recorder could not open an audio device or webcam.
    let mut notes: Vec<String> = Vec::new();
    if !info.audio_note.is_empty() {
        notes.push(format!("Audio unavailable  ·  {}", info.audio_note));
    }
    if !info.webcam_note.is_empty() {
        notes.push(format!("Webcam overlay unavailable  ·  {}", info.webcam_note));
    }
    if !closing {
        for (i, raw) in notes.iter().enumerate() {
            let note = widgets::truncate(&p, raw, theme::regular(10.5), BAR_W - 24.0);
            let tw = p.layout_no_wrap(note.clone(), theme::regular(10.5), theme::white(1.0)).size().x;
            let y = bar.bottom() + 11.5 + i as f32 * 20.0;
            let r = Rect::from_center_size(pos2(bar.center().x, y), vec2(tw + 16.0, 19.0));
            p.rect(r, CornerRadius::same(11), Color32::from_rgba_unmultiplied(17, 18, 24, 224), Stroke::new(1.0_f32, theme::white(0.10)), StrokeKind::Inside);
            p.text(r.center() + vec2(0.0, -0.5), Align2::CENTER_CENTER, note, theme::regular(10.5), Color32::from_rgb(0xff, 0xb3, 0x6b));
        }
    }

    // Cursor feedback.
    if !closing && (pause_h || stop_h || ghost_h) {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }

    // Clicks.
    if let Some(c) = click {
        if pause_r.contains(c) && !closing {
            return Some(if paused { HudAction::Resume } else { HudAction::Pause });
        }
        if stop_r.contains(c) && !closing {
            return Some(HudAction::Stop);
        }
        if ghost_r.contains(c) && !closing {
            return Some(HudAction::Cancel);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Start-of-recording toast
// ---------------------------------------------------------------------------

pub fn toast_ui(ctx: &egui::Context, info: &HudInfo) -> Option<HudAction> {
    ctx.request_repaint();
    let screen = ctx.screen_rect();
    let p = ctx.layer_painter(LayerId::new(Order::Foreground, egui::Id::new("sr-rec-toast")));
    let toast = Rect::from_min_size(pos2(screen.left() + TOAST_PAD_X, screen.top() + TOAST_PAD_T), vec2(TOAST_W, TOAST_H));

    let ptr = ctx.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
    let pressed = ctx.input(|i| i.pointer.primary_pressed());
    let x_c = pos2(toast.right() - 13.0 - 12.0, toast.top() + 13.0 + 12.0);
    let x_r = Rect::from_center_size(x_c, vec2(26.0, 26.0));
    let x_h = ptr.map(|m| x_r.contains(m)).unwrap_or(false);

    widgets::glow(&p, toast, 13, [0, 12], 26, theme::black(0.66));
    p.rect(
        toast,
        CornerRadius::same(13),
        Color32::from_rgba_unmultiplied(28, 29, 35, 248),
        Stroke::new(1.0_f32, theme::white(0.13)),
        StrokeKind::Inside,
    );

    let ti = Rect::from_min_size(pos2(toast.left() + 13.0, toast.top() + 13.0), vec2(38.0, 38.0));
    p.rect(ti, CornerRadius::same(10), Color32::from_rgb(0x2c, 0x20, 0x24), Stroke::new(1.0_f32, theme::red_a(0.30)), StrokeKind::Inside);
    icons::draw_centered(&p, "video", ti.center(), 18.0, Color32::from_rgb(0xff, 0x6f, 0x67), None);

    let tx = ti.right() + 11.0;
    p.text(pos2(tx, toast.top() + 13.0), Align2::LEFT_TOP, "SnipRust is recording", theme::semi(12.5), theme::TEXT);
    p.text(
        pos2(tx, toast.top() + 32.5),
        Align2::LEFT_TOP,
        format!("Region {} × {} · {} fps · MP4", info.w, info.h, info.fps),
        theme::regular(11.5),
        theme::TEXT3,
    );

    if x_h {
        p.circle_filled(x_c, 13.0, theme::white(0.08));
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
    icons::draw_centered(&p, "x", x_c, 14.0, if x_h { Color32::WHITE } else { theme::TEXT3 }, None);

    if pressed {
        if let Some(c) = ptr {
            if x_r.contains(c) {
                return Some(HudAction::HideToast);
            }
        }
    }
    None
}

/// Convenience for drawing a mini pill in debug overlays.
#[allow(dead_code)]
pub fn pill(p: &Painter, rect: Rect, fill: Color32, border: Color32) {
    p.rect(rect, CornerRadius::same((rect.height() * 0.5) as u8), fill, Stroke::new(1.0_f32, border), StrokeKind::Inside);
}

#[allow(dead_code)]
fn _unused(_: Pos2, _: Vec2) {}
