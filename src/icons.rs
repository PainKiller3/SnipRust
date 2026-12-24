//! Vector icon set ported from the SnipRust mockups (mockups/icons.js).
//! A tiny SVG-subset parser turns the 24x24 line icons into egui shapes so the
//! app looks exactly like the approved design without bundling image assets.

use eframe::egui::epaint::{CircleShape, PathShape};
use eframe::egui::{pos2, Color32, Painter, Pos2, Rect, Shape, Stroke};

include!("icon_data.rs");

#[derive(Debug)]
enum ShapeDef {
    Path { subs: Vec<SubPath> },
    Circle { cx: f32, cy: f32, r: f32, filled: bool },
    Rect { x: f32, y: f32, w: f32, h: f32, rx: f32, filled: bool },
}

#[derive(Debug)]
struct SubPath {
    pts: Vec<[f32; 2]>,
    closed: bool,
    filled: bool,
}

struct Icon {
    shapes: Vec<ShapeDef>,
}

fn icons() -> &'static std::collections::HashMap<&'static str, Icon> {
    static MAP: std::sync::OnceLock<std::collections::HashMap<&'static str, Icon>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| {
        let mut m = std::collections::HashMap::new();
        for (name, body) in SYMBOLS {
            m.insert(*name, parse_icon(body));
        }
        m
    })
}

fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("{key}=\"");
    let start = tag.find(&pat)? + pat.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn parse_icon(body: &str) -> Icon {
    let mut shapes = Vec::new();
    let mut rest = body;
    while let Some(lt) = rest.find('<') {
        let after = &rest[lt + 1..];
        let Some(gt) = after.find('>') else { break };
        let tag = &after[..gt];
        rest = &after[gt + 1..];
        if tag.starts_with('/') {
            continue;
        }
        let tag_name = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        let fill_attr = attr(tag, "fill");
        let filled = fill_attr == Some("currentColor");
        match tag_name {
            "path" => {
                if let Some(d) = attr(tag, "d") {
                    let subs = parse_path_d(d, filled);
                    shapes.push(ShapeDef::Path { subs });
                }
            }
            "circle" => {
                let num = |k: &str| attr(tag, k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                shapes.push(ShapeDef::Circle {
                    cx: num("cx"),
                    cy: num("cy"),
                    r: num("r"),
                    filled,
                });
            }
            "rect" => {
                let num = |k: &str| attr(tag, k).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                shapes.push(ShapeDef::Rect {
                    x: num("x"),
                    y: num("y"),
                    w: num("width"),
                    h: num("height"),
                    rx: num("rx").min(num("ry").max(num("rx"))),
                    filled,
                });
            }
            _ => {}
        }
    }
    Icon { shapes }
}

// ---------------------------------------------------------------------------
// SVG path data parser
// ---------------------------------------------------------------------------

struct Lexer<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Lexer<'a> {
    fn new(s: &'a str) -> Self {
        Self { b: s.as_bytes(), i: 0 }
    }
    fn skip_sep(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b',' | b'\n' | b'\r' | b'\t') {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<char> {
        self.skip_sep();
        self.b.get(self.i).map(|&c| c as char)
    }
    fn peek_cmd(&mut self) -> Option<char> {
        let c = self.peek()?;
        if c.is_ascii_alphabetic() && c != 'e' && c != 'E' {
            Some(c)
        } else {
            None
        }
    }
    fn number(&mut self) -> Option<f32> {
        self.skip_sep();
        let start = self.i;
        if self.i < self.b.len() && matches!(self.b[self.i], b'+' | b'-') {
            self.i += 1;
        }
        let mut digits = false;
        while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
            self.i += 1;
            digits = true;
        }
        if self.i < self.b.len() && self.b[self.i] == b'.' {
            self.i += 1;
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
                digits = true;
            }
        }
        if digits && self.i < self.b.len() && matches!(self.b[self.i], b'e' | b'E') {
            let save = self.i;
            self.i += 1;
            if self.i < self.b.len() && matches!(self.b[self.i], b'+' | b'-') {
                self.i += 1;
            }
            let mut ed = false;
            while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
                self.i += 1;
                ed = true;
            }
            if !ed {
                self.i = save;
            }
        }
        if !digits {
            return None;
        }
        std::str::from_utf8(&self.b[start..self.i]).ok()?.parse::<f32>().ok()
    }
    fn flag(&mut self) -> Option<bool> {
        self.skip_sep();
        let c = *self.b.get(self.i)?;
        if c == b'0' || c == b'1' {
            self.i += 1;
            Some(c == b'1')
        } else {
            None
        }
    }
}

