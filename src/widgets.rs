//! Small custom-painted UI helpers shared by all windows.

use crate::theme;
use eframe::egui::epaint::Shadow;
use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

/// A keyboard-key chip like `Esc` or `Win`.
pub fn kbd_size(painter: &Painter, text: &str) -> Vec2 {
    let g = painter.layout_no_wrap(text.to_string(), theme::regular(11.0), theme::TEXT2);
    vec2(g.size().x + 13.0, 21.0)
}

pub fn kbd_at(painter: &Painter, min: Pos2, text: &str) -> Rect {
    let size = kbd_size(painter, text);
    let rect = Rect::from_min_size(min, size);
    let cr = CornerRadius::same(5);
    painter.rect(rect, cr, Color32::from_rgb(0x2c, 0x2c, 0x34), Stroke::new(1.0_f32, theme::white(0.14)), StrokeKind::Inside);
    // bottom highlight to mimic the 2px bottom border of the mockup keys
    painter.line_segment(
        [pos2(rect.left() + 3.5, rect.bottom() - 1.5), pos2(rect.right() - 3.5, rect.bottom() - 1.5)],
        Stroke::new(1.5_f32, theme::white(0.16)),
    );
    painter.text(rect.center() - vec2(0.0, 0.5), Align2::CENTER_CENTER, text, theme::regular(11.0), theme::TEXT2);
    rect
}

/// Soft drop shadow behind a rounded rectangle.
pub fn shadow(painter: &Painter, rect: Rect, radius: u8, offset: [i8; 2], blur: u8, alpha: f32) {
    let sh = Shadow { offset, blur, spread: 0, color: Color32::from_black_alpha((alpha.clamp(0.0, 1.0) * 255.0) as u8) };
    painter.add(sh.as_shape(rect, CornerRadius::same(radius)));
}

/// Rounded rect with border, inside stroke.
pub fn card(painter: &Painter, rect: Rect, radius: u8, fill: Color32, border: Color32) {
    painter.rect(rect, CornerRadius::same(radius), fill, Stroke::new(1.0_f32, border), StrokeKind::Inside);
}

/// Truncate text with an ellipsis so it fits `max_w` at `font`.
pub fn truncate(painter: &Painter, text: &str, font: FontId, max_w: f32) -> String {
    if painter.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE).size().x <= max_w {
        return text.to_string();
    }
    let mut s: String = text.to_string();
    while s.chars().count() > 1 {
        s.pop();
        let candidate = format!("{}…", s.trim_end());
        if painter.layout_no_wrap(candidate.clone(), font.clone(), Color32::WHITE).size().x <= max_w {
            return candidate;
        }
    }
    "…".to_string()
}

/// One-line text clipped to `rect` horizontally (ellipsis).
pub fn text_clipped(painter: &Painter, rect: Rect, text: &str, font: FontId, color: Color32, anchor: Align2) -> Rect {
    let t = truncate(painter, text, font.clone(), rect.width());
    let p = match anchor {
        Align2::LEFT_CENTER => pos2(rect.left(), rect.center().y),
        Align2::LEFT_TOP => rect.left_top(),
        Align2::LEFT_BOTTOM => rect.left_bottom(),
        Align2::RIGHT_CENTER => pos2(rect.right(), rect.center().y),
        Align2::RIGHT_TOP => rect.right_top(),
        Align2::RIGHT_BOTTOM => rect.right_bottom(),
        Align2::CENTER_CENTER => rect.center(),
        Align2::CENTER_TOP => rect.center_top(),
        Align2::CENTER_BOTTOM => rect.center_bottom(),
    };
    painter.text(p, anchor, t, font, color)
}

