//! SnipRust - native Windows snipping + screen recording app.
//! Entry point and application controller: root window, capture countdown,
//! overlay / editor / recording viewports, tray icon and global hotkeys.

#![allow(dead_code)]

mod capture;
mod config;
mod editor;
mod export;
mod gallery;
mod home;
mod hud;
mod icon_data;
mod icons;
mod ocr;
mod overlay;
mod platform;
mod recorder;
mod theme;
mod webcam;
mod widgets;

use crate::capture::MonitorInfo;
use crate::config::{CaptureMode, Paths, Settings};
use crate::editor::EditorState;
use crate::gallery::Gallery;
use crate::hud::HudInfo;
use crate::overlay::{OverlayKind, OverlayOutcome, OverlayState};
use crate::recorder::{RecorderHandle, RecordingSpec, WebcamSpec};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, ColorImage, CornerRadius, CursorIcon, LayerId, Order, Rect, Stroke, StrokeKind,
    TextureHandle, TextureOptions, ViewportBuilder, ViewportCommand, ViewportId,
};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use image::RgbaImage;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const CD_TITLE: &str = "SnipRust Countdown";
const EDIT_TITLE: &str = "SnipRust — Edit snip";
const CD_W: f32 = 320.0;
const CD_H: f32 = 86.0;

fn countdown_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("sniprust-countdown")
}

fn editor_viewport_id(id: u64) -> ViewportId {
    ViewportId::from_hash_of(("sniprust-editor", id))
}

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
    t.push('…');
    t
}

// ---------------------------------------------------------------------------
// Countdown state & UI
// ---------------------------------------------------------------------------

struct CountdownState {
    mode: CaptureMode,
    mon: MonitorInfo,
    delay: f32,
    started: Instant,
    ready_at: Instant,
    /// Set once the countdown window has been closed; the capture happens at
    /// this instant so the countdown pill never ends up inside the screenshot.
    capture_at: Option<Instant>,
    hidden_style_done: bool,
}

impl CountdownState {
    fn new(mode: CaptureMode, mon: MonitorInfo, delay_secs: u32) -> Self {
        let warm = if mode == CaptureMode::Record {
            0.38
        } else if delay_secs == 0 {
            0.45
        } else {
            0.20
        };
        let now = Instant::now();
        Self {
            mode,
            mon,
            delay: delay_secs as f32,
            started: now,
            ready_at: now + Duration::from_secs_f64(delay_secs as f64 + warm),
            capture_at: None,
            hidden_style_done: false,
        }
    }
    fn total(&self) -> f32 {
        (self.delay + 0.0).max(0.01)
    }
    fn progress(&self, now: Instant) -> f32 {
        let total = self.ready_at.saturating_duration_since(self.started).as_secs_f32().max(0.01);
        let e = now.saturating_duration_since(self.started).as_secs_f32();
        (e / total).clamp(0.0, 1.0)
    }
}

fn countdown_builder(st: &CountdownState) -> ViewportBuilder {
    let mon = &st.mon;
    let s = mon.scale.max(0.25);
    let mx = mon.x as f32 / s;
    let my = mon.y as f32 / s;
    let mw = mon.w as f32 / s;
    let pos = [mx + (mw - CD_W).max(0.0) * 0.5, my + 22.0];
    ViewportBuilder::default()
        .with_title(CD_TITLE)
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
        .with_position(pos)
        .with_inner_size([CD_W, CD_H])
        .with_min_inner_size([CD_W, CD_H])
        .with_max_inner_size([CD_W, CD_H])
        .with_active(false)
}

