//! SnipRust home window: the "Capture" page with the five capture cards,
//! delay / audio / webcam controls, tuning popover and the Recent snips gallery.

use crate::config::{CaptureMode, Paths, Settings, WebcamCorner, WebcamSize};
use crate::gallery::{self, Gallery, SnipKind};
use crate::theme;
use crate::widgets;
use crate::{icons, platform};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Painter, Pos2, Rect, Stroke, StrokeKind,
    TextureHandle, ViewportCommand,
};
use std::time::Instant;

const CARD_BASE: Color32 = Color32::from_rgb(0x20, 0x20, 0x27);
const CARD_H: f32 = 168.0;
const THUMB_H: f32 = 122.0;
const GAP: f32 = 13.0;

pub struct Toast {
    pub msg: String,
    pub at: Instant,
    pub ok: bool,
}

pub enum HomeAction {
    Start(CaptureMode),
    OpenFolder,
    Exit,
    Edit(usize),
    OpenItem(usize),
    CopyItem(usize),
    RevealItem(usize),
    Notice(String, bool),
}

pub struct HomeState {
    pub mode: CaptureMode,
    pub seg: usize,
    pub delay_open: bool,
    pub tune_open: bool,
    pub scroll: f32,
}

impl HomeState {
    pub fn new(mode: CaptureMode) -> Self {
        Self { mode, seg: 0, delay_open: false, tune_open: false, scroll: 0.0 }
    }
}

#[derive(Default)]
pub struct HomeResult {
    pub actions: Vec<HomeAction>,
    pub settings_changed: bool,
}

fn tw(p: &Painter, text: &str, font: FontId) -> f32 {
    p.layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x
}

fn delay_label(secs: u32) -> String {
    match secs {
        0 => "No delay".to_string(),
        1 => "1 second".to_string(),
        n => format!("{n} seconds"),
    }
}

// ---------------------------------------------------------------------------
// Capture cards
// ---------------------------------------------------------------------------

fn draw_mode_card(p: &Painter, rect: Rect, active: bool, hovered: bool, icon: &str, name: &str, desc: &str, key: &str) {
    if active {
        widgets::glow(p, rect, 12, [0, 8], 22, Color32::from_rgba_unmultiplied(76, 194, 255, 86));
    }
    let (top, bottom, border) = if active {
        (theme::mix(CARD_BASE, theme::ACCENT, 0.17), theme::mix(CARD_BASE, theme::ACCENT, 0.04), theme::accent_a(0.75))
    } else if hovered {
        (theme::mix(CARD_BASE, Color32::WHITE, 0.078), theme::mix(CARD_BASE, Color32::WHITE, 0.032), theme::border2())
    } else {
        (theme::mix(CARD_BASE, Color32::WHITE, 0.045), theme::mix(CARD_BASE, Color32::WHITE, 0.015), theme::border())
    };
    widgets::grad_rect(p, rect, 12.0, top, bottom);
    if active {
        p.rect_stroke(rect.expand(1.0), CornerRadius::same(13), Stroke::new(1.0_f32, theme::accent_a(0.35)), StrokeKind::Middle);
    }
    p.rect_stroke(rect, CornerRadius::same(12), Stroke::new(1.0_f32, border), StrokeKind::Inside);

    // tile
    let tile = Rect::from_min_size(pos2(rect.left() + 14.0, rect.top() + 13.0), vec2(34.0, 34.0));
    if active {
        widgets::grad_rect(p, tile, 9.0, Color32::from_rgb(0x59, 0xcb, 0xff), Color32::from_rgb(0x2f, 0x9f, 0xef));
        icons::draw_centered(p, icon, tile.center(), 18.0, Color32::from_rgb(0x05, 0x22, 0x33), None);
    } else {
        p.rect(tile, CornerRadius::same(9), theme::SURFACE, Stroke::new(1.0_f32, theme::border()), StrokeKind::Inside);
        if hovered {
            icons::draw_centered(p, icon, tile.center(), 18.0, theme::TEXT, None);
        } else {
            icons::draw_centered(p, icon, tile.center(), 18.0, theme::TEXT2, None);
        }
    }

    // labels
    p.text(pos2(rect.left() + 14.0, rect.top() + 56.0), Align2::LEFT_TOP, name, theme::semi(13.5), theme::TEXT);
    p.text(pos2(rect.left() + 14.0, rect.top() + 77.0), Align2::LEFT_TOP, desc, theme::regular(11.5), theme::TEXT3);

    // key badge
    let kw = tw(p, key, theme::semi(10.5)) + 13.0;
    let key_rect = Rect::from_min_size(pos2(rect.right() - 12.0 - kw, rect.top() + 12.0), vec2(kw, 18.0));
    let (kbg, kbd, ktx) = if active {
        (theme::accent_a(0.14), theme::accent_a(0.30), theme::ACCENT)
    } else {
        (theme::white(0.05), theme::border(), theme::TEXT3)
    };
    p.rect(key_rect, CornerRadius::same(5), kbg, Stroke::new(1.0_f32, kbd), StrokeKind::Inside);
    p.text(key_rect.center() + vec2(0.0, -0.5), Align2::CENTER_CENTER, key, theme::semi(10.5), ktx);
}

fn draw_record_card(p: &Painter, rect: Rect, hovered: bool) {
    if hovered {
        widgets::glow(p, rect, 12, [0, 8], 22, theme::red_a(0.24));
    }
    let t = if hovered { 0.235 } else { 0.19 };
    let b = if hovered { 0.075 } else { 0.045 };
    widgets::grad_rect(p, rect, 12.0, theme::mix(CARD_BASE, theme::RED, t), theme::mix(CARD_BASE, theme::RED, b));
    p.rect_stroke(
        rect,
        CornerRadius::same(12),
        Stroke::new(1.0_f32, theme::red_a(if hovered { 0.66 } else { 0.40 })),
        StrokeKind::Inside,
    );

    let tile = Rect::from_center_size(pos2(rect.left() + 14.0 + 19.0, rect.center().y), vec2(38.0, 38.0));
    widgets::glow(p, tile, 19, [0, 6], 16, theme::red_a(0.50));
    widgets::grad_rect(p, tile, 19.0, Color32::from_rgb(0xff, 0x73, 0x6b), Color32::from_rgb(0xe8, 0x45, 0x3d));
    icons::draw_centered(p, "video", tile.center(), 18.0, Color32::WHITE, None);

    let tx = rect.left() + 14.0 + 38.0 + 12.0;
    p.text(pos2(tx, rect.center().y - 17.0), Align2::LEFT_TOP, "Record video", theme::bold(13.5), theme::TEXT);
    p.text(
        pos2(tx, rect.center().y + 3.0),
        Align2::LEFT_TOP,
        "Region · mic · system audio",
        theme::regular(11.5),
        Color32::from_rgb(0xd9, 0xa9, 0xa6),
    );

    let gc = pos2(rect.right() - 14.0 - 15.0, rect.center().y);
    p.circle_filled(gc, 15.0, theme::white(if hovered { 0.13 } else { 0.08 }));
    p.circle_stroke(gc, 14.5, Stroke::new(1.0_f32, theme::border2()));
    icons::draw_centered(p, "chev-right", gc, 15.0, Color32::WHITE, None);
}