fn sample_cubic(out: &mut Vec<[f32; 2]>, p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], n: usize) {
    for k in 1..=n {
        let t = k as f32 / n as f32;
        let u = 1.0 - t;
        let x = u * u * u * p0[0] + 3.0 * u * u * t * p1[0] + 3.0 * u * t * t * p2[0] + t * t * t * p3[0];
        let y = u * u * u * p0[1] + 3.0 * u * u * t * p1[1] + 3.0 * u * t * t * p2[1] + t * t * t * p3[1];
        out.push([x, y]);
    }
}

fn sample_quad(out: &mut Vec<[f32; 2]>, p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], n: usize) {
    for k in 1..=n {
        let t = k as f32 / n as f32;
        let u = 1.0 - t;
        let x = u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0];
        let y = u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1];
        out.push([x, y]);
    }
}

/// SVG endpoint-to-center arc conversion (spec F.6.5).
fn sample_arc(
    out: &mut Vec<[f32; 2]>,
    p0: [f32; 2],
    mut rx: f32,
    mut ry: f32,
    x_rot_deg: f32,
    large_arc: bool,
    sweep: bool,
    p1: [f32; 2],
) {
    if rx == 0.0 || ry == 0.0 {
        out.push(p1);
        return;
    }
    rx = rx.abs();
    ry = ry.abs();
    let phi = x_rot_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let dx2 = (p0[0] - p1[0]) / 2.0;
    let dy2 = (p0[1] - p1[1]) / 2.0;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;
    let lam = x1p * x1p / (rx * rx) + y1p * y1p / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let num = rx2 * ry2 - rx2 * y1p * y1p - ry2 * x1p * x1p;
    let den = rx2 * y1p * y1p + ry2 * x1p * x1p;
    let mut coef = if den > 0.0 { (num / den).max(0.0).sqrt() } else { 0.0 };
    if large_arc == sweep {
        coef = -coef;
    }
    let cxp = coef * (rx * y1p / ry);
    let cyp = -coef * (ry * x1p / rx);
    let cx = cos_phi * cxp - sin_phi * cyp + (p0[0] + p1[0]) / 2.0;
    let cy = sin_phi * cxp + cos_phi * cyp + (p0[1] + p1[1]) / 2.0;

    let ang = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
        let dot = ux * vx + uy * vy;
        let len = ((ux * ux + uy * uy) * (vx * vx + vy * vy)).sqrt();
        let mut a = (dot / len).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 {
            a = -a;
        }
        a
    };
    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let theta1 = ang(1.0, 0.0, ux, uy);
    let mut dtheta = ang(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= std::f32::consts::TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += std::f32::consts::TAU;
    }
    let n = ((dtheta.abs() / (std::f32::consts::PI / 9.0)).ceil() as usize).max(2);
    for k in 1..=n {
        let t = theta1 + dtheta * (k as f32 / n as f32);
        let (st, ct) = t.sin_cos();
        let x = cos_phi * rx * ct - sin_phi * ry * st + cx;
        let y = sin_phi * rx * ct + cos_phi * ry * st + cy;
        out.push([x, y]);
    }
}