/// Returns true when the user clicked the cancel button.
fn countdown_ui(ctx: &egui::Context, st: &CountdownState) -> bool {
    ctx.request_repaint();
    let screen = ctx.screen_rect();
    let p = ctx.layer_painter(LayerId::new(Order::Foreground, egui::Id::new("sr-countdown")));
    let pill = Rect::from_min_size(pos2(screen.left() + 16.0, screen.top() + 16.0), vec2(CD_W - 32.0, 54.0));
    let cy = pill.center().y - 2.0;
    let ptr = ctx.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
    let pressed = ctx.input(|i| i.pointer.primary_pressed());
    let time = st.started.elapsed().as_secs_f32();
    let delay_phase = st.delay > 0.0 && time < st.delay;

    widgets::glow(&p, pill, 27, [0, 12], 24, theme::black(0.64));
    p.rect(
        pill,
        CornerRadius::same(27),
        Color32::from_rgba_unmultiplied(20, 21, 27, 248),
        Stroke::new(1.0_f32, theme::white(0.14)),
        StrokeKind::Inside,
    );

    let ic = pos2(pill.left() + 27.0, cy);
    icons::draw_centered(&p, "clock", ic, 17.0, theme::ACCENT, None);

    let label = match st.mode {
        CaptureMode::Record => "Choose recording area…".to_string(),
        _ => {
            if delay_phase {
                let rem = (st.delay - time).ceil().max(1.0) as i32;
                format!("Snip in {rem}s")
            } else if st.delay <= 0.0 {
                "Capturing…".to_string()
            } else {
                "Get ready…".to_string()
            }
        }
    };
    p.text(pos2(pill.left() + 46.0, cy - 0.5), Align2::LEFT_CENTER, label, theme::semi(13.5), Color32::WHITE);

    let track = Rect::from_min_max(pos2(pill.left() + 20.0, pill.bottom() - 11.0), pos2(pill.right() - 20.0, pill.bottom() - 9.0));
    p.rect_filled(track, CornerRadius::same(1), theme::white(0.08));
    let prog = if st.mode == CaptureMode::Record {
        let t = (time * 0.9).fract();
        let w = track.width() * 0.28;
        let x = track.left() + (track.width() - w) * t;
        Rect::from_min_max(pos2(x, track.top()), pos2(x + w, track.bottom()))
    } else {
        let w = (track.width() * st.progress(Instant::now())).max(2.0);
        Rect::from_min_max(track.min, pos2(track.left() + w, track.bottom()))
    };
    p.rect_filled(prog, CornerRadius::same(1), theme::ACCENT);

    let xc = pos2(pill.right() - 10.0 - 14.0, cy);
    let xr = Rect::from_center_size(xc, vec2(28.0, 28.0));
    let xh = ptr.map(|m| xr.contains(m)).unwrap_or(false);
    if xh {
        p.circle_filled(xc, 14.0, theme::white(0.09));
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
    icons::draw_centered(&p, "x", xc, 15.0, if xh { Color32::WHITE } else { theme::TEXT2 }, None);

    if pressed {
        if let Some(m) = ptr {
            if xr.contains(m) {
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Phase state
// ---------------------------------------------------------------------------

struct RecordingState {
    handle: RecorderHandle,
    mon: MonitorInfo,
    /// Physical screen rectangle (virtual-screen coordinates), even sized.
    region: (i32, i32, u32, u32),
    poster: PathBuf,
    stem: String,
    fps: u32,
    mic_on: bool,
    sys_on: bool,
    started: Instant,
    toast_hidden: bool,
    toast_shown: bool,
    /// Bitmask of HUD windows that already received their one-time native setup.
    hud_ready: u8,
    ending: bool,
}

enum Phase {
    Idle,
    Countdown(CountdownState),
    Overlay(OverlayState),
    Editor(EditorState),
    Recording(RecordingState),
}

#[derive(Clone, Copy)]
enum HotkeyAction {
    Snip,
    Record,
}

struct Hotkeys {
    _manager: Option<GlobalHotKeyManager>,
    map: Vec<(u32, HotkeyAction)>,
}

impl Hotkeys {
    fn setup() -> (Self, Option<String>) {
        let mut failures: Vec<&'static str> = Vec::new();
        let manager = match GlobalHotKeyManager::new() {
            Ok(m) => Some(m),
            Err(_) => None,
        };
        let mut map = Vec::new();
        if let Some(m) = &manager {
            let wanted: [(&'static str, Modifiers, Code, HotkeyAction); 3] = [
                ("Win + Shift + S", Modifiers::META | Modifiers::SHIFT, Code::KeyS, HotkeyAction::Snip),
                ("Ctrl + Alt + S", Modifiers::CONTROL | Modifiers::ALT, Code::KeyS, HotkeyAction::Snip),
                ("Ctrl + Alt + R", Modifiers::CONTROL | Modifiers::ALT, Code::KeyR, HotkeyAction::Record),
            ];
            for (label, mods, code, action) in wanted {
                let hk = HotKey::new(Some(mods), code);
                match m.register(hk) {
                    Ok(()) => map.push((hk.id(), action)),
                    Err(_) => failures.push(label),
                }
            }
        } else {
            failures.push("global hotkeys");
        }
        let note = if failures.is_empty() {
            None
        } else {
            Some(format!("Already in use: {}", failures.join(", ")))
        };
        (Self { _manager: manager, map }, note)
    }
    fn action_for(&self, id: u32) -> Option<HotkeyAction> {
        self.map.iter().find(|(hid, _)| *hid == id).map(|(_, a)| *a)
    }
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

struct SnipRustApp {
    paths: Paths,
    settings: Settings,
    bg: TextureHandle,
    gallery: Gallery,
    home: home::HomeState,
    toast: Option<home::Toast>,
    hotkey_note: Option<String>,
    phase: Phase,
    root_visible: bool,
    parked: Option<platform::ParkedWindow>,
    root_styled: bool,
    exiting: bool,
    exit_requested: bool,
    next_id: u64,
    editor_styled_id: Option<u64>,
    /// Keep re-centering the freshly created editor window briefly: winit's own
    /// default placement can land after our first measurement.
    editor_fit_until: Option<Instant>,
    editor_presaved: bool,
    trays: Vec<TrayIcon>,
    hotkeys: Hotkeys,
}

impl SnipRustApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        theme::install(ctx);
        theme::setup_style(ctx);
        let paths = Paths::resolve();
        let settings = Settings::load(&paths.settings_file());
        let mode = if settings.last_mode == CaptureMode::Record {
            CaptureMode::Rect
        } else {
            settings.last_mode
        };
        let bg = theme::make_bg_texture(ctx);
        let gallery = gallery::scan(ctx, &paths);
        let (hotkeys, hotkey_note) = Hotkeys::setup();
        let tray = build_tray();
        let mut trays = Vec::new();
        if let Some(t) = tray {
            trays.push(t);
        }
        Self {
            paths,
            settings,
            bg,
            gallery,
            home: home::HomeState::new(mode),
            toast: None,
            hotkey_note,
            phase: Phase::Idle,
            root_visible: true,
            parked: None,
            root_styled: false,
            exiting: false,
            exit_requested: false,
            next_id: 1,
            editor_styled_id: None,
            editor_fit_until: None,
            editor_presaved: false,
            trays,
            hotkeys,
        }
    }

    fn fresh_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        id
    }

    fn set_toast(&mut self, msg: impl Into<String>, ok: bool) {
        self.toast = Some(home::Toast { msg: shorten(&msg.into(), 76), at: Instant::now(), ok });
    }

    fn refresh_gallery(&mut self, ctx: &egui::Context) {
        self.gallery = gallery::scan(ctx, &self.paths);
    }

    fn hide_root(&mut self, ctx: &egui::Context) {
        if self.root_visible {
            self.root_visible = false;
            // Park the window off-screen instead of hiding it: the event loop
            // needs at least one mapped window to keep calling `update`.
            self.parked = platform::park_window("SnipRust");
            if self.parked.is_none() {
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            }
        }
    }

    fn reveal_root(&mut self, ctx: &egui::Context) {
        if !self.root_visible {
            self.root_visible = true;
            platform::unpark_window("SnipRust", self.parked.take());
        }
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn save_settings(&self) {
        self.settings.save(&self.paths.settings_file());
    }

    // -----------------------------------------------------------------------
    // Capture start / countdown
    // -----------------------------------------------------------------------

    fn begin_capture(&mut self, ctx: &egui::Context, mode: CaptureMode) {
        if !matches!(self.phase, Phase::Idle) || self.exiting {
            return;
        }
        self.hide_root(ctx);
        self.home.delay_open = false;
        self.home.tune_open = false;
        self.toast = None;
        let (px, py) = platform::cursor_pos();
        let mon = if mode == CaptureMode::Full {
            capture::primary_monitor()
        } else {
            capture::monitor_at(px, py)
        };
        let delay = if mode == CaptureMode::Record { 0 } else { self.settings.delay };
        let cd = CountdownState::new(mode, mon, delay);
        self.phase = Phase::Countdown(cd);
        ctx.request_repaint();
    }

    fn process_countdown(&mut self, ctx: &egui::Context, mut cd: CountdownState) {
        let now = Instant::now();
        if let Some(cap_at) = cd.capture_at {
            if now >= cap_at {
                self.finish_countdown(ctx, cd);
            } else {
                self.phase = Phase::Countdown(cd);
                ctx.request_repaint_after(Duration::from_millis(8));
            }
            return;
        }
        let vb = countdown_builder(&cd);
        let mut cancelled = false;
        ctx.show_viewport_immediate(countdown_viewport_id(), vb, |child_ctx, _| {
            cancelled = countdown_ui(child_ctx, &cd);
        });
        if !cd.hidden_style_done && platform::prepare_hud_window(CD_TITLE) {
            cd.hidden_style_done = true;
        }

        let root_esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if cancelled || root_esc {
            ctx.send_viewport_cmd_to(countdown_viewport_id(), ViewportCommand::Close);
            self.phase = Phase::Idle;
            self.reveal_root(ctx);
            return;
        }
        if now >= cd.ready_at {
            // Hide the pill synchronously first so it is already gone from the
            // composited desktop when the screenshot is taken a moment later.
            platform::hide_window(CD_TITLE);
            ctx.send_viewport_cmd_to(countdown_viewport_id(), ViewportCommand::Close);
            cd.capture_at = Some(now + Duration::from_millis(140));
            self.phase = Phase::Countdown(cd);
            ctx.request_repaint_after(Duration::from_millis(8));
            return;
        }
        self.phase = Phase::Countdown(cd);
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    fn finish_countdown(&mut self, ctx: &egui::Context, cd: CountdownState) {
        // Belt and braces: if the countdown pill is somehow still mapped, hide
        // it and give the compositor a beat to drop it before grabbing pixels.
        if platform::hide_window(CD_TITLE) {
            std::thread::sleep(Duration::from_millis(90));
        }
        match cd.mode {
            CaptureMode::Record => match self.make_overlay(ctx, OverlayKind::Record, cd.mon) {
                Ok(ov) => {
                    self.phase = Phase::Overlay(ov);
                    ctx.request_repaint();
                }
                Err(e) => self.capture_failed(ctx, e),
            },
            CaptureMode::Full => match capture::capture_all() {
                Ok(img) => self.deliver_screenshot(ctx, img, false),
                Err(e) => self.capture_failed(ctx, e),
            },
            other => {
                let kind = match other {
                    CaptureMode::Rect => OverlayKind::Snip,
                    CaptureMode::Free => OverlayKind::Free,
                    CaptureMode::Window => OverlayKind::Window,
                    _ => OverlayKind::Snip,
                };
                match self.make_overlay(ctx, kind, cd.mon) {
                    Ok(ov) => {
                        self.phase = Phase::Overlay(ov);
                        ctx.request_repaint();
                    }
                    Err(e) => self.capture_failed(ctx, e),
                }
            }
        }
    }

    fn capture_failed(&mut self, ctx: &egui::Context, err: String) {
        self.phase = Phase::Idle;
        self.reveal_root(ctx);
        self.set_toast(format!("Could not capture the screen: {err}"), false);
    }

    fn make_overlay(&mut self, ctx: &egui::Context, kind: OverlayKind, mon: MonitorInfo) -> Result<OverlayState, String> {
        let image = capture::capture_monitor(&mon)?;
        let (w, h) = (image.width() as usize, image.height() as usize);
        let color = ColorImage::from_rgba_unmultiplied([w, h], image.as_raw());
        let tex = ctx.load_texture(format!("sr-overlay-{}", self.fresh_id()), color, TextureOptions::LINEAR);
        Ok(OverlayState::new(kind, mon, Arc::new(image), tex, true))
    }

    fn process_overlay(&mut self, ctx: &egui::Context, mut ov: OverlayState) {
        let mut outcome: Option<OverlayOutcome> = None;
        ctx.show_viewport_immediate(overlay::overlay_viewport_id(), ov.builder(), |child_ctx, _| {
            outcome = overlay::ui(child_ctx, &mut ov);
        });
        // Make sure the overlay window gets keyboard focus once it exists.
        if let Some(out) = outcome {
            ctx.send_viewport_cmd_to(overlay::overlay_viewport_id(), ViewportCommand::Close);

            match out {
                OverlayOutcome::Cancel => {
                    self.phase = Phase::Idle;
                    self.reveal_root(ctx);
                }
                OverlayOutcome::Accept { rect, save, freeform } => {
                    let cropped = match freeform {
                        Some(poly) => capture::crop_freeform(&ov.image, rect, &poly),
                        None => capture::crop_rect(&ov.image, rect.0, rect.1, rect.2, rect.3),
                    };
                    match cropped {
                        Ok(img) => self.deliver_screenshot(ctx, img, save),
                        Err(e) => {
                            self.phase = Phase::Idle;
                            self.reveal_root(ctx);
                            self.set_toast(format!("Could not crop the snip: {e}"), false);
                        }
                    }
                }
                OverlayOutcome::StartRecord { rect } => {
                    let mon = ov.mon.clone();
                    self.start_recording(ctx, mon, rect);
                }
            }
            return;
        }
        self.phase = Phase::Overlay(ov);
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    // -----------------------------------------------------------------------
    // Screenshot accept: save / copy / open editor
    // -----------------------------------------------------------------------

    fn deliver_screenshot(&mut self, ctx: &egui::Context, img: RgbaImage, save_file: bool) {
        let stem = config::new_snip_stem(chrono::Local::now());
        let auto_save = save_file || self.settings.save_after;
        let copy_wanted = self.settings.copy_after || !auto_save;
        let mut saved_path: Option<PathBuf> = None;
        let mut saved_name = String::new();
        let mut copied = false;
        let mut err: Option<String> = None;

        if auto_save {
            let path = config::unique_path(&self.paths.snips, &stem, "png");
            match export::save_png(&img, &path) {
                Ok(()) => {
                    saved_name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    saved_path = Some(path);
                }
                Err(e) => err = Some(format!("Could not save the snip: {e}")),
            }
        }
        if copy_wanted {
            match capture::copy_image_to_clipboard(&img) {
                Ok(()) => copied = true,
                Err(e) => {
                    if err.is_none() {
                        err = Some(format!("Clipboard unavailable: {e}"));
                    }
                }
            }
        }
        // Never let a snip vanish just because copying and auto-save were both off.
        if !auto_save && !copied && err.is_none() {
            let path = config::unique_path(&self.paths.snips, &stem, "png");
            match export::save_png(&img, &path) {
                Ok(()) => {
                    saved_name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    saved_path = Some(path);
                }
                Err(e) => err = Some(format!("Could not save the snip: {e}")),
            }
        }


        if self.settings.open_editor {
            let id = self.fresh_id();
            self.editor_presaved = saved_path.is_some();
            let ed = EditorState::new(ctx, id, Arc::new(img), saved_path, stem, self.paths.snips.clone());
            self.phase = Phase::Editor(ed);
            ctx.request_repaint();
            return;
        }

        self.phase = Phase::Idle;
        self.refresh_gallery(ctx);
        self.reveal_root(ctx);
        let was_saved = saved_path.is_some();
        if let Some(e) = err {
            self.set_toast(e, false);
        } else if was_saved && copied {
            self.set_toast(format!("Saved & copied · {saved_name}"), true);
        } else if was_saved {
            self.set_toast(format!("Saved to Pictures › SnipRust · {saved_name}"), true);
        } else if copied {
            self.set_toast("Copied to clipboard", true);
        }
    }

    // -----------------------------------------------------------------------
    // Editor
    // -----------------------------------------------------------------------

    fn process_editor(&mut self, ctx: &egui::Context, mut ed: EditorState) {
        let id = ed.id;
        let vid = editor_viewport_id(id);
        let vb = ed.builder();
        let mut saved_this_session = false;
        ctx.show_viewport_immediate(vid, vb, |child_ctx, _| {
            let ev = editor::ui(child_ctx, &mut ed);
            if let Some(ev) = ev {
                if ev.saved {
                    saved_this_session = true;
                }
            }
        });

        if self.editor_styled_id != Some(id) && platform::find_window(EDIT_TITLE).is_some() {
            platform::style_by_title(EDIT_TITLE);
            platform::center_in_work_area(EDIT_TITLE);
            // Make sure the freshly created editor window really gets the
            // foreground: the parked root window must never keep it.
            platform::focus_window(EDIT_TITLE);
            ctx.send_viewport_cmd_to(vid, ViewportCommand::Focus);
            self.editor_styled_id = Some(id);
            self.editor_fit_until = Some(Instant::now() + Duration::from_millis(1400));
        }
        if let Some(until) = self.editor_fit_until {
            if Instant::now() < until {
                platform::center_in_work_area(EDIT_TITLE);
            } else {
                self.editor_fit_until = None;
            }
        }
        if ed.close_requested {
            ctx.send_viewport_cmd_to(vid, ViewportCommand::Close);
            self.editor_styled_id = None;
            self.editor_fit_until = None;
            let saved = saved_this_session || self.editor_presaved;
            self.editor_presaved = false;
            self.phase = Phase::Idle;
            self.refresh_gallery(ctx);
            self.reveal_root(ctx);
            if saved {
                self.set_toast("Saved to Pictures › SnipRust", true);
            }
        } else {
            self.phase = Phase::Editor(ed);
            ctx.request_repaint_after(Duration::from_millis(24));
        }
    }

    fn open_editor_for_existing(&mut self, ctx: &egui::Context, idx: usize) {
        let Some((path, stem)) = self.gallery.items.get(idx).map(|it| (it.path.clone(), it.stem.clone())) else {
            return;
        };
        let img = match image::open(&path) {
            Ok(i) => i.to_rgba8(),
            Err(e) => {
                self.set_toast(format!("Could not open image: {e}"), false);
                return;
            }
        };
        self.hide_root(ctx);
        self.toast = None;
        self.editor_presaved = false;
        let id = self.fresh_id();
        let ed = EditorState::new(ctx, id, Arc::new(img), Some(path), stem, self.paths.snips.clone());
        self.phase = Phase::Editor(ed);
        ctx.request_repaint();
    }

    // -----------------------------------------------------------------------
    // Recording
    // -----------------------------------------------------------------------

    fn start_recording(&mut self, _ctx: &egui::Context, mon: MonitorInfo, rect: (i32, i32, i32, i32)) {
        if rect.2 < 16 || rect.3 < 16 {
            self.phase = Phase::Idle;
            self.reveal_root(_ctx);
            self.set_toast("Recording area is too small", false);
            return;
        }
        let w = ((rect.2.max(2) / 2) * 2) as u32;
        let h = ((rect.3.max(2) / 2) * 2) as u32;
        let region = (mon.x + rect.0, mon.y + rect.1, w, h);
        let stem0 = config::new_recording_stem(chrono::Local::now());
        let out_path = config::unique_path(&self.paths.recordings, &stem0, "mp4");
        let stem = out_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| stem0.clone());
        let poster = gallery::poster_path(&self.paths, &stem);
        let fps = self.settings.fps.clamp(10, 60);
        let mic = self.settings.mic;
        let sys = self.settings.system_audio;
        let webcam = self.settings.webcam.then_some(WebcamSpec {
            corner: self.settings.webcam_corner,
            size: self.settings.webcam_size,
        });
        let spec = RecordingSpec {
            x: region.0,
            y: region.1,
            w,
            h,
            fps,
            mic,
            system: sys,
            webcam,
            out_path,
            poster_path: Some(poster.clone()),
        };
        let handle = RecorderHandle::start(spec);
        self.phase = Phase::Recording(RecordingState {
            handle,
            mon,
            region,
            poster,
            stem,
            fps,
            mic_on: mic,
            sys_on: sys,
            started: Instant::now(),
            toast_hidden: false,
            toast_shown: false,
            hud_ready: 0,
            ending: false,
        });
        _ctx.request_repaint();
    }

    fn close_hud_viewports(&self, ctx: &egui::Context, toast_was_shown: bool) {
        ctx.send_viewport_cmd_to(hud::frame_viewport_id(), ViewportCommand::Close);
        ctx.send_viewport_cmd_to(hud::bar_viewport_id(), ViewportCommand::Close);
        if toast_was_shown {
            ctx.send_viewport_cmd_to(hud::toast_viewport_id(), ViewportCommand::Close);
        }
    }

    fn process_recording(&mut self, ctx: &egui::Context, mut rec: RecordingState) {
        let (info, done) = {
            let guard = rec.handle.shared.lock().unwrap();
            let info = HudInfo {
                state: guard.state,
                ending: rec.ending,
                elapsed: guard.elapsed,
                mic_level: guard.mic_level,
                sys_level: guard.sys_level,
                mic_on: rec.mic_on,
                sys_on: rec.sys_on,
                audio_note: guard.audio_note.clone(),
                webcam_on: guard.webcam_on,
                webcam_note: guard.webcam_note.clone(),
                w: rec.region.2,
                h: rec.region.3,
                fps: rec.fps,
            };
            (info, guard.done.clone())
        };

        if let Some(done) = done {
            rec.handle.join();
            self.close_hud_viewports(ctx, rec.toast_shown);
            self.phase = Phase::Idle;
            let mut note = String::new();
            if !info.audio_note.is_empty() {
                note.push_str(" · audio unavailable");
            }
            if !info.webcam_note.is_empty() {
                note.push_str(" · webcam overlay unavailable");
            }
            if done.cancelled {
                self.refresh_gallery(ctx);
                self.reveal_root(ctx);
                self.set_toast("Recording discarded", false);
            } else if let Some(err) = done.error {
                self.refresh_gallery(ctx);
                self.reveal_root(ctx);
                self.set_toast(format!("Recording failed: {err}"), false);
            } else {
                let _ = &rec.poster;
                gallery::add_recording_index(&self.paths, &rec.stem, done.w, done.h, done.duration);
                let fname = done
                    .path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| format!("{}.mp4", rec.stem));
                self.refresh_gallery(ctx);
                self.reveal_root(ctx);
                self.set_toast(format!("Recording saved · {fname}{note}"), true);
            }
            return;
        }

        // Region frame (click-through).
        ctx.show_viewport_immediate(hud::frame_viewport_id(), hud::frame_builder(&rec.mon), |child_ctx, _| {
            hud::frame_ui(child_ctx, rec.region, &rec.mon, info.paused());
        });
        if rec.hud_ready & 1 == 0 && platform::prepare_hud_window(hud::FRAME_TITLE) {
            rec.hud_ready |= 1;
        }

        // Control bar.
        let mut action: Option<hud::HudAction> = None;
        let bar_pos = hud::bar_window_pos(rec.region, &rec.mon);
        ctx.show_viewport_immediate(hud::bar_viewport_id(), hud::bar_builder(bar_pos), |child_ctx, _| {
            action = hud::bar_ui(child_ctx, &info);
        });
        if rec.hud_ready & 2 == 0 && platform::prepare_hud_window(hud::BAR_TITLE) {
            rec.hud_ready |= 2;
        }

        // Start-of-recording toast (auto hides after 6 seconds or on click).
        let want_toast = !rec.toast_hidden && rec.started.elapsed().as_secs_f32() < 6.0;
        if want_toast {
            rec.toast_shown = true;
            let mut ta: Option<hud::HudAction> = None;
            let tpos = hud::toast_window_pos(&rec.mon);
            ctx.show_viewport_immediate(hud::toast_viewport_id(), hud::toast_builder(tpos), |child_ctx, _| {
                ta = hud::toast_ui(child_ctx, &info);
            });
            if rec.hud_ready & 4 == 0 && platform::prepare_hud_window(hud::TOAST_TITLE) {
                rec.hud_ready |= 4;
            }
            if ta == Some(hud::HudAction::HideToast) {
                rec.toast_hidden = true;
                rec.toast_shown = false;
                ctx.send_viewport_cmd_to(hud::toast_viewport_id(), ViewportCommand::Close);
            }
        } else if rec.toast_shown {
            rec.toast_shown = false;
            ctx.send_viewport_cmd_to(hud::toast_viewport_id(), ViewportCommand::Close);
        }

        match action {
            Some(hud::HudAction::Pause) => rec.handle.pause(),
            Some(hud::HudAction::Resume) => rec.handle.resume(),
            Some(hud::HudAction::Stop) => {
                rec.ending = true;
                rec.handle.stop();
            }
            Some(hud::HudAction::Cancel) => {
                rec.ending = true;
                rec.handle.cancel();
            }
            _ => {}
        }
        self.phase = Phase::Recording(rec);
        ctx.request_repaint_after(Duration::from_millis(15));
    }

    // -----------------------------------------------------------------------
    // External requests: tray + hotkeys
    // -----------------------------------------------------------------------

    fn poll_system(&mut self, ctx: &egui::Context) {
        let mut show_home = false;
        let mut open_folder = false;
        let mut starts: Vec<CaptureMode> = Vec::new();
        let mut quit = false;

        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                show_home = true;
            }
        }
        while let Ok(ev) = tray_icon::menu::MenuEvent::receiver().try_recv() {
            match ev.id.0.as_str() {
                "open" => show_home = true,
                "rect" => starts.push(CaptureMode::Rect),
                "free" => starts.push(CaptureMode::Free),
                "window" => starts.push(CaptureMode::Window),
                "full" => starts.push(CaptureMode::Full),
                "record" => starts.push(CaptureMode::Record),
                "folder" => open_folder = true,
                "quit" => quit = true,
                _ => {}
            }
        }
        while let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
            if ev.state() == HotKeyState::Pressed {
                if let Some(act) = self.hotkeys.action_for(ev.id()) {
                    match act {
                        HotkeyAction::Snip => starts.push(CaptureMode::Rect),
                        HotkeyAction::Record => starts.push(CaptureMode::Record),
                    }
                }
            }
        }

        if quit {
            self.exit_requested = true;
        }
        if self.exit_requested {
            self.shutdown(ctx);
            return;
        }

        let idle = matches!(self.phase, Phase::Idle);
        if !idle {
            return;
        }
        if open_folder {
            platform::open_path(&self.paths.snips);
        }
        if let Some(mode) = starts.first().copied() {
            self.begin_capture(ctx, mode);
            return;
        }
        if show_home {
            self.refresh_gallery(ctx);
            self.reveal_root(ctx);
        }
    }

    // -----------------------------------------------------------------------
    // Home actions
    // -----------------------------------------------------------------------

    fn handle_home_action(&mut self, ctx: &egui::Context, action: home::HomeAction) {
        match action {
            home::HomeAction::Start(mode) => self.begin_capture(ctx, mode),
            home::HomeAction::OpenFolder => platform::open_path(&self.paths.snips),
            home::HomeAction::Exit => self.exit_requested = true,
            home::HomeAction::Notice(msg, ok) => self.set_toast(msg, ok),
            home::HomeAction::Edit(idx) => self.open_editor_for_existing(ctx, idx),
            home::HomeAction::OpenItem(idx) => {
                if let Some(p) = self.gallery.items.get(idx).map(|it| it.path.clone()) {
                    platform::open_path(&p);
                }
            }
            home::HomeAction::RevealItem(idx) => {
                if let Some(p) = self.gallery.items.get(idx).map(|it| it.path.clone()) {
                    platform::reveal_in_folder(&p);
                }
            }
            home::HomeAction::CopyItem(idx) => {
                let Some(p) = self.gallery.items.get(idx).map(|it| it.path.clone()) else { return };
                match image::open(&p) {
                    Ok(i) => match capture::copy_image_to_clipboard(&i.to_rgba8()) {
                        Ok(()) => self.set_toast("Copied to clipboard", true),
                        Err(e) => self.set_toast(format!("Clipboard unavailable: {e}"), false),
                    },
                    Err(e) => self.set_toast(format!("Could not open image: {e}"), false),
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Shutdown
    // -----------------------------------------------------------------------

    fn shutdown(&mut self, ctx: &egui::Context) {
        if self.exiting {
            return;
        }
        self.exiting = true;
        self.exit_requested = true;
        match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Recording(mut rec) => {
                rec.handle.cancel();
                rec.handle.join();
                self.close_hud_viewports(ctx, rec.toast_shown);
            }
            Phase::Editor(ed) => {
                ctx.send_viewport_cmd_to(editor_viewport_id(ed.id), ViewportCommand::Close);
            }
            Phase::Overlay(_) => {
                ctx.send_viewport_cmd_to(overlay::overlay_viewport_id(), ViewportCommand::Close);
            }
            Phase::Countdown(_) => {
                ctx.send_viewport_cmd_to(countdown_viewport_id(), ViewportCommand::Close);
            }
            Phase::Idle => {}
        }
        self.save_settings();
        self.root_visible = false;
        self.trays.clear();
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
}

fn build_tray() -> Option<TrayIcon> {
    let menu = Menu::new();
    let _ = menu.append(&MenuItem::with_id("open", "Open SnipRust", true, None));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("rect", "Snip rectangle area", true, None));
    let _ = menu.append(&MenuItem::with_id("free", "Snip freeform area", true, None));
    let _ = menu.append(&MenuItem::with_id("window", "Snip a window", true, None));
    let _ = menu.append(&MenuItem::with_id("full", "Snip full screen", true, None));
    let _ = menu.append(&MenuItem::with_id("record", "Record video", true, None));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("folder", "Open snips folder", true, None));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("quit", "Quit SnipRust", true, None));
    let rgba = platform::logo_rgba(64);
    let mut icon_opt = Icon::from_rgba(rgba, 64, 64).ok();
    if icon_opt.is_none() {
        icon_opt = Icon::from_rgba(platform::logo_rgba(32), 32, 32).ok();
    }
    let mut builder = TrayIconBuilder::new()
        .with_id("sniprust-tray")
        .with_tooltip("SnipRust - snip & record")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false);
    if let Some(icon) = icon_opt {
        builder = builder.with_icon(icon);
    }
    builder.build().ok()
}

impl eframe::App for SnipRustApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.exiting {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(50));


        if !self.root_styled && platform::find_window("SnipRust").is_some() {
            platform::style_by_title("SnipRust");
            platform::center_in_work_area("SnipRust");
            self.root_styled = true;
        }

        self.poll_system(ctx);
        if self.exiting {
            return;
        }

        let phase = std::mem::replace(&mut self.phase, Phase::Idle);
        match phase {
            Phase::Idle => {}
            Phase::Countdown(cd) => self.process_countdown(ctx, cd),
            Phase::Overlay(ov) => self.process_overlay(ctx, ov),
            Phase::Editor(ed) => self.process_editor(ctx, ed),
            Phase::Recording(rec) => self.process_recording(ctx, rec),
        }

        if self.root_visible && matches!(self.phase, Phase::Idle) && !self.exiting {
            let note = self.hotkey_note.clone();
            let res = home::ui(
                ctx,
                &mut self.home,
                &mut self.settings,
                &self.gallery,
                &self.bg,
                &self.paths,
                self.toast.as_ref(),
                note.as_deref(),
            );
            if res.settings_changed {
                self.save_settings();
            }
            for act in res.actions {
                self.handle_home_action(ctx, act);
                if self.exit_requested {
                    break;
                }
            }
            if let Some(t) = &self.toast {
                if t.at.elapsed().as_secs_f32() >= 3.2 {
                    self.toast = None;
                } else if matches!(self.phase, Phase::Idle) {
                    ctx.request_repaint_after(Duration::from_millis(80));
                }
            }
            if self.exit_requested && !self.exiting {
                self.shutdown(ctx);
            }
        }

        // The root window may only end the app while it is actually showing the
        // home screen. While parked off-screen with the editor (or any other
        // child window) active, a stray close request is cancelled instead of
        // tearing the whole app down.
        if !self.exiting && ctx.input(|i| i.viewport().close_requested()) {
            if self.root_visible && matches!(self.phase, Phase::Idle) {
                self.shutdown(ctx);
            } else {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                if matches!(self.phase, Phase::Editor(_)) {
                    platform::focus_window(EDIT_TITLE);
                    if let Phase::Editor(ed) = &self.phase {
                        ctx.send_viewport_cmd_to(editor_viewport_id(ed.id), ViewportCommand::Focus);
                    }
                }
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Phase::Recording(mut rec) = std::mem::replace(&mut self.phase, Phase::Idle) {
            rec.handle.cancel();
            rec.handle.join();
        }
        self.save_settings();
    }
}

fn main() -> eframe::Result<()> {
    let icon = egui::IconData {
        rgba: platform::logo_rgba(64),
        width: 64,
        height: 64,
    };
    let viewport = ViewportBuilder::default()
        .with_title("SnipRust")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([1024.0, 680.0])
        .with_decorations(false)
        // The GL config is chosen once for the root viewport; an alpha-capable
        // pixel format is what lets the recording HUD's child windows be
        // transparent. The root paints its own opaque background every frame.
        .with_transparent(true)
        .with_resizable(true)
        .with_app_id("SnipRust")
        .with_icon(icon);
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    eframe::run_native("SnipRust", options, Box::new(|cc| Ok(Box::new(SnipRustApp::new(cc)))))
}
