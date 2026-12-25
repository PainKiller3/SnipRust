//! SnipRust annotation editor window: pen, highlighter, eraser, crop, text,
//! shapes, undo/redo, zoom and Copy / Save, laid out like the approved mockup.

use crate::capture;
use crate::export::{self, Annot, ShapeKind, ViewRect};
use crate::ocr;
use crate::{icons, theme, widgets};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, Event, Id, Key, Margin, Modifiers, Order, Pos2, Rect,
    Sense, Stroke, StrokeKind, TextEdit, TextureHandle, TextureOptions, TextureWrapMode, UiBuilder, Vec2,
    ViewportCommand,
};
use image::RgbaImage;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Pen,
    Marker,
    Eraser,
    Crop,
    Text,
    Shapes,
}

impl Tool {
    pub fn label(self) -> &'static str {
        match self {
            Tool::Pen => "Pen",
            Tool::Marker => "Highlighter",
            Tool::Eraser => "Eraser",
            Tool::Crop => "Crop",
            Tool::Text => "Text",
            Tool::Shapes => "Shapes",
        }
    }
    pub fn shortcut(self) -> &'static str {
        match self {
            Tool::Pen => "P",
            Tool::Marker => "H",
            Tool::Eraser => "E",
            Tool::Crop => "C",
            Tool::Text => "T",
            Tool::Shapes => "R",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Tool::Pen => "pen",
            Tool::Marker => "mark",
            Tool::Eraser => "eraser",
            Tool::Crop => "crop",
            Tool::Text => "text",
            Tool::Shapes => "shapes",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Tool::Pen => "Drag on the image to draw",
            Tool::Marker => "Drag to highlight — the screenshot stays visible underneath",
            Tool::Eraser => "Drag over annotations to erase them",
            Tool::Crop => "Drag a rectangle to crop — the crop is non-destructive",
            Tool::Text => "Click on the image, type your note, press Enter",
            Tool::Shapes => "Drag to draw the selected shape",
        }
    }
}

pub fn pen_width(i: usize) -> f32 {
    [2.5, 4.0, 6.5][i.min(2)]
}
pub fn marker_width(i: usize) -> f32 {
    [12.0, 17.0, 25.0][i.min(2)]
}
pub fn eraser_width(i: usize) -> f32 {
    [16.0, 28.0, 46.0][i.min(2)]
}
pub fn text_size(i: usize) -> f32 {
    [16.0, 22.0, 30.0][i.min(2)]
}

#[derive(Clone)]
struct Snap {
    view: ViewRect,
    annots: Vec<Annot>,
}

enum Drag {
    Stroke { pts: Vec<(f32, f32)> },
    Shape { a: (f32, f32), b: (f32, f32) },
    Crop { a: (f32, f32), b: (f32, f32) },
}

struct PendingText {
    pos: (f32, f32),
    text: String,
}

/// State of the OCR result modal opened from the editor toolbar.
struct OcrPanel {
    text: String,
    error: Option<String>,
    running: bool,
    rx: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    started: Instant,
    copied_at: Option<Instant>,
    copy_error: Option<String>,
    focus_pending: bool,
}

pub struct EditorState {
    pub id: u64,
    pub base: Arc<RgbaImage>,
    pub view: ViewRect,
    annots: Vec<Annot>,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    pub tool: Tool,
    pub color_idx: usize,
    pub size_idx: usize,
    pub shape_kind: ShapeKind,
    drag: Option<Drag>,
    pending_text: Option<PendingText>,
    preview: Option<TextureHandle>,
    preview_size: [usize; 2],
    dirty: bool,
    pub zoom: f32,
    fit_pending: bool,
    pan: Vec2,
    pub save_path: Option<PathBuf>,
    stem: String,
    snips_dir: PathBuf,
    dotgrid: Option<TextureHandle>,
    toast: Option<(String, Instant)>,
    ocr: Option<OcrPanel>,
    pub close_requested: bool,
    was_maximized: bool,
    pub saved_once: bool,
}

pub struct EditorEvent {
    pub message: String,
    pub saved: bool,
}

impl EditorState {
    pub fn new(
        ctx: &egui::Context,
        id: u64,
        base: Arc<RgbaImage>,
        save_path: Option<PathBuf>,
        stem: String,
        snips_dir: PathBuf,
    ) -> Self {
        let view = ViewRect::full(base.width(), base.height());
        let dotgrid = Some(ctx.load_texture(
            format!("editor-dotgrid-{id}"),
            theme::make_dotgrid(352, 352),
            TextureOptions { wrap_mode: TextureWrapMode::Repeat, ..TextureOptions::LINEAR },
        ));
        let saved_once = save_path.is_some();
        Self {
            id,
            base,
            view,
            annots: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            tool: Tool::Pen,
            color_idx: 0,
            size_idx: 1,
            shape_kind: ShapeKind::Arrow,
            drag: None,
            pending_text: None,
            preview: None,
            preview_size: [0, 0],
            dirty: true,
            zoom: 1.0,
            fit_pending: true,
            pan: Vec2::ZERO,
            save_path,
            stem,
            saved_once,
            snips_dir,
            dotgrid,
            toast: None,
            ocr: None,
            close_requested: false,
            was_maximized: false,
        }
    }

    pub fn builder(&self) -> egui::ViewportBuilder {
        egui::ViewportBuilder::default()
            .with_title(crate::EDIT_TITLE)
            .with_decorations(false)
            .with_transparent(false)
            .with_resizable(true)
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([980.0, 640.0])
            .with_active(true)
            .with_app_id("SnipRustEditor")
    }

