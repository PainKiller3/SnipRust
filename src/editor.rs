//! SnipRust annotation editor window: pen, highlighter, eraser, crop, text,
//! shapes, undo/redo, zoom and Copy / Save, laid out like the approved mockup.

use crate::capture;
use crate::export::{self, Annot, ShapeKind, ViewRect};
use crate::{icons, theme, widgets};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, Event, Key, Modifiers, Pos2, Rect, Stroke,
    StrokeKind, TextureHandle, TextureOptions, TextureWrapMode, Vec2, ViewportCommand,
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
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Btn {
    Tool(Tool),
    Undo,
    Redo,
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
    let save_rect = Rect::from_min_size(pos2(screen.right() - 22.0 - save_w, tcy - 17.0), vec2(save_w, 34.0));
    let copy_rect = Rect::from_min_size(pos2(save_rect.left() - 8.0 - copy_w, tcy - 17.0), vec2(copy_w, 34.0));
    hits.push(Hit { btn: Btn::Save, rect: save_rect, visual: save_rect });
    hits.push(Hit { btn: Btn::Copy, rect: copy_rect, visual: copy_rect });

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
            let (ptr, pressed, down, released, secondary, raw_scroll, ctrl, shift, space_down, middle_down) = ctx.input(|i| {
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

            // ----- keyboard shortcuts -----
            if ed.pending_text.is_none() {
                let undo = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
                let redo1 = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z));
                let redo2 = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Y));
                let copy = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::C));
                let save = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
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
            if ed.pending_text.is_some() {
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

    event
}