fn parse_path_d(d: &str, filled: bool) -> Vec<SubPath> {
    let mut lx = Lexer::new(d);
    let mut subs: Vec<SubPath> = Vec::new();
    let mut cur = [0.0f32, 0.0];
    let mut start = [0.0f32, 0.0];
    let mut last_ctrl: Option<[f32; 2]> = None;
    let mut prev_cmd = ' ';
    let mut cmd = ' ';

    let ensure = |subs: &mut Vec<SubPath>| {
        if subs.is_empty() {
            subs.push(SubPath { pts: Vec::new(), closed: false, filled });
        }
    };

    loop {
        if let Some(c) = lx.peek_cmd() {
            cmd = c;
            lx.i += 1;
        } else if lx.peek().is_none() {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let up = cmd.to_ascii_uppercase();
        let ox = if rel { cur[0] } else { 0.0 };
        let oy = if rel { cur[1] } else { 0.0 };

        match up {
            'M' => {
                let (Some(x), Some(y)) = (lx.number(), lx.number()) else { break };
                cur = [ox + x, oy + y];
                start = cur;
                subs.push(SubPath { pts: vec![cur], closed: false, filled });
                last_ctrl = None;
                prev_cmd = cmd;
                cmd = if rel { 'l' } else { 'L' };
                continue;
            }
            'L' => {
                let (Some(x), Some(y)) = (lx.number(), lx.number()) else { break };
                ensure(&mut subs);
                cur = [ox + x, oy + y];
                subs.last_mut().unwrap().pts.push(cur);
                last_ctrl = None;
            }
            'H' => {
                let Some(x) = lx.number() else { break };
                ensure(&mut subs);
                cur = [ox + x, cur[1]];
                subs.last_mut().unwrap().pts.push(cur);
                last_ctrl = None;
            }
            'V' => {
                let Some(y) = lx.number() else { break };
                ensure(&mut subs);
                cur = [cur[0], oy + y];
                subs.last_mut().unwrap().pts.push(cur);
                last_ctrl = None;
            }
            'C' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    lx.number(), lx.number(), lx.number(), lx.number(), lx.number(), lx.number(),
                ) else { break };
                ensure(&mut subs);
                let p1 = [ox + x1, oy + y1];
                let p2 = [ox + x2, oy + y2];
                let p3 = [ox + x, oy + y];
                sample_cubic(&mut subs.last_mut().unwrap().pts, cur, p1, p2, p3, 14);
                last_ctrl = Some(p2);
                cur = p3;
            }
            'S' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) =
                    (lx.number(), lx.number(), lx.number(), lx.number())
                else { break };
                ensure(&mut subs);
                let p1 = if matches!(prev_cmd.to_ascii_uppercase(), 'C' | 'S') {
                    let c = last_ctrl.unwrap_or(cur);
                    [2.0 * cur[0] - c[0], 2.0 * cur[1] - c[1]]
                } else {
                    cur
                };
                let p2 = [ox + x2, oy + y2];
                let p3 = [ox + x, oy + y];
                sample_cubic(&mut subs.last_mut().unwrap().pts, cur, p1, p2, p3, 14);
                last_ctrl = Some(p2);
                cur = p3;
            }
            'Q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) =
                    (lx.number(), lx.number(), lx.number(), lx.number())
                else { break };
                ensure(&mut subs);
                let p1 = [ox + x1, oy + y1];
                let p2 = [ox + x, oy + y];
                sample_quad(&mut subs.last_mut().unwrap().pts, cur, p1, p2, 12);
                last_ctrl = Some(p1);
                cur = p2;
            }
            'T' => {
                let (Some(x), Some(y)) = (lx.number(), lx.number()) else { break };
                ensure(&mut subs);
                let p1 = if matches!(prev_cmd.to_ascii_uppercase(), 'Q' | 'T') {
                    let c = last_ctrl.unwrap_or(cur);
                    [2.0 * cur[0] - c[0], 2.0 * cur[1] - c[1]]
                } else {
                    cur
                };
                let p2 = [ox + x, oy + y];
                sample_quad(&mut subs.last_mut().unwrap().pts, cur, p1, p2, 12);
                last_ctrl = Some(p1);
                cur = p2;
            }
            'A' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    lx.number(), lx.number(), lx.number(), lx.flag(), lx.flag(), lx.number(), lx.number(),
                ) else { break };
                ensure(&mut subs);
                let p1 = [ox + x, oy + y];
                sample_arc(&mut subs.last_mut().unwrap().pts, cur, rx, ry, rot, large, sweep, p1);
                cur = p1;
                last_ctrl = None;
            }
            'Z' => {
                if let Some(last) = subs.last_mut() {
                    last.closed = true;
                }
                cur = start;
                last_ctrl = None;
            }
            _ => break,
        }
        prev_cmd = cmd;
    }
    subs.retain(|s| s.pts.len() > 1);
    subs
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