    pub fn display_name(&self) -> String {
        match &self.save_path {
            Some(p) => p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| format!("{}.png", self.stem)),
            None => format!("{}.png", self.stem),
        }
    }

    fn color(&self) -> [u8; 4] {
        export::color_rgba(export::PALETTE[self.color_idx.min(5)])
    }

    fn preview_color(&self) -> Color32 {
        let c = export::PALETTE[self.color_idx.min(5)];
        Color32::from_rgb(c[0], c[1], c[2])
    }

    fn push_undo(&mut self) {
        self.undo.push(Snap { view: self.view, annots: self.annots.clone() });
        if self.undo.len() > 80 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn pending_annot(&self) -> Option<Annot> {
        let color = self.color();
        match &self.drag {
            Some(Drag::Stroke { pts }) if !pts.is_empty() => match self.tool {
                Tool::Marker => Some(Annot::Marker { color, width: marker_width(self.size_idx), pts: pts.clone() }),
                Tool::Eraser => Some(Annot::Erase { width: eraser_width(self.size_idx), pts: pts.clone() }),
                _ => Some(Annot::Stroke { color, width: pen_width(self.size_idx), pts: pts.clone() }),
            },
            Some(Drag::Shape { a, b }) => {
                Some(Annot::Shape { kind: self.shape_kind, color, width: pen_width(self.size_idx), a: *a, b: *b })
            }
            _ => None,
        }
    }

    fn ensure_preview(&mut self, ctx: &egui::Context) {
        if !self.dirty {
            return;
        }
        let pending = self.pending_annot();
        let img = export::render(&self.base, self.view, &self.annots, pending.as_ref());
        let size = [img.width() as usize, img.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        if self.preview.is_none() || self.preview_size != size {
            self.preview = Some(ctx.load_texture(format!("editor-preview-{}", self.id), color, TextureOptions::LINEAR));
            self.preview_size = size;
        } else if let Some(t) = &mut self.preview {
            t.set(color, TextureOptions::LINEAR);
        }
        self.dirty = false;
    }

    fn compose(&mut self) -> RgbaImage {
        self.commit_pending_text();
        export::render(&self.base, self.view, &self.annots, None)
    }

    fn commit_pending_text(&mut self) {
        if let Some(pt) = self.pending_text.take() {
            let text = pt.text.trim_end().to_string();
            if !text.is_empty() {
                self.push_undo();
                self.annots.push(Annot::Text { pos: pt.pos, text, color: self.color(), size: text_size(self.size_idx) });
                self.dirty = true;
            }
        }
    }

    fn copy(&mut self) -> EditorEvent {
        let img = self.compose();
        match capture::copy_image_to_clipboard(&img) {
            Ok(()) => {
                self.toast = Some(("Copied to clipboard".into(), Instant::now()));
                EditorEvent { message: "Copied to clipboard".into(), saved: false }
            }
            Err(e) => {
                self.toast = Some((e.clone(), Instant::now()));
                EditorEvent { message: e, saved: false }
            }
        }
    }

    fn save(&mut self) -> EditorEvent {
        let img = self.compose();
        let path = match &self.save_path {
            Some(p) => p.clone(),
            None => crate::config::unique_path(&self.snips_dir, &self.stem, "png"),
        };
        match export::save_png(&img, &path) {
            Ok(()) => {
                self.save_path = Some(path);
                self.saved_once = true;
                let msg = "Saved to Pictures › SnipRust".to_string();
                self.toast = Some((msg.clone(), Instant::now()));
                EditorEvent { message: msg, saved: true }
            }
            Err(e) => {
                self.toast = Some((e.clone(), Instant::now()));
                EditorEvent { message: e, saved: false }
            }
        }
    }

    fn zoom_by(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(0.1, 8.0);
        self.fit_pending = false;
    }

    /// Render the current snip (crop + annotations) and start Windows OCR on
    /// a worker thread. The result modal polls the channel while it is open.
    fn start_ocr(&mut self) {
        if self.ocr.is_some() {
            return;
        }
        self.commit_pending_text();
        self.drag = None;
        let img = export::render(&self.base, self.view, &self.annots, None);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(ocr::recognize(&img));
        });
        self.ocr = Some(OcrPanel {
            text: String::new(),
            error: None,
            running: true,
            rx: Some(rx),
            started: Instant::now(),
            copied_at: None,
            copy_error: None,
            focus_pending: false,
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Btn {
    Tool(Tool),
    Undo,
    Redo,
    Ocr,
    Copy,
    Save,
    Color(usize),
    Size(usize),
    Shape(ShapeKind),
    ZoomOut,
    ZoomIn,
    ZoomReset,
}

#[derive(Clone, Copy)]
struct Hit {
    btn: Btn,
    rect: Rect,
    visual: Rect,
}

const TOOLBAR_H: f32 = 56.0;
const TITLEBAR_H: f32 = 44.0;

fn build_hits(screen: Rect, shapes_tool: bool) -> Vec<Hit> {
    let mut hits = Vec::new();
    let top = TITLEBAR_H;
    let tcy = top + TOOLBAR_H * 0.5;
    // centered tools
    let seq: [Btn; 10] = [
        Btn::Tool(Tool::Pen),
        Btn::Tool(Tool::Marker),
        Btn::Tool(Tool::Eraser),
        Btn::Undo, // placeholder swapped below
        Btn::Tool(Tool::Crop),
        Btn::Tool(Tool::Text),
        Btn::Tool(Tool::Shapes),
        Btn::Undo,
        Btn::Undo,
        Btn::Redo,
    ];
    let _ = seq;
    let mut items: Vec<Option<Btn>> = vec![
        Some(Btn::Tool(Tool::Pen)),
        Some(Btn::Tool(Tool::Marker)),
        Some(Btn::Tool(Tool::Eraser)),
        None,
        Some(Btn::Tool(Tool::Crop)),
        Some(Btn::Tool(Tool::Text)),
        Some(Btn::Tool(Tool::Shapes)),
        None,
        Some(Btn::Undo),
        Some(Btn::Redo),
    ];
    let mut widths: Vec<f32> = Vec::new();
    for it in &items {
        match it {
            Some(_) => widths.push(38.0),
            None => widths.push(13.0),
        }
    }
    let gap = 4.0;
    let total: f32 = widths.iter().sum::<f32>() + gap * (items.len() - 1) as f32;
    let mut x = (screen.center().x - total * 0.5).round();
    for (it, w) in items.drain(..).zip(widths.iter()) {
        let rect = Rect::from_min_size(pos2(x, tcy - 19.0), vec2(*w, 38.0));
        if let Some(btn) = it {
            hits.push(Hit { btn, rect, visual: rect });
        }
        x += *w + gap;
    }
    // actions (right)
    let save_w = 26.0 + 16.0 + 7.0 + export::text_width("Save", 12.5, true) + 4.0;
    let copy_w = 26.0 + 16.0 + 7.0 + export::text_width("Copy", 12.5, true) + 4.0;
    let ocr_w = 26.0 + 16.0 + 7.0 + export::text_width("OCR", 12.5, true) + 4.0;
    let save_rect = Rect::from_min_size(pos2(screen.right() - 22.0 - save_w, tcy - 17.0), vec2(save_w, 34.0));
    let copy_rect = Rect::from_min_size(pos2(save_rect.left() - 8.0 - copy_w, tcy - 17.0), vec2(copy_w, 34.0));
    let ocr_rect = Rect::from_min_size(pos2(copy_rect.left() - 8.0 - ocr_w, tcy - 17.0), vec2(ocr_w, 34.0));
    hits.push(Hit { btn: Btn::Save, rect: save_rect, visual: save_rect });
    hits.push(Hit { btn: Btn::Copy, rect: copy_rect, visual: copy_rect });
    hits.push(Hit { btn: Btn::Ocr, rect: ocr_rect, visual: ocr_rect });

    // palette
    let pal_w = 315.0;
    let pal_h = 46.0;
    let pal = Rect::from_min_size(pos2((screen.center().x - pal_w * 0.5).round(), screen.bottom() - 16.0 - pal_h), vec2(pal_w, pal_h));
    let mut px = pal.left() + 14.0;
    let pcy = pal.center().y;
    for i in 0..6 {
        let visual = Rect::from_min_size(pos2(px, pcy - 9.0), vec2(18.0, 18.0));
        let rect = Rect::from_center_size(visual.center(), vec2(24.0, 24.0));
        hits.push(Hit { btn: Btn::Color(i), rect, visual });
        px += 18.0 + 10.0;
    }
    px += 1.0 + 8.0; // divider + margins
    for i in 0..3 {
        let rect = Rect::from_min_size(pos2(px, pcy - 14.0), vec2(28.0, 28.0));
        hits.push(Hit { btn: Btn::Size(i), rect, visual: rect });
        px += 28.0 + 10.0;
    }

    // shapes chooser (above palette, only while the Shapes tool is active)
    if shapes_tool {
        let labels = ShapeKind::ALL;
        let mut widths = Vec::new();
        for k in labels {
            widths.push(export::text_width(k.label(), 11.5, true) + 20.0);
        }
        let pop = shapes_pop_rect(screen);
        let mut sx = pop.left() + 8.0;
        for (k, w) in labels.into_iter().zip(widths.iter()) {
            let rect = Rect::from_min_size(pos2(sx, pop.top() + 3.0), vec2(*w, 28.0));
            hits.push(Hit { btn: Btn::Shape(k), rect, visual: rect });
            sx += *w + 8.0;
        }
    }

    // zoom controls
    let zr = Rect::from_min_size(pos2(screen.right() - 22.0 - 110.0, screen.bottom() - 18.0 - 36.0), vec2(110.0, 36.0));
    hits.push(Hit { btn: Btn::ZoomOut, rect: Rect::from_min_size(pos2(zr.left() + 4.0, zr.top() + 4.0), vec2(28.0, 28.0)), visual: zr });
    hits.push(Hit { btn: Btn::ZoomReset, rect: Rect::from_min_size(pos2(zr.left() + 32.0, zr.top() + 4.0), vec2(46.0, 28.0)), visual: zr });
    hits.push(Hit { btn: Btn::ZoomIn, rect: Rect::from_min_size(pos2(zr.left() + 78.0, zr.top() + 4.0), vec2(28.0, 28.0)), visual: zr });
    hits
}

fn palette_rect(screen: Rect) -> Rect {
    Rect::from_min_size(pos2((screen.center().x - 157.5).round(), screen.bottom() - 62.0), vec2(315.0, 46.0))
}

fn shapes_pop_rect(screen: Rect) -> Rect {
    let total: f32 = ShapeKind::ALL.iter().map(|k| export::text_width(k.label(), 11.5, true) + 20.0).sum::<f32>() + 24.0;
    let w = total + 16.0;
    let pal = palette_rect(screen);
    Rect::from_min_size(pos2((screen.center().x - w * 0.5).round(), pal.top() - 44.0), vec2(w, 34.0))
}

fn zoom_rect(screen: Rect) -> Rect {
    Rect::from_min_size(pos2(screen.right() - 132.0, screen.bottom() - 54.0), vec2(110.0, 36.0))
}

pub fn ui(ctx: &egui::Context, ed: &mut EditorState) -> Option<EditorEvent> {
    ctx.request_repaint_after(std::time::Duration::from_millis(400));
    let mut event: Option<EditorEvent> = None;
    if ctx.input(|i| i.viewport().close_requested()) {
        ed.close_requested = true;
    }
    let modal_open = ed.ocr.is_some();
    let mut events: Vec<(Btn, Rect)> = Vec::new();

    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            let screen = ui.max_rect();
            let p = ui.painter().clone();
            // Background
            p.rect_filled(screen, 0, theme::WIN);

            widgets::resize_edges(ctx, ed.was_maximized);
            let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ed.was_maximized = maximized;

            // ----- titlebar -----
            let title = widgets::truncate(&p, &format!("{} — Edit snip", ed.display_name()), theme::regular(12.5), (screen.width() - 520.0).max(160.0));
            let tb = widgets::titlebar(ui, &title, maximized, 0xE0 + ed.id);
            if tb.close {
                ed.close_requested = true;
            }
            if tb.minimize {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            if tb.maximize {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }

            // ----- input snapshot -----
            let (mut ptr, mut pressed, mut down, mut released, mut secondary, mut raw_scroll, ctrl, shift, mut space_down, mut middle_down) = ctx.input(|i| {
                (
                    i.pointer.hover_pos(),
                    i.pointer.primary_pressed(),
                    i.pointer.primary_down(),
                    i.pointer.primary_released(),
                    i.pointer.secondary_pressed(),
                    i.raw_scroll_delta,
                    i.modifiers.ctrl,
                    i.modifiers.shift,
                    i.key_down(Key::Space),
                    i.pointer.middle_down(),
                )
            });
            // While the OCR modal is open, all canvas/toolbar interaction is suspended.
            if modal_open {
                ptr = None;
                pressed = false;
                down = false;
                released = false;
                secondary = false;
                raw_scroll = Vec2::ZERO;
                space_down = false;
                middle_down = false;
            }

            // ----- keyboard shortcuts -----
            if !modal_open && ed.pending_text.is_none() {
                let undo = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
                let redo1 = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z));
                let redo2 = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Y));
                let copy = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::C));
                let save = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
                let ocr_keys = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::O));
                if undo {
                    events.push((Btn::Undo, Rect::ZERO));
                }
                if redo1 || redo2 {
                    events.push((Btn::Redo, Rect::ZERO));
                }
                if copy {
                    events.push((Btn::Copy, Rect::ZERO));
                }
                if save {
                    events.push((Btn::Save, Rect::ZERO));
                }
                if ocr_keys {
                    events.push((Btn::Ocr, Rect::ZERO));
                }
                if !ctrl {
                    // single-key tool shortcuts
                    let keys = [(Key::P, Tool::Pen), (Key::H, Tool::Marker), (Key::E, Tool::Eraser), (Key::C, Tool::Crop), (Key::T, Tool::Text), (Key::R, Tool::Shapes)];
                    for (k, t) in keys {
                        if ctx.input(|i| i.key_pressed(k)) {
                            ed.tool = t;
                            ed.pending_text = None;
                        }
                    }
                }
            }

            // ----- button hit tests -----
            let hits = build_hits(screen, ed.tool == Tool::Shapes);
            let mut hovered: Option<Btn> = None;
            if let Some(m) = ptr {
                for h in &hits {
                    if h.rect.contains(m) {
                        hovered = Some(h.btn);
                        break;
                    }
                }
            }
            if pressed {
                if let Some(m) = ptr {
                    for h in &hits {
                        if h.rect.contains(m) {
                            events.push((h.btn, h.rect));
                            break;
                        }
                    }
                }
            }
            if hovered.is_some() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            let _ = shift;

            // process UI actions before geometry is needed
            for (btn, _) in events.drain(..) {
                match btn {
                    Btn::Tool(t) => {
                        if ed.tool == Tool::Shapes && t == Tool::Shapes {
                            // cycle shape kind on repeated click
                            let i = ShapeKind::ALL.iter().position(|k| *k == ed.shape_kind).unwrap_or(0);
                            ed.shape_kind = ShapeKind::ALL[(i + 1) % ShapeKind::ALL.len()];
                        }
                        ed.tool = t;
                        ed.commit_pending_text();
                    }
                    Btn::Color(i) => ed.color_idx = i,
                    Btn::Size(i) => ed.size_idx = i,
                    Btn::Shape(k) => ed.shape_kind = k,
                    Btn::Undo => {
                        ed.commit_pending_text();
                        if let Some(s) = ed.undo.pop() {
                            ed.redo.push(Snap { view: ed.view, annots: ed.annots.clone() });
                            ed.view = s.view;
                            ed.annots = s.annots;
                            ed.dirty = true;
                            ed.pan = Vec2::ZERO;
                            ed.fit_pending = true;
                        }
                    }
                    Btn::Redo => {
                        ed.commit_pending_text();
                        if let Some(s) = ed.redo.pop() {
                            ed.undo.push(Snap { view: ed.view, annots: ed.annots.clone() });
                            ed.view = s.view;
                            ed.annots = s.annots;
                            ed.dirty = true;
                            ed.pan = Vec2::ZERO;
                            ed.fit_pending = true;
                        }
                    }
                    Btn::Ocr => ed.start_ocr(),
                    Btn::Copy => event = Some(ed.copy()),
                    Btn::Save => event = Some(ed.save()),
                    Btn::ZoomIn => ed.zoom_by(1.25),
                    Btn::ZoomOut => ed.zoom_by(0.8),
                    Btn::ZoomReset => {
                        ed.fit_pending = true;
                        ed.pan = Vec2::ZERO;
                    }
                }
            }

            // ----- geometry -----
            let ws = Rect::from_min_max(pos2(screen.left(), TITLEBAR_H + TOOLBAR_H), screen.right_bottom());
            let fit_area = Rect::from_min_max(ws.min + vec2(36.0, 26.0), ws.max - vec2(36.0, 92.0));
            if ed.fit_pending {
                let f = (fit_area.width() / ed.view.w.max(1) as f32).min(fit_area.height() / ed.view.h.max(1) as f32).min(1.0);
                ed.zoom = f.clamp(0.05, 1.0);
                ed.fit_pending = false;
            }
            if !ed.pan.x.is_finite() {
                ed.pan = Vec2::ZERO;
            }
            // ctrl + wheel zoom
            if ctrl && raw_scroll.y.abs() > 0.01 && ptr.map(|m| ws.contains(m)).unwrap_or(false) {
                let factor = (1.0016f32).powf(raw_scroll.y);
                ed.zoom_by(factor);
            }
            let img_size = vec2(ed.view.w as f32 * ed.zoom, ed.view.h as f32 * ed.zoom);
            let img_rect = Rect::from_center_size(fit_area.center() + ed.pan, img_size);
            let gview = ed.view;
            let gzoom = ed.zoom;
            let to_img = move |s: Pos2| -> (f32, f32) {
                (
                    gview.x as f32 + (s.x - img_rect.left()) / gzoom,
                    gview.y as f32 + (s.y - img_rect.top()) / gzoom,
                )
            };
            let to_screen = move |i: (f32, f32)| -> Pos2 {
                pos2(
                    img_rect.left() + (i.0 - gview.x as f32) * gzoom,
                    img_rect.top() + (i.1 - gview.y as f32) * gzoom,
                )
            };
            let clamp_to_view = move |i: (f32, f32)| -> (f32, f32) {
                (
                    i.0.clamp(gview.x as f32, (gview.x + gview.w) as f32),
                    i.1.clamp(gview.y as f32, (gview.y + gview.h) as f32),
                )
            };

            // ----- panning -----
            let pal = palette_rect(screen);
            let zoom_r = zoom_rect(screen);
            let shape_pop = shapes_pop_rect(screen);
            let shapes_tool = ed.tool == Tool::Shapes;
            let over_ui = move |m: Pos2| -> bool {
                pal.contains(m)
                    || zoom_r.contains(m)
                    || (shapes_tool && shape_pop.contains(m))
                    || m.y < TITLEBAR_H + TOOLBAR_H
            };
            let pan_gesture = (space_down && down) || middle_down;
            if pan_gesture {
                let d = ctx.input(|i| i.pointer.delta());
                ed.pan += d;
            } else if !pan_gesture {
                // clamp pan so the image can never be lost completely
                let lim_x = img_size.x * 0.5 + ws.width() * 0.45;
                let lim_y = img_size.y * 0.5 + ws.height() * 0.45;
                ed.pan.x = ed.pan.x.clamp(-lim_x, lim_x);
                ed.pan.y = ed.pan.y.clamp(-lim_y, lim_y);
            }
            if pan_gesture {
                ctx.set_cursor_icon(CursorIcon::Grabbing);
            }
            let panning = pan_gesture;

            // ----- text input for pending annotation -----
            if !modal_open && ed.pending_text.is_some() {
                let evs = ctx.input(|i| i.events.clone());
                let mut commit = false;
                let mut cancel = false;
                for e in evs {
                    match e {
                        Event::Text(t) => {
                            if let Some(pt) = &mut ed.pending_text {
                                for ch in t.chars() {
                                    if !ch.is_control() && pt.text.chars().count() < 200 {
                                        pt.text.push(ch);
                                    }
                                }
                            }
                        }
                        Event::Key { key: Key::Backspace, pressed: true, .. } => {
                            if let Some(pt) = &mut ed.pending_text {
                                pt.text.pop();
                            }
                        }
                        Event::Key { key: Key::Enter, pressed: true, .. } => commit = true,
                        Event::Key { key: Key::Escape, pressed: true, .. } => cancel = true,
                        _ => {}
                    }
                }
                if cancel {
                    ed.pending_text = None;
                } else if commit {
                    ed.commit_pending_text();
                    ed.dirty = true;
                }
            }

            // ----- pointer editing on the image -----
            let mut dirty_after = false;
            // finish drag when mouse released or no longer down
            if ed.drag.is_some() && (released || (!down && !panning && ed.tool != Tool::Crop)) && !matches!(ed.drag, Some(Drag::Crop { .. })) {
                if let Some(d) = ed.drag.take() {
                    match d {
                        Drag::Stroke { pts } if !pts.is_empty() => {
                            ed.push_undo();
                            match ed.tool {
                                Tool::Marker => ed.annots.push(Annot::Marker { color: ed.color(), width: marker_width(ed.size_idx), pts }),
                                Tool::Eraser => ed.annots.push(Annot::Erase { width: eraser_width(ed.size_idx), pts }),
                                _ => ed.annots.push(Annot::Stroke { color: ed.color(), width: pen_width(ed.size_idx), pts }),
                            }
                            dirty_after = true;
                        }
                        Drag::Shape { a, b } => {
                            let dist = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
                            if dist >= 3.0 {
                                ed.push_undo();
                                ed.annots.push(Annot::Shape { kind: ed.shape_kind, color: ed.color(), width: pen_width(ed.size_idx), a, b });
                            }
                            dirty_after = true;
                        }
                        _ => {}
                    }
                }
            }
            // crop release (always handled, even if pointer left the image)
            let crop_pts = match &ed.drag {
                Some(Drag::Crop { a, b }) => Some((*a, *b)),
                _ => None,
            };
            if let Some((a, b)) = crop_pts {
                if released || !down {
                    ed.drag = None;
                    let x0 = a.0.min(b.0).round() as i32;
                    let y0 = a.1.min(b.1).round() as i32;
                    let x1 = a.0.max(b.0).round() as i32;
                    let y1 = a.1.max(b.1).round() as i32;
                    let vx0 = x0.clamp(ed.view.x, ed.view.x + ed.view.w);
                    let vy0 = y0.clamp(ed.view.y, ed.view.y + ed.view.h);
                    let vx1 = x1.clamp(ed.view.x, ed.view.x + ed.view.w);
                    let vy1 = y1.clamp(ed.view.y, ed.view.y + ed.view.h);
                    if vx1 - vx0 >= 8 && vy1 - vy0 >= 8 {
                        ed.push_undo();
                        ed.view = ViewRect { x: vx0, y: vy0, w: vx1 - vx0, h: vy1 - vy0 };
                        ed.pan = Vec2::ZERO;
                        ed.fit_pending = true;
                        ed.drag = None;
                        dirty_after = true;
                    }
                }
            }

            if let Some(m) = ptr {
                if pressed && !panning && !over_ui(m) && img_rect.contains(m) {
                    let ip = to_img(m);
                    let ipc = clamp_to_view(ip);
                    match ed.tool {
                        Tool::Pen | Tool::Marker | Tool::Eraser => {
                            ed.commit_pending_text();
                            ed.drag = Some(Drag::Stroke { pts: vec![ipc] });
                            dirty_after = true;
                        }
                        Tool::Shapes => {
                            ed.commit_pending_text();
                            ed.drag = Some(Drag::Shape { a: ipc, b: ipc });
                            dirty_after = true;
                        }
                        Tool::Crop => {
                            ed.commit_pending_text();
                            ed.drag = Some(Drag::Crop { a: ipc, b: ipc });
                        }
                        Tool::Text => {
                            if ed.pending_text.is_some() {
                                ed.commit_pending_text();
                            }
                            ed.pending_text = Some(PendingText { pos: ipc, text: String::new() });
                            ed.dirty = true;
                        }
                    }
                } else if down && ed.drag.is_some() && !panning {
                    let ipc = clamp_to_view(to_img(m));
                    match &mut ed.drag {
                        Some(Drag::Stroke { pts }) => {
                            if let Some(&(lx, ly)) = pts.last() {
                                let d = ((ipc.0 - lx).powi(2) + (ipc.1 - ly).powi(2)).sqrt();
                                if d >= 1.4 {
                                    pts.push(ipc);
                                    dirty_after = true;
                                }
                            }
                        }
                        Some(Drag::Shape { b, .. }) => {
                            if b.0 != ipc.0 || b.1 != ipc.1 {
                                *b = ipc;
                                dirty_after = true;
                            }
                        }
                        Some(Drag::Crop { b, .. }) => {
                            *b = ipc;
                        }
                        None => {}
                    }
                }
                // right click with crop/pending pan? cancel pending text
                if secondary {
                    if ed.pending_text.is_some() {
                        ed.pending_text = None;
                    }
                }
                // Ctrl+scroll fallback when egui consumed it into zoom_delta
                if ctrl && ws.contains(m) {
                    let zd = ctx.input(|i| i.zoom_delta());
                    if (zd - 1.0).abs() > 0.001 {
                        // zoom_delta is relative to last frame; applied via raw scroll above when present
                    }
                }
            }
            if dirty_after {
                ed.dirty = true;
            }

            // ----- render preview -----
            ed.ensure_preview(ctx);

            // ----- toolbar background -----
            let toolbar = Rect::from_min_max(pos2(screen.left(), TITLEBAR_H), pos2(screen.right(), TITLEBAR_H + TOOLBAR_H));
            p.rect_filled(toolbar, 0, Color32::from_rgba_unmultiplied(255, 255, 255, 5));
            p.line_segment([pos2(toolbar.left(), toolbar.bottom() - 0.5), pos2(toolbar.right(), toolbar.bottom() - 0.5)], Stroke::new(1.0_f32, theme::border()));

            // ----- workspace background + dot grid -----
            p.rect_filled(ws, 0, theme::WORKSPACE_BG);
            if let Some(dg) = &ed.dotgrid {
                let tile = 352.0;
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(ws.width() / tile, ws.height() / tile));
                p.image(dg.id(), ws, uv, Color32::WHITE);
            }
            let wp = p.with_clip_rect(ws.intersect(screen));

            // image shadow & border
            widgets::glow(&wp, img_rect, 6, [0, 26], 64, theme::black(0.68));
            wp.rect_filled(img_rect.expand(1.0), CornerRadius::same(6), theme::white(0.13));
            if let Some(tex) = &ed.preview {
                wp.image(tex.id(), img_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            // keep image area clipped, plus a subtle border highlight
            let imgp = wp.with_clip_rect(img_rect.intersect(ws));
            imgp.rect_stroke(img_rect, CornerRadius::same(6), Stroke::new(1.0_f32, theme::white(0.08)), StrokeKind::Inside);

            // pending text overlay
            if let Some(pt) = &ed.pending_text {
                let sp = to_screen(pt.pos);
                let fs = text_size(ed.size_idx) * ed.zoom;
                let col = ed.preview_color();
                let tw = export::text_width(&pt.text, fs, true);
                let box_w = (tw.max(fs * 2.6) + 18.0).max(60.0);
                let box_rect = Rect::from_min_size(pos2(sp.x, sp.y), vec2(box_w, fs * 1.42 + 8.0));
                // dashed selection box
                let dash = 5.0;
                let gap = 3.0;
                let mut x = box_rect.left();
                while x < box_rect.right() {
                    let xe = (x + dash).min(box_rect.right());
                    wp.line_segment([pos2(x, box_rect.top()), pos2(xe, box_rect.top())], Stroke::new(1.3_f32, theme::ACCENT));
                    wp.line_segment([pos2(x, box_rect.bottom()), pos2(xe, box_rect.bottom())], Stroke::new(1.3_f32, theme::ACCENT));
                    x += dash + gap;
                }
                let mut y = box_rect.top();
                while y < box_rect.bottom() {
                    let ye = (y + dash).min(box_rect.bottom());
                    wp.line_segment([pos2(box_rect.left(), y), pos2(box_rect.left(), ye)], Stroke::new(1.3_f32, theme::ACCENT));
                    wp.line_segment([pos2(box_rect.right(), y), pos2(box_rect.right(), ye)], Stroke::new(1.3_f32, theme::ACCENT));
                    y += dash + gap;
                }
                if pt.text.is_empty() {
                    wp.text(pos2(sp.x + 4.0, sp.y + 1.0), Align2::LEFT_TOP, "Type…", theme::bold(fs), theme::fade(col, 0.45));
                } else {
                    wp.text(pos2(sp.x + 4.0, sp.y + 1.0), Align2::LEFT_TOP, &pt.text, theme::bold(fs), col);
                }
                let blink = ((ctx.input(|i| i.time) * 1.8) as i64) % 2 == 0;
                if blink || !pt.text.is_empty() {
                    let cx = sp.x + 4.0 + tw + 1.5;
                    wp.line_segment([pos2(cx, sp.y + 3.0), pos2(cx, sp.y + fs * 1.15 + 1.0)], Stroke::new(1.6_f32, col));
                }
            }

            // crop overlay
            if let Some(Drag::Crop { a, b }) = &ed.drag {
                let pa = to_screen(*a);
                let pb = to_screen(*b);
                let cr = Rect::from_two_pos(pa, pb).intersect(img_rect);
                // dim outside crop within workspace
                let dim = theme::black(0.50);
                if cr.top() > ws.top() {
                    wp.rect_filled(Rect::from_min_max(ws.left_top(), pos2(ws.right(), cr.top())), 0, dim);
                }
                if cr.bottom() < ws.bottom() {
                    wp.rect_filled(Rect::from_min_max(pos2(ws.left(), cr.bottom()), ws.right_bottom()), 0, dim);
                }
                if cr.left() > ws.left() {
                    wp.rect_filled(Rect::from_min_max(pos2(ws.left(), cr.top()), pos2(cr.left(), cr.bottom())), 0, dim);
                }
                if cr.right() < ws.right() {
                    wp.rect_filled(Rect::from_min_max(pos2(cr.right(), cr.top()), pos2(ws.right(), cr.bottom())), 0, dim);
                }
                wp.rect_stroke(cr.expand(1.0), CornerRadius::same(2), Stroke::new(2.0_f32, theme::ACCENT), StrokeKind::Middle);
                for hp in [cr.left_top(), cr.right_top(), cr.right_bottom(), cr.left_bottom()] {
                    wp.circle_filled(hp, 5.0, Color32::WHITE);
                }
            }

            // ----- toolbar widgets -----
            for h in &hits {
                let hov = ptr.map(|m| h.rect.contains(m)).unwrap_or(false);
                match h.btn {
                    Btn::Tool(t) => {
                        let active = ed.tool == t;
                        let r = h.rect;
                        if active {
                            p.rect_filled(r, CornerRadius::same(9), theme::accent_a(0.14));
                            p.rect_stroke(r, CornerRadius::same(9), Stroke::new(1.0_f32, theme::accent_a(0.35)), StrokeKind::Inside);
                        } else if hov {
                            p.rect_filled(r, CornerRadius::same(9), theme::white(0.06));
                        }
                        let col = if active { theme::ACCENT } else if hov { theme::TEXT } else { theme::TEXT2 };
                        icons::draw_centered(&p, t.icon(), r.center(), 19.0, col, None);
                    }
                    Btn::Undo | Btn::Redo => {
                        let enabled = match h.btn {
                            Btn::Undo => !ed.undo.is_empty(),
                            Btn::Redo => !ed.redo.is_empty(),
                            _ => false,
                        };
                        let r = h.rect;
                        if hov && enabled {
                            p.rect_filled(r, CornerRadius::same(9), theme::white(0.06));
                        }
                        let col = if enabled { if hov { theme::TEXT } else { theme::TEXT2 } } else { theme::TEXT3 };
                        icons::draw_centered(&p, if matches!(h.btn, Btn::Undo) { "undo" } else { "redo" }, r.center(), 19.0, col, None);
                    }
                    Btn::Ocr => {
                        let r = h.rect;
                        let fill = if hov { Color32::from_rgb(0x35, 0x35, 0x3f) } else { theme::SURFACE };
                        widgets::card(&p, r, 8, fill, theme::border2());
                        icons::draw_centered(&p, "ocr", pos2(r.left() + 13.0 + 8.0, r.center().y), 16.0, theme::TEXT, None);
                        p.text(pos2(r.left() + 13.0 + 8.0 + 8.0 + 7.0, r.center().y), Align2::LEFT_CENTER, "OCR", theme::semi(12.5), theme::TEXT);
                    }
                    Btn::Copy => {
                        let r = h.rect;
                        let fill = if hov { Color32::from_rgb(0x35, 0x35, 0x3f) } else { theme::SURFACE };
                        widgets::card(&p, r, 8, fill, theme::border2());
                        icons::draw_centered(&p, "copy", pos2(r.left() + 13.0 + 8.0, r.center().y), 16.0, theme::TEXT, None);
                        p.text(pos2(r.left() + 13.0 + 8.0 + 8.0 + 7.0, r.center().y), Align2::LEFT_CENTER, "Copy", theme::semi(12.5), theme::TEXT);
                    }
                    Btn::Save => {
                        let r = h.rect;
                        widgets::glow(&p, r, 8, [0, 7], 18, theme::accent_a(0.45));
                        let fill = if hov { Color32::from_rgb(0x5c, 0xc9, 0xff) } else { Color32::from_rgb(0x4a, 0xb9, 0xf8) };
                        p.rect(r, CornerRadius::same(8), fill, Stroke::new(1.0_f32, theme::white(0.28)), StrokeKind::Inside);
                        let ink = Color32::from_rgb(0x04, 0x23, 0x30);
                        icons::draw_centered(&p, "save", pos2(r.left() + 13.0 + 8.0, r.center().y), 16.0, ink, None);
                        p.text(pos2(r.left() + 13.0 + 8.0 + 8.0 + 7.0, r.center().y), Align2::LEFT_CENTER, "Save", theme::semi(12.5), ink);
                    }
                    _ => {}
                }
            }
            // separators in tool row (positions relative to Pen/Marker/Eraser...)
            // derive separator centers from specific gaps between tool buttons
            let separators = [3usize, 7usize];
            let tool_hits: Vec<&Hit> = hits.iter().filter(|h| matches!(h.btn, Btn::Tool(_) | Btn::Undo | Btn::Redo)).collect();
            // tool_hits order: 6 tools, undo, redo
            for idx in separators {
                if idx == 3 {
                    let right = tool_hits[2].rect.right();
                    let left = tool_hits[3].rect.left();
                    let x = (right + left) * 0.5;
                    let y = TITLEBAR_H + TOOLBAR_H * 0.5;
                    p.line_segment([pos2(x, y - 11.0), pos2(x, y + 11.0)], Stroke::new(1.0_f32, theme::border2()));
                } else {
                    let right = tool_hits[5].rect.right();
                    let left = tool_hits[6].rect.left();
                    let x = (right + left) * 0.5;
                    let y = TITLEBAR_H + TOOLBAR_H * 0.5;
                    p.line_segment([pos2(x, y - 11.0), pos2(x, y + 11.0)], Stroke::new(1.0_f32, theme::border2()));
                }
            }

            // Tooltip under toolbar for hovered tool / undo / redo
            if let Some(hb) = hovered {
                let tip = match hb {
                    Btn::Tool(t) => Some(format!("{}  ·  {}", t.label(), t.shortcut())),
                    Btn::Undo => Some("Undo  ·  Ctrl+Z".to_string()),
                    Btn::Redo => Some("Redo  ·  Ctrl+Y".to_string()),
                    Btn::Ocr => Some("Extract text with Windows OCR  ·  Ctrl+Shift+O".to_string()),
                    _ => None,
                };
                if let Some(tip) = tip {
                    if let Some(h) = hits.iter().find(|x| x.btn == hb) {
                        let w = export::text_width(&tip, 11.5, false) + 24.0;
                        let tr = Rect::from_min_size(pos2((h.rect.center().x - w * 0.5).clamp(screen.left() + 8.0, screen.right() - w - 8.0), TITLEBAR_H + TOOLBAR_H + 8.0), vec2(w, 26.0));
                        widgets::glow(&p, tr, 8, [0, 8], 18, theme::black(0.45));
                        p.rect(tr, CornerRadius::same(8), Color32::from_rgba_unmultiplied(38, 38, 45, 248), Stroke::new(1.0_f32, theme::border2()), StrokeKind::Inside);
                        p.text(tr.center(), Align2::CENTER_CENTER, tip, theme::regular(11.5), theme::TEXT2);
                    }
                }
            }

            // ----- palette & zoom -----
            p.rect_filled(Rect::from_min_max(screen.left_top(), pos2(screen.right(), TITLEBAR_H)), 0, Color32::TRANSPARENT);
            // dark gradient at bottom of workspace to separate palette slightly
            widgets::glow(&p, pal, 14, [0, 16], 44, theme::black(0.58));
            p.rect(pal, CornerRadius::same(14), Color32::from_rgba_unmultiplied(38, 38, 45, 248), Stroke::new(1.0_f32, theme::border2()), StrokeKind::Inside);
            // shape chooser backdrop (must sit behind the shape buttons)
            if ed.tool == Tool::Shapes {
                let pop = shapes_pop_rect(screen);
                widgets::glow(&p, pop, 10, [0, 10], 24, theme::black(0.45));
                p.rect(pop, CornerRadius::same(10), Color32::from_rgba_unmultiplied(38, 38, 45, 248), Stroke::new(1.0_f32, theme::border2()), StrokeKind::Inside);
                p.text(pos2(pop.left() + 10.0, pop.top() - 4.0), Align2::LEFT_BOTTOM, "Shape", theme::regular(10.5), theme::TEXT3);
            }
            // zoom backdrop (behind the − / 100% / + controls)
            widgets::glow(&p, zoom_r, 10, [0, 8], 20, theme::black(0.4));
            p.rect(zoom_r, CornerRadius::same(10), Color32::from_rgba_unmultiplied(32, 32, 38, 240), Stroke::new(1.0_f32, theme::border2()), StrokeKind::Inside);
            for h in &hits {
                match h.btn {
                    Btn::Color(i) => {
                        let c = export::PALETTE[i];
                        let col = Color32::from_rgb(c[0], c[1], c[2]);
                        let ctr = h.visual.center();
                        if ed.color_idx == i {
                            p.circle_stroke(ctr, 12.5, Stroke::new(2.0_f32, theme::ACCENT));
                        }
                        p.circle_filled(ctr, 9.0, col);
                        p.circle_stroke(ctr, 8.5, Stroke::new(1.0_f32, theme::white(0.18)));
                    }
                    Btn::Size(i) => {
                        let r = h.rect;
                        let active = ed.size_idx == i;
                        if active {
                            p.rect_filled(r, CornerRadius::same(8), theme::accent_a(0.14));
                            p.rect_stroke(r, CornerRadius::same(8), Stroke::new(1.0_f32, theme::accent_a(0.40)), StrokeKind::Inside);
                        } else if ptr.map(|m| r.contains(m)).unwrap_or(false) {
                            p.rect_filled(r, CornerRadius::same(8), theme::white(0.06));
                        }
                        let d = [6.0, 10.0, 14.0][i];
                        p.circle_filled(r.center(), d * 0.5, if active { theme::ACCENT } else { Color32::from_rgb(0xe9, 0xe9, 0xf0) });
                    }
                    Btn::Shape(k) => {
                        let r = h.rect;
                        let active = ed.shape_kind == k;
                        if active {
                            p.rect_filled(r, CornerRadius::same(7), theme::accent_a(0.16));
                            p.rect_stroke(r, CornerRadius::same(7), Stroke::new(1.0_f32, theme::accent_a(0.45)), StrokeKind::Inside);
                        } else if ptr.map(|m| r.contains(m)).unwrap_or(false) {
                            p.rect_filled(r, CornerRadius::same(7), theme::white(0.07));
                        }
                        p.text(r.center(), Align2::CENTER_CENTER, k.label(), theme::semi(11.5), if active { theme::ACCENT } else { theme::TEXT2 });
                    }
                    Btn::ZoomOut | Btn::ZoomIn | Btn::ZoomReset => {
                        let r = h.rect;
                        let active_zoom = ctx.input(|i| i.time).fract() < 2.0;
                        let _ = active_zoom;
                        if ptr.map(|m| r.contains(m)).unwrap_or(false) {
                            p.rect_filled(r, CornerRadius::same(7), theme::white(0.07));
                        }
                        if matches!(h.btn, Btn::ZoomOut) {
                            p.text(r.center(), Align2::CENTER_CENTER, "−", theme::regular(16.0), theme::TEXT2);
                        } else if matches!(h.btn, Btn::ZoomIn) {
                            p.text(r.center(), Align2::CENTER_CENTER, "+", theme::regular(16.0), theme::TEXT2);
                        } else {
                            p.text(r.center(), Align2::CENTER_CENTER, format!("{:.0}%", ed.zoom * 100.0), theme::semi(12.5), theme::TEXT);
                        }
                    }
                    _ => {}
                }
            }
            // palette divider
            let div_x = (pal.left() + 14.0 + 6.0 * 18.0 + 5.0 * 10.0 + 10.0 + 2.5).round();
            p.line_segment([pos2(div_x, pal.center().y - 10.0), pos2(div_x, pal.center().y + 10.0)], Stroke::new(1.0_f32, theme::white(0.13)));

            // ----- subtle hints -----
            let hint = if panning { "Release to drop · drag with Space or middle mouse to pan".to_string() } else if let Some(Drag::Crop { .. }) = &ed.drag { "Release to apply crop".to_string() } else { format!("{}  ·  {}", ed.tool.label(), ed.tool.hint()) };
            let hint_w = export::text_width(&hint, 11.5, false) + 22.0;
            let hr = Rect::from_min_size(pos2(ws.left() + 16.0, ws.top() + 12.0), vec2(hint_w, 25.0));
            p.rect(hr, CornerRadius::same(8), Color32::from_rgba_unmultiplied(22, 22, 28, 185), Stroke::new(1.0_f32, theme::border()), StrokeKind::Inside);
            p.text(pos2(hr.left() + 11.0, hr.center().y), Align2::LEFT_CENTER, hint, theme::regular(11.5), theme::TEXT2);

            // shortkeys text top right of workspace
            let keys = "P Pen   H Highlighter   E Eraser   C Crop   T Text   R Shapes";
            p.text(pos2(ws.right() - 18.0, ws.top() + 24.5), Align2::RIGHT_CENTER, keys, theme::regular(11.0), theme::TEXT3);

            // cursor
            if !panning && ed.pending_text.is_none() {
                if let Some(m) = ptr {
                    if ws.contains(m) && !over_ui(m) {
                        ctx.set_cursor_icon(match ed.tool {
                            Tool::Text => CursorIcon::Text,
                            _ => CursorIcon::Crosshair,
                        });
                    }
                }
            }

            // ----- toast -----
            if let Some((msg, at)) = &ed.toast {
                if at.elapsed().as_secs_f32() < 2.8 {
                    let w = export::text_width(msg, 12.0, true) + 52.0;
                    let tr = Rect::from_min_size(pos2((screen.center().x - w * 0.5).round(), ws.top() + 14.0), vec2(w, 34.0));
                    widgets::glow(&p, tr, 17, [0, 10], 26, theme::black(0.5));
                    p.rect(tr, CornerRadius::same(17), Color32::from_rgba_unmultiplied(28, 29, 35, 250), Stroke::new(1.0_f32, theme::border2()), StrokeKind::Inside);
                    let ok = !msg.to_lowercase().contains("could not") && !msg.to_lowercase().contains("unavailable") && !msg.to_lowercase().contains("failed");
                    icons::draw_centered(&p, if ok { "check" } else { "x" }, pos2(tr.left() + 22.0, tr.center().y), 15.0, if ok { theme::GREEN } else { theme::RED }, None);
                    p.text(pos2(tr.left() + 36.0, tr.center().y), Align2::LEFT_CENTER, msg, theme::semi(12.0), theme::TEXT);
                    ctx.request_repaint_after(std::time::Duration::from_millis(150));
                } else {
                    ed.toast = None;
                }
            }
        });

    if modal_open && ed.ocr.is_some() {
        ocr_modal(ctx, ed);
    }

    event
}

