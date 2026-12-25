//! Fonts, colours and custom-painted controls.
use eframe::egui::{
    self, Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, Mesh, Painter,
    Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use eframe::egui::epaint::PathShape;
use ecoba::scan::{Group, Safety};
use ecoba::settings::Look;
use std::{cell::Cell, f32::consts::TAU, sync::Arc};

thread_local! {
    /// Whether the light look is being drawn. Set at the start of each frame.
    static LIGHT: Cell<bool> = const { Cell::new(false) };
}

pub fn set_light(on: bool) {
    LIGHT.set(on);
}
pub fn is_light() -> bool {
    LIGHT.get()
}
fn pick(dark: [u8; 3], light: [u8; 3]) -> Color32 {
    let [r, g, b] = if is_light() { light } else { dark };
    Color32::from_rgb(r, g, b)
}

pub fn ink() -> Color32 {
    pick([240, 245, 247], [16, 32, 42])
}
pub fn ink2() -> Color32 {
    pick([176, 190, 197], [62, 82, 94])
}
pub fn ink3() -> Color32 {
    pick([134, 151, 160], [96, 116, 128])
}
pub fn base() -> Color32 {
    pick([11, 20, 25], [238, 244, 247])
}
pub fn panel() -> Color32 {
    pick([20, 32, 38], [252, 253, 254])
}
pub fn warn() -> Color32 {
    pick([250, 178, 25], [150, 84, 0])
}
/// A thin layer that lifts something off the background.
pub fn glass(alpha: u8) -> Color32 {
    if is_light() { Color32::from_rgba_unmultiplied(20, 60, 82, (alpha as f32 * 0.72) as u8) } else { Color32::from_white_alpha(alpha) }
}
/// The body of a card, brighter as `hot` goes from 0 to 1.
pub fn card(hot: f32) -> Color32 {
    if is_light() { Color32::from_white_alpha((158.0 + 70.0 * hot) as u8) } else { glass((13.0 + 13.0 * hot) as u8) }
}
/// Something sunk into the background.
pub fn shade(alpha: u8) -> Color32 {
    if is_light() { Color32::from_rgba_unmultiplied(20, 60, 82, (alpha as f32 * 0.24) as u8) } else { Color32::from_black_alpha(alpha) }
}
pub const NEUTRAL: Color32 = Color32::from_rgb(92, 110, 120);
pub const DANGER: Color32 = Color32::from_rgb(208, 59, 59);
pub const GOOD: Color32 = Color32::from_rgb(12, 163, 12);

/// Categorical colours in a fixed order, checked for colour-blind separation.
pub const SERIES: [Color32; 5] = [
    Color32::from_rgb(0x33, 0x8c, 0xed),
    Color32::from_rgb(0xe7, 0x66, 0x24),
    Color32::from_rgb(0x00, 0xa8, 0x88),
    Color32::from_rgb(0xd2, 0x8e, 0x05),
    Color32::from_rgb(0xe2, 0x4d, 0x8b),
];

pub fn group_color(group: Group) -> Color32 {
    SERIES[Group::ALL.iter().position(|g| *g == group).unwrap_or(0)]
}


pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

/// Uses the Mac's own San Francisco fonts, or egui's if they are missing.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (key, file, weight) in [
        ("regular", "SFNS.ttf", 420.0),
        ("semibold", "SFNS.ttf", 620.0),
        ("display", "SFNSRounded.ttf", 700.0),
    ] {
        let mut names = fallback.clone();
        if let Ok(bytes) = std::fs::read(format!("/System/Library/Fonts/{file}")) {
            let mut data = FontData::from_owned(bytes);
            data.tweak.coords.push(b"wght", weight);
            fonts.font_data.insert(key.into(), Arc::new(data));
            names.insert(0, key.into());
        }
        let family = match key {
            "regular" => FontFamily::Proportional,
            _ => FontFamily::Name(key.into()),
        };
        fonts.families.insert(family, names);
    }
    ctx.set_fonts(fonts);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        set_light(theme == egui::Theme::Light);
        ctx.style_mut_of(theme, style);
    }
}