fn rounded_rect_pts(x: f32, y: f32, w: f32, h: f32, rx: f32) -> Vec<[f32; 2]> {
    let r = rx.min(w / 2.0).min(h / 2.0);
    if r <= 0.01 {
        return vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    }
    let mut pts = Vec::new();
    let corners = [
        (x + w - r, y + r, -std::f32::consts::FRAC_PI_2), // top-right
        (x + w - r, y + h - r, 0.0),                      // bottom-right
        (x + r, y + h - r, std::f32::consts::FRAC_PI_2),  // bottom-left
        (x + r, y + r, std::f32::consts::PI),             // top-left
    ];
    for (cx, cy, a0) in corners {
        for k in 0..=6 {
            let a = a0 + (std::f32::consts::FRAC_PI_2) * (k as f32 / 6.0);
            pts.push([cx + r * a.cos(), cy + r * a.sin()]);
        }
    }
    pts
}

/// Draw an icon from the SnipRust set into `rect` (square, in points).
/// `stroke_px` overrides the default stroke width (1.7px at 24px size).
pub fn draw(painter: &Painter, name: &str, rect: Rect, color: Color32, stroke_px: Option<f32>) {
    let Some(icon) = icons().get(name) else { return };
    let s = rect.width() / 24.0;
    let stroke = Stroke::new(stroke_px.unwrap_or(1.7 * s), color);
    let map = |p: [f32; 2]| pos2(rect.min.x + p[0] * s, rect.min.y + p[1] * s);
    for shape in &icon.shapes {
        match shape {
            ShapeDef::Circle { cx, cy, r, filled } => {
                let c = pos2(rect.min.x + cx * s, rect.min.y + cy * s);
                if *filled {
                    painter.add(Shape::Circle(CircleShape::filled(c, r * s, color)));
                } else {
                    painter.add(Shape::Circle(CircleShape::stroke(c, r * s, stroke)));
                }
            }
            ShapeDef::Rect { x, y, w, h, rx, filled } => {
                let pts: Vec<Pos2> = rounded_rect_pts(*x, *y, *w, *h, *rx).into_iter().map(map).collect();
                if *filled {
                    painter.add(Shape::Path(PathShape::convex_polygon(pts, color, Stroke::NONE)));
                } else {
                    painter.add(Shape::Path(PathShape::closed_line(pts, stroke)));
                }
            }
            ShapeDef::Path { subs } => {
                for sub in subs {
                    let pts: Vec<Pos2> = sub.pts.iter().map(|&p| map(p)).collect();
                    if sub.filled {
                        painter.add(Shape::Path(PathShape::convex_polygon(pts, color, Stroke::NONE)));
                    } else if sub.closed {
                        painter.add(Shape::Path(PathShape::closed_line(pts, stroke)));
                    } else if pts.len() >= 2 {
                        painter.add(Shape::Path(PathShape::line(pts, stroke)));
                    }
                }
            }
        }
    }
}

/// Icon at an arbitrary rect, keeping aspect ratio centered.
pub fn draw_centered(painter: &Painter, name: &str, center: Pos2, size: f32, color: Color32, stroke_px: Option<f32>) {
    let rect = Rect::from_center_size(center, eframe::egui::vec2(size, size));
    draw(painter, name, rect, color, stroke_px);
}

/// All icon names (for debugging / tests).
#[allow(dead_code)]
pub fn names() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = icons().keys().copied().collect();
    v.sort_unstable();
    v
}