/// Geometry of the OCR modal for a given editor screen rect.
struct OcrLayout {
    panel: Rect,
    body: Rect,
    x: Rect,
    copy: Rect,
    close: Rect,
    btn_cy: f32,
}

fn ocr_layout(screen: Rect) -> OcrLayout {
    let pw = (screen.width() - 120.0).clamp(420.0, 720.0);
    let ph = (screen.height() - 140.0).clamp(320.0, 480.0);
    let panel = Rect::from_center_size(screen.center() + vec2(0.0, 4.0), vec2(pw, ph));
    let pad = 22.0;
    let x = Rect::from_min_size(pos2(panel.right() - pad - 30.0, panel.top() + 21.0), vec2(30.0, 30.0));
    let body = Rect::from_min_max(pos2(panel.left() + pad, panel.top() + 84.0), pos2(panel.right() - pad, panel.bottom() - 66.0));
    let btn_cy = panel.bottom() - 36.0;
    let copy_tw = export::text_width("Copy text", 12.5, true).max(export::text_width("Copied!", 12.5, true));
    let copy_w = 14.0 + 15.0 + 7.0 + copy_tw + 16.0;
    let copy = Rect::from_min_size(pos2(panel.right() - pad - copy_w, btn_cy - 18.0), vec2(copy_w, 36.0));
    let close_w = export::text_width("Close", 12.5, true) + 30.0;
    let close = Rect::from_min_size(pos2(copy.left() - 10.0 - close_w, btn_cy - 18.0), vec2(close_w, 36.0));
    OcrLayout { panel, body, x, copy, close, btn_cy }
}