/// Switches the look. "Match my Mac" follows macOS as it changes.
pub fn set_look(ctx: &egui::Context, look: Look) {
    ctx.set_theme(match look {
        Look::Dark => egui::ThemePreference::Dark,
        Look::Light => egui::ThemePreference::Light,
        Look::Auto => egui::ThemePreference::System,
    });
}

fn style(s: &mut egui::Style) {
    s.spacing.item_spacing = vec2(8.0, 8.0);
    s.spacing.button_padding = vec2(12.0, 6.0);
    s.spacing.slider_width = 220.0;
    s.interaction.selectable_labels = false;
    s.text_styles.insert(egui::TextStyle::Body, regular(13.5));
    s.text_styles.insert(egui::TextStyle::Button, regular(13.5));
    let v = &mut s.visuals;
    v.override_text_color = Some(ink());
    v.window_fill = panel();
    v.window_stroke = Stroke::new(1.0, glass(24));
    v.window_corner_radius = 14.into();
    v.menu_corner_radius = 10.into();
    v.extreme_bg_color = shade(80);
    v.selection.bg_fill = SERIES[0];
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = 8.into();
        w.weak_bg_fill = glass(16);
        w.bg_fill = glass(40);
        w.bg_stroke = Stroke::NONE;
    }
    v.widgets.hovered.weak_bg_fill = glass(30);
    v.widgets.active.weak_bg_fill = glass(44);
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

/// Colour that closes in from the four corners, meeting at the centre.
pub struct Sweep {
    /// How far in it has come, from 0 (corners) to 1 (centre).
    pub progress: f32,
    /// Moves the colours inward as it grows.
    pub drift: f32,
    /// Fades the whole effect, from 0 to 1.
    pub amount: f32,
}

impl Sweep {
    /// The colour at (u, v) and how strongly it covers the backdrop.
    fn at(&self, u: f32, v: f32) -> (Color32, f32) {
        // 0 in the nearest corner, 1 in the centre.
        let depth = u.min(1.0 - u).hypot(v.min(1.0 - v)) / 0.5f32.hypot(0.5);
        const EDGE: f32 = 0.22;
        let front = 0.1 + self.progress * (0.9 + EDGE);
        let t = ((front - depth) / EDGE).clamp(0.0, 1.0);
        let filled = t * t * (3.0 - 2.0 * t);
        let crest = (-((depth - front + EDGE * 0.6) / 0.1).powi(2)).exp();
        // The palette in rainbow order, so neighbours blend without going muddy.
        const ORDER: [usize; 5] = [0, 2, 3, 1, 4];
        let x = (depth * 2.2 - self.drift).rem_euclid(ORDER.len() as f32);
        let i = x as usize % ORDER.len();
        let color = mix(SERIES[ORDER[i]], SERIES[ORDER[(i + 1) % ORDER.len()]], x.fract());
        (color, self.amount * (0.40 * filled + 0.22 * crest))
    }
}

/// Full-window colour wash: a dark base lit from two corners.
pub fn backdrop(p: &Painter, rect: Rect, hue: Color32, strength: f32, sweep: Option<Sweep>) {
    // Finer while sweeping, so the moving edge stays smooth.
    let n: u32 = if sweep.is_some() { 56 } else { 28 };
    // Full strength would drown dark text on the light look.
    let soft = if is_light() { 0.62 } else { 1.0 };
    let mut mesh = Mesh::default();
    let glow = |u: f32, v: f32, cx: f32, cy: f32, r: f32| {
        let d = ((u - cx).powi(2) + (v - cy).powi(2)) / (r * r);
        (-d * 2.2).exp()
    };
    for y in 0..=n {
        for x in 0..=n {
            let (u, v) = (x as f32 / n as f32, y as f32 / n as f32);
            let light = 0.62 * glow(u, v, 0.98, -0.05, 0.85) + 0.30 * glow(u, v, 0.1, 1.1, 0.7);
            let mut color = mix(base(), hue, light * strength * soft);
            if let Some((tint, cover)) = sweep.as_ref().map(|s| s.at(u, v)) {
                color = mix(color, tint, cover * strength * soft);
            }
            mesh.colored_vertex(rect.lerp_inside(vec2(u, v)), color);
        }
    }
    for y in 0..n {
        for x in 0..n {
            let i = y * (n + 1) + x;
            mesh.add_triangle(i, i + 1, i + n + 1);
            mesh.add_triangle(i + 1, i + n + 2, i + n + 1);
        }
    }
    p.add(mesh);
}