// ---------------------------------------------------------------------------
// Controls
// ---------------------------------------------------------------------------

struct CtrlLayout {
    delay: Rect,
    mic: Rect,
    sys: Rect,
    webcam: Rect,
    tune: Rect,
    folder: Rect,
    delay_pop: Rect,
    tune_pop: Rect,
    delay_w: f32,
    val_w: f32,
    label_ws: [f32; 3],
}

fn toggle_width(p: &Painter, label: &str) -> f32 {
    10.0 + 16.0 + 8.0 + tw(p, label, theme::semi(12.5)) + 8.0 + 26.0 + 10.0
}

fn compute_layout(p: &Painter, screen: Rect, settings: &Settings) -> CtrlLayout {
    let left = screen.left() + 32.0;
    let right = screen.right() - 32.0;
    let content_w = (right - left).max(400.0);
    let head_top = screen.top() + 44.0 + 18.0;
    let mode_y = head_top + 52.0 + 16.0;
    let controls_y = mode_y + 108.0 + 14.0;
    let ctrl_h = 34.0;

    let delay_w = tw(p, "Delay", theme::regular(12.5));
    let val_w = tw(p, &delay_label(settings.delay), theme::semi(12.5));
    let pill_w = 11.0 + 16.0 + 8.0 + delay_w + 4.0 + val_w + 8.0 + 14.0 + 11.0;
    let mic_w = toggle_width(p, "Microphone");
    let sys_w = toggle_width(p, "System audio");
    let web_w = toggle_width(p, "Webcam");
    let mut x = left;
    let delay = Rect::from_min_size(pos2(x, controls_y), vec2(pill_w, ctrl_h));
    x += pill_w + 10.0;
    let mic = Rect::from_min_size(pos2(x, controls_y), vec2(mic_w, ctrl_h));
    x += mic_w + 10.0;
    let sys = Rect::from_min_size(pos2(x, controls_y), vec2(sys_w, ctrl_h));
    x += sys_w + 10.0;
    let webcam = Rect::from_min_size(pos2(x, controls_y), vec2(web_w, ctrl_h));
    x += web_w + 10.0;
    let tune = Rect::from_min_size(pos2(x, controls_y), vec2(34.0, ctrl_h));
    let folder_w = 12.0 + 16.0 + 7.0 + tw(p, "Open snips folder", theme::regular(12.5)) + 12.0;
    let folder = Rect::from_min_size(pos2(right - folder_w, controls_y), vec2(folder_w, ctrl_h));

    let delay_pop = Rect::from_min_size(pos2(delay.left(), controls_y + ctrl_h + 6.0), vec2(162.0, 138.0));
    let tune_w = 292.0;
    let tune_pop = Rect::from_min_size(pos2((tune.right() - tune_w).max(left), controls_y + ctrl_h + 6.0), vec2(tune_w, 382.0));
    let _ = content_w;
    CtrlLayout { delay, mic, sys, webcam, tune, folder, delay_pop, tune_pop, delay_w, val_w, label_ws: [mic_w, sys_w, web_w] }
}

fn webcam_corner_buttons(pop: Rect) -> [(Rect, WebcamCorner); 4] {
    let cols = [
        [WebcamCorner::TopLeft, WebcamCorner::TopRight],
        [WebcamCorner::BottomLeft, WebcamCorner::BottomRight],
    ];
    let mut out = [(Rect::NOTHING, WebcamCorner::TopLeft); 4];
    let bw = 88.0;
    let gap = 6.0;
    let x0 = pop.right() - 14.0 - (bw * 2.0 + gap);
    let y0 = pop.top() + 205.0;
    let mut i = 0usize;
    for (row, pair) in cols.iter().enumerate() {
        for (col, corner) in pair.iter().enumerate() {
            let x = x0 + col as f32 * (bw + gap);
            let y = y0 + row as f32 * 25.0;
            out[i] = (Rect::from_min_size(pos2(x, y), vec2(bw, 22.0)), *corner);
            i += 1;
        }
    }
    out
}

fn webcam_size_buttons(pop: Rect) -> [(Rect, WebcamSize); 3] {
    let bw = 60.0;
    let gap = 5.0;
    let x0 = pop.right() - 14.0 - (bw * 3.0 + gap * 2.0);
    let y = pop.top() + 258.0;
    let mut out = [(Rect::NOTHING, WebcamSize::Small); 3];
    for (i, sz) in WebcamSize::ALL.iter().enumerate() {
        let x = x0 + i as f32 * (bw + gap);
        out[i] = (Rect::from_min_size(pos2(x, y), vec2(bw, 22.0)), *sz);
    }
    out
}

fn corner_label(c: WebcamCorner) -> &'static str {
    match c {
        WebcamCorner::TopLeft => "Top left",
        WebcamCorner::TopRight => "Top right",
        WebcamCorner::BottomLeft => "Bottom left",
        WebcamCorner::BottomRight => "Bottom right",
    }
}

fn draw_pill(p: &Painter, r: Rect, hovered: bool, open: bool) {
    let fill = if open { Color32::from_rgb(0x32, 0x32, 0x3c) } else if hovered { Color32::from_rgb(0x30, 0x30, 0x39) } else { theme::SURFACE };
    let border = if open { theme::accent_a(0.45) } else if hovered { theme::border2() } else { theme::border() };
    p.rect(r, CornerRadius::same(9), fill, Stroke::new(1.0_f32, border), StrokeKind::Inside);
}