/// Set the pointer cursor when `hovered`.
pub fn hover_cursor(ui: &egui::Ui, resp: &egui::Response) {
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// Simple horizontal fade / overlay dim used in overlays.
pub fn rounded_outline(painter: &Painter, rect: Rect, radius: u8, stroke: Stroke) {
    painter.rect_stroke(rect, CornerRadius::same(radius), stroke, StrokeKind::Inside);
}

/// Coloured glow / drop shadow behind a rounded rectangle.
pub fn glow(painter: &Painter, rect: Rect, radius: u8, offset: [i8; 2], blur: u8, color: Color32) {
    let sh = Shadow { offset, blur, spread: 0, color };
    painter.add(sh.as_shape(rect, CornerRadius::same(radius)));
}

/// Filled rounded rectangle with a vertical linear gradient (top → bottom).
/// epaint 0.31 has no gradient brush, so we build a small triangle fan with
/// per-vertex colours; visually identical to a CSS linear-gradient.
pub fn grad_rect(painter: &Painter, rect: Rect, radius: f32, top: Color32, bottom: Color32) {
    use eframe::egui::{pos2, Mesh, Shape};
    if rect.width() <= 0.5 || rect.height() <= 0.5 {
        return;
    }
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    let mut pts: Vec<Pos2> = Vec::with_capacity(32);
    if r <= 0.5 {
        pts.extend([rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()]);
    } else {
        let segs = 5usize;
        let corners = [
            (pos2(rect.left() + r, rect.top() + r), std::f32::consts::PI, 1.5 * std::f32::consts::PI),
            (pos2(rect.right() - r, rect.top() + r), 1.5 * std::f32::consts::PI, 2.0 * std::f32::consts::PI),
            (pos2(rect.right() - r, rect.bottom() - r), 0.0, 0.5 * std::f32::consts::PI),
            (pos2(rect.left() + r, rect.bottom() - r), 0.5 * std::f32::consts::PI, std::f32::consts::PI),
        ];
        // The four rounded corners already form a closed convex outline
        // (their arcs meet at the middle of each side), so the fan needs no
        // extra side points.
        for (c, a0, a1) in corners {
            for i in 0..=segs {
                let t = i as f32 / segs as f32;
                let a = a0 + (a1 - a0) * t;
                pts.push(pos2(c.x + a.cos() * r, c.y + a.sin() * r));
            }
        }
    }
    let color_at = |y: f32| -> Color32 {
        let t = ((y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        Color32::from_rgb(
            (top.r() as f32 + (bottom.r() as f32 - top.r() as f32) * t).round() as u8,
            (top.g() as f32 + (bottom.g() as f32 - top.g() as f32) * t).round() as u8,
            (top.b() as f32 + (bottom.b() as f32 - top.b() as f32) * t).round() as u8,
        )
    };
    let mut mesh = Mesh::default();
    let center = rect.center();
    mesh.colored_vertex(center, color_at(center.y));
    let ci = 0u32;
    let mut idx: Vec<u32> = Vec::with_capacity(pts.len());
    for p in pts.iter() {
        idx.push(mesh.vertices.len() as u32);
        mesh.colored_vertex(*p, color_at(p.y));
    }
    for i in 0..idx.len() {
        mesh.add_triangle(ci, idx[i], idx[(i + 1) % idx.len()]);
    }
    painter.add(Shape::mesh(mesh));
}

#[derive(Default)]
pub struct TitlebarResult {
    pub minimize: bool,
    pub maximize: bool,
    pub close: bool,
}

/// SnipRust custom titlebar (44px): brand badge + name, centered title and
/// custom caption buttons. Also handles window dragging and double-click maximize.
pub fn titlebar(ui: &egui::Ui, title: &str, is_maximized: bool, id_salt: u64) -> TitlebarResult {
    use crate::icons;
    use eframe::egui::ViewportCommand;

    let ctx = ui.ctx().clone();
    let full = ui.max_rect();
    let bar = Rect::from_min_size(full.min, vec2(full.width(), 44.0));
    let p = ui.painter().clone();

    // Brand
    let badge = Rect::from_min_size(pos2(bar.left() + 16.0, bar.top() + 10.0), vec2(24.0, 24.0));
    glow(&p, badge, 7, [0, 2], 10, Color32::from_rgba_unmultiplied(60, 170, 240, 102));
    p.rect_filled(badge, CornerRadius::same(7), Color32::from_rgb(0x3f, 0xad, 0xf3));
    p.rect_filled(Rect::from_min_size(badge.min, vec2(24.0, 12.0)), CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 }, Color32::from_rgba_unmultiplied(120, 215, 255, 50));
    icons::draw_centered(&p, "logo", badge.center(), 15.0, Color32::from_rgb(0x06, 0x23, 0x34), Some(1.35));
    p.text(pos2(badge.right() + 9.0, bar.center().y), Align2::LEFT_CENTER, "SnipRust", theme::semi(13.0), theme::TEXT);
    // Centered title
    p.text(pos2(bar.center().x, bar.center().y), Align2::CENTER_CENTER, title, theme::regular(12.5), theme::TEXT2);

    // Caption buttons
    let mut res = TitlebarResult::default();
    let hover = ctx.input(|i| i.pointer.hover_pos());
    let btn = |p: &Painter, x0: f32, icon: &str, close: bool, hover_pos: Option<Pos2>| -> bool {
        let r = Rect::from_min_size(pos2(x0, bar.top()), vec2(46.0, 44.0));
        let hov = hover_pos.map(|h| r.contains(h)).unwrap_or(false);
        if hov {
            let fill = if close { Color32::from_rgb(0xc4, 0x2b, 0x1c) } else { theme::white(0.075) };
            p.rect_filled(r, 0, fill);
        }
        let col = if close && hov { Color32::WHITE } else { theme::TEXT2 };
        icons::draw_centered(p, icon, r.center(), 13.0, col, Some(1.5));
        hov
    };
    let right = bar.right();
    let close_rect = Rect::from_min_size(pos2(right - 46.0, bar.top()), vec2(46.0, 44.0));
    let max_rect = Rect::from_min_size(pos2(right - 92.0, bar.top()), vec2(46.0, 44.0));
    let min_rect = Rect::from_min_size(pos2(right - 138.0, bar.top()), vec2(46.0, 44.0));
    let close_hov = btn(&p, right - 46.0, "x", true, hover);
    let max_hov = btn(&p, right - 92.0, if is_maximized { "min" } else { "max" }, false, hover);
    let min_hov = btn(&p, right - 138.0, "min", false, hover);

    // Drag zone: everything left of the caption buttons.
    let drag_rect = Rect::from_min_max(bar.min, pos2(right - 138.0, bar.bottom()));
    let drag = ui.interact(drag_rect, egui::Id::new(("sr-titlebar", id_salt)), egui::Sense::click_and_drag());
    if drag.hovered() || drag.dragged() {
        ctx.set_cursor_icon(egui::CursorIcon::Default);
    }
    if drag.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }

    let x = ui.interact(min_rect, egui::Id::new(("sr-min", id_salt)), egui::Sense::click());
    let m = ui.interact(max_rect, egui::Id::new(("sr-max", id_salt)), egui::Sense::click());
    let c = ui.interact(close_rect, egui::Id::new(("sr-close", id_salt)), egui::Sense::click());
    for (r, hov) in [(min_rect, min_hov), (max_rect, max_hov), (close_rect, close_hov)] {
        if hov {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let _ = r;
    }
    if x.clicked() {
        res.minimize = true;
    }
    if m.clicked() {
        res.maximize = true;
    }
    if c.clicked() {
        res.close = true;
    }
    if drag.double_clicked() {
        res.maximize = true;
    }
    res
}

/// Detect pointer presses on the outer 5px of the window and start an OS resize.
pub fn resize_edges(ctx: &egui::Context, maximized: bool) {
    if maximized {
        return;
    }
    let (ptr, pressed) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.primary_pressed()));
    let Some(p) = ptr else { return };
    let r = ctx.screen_rect();
    let e = 5.0;
    let l = p.x <= r.left() + e;
    let rr = p.x >= r.right() - e;
    let t = p.y <= r.top() + e;
    let b = p.y >= r.bottom() - e;
    let dir = match (l, rr, t, b) {
        (true, _, true, _) => Some((egui::ResizeDirection::NorthWest, egui::CursorIcon::ResizeNwSe)),
        (_, true, true, _) => Some((egui::ResizeDirection::NorthEast, egui::CursorIcon::ResizeNeSw)),
        (true, _, _, true) => Some((egui::ResizeDirection::SouthWest, egui::CursorIcon::ResizeNeSw)),
        (_, true, _, true) => Some((egui::ResizeDirection::SouthEast, egui::CursorIcon::ResizeNwSe)),
        (true, _, _, _) => Some((egui::ResizeDirection::West, egui::CursorIcon::ResizeHorizontal)),
        (_, true, _, _) => Some((egui::ResizeDirection::East, egui::CursorIcon::ResizeHorizontal)),
        (_, _, true, _) => Some((egui::ResizeDirection::North, egui::CursorIcon::ResizeVertical)),
        (_, _, _, true) => Some((egui::ResizeDirection::South, egui::CursorIcon::ResizeVertical)),
        _ => None,
    };
    if let Some((dir, cursor)) = dir {
        ctx.set_cursor_icon(cursor);
        if pressed {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }
}