/// Soft round light behind the ring.
pub fn halo(p: &Painter, center: Pos2, radius: f32, color: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    const N: u32 = 64;
    for ring in 1..=6u32 {
        let t = ring as f32 / 6.0;
        let fade = (1.0 - t) * (1.0 - t);
        for i in 0..N {
            let a = i as f32 / N as f32 * TAU;
            mesh.colored_vertex(center + Vec2::angled(a) * radius * t, color.gamma_multiply(fade));
        }
    }
    let at = |ring: u32, i: u32| 1 + (ring - 1) * N + i % N;
    for i in 0..N {
        mesh.add_triangle(0, at(1, i), at(1, i + 1));
        for r in 1..6 {
            mesh.add_triangle(at(r, i), at(r + 1, i), at(r + 1, i + 1));
            mesh.add_triangle(at(r, i), at(r + 1, i + 1), at(r, i + 1));
        }
    }
    p.add(mesh);
}

/// Angles run clockwise from 12 o'clock, in turns (0 to 1).
pub fn arc(p: &Painter, center: Pos2, radius: f32, width: f32, from: f32, to: f32, color: Color32) {
    if to - from <= 0.0002 {
        return;
    }
    let steps = (((to - from) * TAU * radius / 3.0).ceil() as usize).clamp(2, 400);
    let points = (0..=steps)
        .map(|i| {
            let t = from + (to - from) * i as f32 / steps as f32;
            center + Vec2::angled((t - 0.25) * TAU) * radius
        })
        .collect();
    p.add(PathShape::line(points, Stroke::new(width, color)));
}

/// Where `pos` falls on a ring chart: (turns, distance from the centre).
pub fn polar(center: Pos2, pos: Pos2) -> (f32, f32) {
    let d = pos - center;
    ((d.angle() / TAU + 0.25).rem_euclid(1.0), d.length())
}

pub fn text(p: &Painter, pos: Pos2, align: Align2, s: impl ToString, font: FontId, color: Color32) -> Rect {
    p.text(pos, align, s, font, color)
}

/// One line, shortened with "…" to fit `width`.
pub fn line(p: &Painter, pos: Pos2, s: &str, font: FontId, color: Color32, width: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(s.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    let galley = p.layout_job(job);
    p.galley(pos - vec2(0.0, galley.size().y / 2.0), galley, color);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Danger,
    Quiet,
}

pub fn button(ui: &mut Ui, label: &str, kind: Kind) -> Response {
    let height = if kind == Kind::Quiet { 32.0 } else { 38.0 };
    let font = if kind == Kind::Quiet { semibold(13.0) } else { semibold(14.0) };
    let galley = ui.painter().layout_no_wrap(label.into(), font, ink());
    let pad = if kind == Kind::Quiet { 14.0 } else { 22.0 };
    let (rect, r) = ui.allocate_exact_size(vec2(galley.size().x + pad * 2.0, height), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    let hot = ui.ctx().animate_bool_responsive(r.id, r.hovered() || r.has_focus());
    let (fill, ink) = match kind {
        Kind::Primary if is_light() => (mix(ink(), SERIES[0], hot * 0.35), Color32::WHITE),
        Kind::Primary => (mix(Color32::from_rgb(222, 232, 236), Color32::WHITE, hot), base()),
        Kind::Danger => (mix(DANGER, Color32::WHITE, hot * 0.14), Color32::WHITE),
        Kind::Quiet => (glass((18.0 + 20.0 * hot) as u8), ink()),
    };
    let rect = if r.is_pointer_button_down_on() { rect.shrink(1.0) } else { rect };
    ui.painter().rect_filled(rect, height / 2.0, fill);
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), height / 2.0 + 2.0, Stroke::new(1.5, ink2()), StrokeKind::Outside);
    }
    ui.painter().galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, ink);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(40.0, 24.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let state = *on;
    r.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), state, label));
    let t = ui.ctx().animate_bool_responsive(r.id, *on);
    ui.painter().rect_filled(rect, 12.0, mix(NEUTRAL, SERIES[2], t));
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 9.0, Color32::WHITE);
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), 14.0, Stroke::new(1.5, ink2()), StrokeKind::Outside);
    }
    r
}