/// Painted modal showing the OCR result with selectable text, Copy and Close.
fn ocr_modal(ctx: &egui::Context, ed: &mut EditorState) {
    let id = ed.id;
    let Some(mut panel) = ed.ocr.take() else { return };

    // Poll the OCR worker thread.
    if panel.running {
        let mut done = None;
        if let Some(rx) = &panel.rx {
            match rx.try_recv() {
                Ok(res) => done = Some(res),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    done = Some(Err("OCR stopped unexpectedly. Please try again.".to_string()));
                }
            }
        }
        if let Some(res) = done {
            panel.running = false;
            panel.rx = None;
            match res {
                Ok(text) => {
                    panel.text = text;
                    panel.focus_pending = true;
                }
                Err(e) => panel.error = Some(e),
            }
        }
    }

    let screen = ctx.screen_rect();
    let dim = theme::black(0.56);
    let mut close = false;
    let mut do_copy = false;
    let copied_fresh = panel.copied_at.map(|t| t.elapsed().as_secs_f32() < 1.6).unwrap_or(false);
    if copied_fresh {
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }

    // Modal keyboard handling (the editor shortcuts are disabled while it is open).
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        close = true;
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::C))
        && !panel.running
        && panel.error.is_none()
        && !panel.text.is_empty()
    {
        do_copy = true;
    }

    let layout = ocr_layout(screen);
    let panel_rect = layout.panel;
    let body = layout.body;
    let x_rect = layout.x;
    let copy_rect = layout.copy;
    let close_rect = layout.close;
    let btn_cy = layout.btn_cy;
    let pad = 22.0;

    let text_id = Id::new(("ocr-text", id));
    if panel.focus_pending && !panel.running && panel.error.is_none() && !panel.text.is_empty() {
        ctx.memory_mut(|m| m.request_focus(text_id));
        panel.focus_pending = false;
    }

    let mut text_changed = false;

    egui::Area::new(Id::new(("ocr-modal", id)))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (full, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            let p = ui.painter().clone();
            p.rect_filled(full, 0, dim);

            // Dialog card
            widgets::glow(&p, panel_rect, 16, [0, 18], 48, theme::black(0.62));
            p.rect(
                panel_rect,
                CornerRadius::same(14),
                Color32::from_rgb(0x24, 0x24, 0x2c),
                Stroke::new(1.0_f32, theme::border2()),
                StrokeKind::Inside,
            );

            // Header: badge, title and live subtitle
            let badge = Rect::from_min_size(pos2(panel_rect.left() + pad, panel_rect.top() + 18.0), vec2(36.0, 36.0));
            p.rect_filled(badge, CornerRadius::same(10), theme::accent_a(0.14));
            p.rect_stroke(badge, CornerRadius::same(10), Stroke::new(1.0_f32, theme::accent_a(0.32)), StrokeKind::Inside);
            icons::draw_centered(&p, "ocr", badge.center(), 20.0, theme::ACCENT, None);
            let tx0 = badge.right() + 12.0;
            p.text(pos2(tx0, badge.top() + 10.5), Align2::LEFT_CENTER, "Extracted text", theme::semi(15.5), theme::TEXT);
            let sub = if panel.running {
                "Windows OCR · reading the current snip…".to_string()
            } else if panel.error.is_some() {
                "Windows OCR · couldn't read text".to_string()
            } else if panel.text.trim().is_empty() {
                "Windows OCR · no text found".to_string()
            } else {
                let chars = panel.text.chars().count();
                let words = panel.text.split_whitespace().count();
                format!(
                    "Windows OCR · {chars} character{} · {words} word{}",
                    if chars == 1 { "" } else { "s" },
                    if words == 1 { "" } else { "s" }
                )
            };
            p.text(pos2(tx0, badge.top() + 27.0), Align2::LEFT_CENTER, sub, theme::regular(11.5), theme::TEXT2);

            // Close X in the header
            let ptr = ctx.input(|i| i.pointer.hover_pos());
            let x_hov = ptr.map(|m| x_rect.contains(m)).unwrap_or(false);
            if x_hov {
                p.rect_filled(x_rect, CornerRadius::same(8), theme::white(0.08));
            }
            icons::draw_centered(&p, "x", x_rect.center(), 13.0, if x_hov { theme::TEXT } else { theme::TEXT2 }, None);
            let x_resp = ui.interact(x_rect, Id::new(("ocr-close-x", id)), Sense::click());
            if x_resp.hovered() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            if x_resp.clicked() {
                close = true;
            }

            // Divider
            let div_y = panel_rect.top() + 68.0;
            p.line_segment(
                [pos2(panel_rect.left() + pad, div_y), pos2(panel_rect.right() - pad, div_y)],
                Stroke::new(1.0_f32, theme::white(0.07)),
            );

            // Body box
            let focused = ctx.memory(|m| m.has_focus(text_id));
            let has_text = !panel.text.trim().is_empty();
            let active_text = !panel.running && panel.error.is_none() && has_text;
            let border_col = if focused && active_text { theme::accent_a(0.45) } else { theme::border() };
            p.rect(
                body,
                CornerRadius::same(10),
                Color32::from_rgb(0x1a, 0x1a, 0x20),
                Stroke::new(1.0_f32, border_col),
                StrokeKind::Inside,
            );

            if panel.running {
                let cx = body.center().x;
                let cy = body.center().y;
                p.text(pos2(cx, cy - 12.0), Align2::CENTER_CENTER, "Reading text…", theme::regular(13.0), theme::TEXT2);
                let t = panel.started.elapsed().as_secs_f32();
                let track_w = 180.0;
                let bar_w = 54.0;
                let x0 = cx - track_w * 0.5;
                let y0 = cy + 14.0;
                p.rect_filled(Rect::from_min_size(pos2(x0, y0), vec2(track_w, 3.0)), CornerRadius::same(2), theme::white(0.09));
                let phase = (t * 1.1) % 1.0;
                let slide = if phase < 0.5 { phase * 2.0 } else { (1.0 - phase) * 2.0 };
                let x = x0 + (track_w - bar_w) * slide;
                p.rect_filled(Rect::from_min_size(pos2(x, y0), vec2(bar_w, 3.0)), CornerRadius::same(2), theme::ACCENT);
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            } else if let Some(err) = &panel.error {
                p.circle_filled(pos2(body.center().x, body.top() + 42.0), 17.0, theme::red_a(0.14));
                icons::draw_centered(&p, "x", pos2(body.center().x, body.top() + 42.0), 15.0, theme::RED, None);
                p.text(pos2(body.center().x, body.top() + 77.0), Align2::CENTER_CENTER, "Couldn't extract text", theme::semi(14.0), theme::TEXT);
                let wrap = (body.width() - 64.0).max(120.0);
                let g = p.layout(err.clone(), theme::regular(12.5), theme::TEXT2, wrap);
                let gw = g.size().x;
                p.galley(pos2(body.center().x - gw * 0.5, body.top() + 95.0), g, theme::TEXT2);
            } else if !has_text {
                p.text(pos2(body.center().x, body.center().y - 10.0), Align2::CENTER_CENTER, "No text found", theme::semi(14.0), theme::TEXT2);
                p.text(
                    pos2(body.center().x, body.center().y + 12.0),
                    Align2::CENTER_CENTER,
                    "Try a sharper crop or larger, clearly visible text.",
                    theme::regular(11.5),
                    theme::TEXT3,
                );
            } else {
                let rows = ((body.height() - 20.0) / 19.0).floor().max(4.0) as usize;
                ui.scope_builder(UiBuilder::new().max_rect(body.shrink(1.0)), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("ocr-scroll", id))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let resp = ui.add(
                                TextEdit::multiline(&mut panel.text)
                                    .id(text_id)
                                    .frame(false)
                                    .font(theme::regular(13.5))
                                    .text_color(theme::TEXT)
                                    .margin(Margin::symmetric(12, 10))
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(rows),
                            );
                            if resp.changed() {
                                text_changed = true;
                            }
                        });
                });
            }

            // Footer buttons
            let can_copy = !panel.running && panel.error.is_none() && has_text;
            let copy_label = if copied_fresh { "Copied!" } else { "Copy text" };
            let copy_hov = can_copy && ptr.map(|m| copy_rect.contains(m)).unwrap_or(false);
            if can_copy {
                if !copied_fresh {
                    widgets::glow(&p, copy_rect, 8, [0, 6], 16, theme::accent_a(if copy_hov { 0.5 } else { 0.3 }));
                }
                let fill = if copied_fresh {
                    Color32::from_rgb(0x33, 0xb8, 0x78)
                } else if copy_hov {
                    Color32::from_rgb(0x5c, 0xc9, 0xff)
                } else {
                    Color32::from_rgb(0x4a, 0xb9, 0xf8)
                };
                p.rect(copy_rect, CornerRadius::same(8), fill, Stroke::new(1.0_f32, theme::white(0.28)), StrokeKind::Inside);
                let ink = Color32::from_rgb(0x04, 0x23, 0x30);
                icons::draw_centered(
                    &p,
                    if copied_fresh { "check" } else { "copy" },
                    pos2(copy_rect.left() + 14.0 + 7.5, copy_rect.center().y),
                    15.0,
                    ink,
                    None,
                );
                p.text(
                    pos2(copy_rect.left() + 14.0 + 15.0 + 7.0, copy_rect.center().y),
                    Align2::LEFT_CENTER,
                    copy_label,
                    theme::semi(12.5),
                    ink,
                );
            } else {
                p.rect(copy_rect, CornerRadius::same(8), theme::SURFACE, Stroke::new(1.0_f32, theme::border()), StrokeKind::Inside);
                icons::draw_centered(&p, "copy", pos2(copy_rect.left() + 14.0 + 7.5, copy_rect.center().y), 15.0, theme::TEXT3, None);
                p.text(
                    pos2(copy_rect.left() + 14.0 + 15.0 + 7.0, copy_rect.center().y),
                    Align2::LEFT_CENTER,
                    copy_label,
                    theme::semi(12.5),
                    theme::TEXT3,
                );
            }
            let copy_resp = ui.interact(copy_rect, Id::new(("ocr-copy", id)), Sense::click());
            if can_copy {
                if copy_resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
                if copy_resp.clicked() {
                    do_copy = true;
                }
            }

            let close_hov = ptr.map(|m| close_rect.contains(m)).unwrap_or(false);
            let close_fill = if close_hov { Color32::from_rgb(0x3b, 0x3b, 0x46) } else { theme::SURFACE };
            p.rect(close_rect, CornerRadius::same(8), close_fill, Stroke::new(1.0_f32, theme::border2()), StrokeKind::Inside);
            p.text(close_rect.center(), Align2::CENTER_CENTER, "Close", theme::semi(12.5), theme::TEXT);
            let close_resp = ui.interact(close_rect, Id::new(("ocr-close", id)), Sense::click());
            if close_resp.hovered() {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            if close_resp.clicked() {
                close = true;
            }

            // Footer hint (or copy error) on the left
            if let Some(err) = &panel.copy_error {
                let max_w = (close_rect.left() - panel_rect.left() - pad - 12.0).max(60.0);
                let t = widgets::truncate(&p, err, theme::regular(11.0), max_w);
                p.text(pos2(panel_rect.left() + pad, btn_cy), Align2::LEFT_CENTER, t, theme::regular(11.0), theme::RED);
            } else {
                let hint = if can_copy { "Esc  Close   ·   Ctrl+C  Copy all" } else { "Esc  Close" };
                p.text(pos2(panel_rect.left() + pad, btn_cy), Align2::LEFT_CENTER, hint, theme::regular(11.0), theme::TEXT3);
            }

            // Clicking the dimmed backdrop closes the modal.
            let pressed_outside = ctx.input(|i| {
                i.pointer.primary_pressed()
                    && i.pointer.hover_pos().map(|m| !panel_rect.contains(m)).unwrap_or(false)
            });
            if pressed_outside {
                close = true;
            }
        });

    if do_copy {
        match ocr::copy_text_to_clipboard(&panel.text) {
            Ok(()) => {
                panel.copied_at = Some(Instant::now());
                panel.copy_error = None;
                ctx.request_repaint();
            }
            Err(e) => {
                panel.copy_error = Some(e);
                panel.copied_at = None;
            }
        }
    }
    if text_changed {
        panel.copied_at = None;
        panel.copy_error = None;
        ctx.request_repaint();
    }
    if !close {
        ed.ocr = Some(panel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, Event as EguiEvent, PointerButton, RawInput};

    const W: f32 = 1240.0;
    const H: f32 = 780.0;
    static CLIP_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn clip_read() -> Option<String> {
        for _ in 0..80 {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                match cb.get_text() {
                    Ok(t) => return Some(t),
                    Err(arboard::Error::ClipboardOccupied) => {}
                    Err(_) => return None,
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        None
    }

    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(W, H))
    }

    fn frame(ctx: &Context, ed: &mut EditorState, events: Vec<EguiEvent>) -> Option<EditorEvent> {
        let raw = RawInput {
            screen_rect: Some(screen()),
            events,
            ..Default::default()
        };
        let mut out = None;
        let _ = ctx.run(raw, |ctx| {
            out = super::ui(ctx, ed);
        });
        out
    }

    fn click(ctx: &Context, ed: &mut EditorState, pos: Pos2) {
        let _ = frame(ctx, ed, vec![EguiEvent::PointerMoved(pos)]);
        let _ = frame(
            ctx,
            ed,
            vec![EguiEvent::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }],
        );
        let _ = frame(
            ctx,
            ed,
            vec![EguiEvent::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }],
        );
        let _ = frame(ctx, ed, vec![]);
    }

    fn key(ctx: &Context, ed: &mut EditorState, key: Key, modifiers: Modifiers) {
        let _ = frame(
            ctx,
            ed,
            vec![EguiEvent::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }],
        );
    }

    fn editor_with_text(text: &str) -> (Context, EditorState) {
        let ctx = Context::default();
        theme::install(&ctx);
        theme::setup_style(&ctx);
        let base = Arc::new(RgbaImage::from_pixel(760, 260, image::Rgba([255, 255, 255, 255])));
        let mut ed = EditorState::new(&ctx, 1, base, None, "ocr-test".into(), std::env::temp_dir());
        ed.annots.push(Annot::Text { pos: (30.0, 60.0), text: text.into(), color: [0, 0, 0, 255], size: 56.0 });
        ed.dirty = true;
        (ctx, ed)
    }

    fn wait_ocr(ctx: &Context, ed: &mut EditorState) -> String {
        for _ in 0..400 {
            let _ = frame(ctx, ed, vec![]);
            if let Some(p) = &ed.ocr {
                if !p.running {
                    assert!(p.error.is_none(), "OCR returned an error: {:?}", p.error);
                    return p.text.clone();
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("OCR did not finish in time");
    }

    #[test]
    fn ocr_button_extracts_composed_text_and_modal_copies_and_closes() {
        let _guard = CLIP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (ctx, mut ed) = editor_with_text("Hello SnipRust OCR");
        let ocr_pos = build_hits(screen(), false).into_iter().find(|h| h.btn == Btn::Ocr).expect("OCR button").rect.center();
        click(&ctx, &mut ed, ocr_pos);
        assert!(ed.ocr.is_some(), "OCR modal should open when the toolbar button is clicked");

        let text = wait_ocr(&ctx, &mut ed);
        assert!(text.contains("Hello"), "OCR result missed 'Hello': {text:?}");
        assert!(text.contains("SnipRust"), "OCR result missed 'SnipRust': {text:?}");
        assert!(text.contains("OCR"), "OCR result missed 'OCR': {text:?}");

        // Ctrl+C copies the extracted text while the modal is open.
        key(&ctx, &mut ed, Key::C, Modifiers::COMMAND);
        let p = ed.ocr.as_ref().expect("modal still open");
        assert!(p.copied_at.is_some() || p.copy_error.is_some(), "Ctrl+C should trigger text copy");
        if p.copy_error.is_none() {
            assert_eq!(clip_read().as_deref(), Some(text.as_str()));
        }

        // Esc closes the modal.
        key(&ctx, &mut ed, Key::Escape, Modifiers::NONE);
        assert!(ed.ocr.is_none(), "Escape should close the OCR modal");
    }

    #[test]
    fn ocr_modal_copy_button_and_backdrop_close() {
        let _guard = CLIP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (ctx, mut ed) = editor_with_text("Copy me 42");
        key(&ctx, &mut ed, Key::O, Modifiers::COMMAND | Modifiers::SHIFT);
        assert!(ed.ocr.is_some(), "Ctrl+Shift+O should open the OCR modal");
        let text = wait_ocr(&ctx, &mut ed);
        assert!(text.contains("Copy") && text.contains("42"), "unexpected OCR text: {text:?}");

        if let Some(p) = &mut ed.ocr {
            p.copied_at = None;
            p.copy_error = None;
        }
        let layout = ocr_layout(screen());
        click(&ctx, &mut ed, layout.copy.center());
        let p = ed.ocr.as_ref().expect("modal still open");
        assert!(p.copied_at.is_some() || p.copy_error.is_some(), "Copy button should trigger text copy");
        if p.copy_error.is_none() {
            assert_eq!(clip_read().as_deref(), Some(text.as_str()));
        }
        assert!(ed.ocr.is_some(), "Copy should not close the modal");

        // Clicking inside the dialog keeps it open; clicking the backdrop closes it.
        click(&ctx, &mut ed, layout.body.center());
        assert!(ed.ocr.is_some());
        click(&ctx, &mut ed, Pos2::new(12.0, 12.0));
        assert!(ed.ocr.is_none(), "backdrop click should close the OCR modal");
    }

    #[test]
    fn ocr_empty_result_shows_empty_state_and_closes_with_x() {
        let ctx = Context::default();
        theme::install(&ctx);
        theme::setup_style(&ctx);
        let base = Arc::new(RgbaImage::from_pixel(400, 160, image::Rgba([255, 255, 255, 255])));
        let mut ed = EditorState::new(&ctx, 2, base, None, "blank".into(), std::env::temp_dir());
        key(&ctx, &mut ed, Key::O, Modifiers::COMMAND | Modifiers::SHIFT);
        let text = wait_ocr(&ctx, &mut ed);
        assert!(text.trim().is_empty(), "blank image should have no text: {text:?}");
        assert!(ed.ocr.as_ref().unwrap().error.is_none());

        // The X button in the header closes the modal.
        click(&ctx, &mut ed, ocr_layout(screen()).x.center());
        assert!(ed.ocr.is_none(), "X button should close the OCR modal");
    }
}