fn draw_toggle(p: &Painter, r: Rect, label: &str, icon: &str, on: bool, hovered: bool) {
    let (fill, border, txt, icol) = if on {
        let f = if hovered { theme::accent_a(0.16) } else { theme::accent_a(0.10) };
        let b = if hovered { theme::accent_a(0.44) } else { theme::accent_a(0.28) };
        (f, b, theme::TEXT, theme::ACCENT)
    } else if hovered {
        (Color32::from_rgb(0x31, 0x31, 0x3a), theme::border2(), theme::TEXT, theme::TEXT2)
    } else {
        (theme::SURFACE, theme::border(), theme::TEXT2, theme::TEXT3)
    };
    p.rect(r, CornerRadius::same(9), fill, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    let cy = r.center().y;
    icons::draw_centered(p, icon, pos2(r.left() + 10.0 + 8.0, cy), 16.0, icol, None);
    let lx = r.left() + 10.0 + 16.0 + 8.0;
    p.text(pos2(lx, cy), Align2::LEFT_CENTER, label, theme::semi(12.5), txt);
    let tw_ = r.right() - 10.0 - 26.0;
    let sw = Rect::from_min_size(pos2(tw_, cy - 7.0), vec2(26.0, 14.0));
    if on {
        p.rect_filled(sw, CornerRadius::same(7), theme::ACCENT);
        p.circle_filled(pos2(sw.right() - 1.5 - 5.5, cy), 5.5, Color32::from_rgb(0x0b, 0x25, 0x32));
    } else {
        p.rect_filled(sw, CornerRadius::same(7), Color32::from_rgb(0x3d, 0x3d, 0x47));
        p.circle_filled(pos2(sw.left() + 1.5 + 5.5, cy), 5.5, Color32::from_rgb(0x9a, 0x9a, 0xa6));
    }
}

fn popover_frame(p: &Painter, r: Rect) {
    widgets::glow(p, r, 12, [0, 12], 36, theme::black(0.58));
    p.rect(r, CornerRadius::same(12), Color32::from_rgba_unmultiplied(38, 38, 45, 250), Stroke::new(1.0_f32, theme::border2()), StrokeKind::Inside);
}

fn draw_checkbox(p: &Painter, c: Pos2, checked: bool, hovered: bool) {
    let r = Rect::from_center_size(c, vec2(16.0, 16.0));
    if checked {
        p.rect_filled(r, CornerRadius::same(4), theme::ACCENT);
        icons::draw_centered(p, "check", c, 12.0, Color32::from_rgb(0x05, 0x22, 0x33), Some(1.9));
    } else {
        let b = if hovered { theme::white(0.34) } else { theme::white(0.22) };
        p.rect(r, CornerRadius::same(4), theme::white(0.04), Stroke::new(1.0_f32, b), StrokeKind::Inside);
    }
}

// ---------------------------------------------------------------------------
// Gallery cards
// ---------------------------------------------------------------------------

struct CardHit {
    item: usize,
    rect: Rect,
    primary: Rect,
    secondary: Rect,
    primary_w: f32,
}

fn draw_card(
    p: &Painter,
    rect: Rect,
    item: &gallery::SnipItem,
    item_idx: usize,
    hovered: bool,
    clip: Rect,
    scroll_v: f32,
) -> Option<CardHit> {
    let is_video = item.kind == SnipKind::Recording;
    let thumb = Rect::from_min_size(rect.min, vec2(rect.width(), THUMB_H));
    let cp = p.with_clip_rect(clip.intersect(Rect::from_min_max(rect.min - vec2(20.0, 20.0), rect.max + vec2(20.0, 24.0))));

    if hovered {
        widgets::glow(&cp, rect, 11, [0, 10], 26, theme::accent_a(0.42));
    }
    cp.rect_filled(rect, CornerRadius::same(11), theme::SURFACE);
    // thumbnail
    if let Some(tex) = &item.thumb {
        cp.image(tex.id(), thumb, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    } else {
        cp.rect_filled(thumb, CornerRadius { nw: 11, ne: 11, sw: 0, se: 0 }, theme::DARK_PILL);
        icons::draw_centered(&cp, if is_video { "film" } else { "image" }, thumb.center(), 28.0, theme::TEXT3, None);
    }

    // video overlays
    if is_video {
        // REC badge
        let rec_tw = tw(&cp, "REC", theme::bold(10.0));
        let badge = Rect::from_min_size(pos2(thumb.left() + 8.0, thumb.top() + 8.0), vec2(7.0 + 6.0 + 5.0 + rec_tw + 7.0, 18.0));
        cp.rect(badge, CornerRadius::same(6), Color32::from_rgba_unmultiplied(15, 16, 22, 212), Stroke::new(1.0_f32, theme::white(0.14)), StrokeKind::Inside);
        cp.circle_filled(pos2(badge.left() + 7.0 + 3.0, badge.center().y), 3.0, theme::RED);
        cp.text(pos2(badge.left() + 7.0 + 6.0 + 5.0, badge.center().y - 0.5), Align2::LEFT_CENTER, "REC", theme::bold(10.0), Color32::WHITE);
        // play button
        let pc = thumb.center();
        cp.circle_filled(pc, 19.0, Color32::from_rgba_unmultiplied(12, 13, 18, 140));
        cp.circle_stroke(pc, 18.5, Stroke::new(1.0_f32, theme::white(0.35)));
        icons::draw_centered(&cp, "play", pc + vec2(1.5, 0.0), 15.0, Color32::WHITE, None);
        // duration badge (hidden while actions are shown)
        if !hovered {
            if let Some(d) = item.duration {
                let t = gallery::format_duration(d);
                let w = tw(&cp, &t, theme::semi(10.5)) + 14.0;
                let br = Rect::from_min_size(pos2(thumb.right() - 8.0 - w, thumb.bottom() - 8.0 - 18.0), vec2(w, 18.0));
                cp.rect(br, CornerRadius::same(6), Color32::from_rgba_unmultiplied(15, 16, 22, 218), Stroke::new(1.0_f32, theme::white(0.15)), StrokeKind::Inside);
                cp.text(br.center() + vec2(0.0, -0.5), Align2::CENTER_CENTER, t, theme::semi(10.5), Color32::WHITE);
            }
        }
    }

    // border after thumbnail so it stays crisp on top
    let border = if hovered { theme::accent_a(0.80) } else { theme::border() };
    cp.rect_stroke(rect, CornerRadius::same(11), Stroke::new(1.0_f32, border), StrokeKind::Inside);
    if hovered {
        cp.rect_stroke(rect.expand(1.0), CornerRadius::same(12), Stroke::new(1.0_f32, theme::accent_a(0.45)), StrokeKind::Middle);
    }

    // caption
    let cap_x = rect.left() + 11.0;
    let title_font = theme::semi(12.5);
    let title = widgets::truncate(&cp, &item.title, title_font.clone(), rect.width() - 22.0 - 8.0 - 15.0);
    cp.text(pos2(cap_x, thumb.bottom() + 8.0), Align2::LEFT_TOP, title, title_font, theme::TEXT);
    let meta = widgets::truncate(&cp, &item.meta, theme::regular(11.0), rect.width() - 22.0 - 8.0 - 15.0);
    cp.text(pos2(cap_x, thumb.bottom() + 26.0), Align2::LEFT_TOP, meta, theme::regular(11.0), theme::TEXT3);
    icons::draw_centered(&cp, if is_video { "film" } else { "image" }, pos2(rect.right() - 11.0 - 7.5, thumb.bottom() + 23.0), 15.0, theme::TEXT3, None);

    // hover actions
    if hovered {
        let label = if is_video { "Open" } else { "Edit" };
        let primary_w = 9.0 + 13.0 + 5.0 + tw(&cp, label, theme::semi(11.5)) + 9.0;
        let sec = Rect::from_min_size(pos2(thumb.right() - 8.0 - 31.0, thumb.bottom() - 8.0 - 26.0), vec2(31.0, 26.0));
        let pri = Rect::from_min_size(pos2(sec.left() - 6.0 - primary_w, thumb.bottom() - 8.0 - 26.0), vec2(primary_w, 26.0));
        // primary
        widgets::glow(&cp, pri, 7, [0, 4], 10, theme::black(0.35));
        widgets::grad_rect(&cp, pri, 7.0, Color32::from_rgb(0x5e, 0xcb, 0xff), Color32::from_rgb(0x33, 0xad, 0xf2));
        let ink = Color32::from_rgb(0x04, 0x22, 0x2f);
        icons::draw_centered(&cp, if is_video { "play" } else { "pen" }, pos2(pri.left() + 9.0 + 6.5, pri.center().y), 13.0, ink, None);
        cp.text(pos2(pri.left() + 9.0 + 13.0 + 5.0, pri.center().y - 0.5), Align2::LEFT_CENTER, label, theme::semi(11.5), ink);
        // secondary
        cp.rect(sec, CornerRadius::same(7), Color32::from_rgba_unmultiplied(15, 16, 22, 218), Stroke::new(1.0_f32, theme::white(0.16)), StrokeKind::Inside);
        icons::draw_centered(&cp, if is_video { "folder" } else { "copy" }, sec.center(), 13.0, Color32::WHITE, None);
        return Some(CardHit { item: item_idx, rect, primary: pri, secondary: sec, primary_w });
    }
    let _ = scroll_v;
    let z = Rect::ZERO;
    Some(CardHit { item: item_idx, rect, primary: z, secondary: z, primary_w: 0.0 })
}

// ---------------------------------------------------------------------------
// Main UI
// ---------------------------------------------------------------------------

pub fn ui(
    ctx: &egui::Context,
    st: &mut HomeState,
    settings: &mut Settings,
    gallery: &Gallery,
    bg: &TextureHandle,
    paths: &Paths,
    toast: Option<&Toast>,
    hotkey_note: Option<&str>,
) -> HomeResult {
    let mut res = HomeResult::default();
    let mut pixels_per_point = ctx.pixels_per_point();
    let _ = &mut pixels_per_point;

    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
        let screen = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(screen, 0, theme::WIN);
        p.image(bg.id(), screen, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);

        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        widgets::resize_edges(ctx, maximized);
        let tb = widgets::titlebar(ui, "SnipRust", maximized, 7);
        if tb.minimize {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        if tb.maximize {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        if tb.close {
            res.actions.push(HomeAction::Exit);
        }

        // ----- input snapshot -----
        let (ptr, pressed, k1, k2, k3, k4, esc, scroll_delta) = ctx.input(|i| {
            (
                i.pointer.hover_pos(),
                i.pointer.primary_pressed(),
                i.key_pressed(Key::Num1),
                i.key_pressed(Key::Num2),
                i.key_pressed(Key::Num3),
                i.key_pressed(Key::Num4),
                i.key_pressed(Key::Escape),
                i.smooth_scroll_delta.y,
            )
        });
        let mut click: Option<Pos2> = if pressed { ctx.input(|i| i.pointer.interact_pos()) } else { None };
        let pointer_in = |r: Rect| -> bool { ptr.map(|m| r.contains(m)).unwrap_or(false) };
        let mut want_pointer = false;

        // ================= layout =================
        let left = screen.left() + 32.0;
        let right = screen.right() - 32.0;
        let content_w = (right - left).max(400.0);
        let head_top = screen.top() + 44.0 + 18.0;
        let head_h = 52.0;
        let mode_y = head_top + head_h + 16.0;
        let unit = (content_w - 12.0 * 4.0) / 5.6;
        let mode_w = unit;
        let rec_w = unit * 1.6;
        let mut mode_rects: [Rect; 4] = [Rect::ZERO; 4];
        let mut mx = left;
        for r in mode_rects.iter_mut() {
            *r = Rect::from_min_size(pos2(mx, mode_y), vec2(mode_w, 108.0));
            mx += mode_w + 12.0;
        }
        let rec_rect = Rect::from_min_size(pos2(mx, mode_y), vec2(rec_w, 108.0));
        let controls_y = mode_y + 108.0 + 14.0;
        let ctrl_h = 34.0f32;
        let ctrl = compute_layout(&p, screen, settings);

        // popover blocking
        let popup_rect = if st.delay_open {
            Some(ctrl.delay_pop)
        } else if st.tune_open {
            Some(ctrl.tune_pop)
        } else {
            None
        };

        // ================= page head =================
        p.text(pos2(left, head_top), Align2::LEFT_TOP, "Capture", theme::semi(24.0), theme::TEXT);
        p.text(
            pos2(left, head_top + 34.0),
            Align2::LEFT_TOP,
            "Snip anything on your screen — image or video.",
            theme::regular(13.0),
            theme::TEXT2,
        );
        {
            // kbd hint (right aligned, bottom of head)
            let k1w = widgets::kbd_size(&p, "Win").x;
            let k2w = widgets::kbd_size(&p, "Shift").x;
            let k3w = widgets::kbd_size(&p, "S").x;
            let plus_w = 10.0;
            let total = k1w + 7.0 + plus_w + 7.0 + k2w + 7.0 + plus_w + 7.0 + k3w;
            let mut x = right - total;
            let ky = head_top + head_h - 21.0;
            let cy = ky + 10.5;
            let r1 = widgets::kbd_at(&p, pos2(x, ky), "Win");
            x = r1.right() + 7.0;
            p.text(pos2(x + plus_w * 0.5, cy), Align2::CENTER_CENTER, "+", theme::regular(12.0), theme::TEXT3);
            x += plus_w + 7.0;
            let r2 = widgets::kbd_at(&p, pos2(x, ky), "Shift");
            x = r2.right() + 7.0;
            p.text(pos2(x + plus_w * 0.5, cy), Align2::CENTER_CENTER, "+", theme::regular(12.0), theme::TEXT3);
            x += plus_w + 7.0;
            let _ = widgets::kbd_at(&p, pos2(x, ky), "S");
        }

        // ================= capture cards =================
        let modes: [(CaptureMode, &str, &str, &str, &str); 4] = [
            (CaptureMode::Rect, "rect", "Rectangle", "Drag to snip a region", "1"),
            (CaptureMode::Free, "free", "Freeform", "Draw any shape", "2"),
            (CaptureMode::Window, "window", "Window", "Pick a single window", "3"),
            (CaptureMode::Full, "expand", "Full screen", "Every display at once", "4"),
        ];
        for (i, (m, icon, name, desc, key)) in modes.iter().enumerate() {
            let r = mode_rects[i];
            let active = st.mode == *m;
            let hov = pointer_in(r);
            draw_mode_card(&p, r, active, hov, icon, name, desc, key);
        }
        let rec_hov = pointer_in(rec_rect);
        draw_record_card(&p, rec_rect, rec_hov);

        // card clicks / keys
        if click.is_none() && popup_rect.is_none() {
            if k1 || k2 || k3 || k4 {
                let m = if k1 { CaptureMode::Rect } else if k2 { CaptureMode::Free } else if k3 { CaptureMode::Window } else { CaptureMode::Full };
                st.mode = m;
                settings.last_mode = m;
                res.actions.push(HomeAction::Start(m));
                res.settings_changed = true;
            }
        }
        if let Some(c) = click {
            if popup_rect.is_none() {
                let mut started = false;
                for (i, (m, _, _, _, _)) in modes.iter().enumerate() {
                    if mode_rects[i].contains(c) {
                        st.mode = *m;
                        settings.last_mode = *m;
                        res.settings_changed = true;
                        res.actions.push(HomeAction::Start(*m));
                        click = None;
                        started = true;
                        break;
                    }
                }
                if !started && rec_rect.contains(c) {
                    res.actions.push(HomeAction::Start(CaptureMode::Record));
                    click = None;
                }
            }
        }
        if pointer_in(rec_rect) || mode_rects.iter().any(|r| pointer_in(*r)) {
            want_pointer = true;
        }

        // ================= popover clicks =================
        let mut popup_clicked = false;
        if let Some(c) = click {
            if st.delay_open && ctrl.delay_pop.contains(c) {
                for (i, opt) in [0u32, 3, 5, 10].iter().enumerate() {
                    let ir = Rect::from_min_size(pos2(ctrl.delay_pop.left() + 5.0, ctrl.delay_pop.top() + 5.0 + i as f32 * 32.0), vec2(ctrl.delay_pop.width() - 10.0, 30.0));
                    if ir.contains(c) {
                        if settings.delay != *opt {
                            settings.delay = *opt;
                            res.settings_changed = true;
                        }
                        break;
                    }
                }
                st.delay_open = false;
                click = None;
                popup_clicked = true;
            } else if st.tune_open && ctrl.tune_pop.contains(c) {
                let tp = ctrl.tune_pop;
                // check rows
                for (i, which) in [0usize, 1, 2].iter().enumerate() {
                    let row = Rect::from_min_size(pos2(tp.left() + 6.0, tp.top() + 38.0 + i as f32 * 30.0), vec2(tp.width() - 12.0, 28.0));
                    if row.contains(c) {
                        match which {
                            0 => settings.open_editor = !settings.open_editor,
                            1 => settings.copy_after = !settings.copy_after,
                            _ => settings.save_after = !settings.save_after,
                        }
                        res.settings_changed = true;
                    }
                }
                // fps buttons
                let fps_x0 = tp.right() - 14.0 - (44.0 * 3.0 + 8.0);
                for (i, f) in [24u32, 30, 60].iter().enumerate() {
                    let br = Rect::from_min_size(pos2(fps_x0 + i as f32 * 48.0, tp.top() + 140.0), vec2(44.0, 26.0));
                    if br.contains(c) {
                        if settings.fps != *f {
                            settings.fps = *f;
                            res.settings_changed = true;
                        }
                    }
                }
                for (br, corner) in webcam_corner_buttons(tp) {
                    if br.contains(c) && settings.webcam_corner != corner {
                        settings.webcam_corner = corner;
                        res.settings_changed = true;
                    }
                }
                for (br, sz) in webcam_size_buttons(tp) {
                    if br.contains(c) && settings.webcam_size != sz {
                        settings.webcam_size = sz;
                        res.settings_changed = true;
                    }
                }
                click = None;
                popup_clicked = true;
            }
        }
        let _ = popup_clicked;

        // ================= controls =================
        let had_popup = st.delay_open || st.tune_open;
        if esc {
            st.delay_open = false;
            st.tune_open = false;
        }
        if let Some(c) = click {
            if ctrl.delay.contains(c) {
                st.delay_open = !st.delay_open;
                st.tune_open = false;
                click = None;
            } else if ctrl.mic.contains(c) {
                settings.mic = !settings.mic;
                res.settings_changed = true;
                st.delay_open = false;
                st.tune_open = false;
                click = None;
            } else if ctrl.sys.contains(c) {
                settings.system_audio = !settings.system_audio;
                res.settings_changed = true;
                st.delay_open = false;
                st.tune_open = false;
                click = None;
            } else if ctrl.webcam.contains(c) {
                settings.webcam = !settings.webcam;
                res.settings_changed = true;
                st.delay_open = false;
                st.tune_open = false;
                click = None;
            } else if ctrl.tune.contains(c) {
                st.tune_open = !st.tune_open;
                st.delay_open = false;
                click = None;
            } else if ctrl.folder.contains(c) {
                st.delay_open = false;
                st.tune_open = false;
                res.actions.push(HomeAction::OpenFolder);
                click = None;
            }
        }
        let pop_still_open = st.delay_open || st.tune_open;
        if click.is_some() && had_popup && pop_still_open && !popup_clicked_unused(popup_rect, ptr) {
            // Clicking anywhere else dismisses an open popover.
            st.delay_open = false;
            st.tune_open = false;
            click = None;
        } else if click.is_some() && (st.delay_open || st.tune_open) {
            // A click that opened a popover this frame or pressed inside it is fine.
        }

        // draw controls
        {
            let hov = pointer_in(ctrl.delay);
            if hov {
                want_pointer = true;
            }
            draw_pill(&p, ctrl.delay, hov, st.delay_open);
            let cy = ctrl.delay.center().y;
            let ix = ctrl.delay.left() + 11.0;
            icons::draw_centered(&p, "clock", pos2(ix + 8.0, cy), 16.0, theme::TEXT2, None);
            let lx = ix + 16.0 + 8.0;
            p.text(pos2(lx, cy), Align2::LEFT_CENTER, "Delay", theme::regular(12.5), theme::TEXT3);
            p.text(
                pos2(lx + ctrl.delay_w + 4.0, cy),
                Align2::LEFT_CENTER,
                delay_label(settings.delay),
                theme::semi(12.5),
                theme::TEXT,
            );
            icons::draw_centered(&p, "chev-down", pos2(ctrl.delay.right() - 11.0 - 7.0, cy), 14.0, theme::TEXT3, None);
        }
        {
            let items: [(Rect, &str, &str, bool); 3] = [
                (ctrl.mic, "Microphone", "mic", settings.mic),
                (ctrl.sys, "System audio", "speaker", settings.system_audio),
                (ctrl.webcam, "Webcam", "video", settings.webcam),
            ];
            for (r, label, icon, on) in items {
                let hov = pointer_in(r);
                if hov {
                    want_pointer = true;
                }
                draw_toggle(&p, r, label, icon, on, hov);
            }
        }
        {
            let hov = pointer_in(ctrl.tune);
            if hov {
                want_pointer = true;
            }
            let (fill, border, icol) = if st.tune_open {
                (theme::accent_a(0.12), theme::accent_a(0.40), theme::ACCENT)
            } else if hov {
                (Color32::from_rgb(0x31, 0x31, 0x3a), theme::border2(), theme::TEXT)
            } else {
                (theme::SURFACE, theme::border(), theme::TEXT2)
            };
            p.rect(ctrl.tune, CornerRadius::same(9), fill, Stroke::new(1.0_f32, border), StrokeKind::Inside);
            icons::draw_centered(&p, "tune", ctrl.tune.center(), 17.0, icol, None);
        }
        {
            let hov = pointer_in(ctrl.folder);
            if hov {
                want_pointer = true;
                p.rect(ctrl.folder, CornerRadius::same(9), theme::white(0.045), Stroke::new(1.0_f32, theme::border2()), StrokeKind::Inside);
            } else {
                p.rect(ctrl.folder, CornerRadius::same(9), Color32::TRANSPARENT, Stroke::new(1.0_f32, theme::border()), StrokeKind::Inside);
            }
            let cy = ctrl.folder.center().y;
            icons::draw_centered(&p, "folder", pos2(ctrl.folder.left() + 12.0 + 8.0, cy), 16.0, theme::TEXT2, None);
            p.text(pos2(ctrl.folder.left() + 12.0 + 16.0 + 7.0, cy), Align2::LEFT_CENTER, "Open snips folder", theme::regular(12.5), theme::TEXT2);
        }

        // ================= gallery head =================
        let seg_h = 30.0;
        let ghead_cy = controls_y + ctrl_h + 20.0 + seg_h * 0.5;
        let ghead_top = ghead_cy - seg_h * 0.5;
        let h2_font = theme::semi(15.0);
        p.text(pos2(left, ghead_cy), Align2::LEFT_CENTER, "Recent snips", h2_font.clone(), theme::TEXT);
        let h2w = tw(&p, "Recent snips", h2_font);

        // filter
        let filtered: Vec<usize> = gallery
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| match st.seg {
                1 => it.kind == SnipKind::Screenshot,
                2 => it.kind == SnipKind::Recording,
                _ => true,
            })
            .map(|(i, _)| i)
            .collect();

        // count pill
        {
            let cnt = filtered.len().to_string();
            let cw = tw(&p, &cnt, theme::semi(10.5)) + 14.0;
            let cr = Rect::from_min_size(pos2(left + h2w + 9.0, ghead_cy - 9.0), vec2(cw, 18.0));
            p.rect(cr, CornerRadius::same(9), theme::SURFACE, Stroke::new(1.0_f32, theme::border()), StrokeKind::Inside);
            p.text(cr.center() + vec2(0.0, -0.5), Align2::CENTER_CENTER, cnt, theme::semi(10.5), theme::TEXT2);
        }

        // segmented control
        let seg_labels = ["All", "Screenshots", "Recordings"];
        let seg_font = theme::semi(12.0);
        let seg_ws: Vec<f32> = seg_labels.iter().map(|l| tw(&p, l, seg_font.clone()) + 24.0).collect();
        let seg_total: f32 = seg_ws.iter().sum::<f32>() + 2.0 * 2.0 + 6.0;
        let seg_rect = Rect::from_min_size(pos2(right - seg_total, ghead_top), vec2(seg_total, seg_h));
        p.rect(seg_rect, CornerRadius::same(9), theme::SURFACE, Stroke::new(1.0_f32, theme::border()), StrokeKind::Inside);
        {
            let mut sx = seg_rect.left() + 3.0;
            for (i, l) in seg_labels.iter().enumerate() {
                let r = Rect::from_min_size(pos2(sx, seg_rect.top() + 3.0), vec2(seg_ws[i], 24.0));
                let on = st.seg == i;
                let hov = pointer_in(r);
                if on {
                    widgets::glow(&p, r, 6, [0, 1], 3, theme::black(0.35));
                    p.rect(r, CornerRadius::same(6), theme::SURFACE2, Stroke::NONE, StrokeKind::Inside);
                    p.text(r.center() + vec2(0.0, -0.5), Align2::CENTER_CENTER, *l, seg_font.clone(), theme::TEXT);
                } else {
                    if hov {
                        p.rect(r, CornerRadius::same(6), theme::white(0.04), Stroke::NONE, StrokeKind::Inside);
                        want_pointer = true;
                    }
                    p.text(
                        r.center() + vec2(0.0, -0.5),
                        Align2::CENTER_CENTER,
                        *l,
                        seg_font.clone(),
                        if hov { theme::TEXT } else { theme::TEXT2 },
                    );
                }
                if let Some(c) = click {
                    if r.contains(c) {
                        if st.seg != i {
                            st.seg = i;
                            st.scroll = 0.0;
                        }
                        click = None;
                    }
                }
                sx += seg_ws[i] + 2.0;
            }
        }

        // ================= gallery grid =================
        let grid_top = ghead_top + seg_h + 11.0;
        let status_h = 34.0;
        let status_top = screen.bottom() - status_h;
        let clip = Rect::from_min_max(pos2(screen.left(), grid_top), pos2(screen.right(), status_top));
        let view_h = (clip.height()).max(1.0);
        let cols = 3usize;
        let card_w = ((content_w - GAP * 2.0) / 3.0).floor();
        let rows = (filtered.len() + cols - 1) / cols;
        let content_h = if rows == 0 { 0.0 } else { rows as f32 * CARD_H + (rows - 1) as f32 * GAP };
        let max_scroll = (content_h - view_h + 4.0).max(0.0);

        // wheel scrolling
        if pointer_in(clip) && scroll_delta.abs() > 0.01 {
            st.scroll = (st.scroll - scroll_delta).clamp(0.0, max_scroll);
        }
        if st.scroll > max_scroll {
            st.scroll = max_scroll;
        }

        let mut hits: Vec<CardHit> = Vec::new();
        if filtered.is_empty() {
            // empty state
            let cx = screen.center().x;
            let ey = clip.top() + (clip.height().min(340.0)) * 0.42;
            let tile = Rect::from_center_size(pos2(cx, ey - 16.0), vec2(56.0, 56.0));
            p.rect(tile, CornerRadius::same(16), theme::white(0.04), Stroke::new(1.0_f32, theme::border()), StrokeKind::Inside);
            let icon = match st.seg {
                1 => "image",
                2 => "film",
                _ => "rect",
            };
            icons::draw_centered(&p, icon, tile.center(), 26.0, theme::TEXT3, None);
            let (title, sub) = match st.seg {
                1 => ("No screenshots yet", "Pick a capture mode above — snips you save show up here."),
                2 => ("No recordings yet", "Hit Record video, select a region and your clips will land here."),
                _ => ("No snips yet", "Press Win+Shift+S or pick a capture mode above — your snips appear here."),
            };
            p.text(pos2(cx, ey + 26.0), Align2::CENTER_CENTER, title, theme::semi(15.0), theme::TEXT);
            p.text(pos2(cx, ey + 48.0), Align2::CENTER_CENTER, sub, theme::regular(12.0), theme::TEXT3);
        } else {
            let cp = p.with_clip_rect(clip);
            for (n, &item_idx) in filtered.iter().enumerate() {
                let row = n / cols;
                let col = n % cols;
                let x = left + col as f32 * (card_w + GAP);
                let y = grid_top + row as f32 * (CARD_H + GAP) - st.scroll;
                let rect = Rect::from_min_size(pos2(x, y), vec2(card_w, CARD_H));
                if rect.bottom() < clip.top() - 24.0 || rect.top() > clip.bottom() + 24.0 {
                    continue;
                }
                let item = &gallery.items[item_idx];
                let hov = ptr.map(|m| rect.contains(m)).unwrap_or(false) && clip.contains(ptr.unwrap_or(Pos2::ZERO));
                if let Some(hit) = draw_card(&cp, rect, item, item_idx, hov, clip, st.scroll) {
                    hits.push(hit);
                }
            }
        }

        // scrollbar
        if max_scroll > 0.5 {
            let track = Rect::from_min_max(pos2(screen.right() - 11.0, grid_top + 2.0), pos2(screen.right() - 7.0, status_top - 4.0));
            let th = ((view_h / content_h) * track.height()).clamp(36.0, track.height());
            let ty = track.top() + (st.scroll / max_scroll) * (track.height() - th);
            p.rect_filled(track, CornerRadius::same(2), theme::white(0.04));
            p.rect_filled(Rect::from_min_size(pos2(track.left(), ty), vec2(4.0, th)), CornerRadius::same(2), theme::white(0.18));
        }

        // gallery clicks
        if let Some(c) = click {
            if !clip.contains(c) {
                // Click below/outside the grid: dismiss popovers later, ignore.
            } else {
                for h in &hits {
                    if h.rect.contains(c) {
                        if h.primary_w > 0.0 && gallery.items[h.item].thumb.is_some() {
                            if h.primary.contains(c) {
                                if gallery.items[h.item].kind == SnipKind::Recording {
                                    res.actions.push(HomeAction::OpenItem(h.item));
                                } else {
                                    res.actions.push(HomeAction::Edit(h.item));
                                }
                                click = None;
                                break;
                            }
                            if h.secondary.contains(c) {
                                if gallery.items[h.item].kind == SnipKind::Recording {
                                    res.actions.push(HomeAction::RevealItem(h.item));
                                } else {
                                    res.actions.push(HomeAction::CopyItem(h.item));
                                }
                                click = None;
                                break;
                            }
                        }
                        if gallery.items[h.item].kind == SnipKind::Recording {
                            res.actions.push(HomeAction::OpenItem(h.item));
                        } else {
                            res.actions.push(HomeAction::Edit(h.item));
                        }
                        click = None;
                        break;
                    }
                }
            }
        }

        // hover pointer for cards & hover tracking
        if clip.contains(ptr.unwrap_or(Pos2::ZERO)) {
            if hits.iter().any(|h| h.rect.contains(ptr.unwrap_or(Pos2::ZERO))) {
                want_pointer = true;
            }
        }
        let _ = click;

        // ================= status bar =================
        {
            let cy = status_top + status_h * 0.5;
            p.line_segment([pos2(screen.left(), status_top + 0.5), pos2(screen.right(), status_top + 0.5)], Stroke::new(1.0_f32, theme::border()));
            icons::draw_centered(&p, "folder", pos2(left + 7.0, cy), 14.0, theme::TEXT3, None);
            p.text(pos2(left + 14.0 + 6.0, cy), Align2::LEFT_CENTER, "Saved to Pictures › SnipRust", theme::regular(11.5), theme::TEXT3);
            let total = gallery.items.len();
            let right_text = format!("{} {} · {}", total, if total == 1 { "snip" } else { "snips" }, crate::config::human_size(gallery.total_bytes));
            p.text(pos2(right, cy), Align2::RIGHT_CENTER, right_text, theme::regular(11.5), theme::TEXT3);
        }

        // ================= popovers (on top) =================
        if st.delay_open {
            let pop = ctrl.delay_pop;
            popover_frame(&p, pop);
            for (i, (opt, label)) in [(0u32, "No delay"), (3, "3 seconds"), (5, "5 seconds"), (10, "10 seconds")].iter().enumerate() {
                let ir = Rect::from_min_size(pos2(pop.left() + 5.0, pop.top() + 5.0 + i as f32 * 32.0), vec2(pop.width() - 10.0, 30.0));
                let active = settings.delay == *opt;
                let hov = pointer_in(ir);
                if hov {
                    want_pointer = true;
                    p.rect(ir, CornerRadius::same(8), theme::white(0.06), Stroke::NONE, StrokeKind::Inside);
                }
                let col = if active { theme::ACCENT } else { if hov { theme::TEXT } else { theme::TEXT2 } };
                p.text(pos2(ir.left() + 10.0, ir.center().y), Align2::LEFT_CENTER, *label, if active { theme::semi(12.0) } else { theme::regular(12.0) }, col);
                if active {
                    icons::draw_centered(&p, "check", pos2(ir.right() - 16.0, ir.center().y), 14.0, theme::ACCENT, None);
                }
            }
        }
        if st.tune_open {
            let pop = ctrl.tune_pop;
            popover_frame(&p, pop);
            p.text(pos2(pop.left() + 14.0, pop.top() + 13.0), Align2::LEFT_TOP, "Capture options", theme::semi(12.0), theme::TEXT);
            let rows: [(&str, bool); 3] = [
                ("Open in editor after capture", settings.open_editor),
                ("Copy to clipboard after capture", settings.copy_after),
                ("Save file automatically", settings.save_after),
            ];
            for (i, (label, on)) in rows.iter().enumerate() {
                let row = Rect::from_min_size(pos2(pop.left() + 6.0, pop.top() + 38.0 + i as f32 * 30.0), vec2(pop.width() - 12.0, 28.0));
                let hov = pointer_in(row);
                if hov {
                    want_pointer = true;
                    p.rect(row, CornerRadius::same(8), theme::white(0.05), Stroke::NONE, StrokeKind::Inside);
                }
                draw_checkbox(&p, pos2(row.left() + 18.0, row.center().y), *on, hov);
                p.text(pos2(row.left() + 18.0 + 8.0 + 9.0, row.center().y), Align2::LEFT_CENTER, *label, theme::regular(12.5), if hov { theme::TEXT } else { theme::TEXT2 });
            }
            // divider
            let d1 = pop.top() + 134.0;
            p.line_segment([pos2(pop.left() + 14.0, d1), pos2(pop.right() - 14.0, d1)], Stroke::new(1.0_f32, theme::white(0.08)));
            p.text(pos2(pop.left() + 14.0, pop.top() + 148.0), Align2::LEFT_CENTER, "Recording frame rate", theme::regular(12.0), theme::TEXT2);
            let fps_x0 = pop.right() - 14.0 - (44.0 * 3.0 + 8.0);
            for (i, f) in [24u32, 30, 60].iter().enumerate() {
                let br = Rect::from_min_size(pos2(fps_x0 + i as f32 * 48.0, pop.top() + 140.0), vec2(44.0, 26.0));
                let active = settings.fps == *f;
                let hov = pointer_in(br);
                if hov {
                    want_pointer = true;
                }
                let (fill, border, col) = if active {
                    (theme::accent_a(0.16), theme::accent_a(0.45), theme::ACCENT)
                } else if hov {
                    (theme::white(0.07), theme::white(0.16), theme::TEXT)
                } else {
                    (theme::white(0.04), theme::border(), theme::TEXT2)
                };
                p.rect(br, CornerRadius::same(7), fill, Stroke::new(1.0_f32, border), StrokeKind::Inside);
                p.text(br.center() + vec2(0.0, -0.5), Align2::CENTER_CENTER, format!("{f}"), theme::semi(11.5), col);
            }
            let d2 = pop.top() + 176.0;
            p.line_segment([pos2(pop.left() + 14.0, d2), pos2(pop.right() - 14.0, d2)], Stroke::new(1.0_f32, theme::white(0.08)));

            // Webcam overlay: corner placement and bubble size.
            p.text(pos2(pop.left() + 14.0, pop.top() + 189.0), Align2::LEFT_TOP, "Webcam bubble", theme::semi(12.0), theme::TEXT);
            p.text(pos2(pop.left() + 14.0, pop.top() + 228.0), Align2::LEFT_CENTER, "Corner", theme::regular(12.0), theme::TEXT2);
            for (br, corner) in webcam_corner_buttons(pop) {
                let active = settings.webcam_corner == corner;
                let hov = pointer_in(br);
                if hov {
                    want_pointer = true;
                }
                let (fill, border, col) = if active {
                    (theme::accent_a(0.16), theme::accent_a(0.45), theme::ACCENT)
                } else if hov {
                    (theme::white(0.07), theme::white(0.16), theme::TEXT)
                } else {
                    (theme::white(0.04), theme::border(), theme::TEXT2)
                };
                p.rect(br, CornerRadius::same(7), fill, Stroke::new(1.0_f32, border), StrokeKind::Inside);
                p.text(br.center() + vec2(0.0, -0.5), Align2::CENTER_CENTER, corner_label(corner), theme::semi(10.5), col);
            }
            p.text(pos2(pop.left() + 14.0, pop.top() + 269.0), Align2::LEFT_CENTER, "Size", theme::regular(12.0), theme::TEXT2);
            for (br, size) in webcam_size_buttons(pop) {
                let active = settings.webcam_size == size;
                let hov = pointer_in(br);
                if hov {
                    want_pointer = true;
                }
                let (fill, border, col) = if active {
                    (theme::accent_a(0.16), theme::accent_a(0.45), theme::ACCENT)
                } else if hov {
                    (theme::white(0.07), theme::white(0.16), theme::TEXT)
                } else {
                    (theme::white(0.04), theme::border(), theme::TEXT2)
                };
                p.rect(br, CornerRadius::same(7), fill, Stroke::new(1.0_f32, border), StrokeKind::Inside);
                p.text(br.center() + vec2(0.0, -0.5), Align2::CENTER_CENTER, size.label(), theme::semi(10.5), col);
            }
            if !settings.webcam {
                let hint = widgets::truncate(&p, "Turn on Webcam to use the overlay", theme::regular(10.5), pop.width() - 28.0);
                p.text(pos2(pop.left() + 14.0, pop.top() + 286.0), Align2::LEFT_TOP, hint, theme::regular(10.5), theme::TEXT3);
            }

            let d3 = pop.top() + 301.0;
            p.line_segment([pos2(pop.left() + 14.0, d3), pos2(pop.right() - 14.0, d3)], Stroke::new(1.0_f32, theme::white(0.08)));
            let mut hy = d3 + 7.0;
            for line in ["Win + Shift + S  -  Snip", "Ctrl + Alt + S  -  Snip", "Ctrl + Alt + R  -  Record"] {
                p.text(pos2(pop.left() + 14.0, hy), Align2::LEFT_TOP, line, theme::regular(11.0), theme::TEXT3);
                hy += 15.0;
            }
            if let Some(note) = hotkey_note {
                let t = widgets::truncate(&p, note, theme::regular(10.5), pop.width() - 28.0);
                p.text(pos2(pop.left() + 14.0, hy + 2.0), Align2::LEFT_TOP, t, theme::regular(10.5), Color32::from_rgb(0xff, 0xb3, 0x6b));
            }
        }

        // ================= toast =================
        if let Some(t) = toast {
            if t.at.elapsed().as_secs_f32() < 3.2 {
                let msg_font = theme::semi(12.0);
                let w = tw(&p, &t.msg, msg_font.clone()) + 48.0;
                let tr = Rect::from_min_size(pos2((screen.center().x - w * 0.5).round(), status_top - 44.0), vec2(w, 32.0));
                widgets::glow(&p, tr, 16, [0, 8], 22, theme::black(0.5));
                p.rect(tr, CornerRadius::same(16), Color32::from_rgba_unmultiplied(28, 29, 35, 250), Stroke::new(1.0_f32, theme::border2()), StrokeKind::Inside);
                icons::draw_centered(&p, if t.ok { "check" } else { "x" }, pos2(tr.left() + 21.0, tr.center().y), 14.0, if t.ok { theme::GREEN } else { theme::RED }, None);
                p.text(pos2(tr.left() + 34.0, tr.center().y - 0.5), Align2::LEFT_CENTER, &t.msg, msg_font, theme::TEXT);
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }

        if want_pointer && ctx.input(|i| i.pointer.any_down() || i.pointer.hover_pos().is_some()) {
            if let Some(m) = ptr {
                let hovering_titlebar = m.y < screen.top() + 44.0;
                if !hovering_titlebar && !widgets_pointer_suppressed(m, screen) {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
            }
        }
    });

    // sort gallery stays stable; nothing else to do here
    let _ = paths;
    res
}

fn popup_clicked_unused(_r: Option<Rect>, _ptr: Option<Pos2>) -> bool {
    false
}

/// Titlebar caption buttons are handled by `widgets::titlebar`, which sets its
/// own cursor; avoid overriding it with a pointer cursor from our hit helpers.
fn widgets_pointer_suppressed(m: Pos2, screen: Rect) -> bool {
    m.y < screen.top() + 44.0 && m.x > screen.right() - 140.0
}

// keep the platform import used even if the gallery is empty
#[allow(dead_code)]
fn _unused() {
    let _ = platform::known_folder_pictures;
}