/// Side-by-side choices, like a macOS segmented control.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let before = *value;
    let label_width = |l: &str| ui.painter().layout_no_wrap(l.into(), semibold(12.5), ink()).size().x + 26.0;
    let width: f32 = options.iter().map(|(_, l)| label_width(l)).sum();
    let (outer, _) = ui.allocate_exact_size(vec2(width + 6.0, 32.0), Sense::hover());
    ui.painter().rect_filled(outer, 10.0, shade(70));
    // Always left to right, even inside a right-aligned row.
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.scope_builder(egui::UiBuilder::new().max_rect(outer.shrink(3.0)).layout(layout), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (v, label) in options {
            let on = *value == *v;
            let text = egui::RichText::new(*label).font(semibold(12.5)).color(if on { ink() } else { ink2() });
            let fill = if !on { Color32::TRANSPARENT } else if is_light() { Color32::WHITE } else { glass(38) };
            let r = ui.add(egui::Button::new(text).fill(fill).corner_radius(8));
            r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, *label));
            if r.clicked() {
                *value = *v;
            }
        }
    });
    before != *value
}

pub fn check(p: &Painter, center: Pos2, on: f32, enabled: bool) {
    let r = 9.0;
    p.circle_stroke(center, r, Stroke::new(1.5, if enabled { ink3() } else { glass(28) }));
    if on > 0.0 {
        p.circle_filled(center, (r + 0.5) * on, ink());
        let pts = vec![center + vec2(-4.0, 0.2) * on, center + vec2(-1.2, 3.0) * on, center + vec2(4.2, -3.2) * on];
        p.add(PathShape::line(pts, Stroke::new(2.0, base())));
    }
}

/// Status word with a coloured dot, so meaning never rests on colour alone.
pub fn status(p: &Painter, pos: Pos2, safety: Safety) {
    let (label, color) = match safety {
        Safety::Safe => ("Safe", GOOD),
        Safety::Review => ("Review", warn()),
        Safety::Personal => ("Your file", warn()),
        Safety::Advice => ("Info", ink3()),
    };
    p.circle_filled(pos, 3.5, color);
    text(p, pos + vec2(10.0, 0.0), Align2::LEFT_CENTER, label, regular(12.5), ink2());
}

#[derive(Clone, Copy)]
pub enum Icon {
    Overview,
    Group(Group),
    Map,
    Broom,
    Settings,
    Home,
    Folder,
    Disk,
}

pub fn icon(p: &Painter, c: Pos2, which: Icon, color: Color32) {
    let s = Stroke::new(1.6, color);
    let path = |pts: &[(f32, f32)], close: bool| {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| c + vec2(x, y)).collect();
        p.add(if close { PathShape::closed_line(v, s) } else { PathShape::line(v, s) });
    };
    let square = |x: f32, y: f32, w: f32, r: u8| {
        p.rect_stroke(Rect::from_center_size(c + vec2(x, y), Vec2::splat(w)), r, s, StrokeKind::Middle);
    };
    match which {
        Icon::Overview => {
            arc(p, c, 6.5, 1.6, 0.05, 0.7, color);
            arc(p, c, 6.5, 3.4, 0.78, 0.97, color);
        }
        Icon::Group(Group::AppCaches) => {
            for (x, y) in [(-3.8, -3.8), (3.8, -3.8), (-3.8, 3.8), (3.8, 3.8)] {
                square(x, y, 5.0, 1);
            }
        }
        Icon::Group(Group::DevCaches) => {
            path(&[(-3.5, -4.5), (-8.0, 0.0), (-3.5, 4.5)], false);
            path(&[(3.5, -4.5), (8.0, 0.0), (3.5, 4.5)], false);
        }
        Icon::Group(Group::Projects) => {
            path(&[(0.0, -7.5), (6.5, -3.7), (6.5, 3.7), (0.0, 7.5), (-6.5, 3.7), (-6.5, -3.7)], true);
            path(&[(-6.5, -3.7), (0.0, 0.0), (6.5, -3.7)], false);
            path(&[(0.0, 0.0), (0.0, 7.5)], false);
        }
        Icon::Group(Group::LargeFiles) => {
            path(&[(-5.0, -7.0), (1.5, -7.0), (5.0, -3.5), (5.0, 7.0), (-5.0, 7.0)], true);
            path(&[(-2.0, 1.0), (2.0, 1.0)], false);
        }
        Icon::Group(Group::Managed) => {
            square(-1.8, 1.8, 9.5, 2);
            path(&[(0.0, -7.0), (7.0, -7.0), (7.0, 0.0)], false);
            path(&[(7.0, -7.0), (1.0, -1.0)], false);
        }
        Icon::Map => {
            p.circle_stroke(c, 2.2, s);
            arc(p, c, 5.2, 1.6, 0.0, 0.62, color);
            arc(p, c, 8.0, 1.6, 0.1, 0.36, color);
        }
        Icon::Broom => {
            path(&[(7.0, -8.0), (0.5, -0.5)], false);
            path(&[(-2.0, -2.5), (3.0, 1.8), (-0.5, 8.0), (-8.0, 1.8)], true);
            path(&[(-0.2, 1.2), (-4.0, 5.2)], false);
        }
        Icon::Home => {
            path(&[(-8.0, 0.0), (0.0, -7.0), (8.0, 0.0)], false);
            path(&[(-5.5, -1.0), (-5.5, 7.0), (5.5, 7.0), (5.5, -1.0)], false);
        }
        Icon::Folder => path(&[(-8.0, -6.0), (-2.5, -6.0), (-0.5, -3.5), (8.0, -3.5), (8.0, 6.0), (-8.0, 6.0)], true),
        Icon::Disk => {
            p.rect_stroke(Rect::from_center_size(c, vec2(16.0, 11.0)), 2, s, StrokeKind::Middle);
            path(&[(-8.0, 1.5), (8.0, 1.5)], false);
            p.circle_filled(c + vec2(5.0, 3.6), 1.0, color);
        }
        Icon::Settings => {
            for (y, x) in [(-5.0, 3.0), (0.0, -3.0), (5.0, 1.0)] {
                path(&[(-7.5, y), (7.5, y)], false);
                p.circle_filled(c + vec2(x, y), 2.6, color);
            }
        }
    }
}

/// The app mark: a broom, since "ecoba" is short for escoba.
/// `assets/icon.swift` draws the same shape for the app icon.
pub fn logo(p: &Painter, c: Pos2, r: f32) {
    let tilt = egui::emath::Rot2::from_angle(0.62);
    let at = |x: f32, y: f32| c + tilt * vec2(x, y) * r;
    let shape = |pts: Vec<Pos2>, color| p.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
    p.line_segment([at(0.0, -1.1), at(0.0, 0.0)], Stroke::new(r * 0.17, ink()));
    p.circle_filled(at(0.0, -1.1), r * 0.085, ink());
    shape(vec![at(-0.2, -0.06), at(0.2, -0.06), at(0.32, 0.16), at(-0.32, 0.16)], ink());
    for (i, color) in SERIES[..3].iter().enumerate() {
        let (t0, t1) = (i as f32 / 3.0 + 0.02, (i + 1) as f32 / 3.0 - 0.02);
        let mut pts = vec![at((t0 - 0.5) * 0.7, 0.25), at((t1 - 0.5) * 0.7, 0.25)];
        for k in 0..=5 {
            let t = t1 + (t0 - t1) * k as f32 / 5.0;
            pts.push(at((t - 0.5) * 1.4, 0.93 + 0.16 * (1.0 - (2.0 * t - 1.0).powi(2))));
        }
        shape(pts, *color);
    }
}
