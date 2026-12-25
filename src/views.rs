//! Every screen. Drawing only: changes are requested through `Action`.
use crate::{
    Action, Dialog, Ecoba, Page, Sort,
    theme::{self, *},
};
use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, Frame, Id, Layout, Pos2, Rect, RichText, Role, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use ecoba::{
    clean::Mode,
    scan::{Group, Item, Safety},
    schedule::Every,
    settings::{Look, PERSONAL, Settings},
    size::{Node, human},
};
use std::path::{Path, PathBuf};

mod sweeping;

const SIDEBAR: f32 = 272.0;
const ROW: f32 = 58.0;

const EVERY: [(Every, &str); 4] =
    [(Every::Off, "Off"), (Every::Day, "Daily"), (Every::Week, "Weekly"), (Every::Month, "Monthly")];

/// Shown on the welcome screen as (text, address).
pub(crate) const AUTHOR: (&str, &str) = ("German Bobadilla", "https://germanbobadilla.com");
pub(crate) const REPO: (&str, &str) = ("github.com/germanbobadilla/ecoba", "https://github.com/germanbobadilla/ecoba");

type Actions = Vec<Action>;

fn page_hue(page: Page) -> Color32 {
    match page {
        Page::Overview => Color32::from_rgb(20, 116, 140),
        Page::Group(g) => mix(group_color(g), base(), 0.25),
        Page::Sweep => Color32::from_rgb(58, 88, 168),
        Page::Map => Color32::from_rgb(38, 122, 92),
        Page::Settings => Color32::from_rgb(74, 96, 116),
    }
}

fn page_icon(page: Page) -> Icon {
    match page {
        Page::Overview => Icon::Overview,
        Page::Group(g) => Icon::Group(g),
        Page::Sweep => Icon::Broom,
        Page::Map => Icon::Map,
        Page::Settings => Icon::Settings,
    }
}

/// "12.4 GB" as ("12.4", "GB"), to set the unit smaller.
fn split(bytes: u64) -> (String, String) {
    let s = human(bytes);
    let (n, unit) = s.split_once(' ').unwrap_or((&s, ""));
    (n.into(), unit.into())
}

fn plural(n: usize) -> String {
    format!("{n} item{}", if n == 1 { "" } else { "s" })
}

fn inside<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)), add).inner
}

fn title(ui: &mut Ui, heading: &str, about: &str) {
    ui.label(RichText::new(heading).font(display(28.0)));
    ui.label(RichText::new(about).color(ink2()));
}

fn hero(ui: &Ui, center: Pos2, bytes: u64, size: f32) {
    let (number, unit) = split(bytes);
    let p = ui.painter();
    let n = p.layout_no_wrap(number, display(size), ink());
    let u = p.layout_no_wrap(unit, display(size * 0.38), ink2());
    let left = center.x - (n.size().x + u.size().x + 6.0) / 2.0;
    let (nw, nh, uh) = (n.size().x, n.size().y, u.size().y);
    p.galley(pos2(left, center.y - nh / 2.0), n, ink());
    p.galley(pos2(left + nw + 6.0, center.y + nh / 2.0 - uh - size * 0.13), u, ink2());
}

impl Ecoba {
    pub(crate) fn draw(&mut self, ui: &mut Ui, act: &mut Actions) {
        let full = ui.max_rect();
        let ctx = ui.ctx().clone();
        let glide = if self.settings.animations { 0.45 } else { 0.0 };
        let hue = page_hue(self.page);
        let channel = |name: &str, v: u8| ctx.animate_value_with_time(Id::unique(("hue", name)), v as f32, glide) as u8;
        let hue = Color32::from_rgb(channel("r", hue.r()), channel("g", hue.g()), channel("b", hue.b()));
        backdrop(ui.painter(), full, hue, self.settings.color, self.sweep(&ctx));

        // Stands in for the hidden title bar.
        let top = Rect::from_min_size(full.min, vec2(full.width(), 36.0));
        if ui.interact(top, Id::unique("titlebar"), Sense::drag()).drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        if self.welcome {
            return self.welcome_page(ui, full, act);
        }

        let side = Rect::from_min_size(full.min, vec2(SIDEBAR, full.height()));
        ui.painter().rect_filled(side, 0.0, shade(56));
        inside(ui, side.shrink2(vec2(14.0, 0.0)), |ui| self.sidebar(ui, act));

        let mut body = Rect::from_min_max(pos2(side.right() + 32.0, full.top() + 40.0), full.max - vec2(32.0, 24.0));
        if self.cleaning || (self.chosen().next().is_some() && !matches!(self.page, Page::Map | Page::Settings)) {
            let bar = Rect::from_min_max(pos2(body.left(), body.bottom() - 60.0), body.max);
            self.action_bar(ui, bar, act);
            body.max.y = bar.top() - 14.0;
        }
        if let Some(w) = self.warning.clone() {
            let row = Rect::from_min_size(body.min, vec2(body.width(), 32.0));
            inside(ui, row, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("⚠ {w}")).color(warn()));
                    if button(ui, "Dismiss", Kind::Quiet).clicked() {
                        self.warning = None;
                    }
                })
            });
            body.min.y += 44.0;
        }
        inside(ui, body, |ui| match self.page {
            Page::Overview => self.overview(ui, body, act),
            Page::Group(g) => self.group_page(ui, g, act),
            Page::Sweep => self.sweep_page(ui, body, act),
            Page::Map => self.map_page(ui, body, act),
            Page::Settings => self.settings_page(ui, act),
        });
        self.dialogs(&ctx, act);
    }

    /// Shows how far the scan is: colour closes in from the corners, then fades.
    fn sweep(&self, ctx: &egui::Context) -> Option<Sweep> {
        let moving = self.settings.animations;
        let time = |t: f32| if moving { t } else { 0.0 };
        let amount = ctx.animate_bool_with_time(Id::unique("sweep"), self.scanning, time(1.2));
        if amount <= 0.0 {
            return None;
        }
        let progress = if self.scanning { self.progress } else { 1.0 };
        let progress = ctx.animate_value_with_time(Id::unique(("progress", self.scans)), progress, time(0.8));
        let drift = if moving { (ctx.input(|i| i.time) * 0.5 % 1000.0) as f32 } else { 0.0 };
        if moving {
            ctx.request_repaint();
        }
        Some(Sweep { progress, drift, amount })
    }

    fn sidebar(&self, ui: &mut Ui, act: &mut Actions) {
        ui.add_space(48.0);
        let (mark, r) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Welcome screen"));
        let h = ui.ctx().animate_bool_responsive(r.id.with("hover"), r.hovered() || r.has_focus());
        ui.painter().rect_filled(mark, 9.0, glass((12.0 * h) as u8));
        logo(ui.painter(), mark.left_center() + vec2(24.0, 0.0), 14.0);
        text(ui.painter(), mark.left_center() + vec2(48.0, 0.0), Align2::LEFT_CENTER, "ecoba", display(21.0), ink());
        if r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Welcome screen").clicked() {
            act.push(Action::ShowWelcome);
        }
        ui.add_space(14.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        self.nav(ui, Page::Overview, "Overview", None, act);
        ui.add_space(12.0);
        for g in Group::ALL {
            let (n, bytes) = self.total(|i| i.group == g);
            self.nav(ui, Page::Group(g), g.title(), (n > 0).then_some(bytes), act);
        }
        ui.add_space(12.0);
        self.nav(ui, Page::Sweep, "Sweep a folder", None, act);
        self.nav(ui, Page::Map, "Disk map", None, act);
        self.nav(ui, Page::Settings, "Settings", None, act);

        let Some((total, free)) = self.space else { return };
        let card = Rect::from_min_max(pos2(ui.max_rect().left(), ui.max_rect().bottom() - 88.0), ui.max_rect().max - vec2(0.0, 14.0));
        let p = ui.painter();
        p.rect_filled(card, 12.0, theme::card(0.0));
        let inner = card.shrink(14.0);
        text(p, inner.left_top(), Align2::LEFT_TOP, format!("{} free", human(free)), semibold(14.0), ink());
        let used = 1.0 - free as f32 / total.max(1) as f32;
        let track = Rect::from_min_size(inner.left_top() + vec2(0.0, 24.0), vec2(inner.width(), 6.0));
        p.rect_filled(track, 3.0, glass(28));
        let fill = if used > 0.9 { DANGER } else if used > 0.8 { warn() } else { ink2() };
        p.rect_filled(Rect::from_min_size(track.min, vec2(track.width() * used, 6.0)), 3.0, fill);
        text(p, inner.left_bottom(), Align2::LEFT_BOTTOM, format!("{:.0}% of {} used", used * 100.0, human(total)), regular(11.5), ink2());
    }

    fn nav(&self, ui: &mut Ui, page: Page, label: &str, bytes: Option<u64>, act: &mut Actions) {
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
        let on = self.page == page;
        r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, label));
        let t = ui.ctx().animate_bool_responsive(r.id, on);
        let h = ui.ctx().animate_bool_responsive(r.id.with("hover"), r.hovered() || r.has_focus());
        let p = ui.painter();
        p.rect_filled(rect, 9.0, glass((28.0 * t + 12.0 * h * (1.0 - t)) as u8));
        icon(p, rect.left_center() + vec2(20.0, 0.0), page_icon(page), mix(ink2(), ink(), t));
        let room = rect.width() - if bytes.is_some() { 38.0 + 66.0 } else { 48.0 };
        line(p, rect.left_center() + vec2(38.0, 0.0), label, if on { semibold(13.0) } else { regular(13.0) }, mix(ink2(), ink(), t.max(h)), room);
        if let Some(b) = bytes {
            text(p, rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, human(b), regular(11.5), ink2());
        }
        if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            act.push(Action::Go(page));
        }
    }

    fn overview(&self, ui: &mut Ui, body: Rect, act: &mut Actions) {
        let split_x = body.right() - (body.width() * 0.42).clamp(330.0, 440.0);
        let left = Rect::from_min_max(body.min, pos2(split_x - 28.0, body.bottom()));
        let radius = (left.width() / 2.0 - 16.0).min(left.height() / 2.0 - 76.0).clamp(90.0, 210.0);
        let center = pos2(left.center().x, left.center().y - 40.0);
        self.ring(ui, center, radius, act);

        let buttons = Rect::from_center_size(pos2(center.x, center.y + radius + 58.0), vec2(left.width(), 40.0));
        let (safe_count, _) = self.total(|i| i.safety == Safety::Safe);
        let options: &[(&str, Kind)] = if self.scanning {
            &[]
        } else if safe_count > 0 {
            &[("Clean safe items", Kind::Primary), ("Scan again", Kind::Quiet)]
        } else {
            &[("Scan now", Kind::Primary)]
        };
        let width: f32 = options
            .iter()
            .map(|(l, k)| {
                let (f, pad) = if *k == Kind::Quiet { (semibold(13.0), 28.0) } else { (semibold(14.0), 44.0) };
                ui.painter().layout_no_wrap((*l).into(), f, ink()).size().x + pad
            })
            .sum::<f32>()
            + 10.0 * options.len().saturating_sub(1) as f32;
        let row = Rect::from_center_size(buttons.center(), vec2(width + 2.0, 40.0));
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if self.cleaning {
                ui.disable();
            }
            for (label, kind) in options {
                if button(ui, label, *kind).clicked() {
                    if *label == "Clean safe items" {
                        act.push(Action::SelectSafe(None));
                        act.push(Action::Show(Dialog::Confirm(self.settings.default_mode)));
                    } else {
                        act.push(Action::Scan);
                    }
                }
            }
        });

        let gap = 12.0;
        let height = ((body.height() - gap * 4.0) / 5.0).min(104.0);
        let top = body.center().y - (height * 5.0 + gap * 4.0) / 2.0;
        for (i, g) in Group::ALL.into_iter().enumerate() {
            let y = top + i as f32 * (height + gap);
            let rect = Rect::from_min_max(pos2(split_x, y), pos2(body.right(), y + height));
            self.card(ui, rect, g, act);
        }
    }

    fn ring(&self, ui: &mut Ui, center: Pos2, radius: f32, act: &mut Actions) {
        let ctx = ui.ctx().clone();
        let area = Rect::from_center_size(center, egui::Vec2::splat(radius * 2.0 + 20.0));
        let r = ui.interact(area, Id::unique("ring"), Sense::click());
        let (_, all) = self.total(|_| true);
        let (_, safe) = self.total(|i| i.safety == Safety::Safe);
        let time = if self.settings.animations { 0.6 } else { 0.0 };
        let width = radius * 0.15;
        let p = ui.painter();
        halo(p, center, radius * 1.5, page_hue(Page::Overview).gamma_multiply(0.34));
        arc(p, center, radius - width / 2.0, width, 0.0, 1.0, glass(14));

        let pointer = r.hover_pos().map(|pos| polar(center, pos));
        let on_ring = pointer.filter(|(_, d)| (radius - width - 6.0..radius + 8.0).contains(d));
        let mut hovered = None;
        let mut from = 0.0;
        let gap = 2.0 / (radius * std::f32::consts::TAU);
        for g in Group::ALL {
            let share = self.total(|i| i.group == g).1 as f32 / all.max(1) as f32;
            let share = ctx.animate_value_with_time(Id::unique(("share", g)), share, time);
            let hot = on_ring.is_some_and(|(t, _)| t >= from && t < from + share);
            if hot {
                hovered = Some(g);
            }
            let grow = ctx.animate_bool_responsive(Id::unique(("grow", g)), hot) * 6.0;
            arc(p, center, radius - width / 2.0 + grow / 2.0, width + grow, from + gap / 2.0, from + share - gap / 2.0, group_color(g));
            from += share;
        }
        if self.scanning {
            let now = ctx.input(|i| i.time);
            let head = if self.settings.animations { (now * 0.45).fract() as f32 } else { 0.0 };
            for i in 0..40 {
                let t = i as f32 / 40.0;
                let a = head + t * 0.32;
                arc(p, center, radius + 13.0, 3.0, a, a + 0.008, ink().gamma_multiply(t * t));
            }
            if self.settings.animations {
                ctx.request_repaint();
            }
        }
        let (big, small, extra) = match hovered {
            Some(g) => {
                let (n, bytes) = self.total(|i| i.group == g);
                (bytes, g.title().to_string(), plural(n))
            }
            None if self.scanning => (all, "found so far".into(), "Scanning your Mac".into()),
            None if self.items.is_empty() => {
                let done = self.scanned_with.is_some();
                (0, if done { "Nothing to clean up" } else { "Ready to scan" }.into(), String::new())
            }
            None => (all, "found".into(), format!("{} safe to clean", human(safe))),
        };
        let shown = if hovered.is_some() {
            big
        } else {
            // Counted in MB: f32 cannot hold bytes exactly.
            (ctx.animate_value_with_time(Id::unique("hero"), (big / 1_000_000) as f32, time) as u64) * 1_000_000
        };
        hero(ui, center - vec2(0.0, 16.0), shown, radius * 0.40);
        let p = ui.painter();
        text(p, center + vec2(0.0, radius * 0.24), Align2::CENTER_CENTER, small, semibold(15.0), ink());
        text(p, center + vec2(0.0, radius * 0.24 + 22.0), Align2::CENTER_CENTER, extra, regular(13.0), ink2());
        if let Some(g) = hovered {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
            if r.clicked() {
                act.push(Action::Go(Page::Group(g)));
            }
        }
    }

    fn card(&self, ui: &mut Ui, rect: Rect, g: Group, act: &mut Actions) {
        let r = ui.interact(rect, Id::unique(("card", g)), Sense::click());
        let (n, bytes) = self.total(|i| i.group == g);
        let label = format!("Open {}, {}", g.title(), human(bytes));
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
        let hot = ui.ctx().animate_bool_responsive(r.id, r.hovered() || r.has_focus());
        let p = ui.painter();
        let rect = rect.translate(vec2(0.0, -2.0 * hot));
        p.rect_filled(rect, 14.0, theme::card(hot));
        p.rect_stroke(rect, 14.0, Stroke::new(1.0, glass((14.0 + 26.0 * hot) as u8)), StrokeKind::Inside);
        let tile = Rect::from_center_size(rect.left_center() + vec2(40.0, 0.0), egui::Vec2::splat(42.0));
        p.rect_filled(tile, 12.0, group_color(g));
        icon(p, tile.center(), Icon::Group(g), Color32::WHITE);
        let x = tile.right() + 16.0;
        let y = rect.center().y;
        line(p, pos2(x, y - 11.0), g.title(), semibold(14.5), ink(), rect.right() - x - 110.0);
        let (_, safe) = self.total(|i| i.group == g && i.safety == Safety::Safe);
        let detail = match g {
            _ if n == 0 && self.scanning => "Looking…".into(),
            _ if self.settings.scan.hidden.contains(&g) => "Turned off in Settings".into(),
            _ if n == 0 => "Nothing found".into(),
            Group::LargeFiles => format!("{}, yours to review", plural(n)),
            Group::Managed => format!("{}, for information", plural(n)),
            _ => format!("{}, {} safe", plural(n), human(safe)),
        };
        line(p, pos2(x, y + 11.0), &detail, regular(12.5), ink2(), rect.right() - x - 110.0);
        if n > 0 {
            text(p, rect.right_center() - vec2(18.0, 0.0), Align2::RIGHT_CENTER, human(bytes), display(19.0), ink());
        }
        if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            act.push(Action::Go(Page::Group(g)));
        }
    }

    fn group_page(&mut self, ui: &mut Ui, g: Group, act: &mut Actions) {
        title(ui, g.title(), g.about());
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let search = egui::TextEdit::singleline(&mut self.search)
                .hint_text("Search")
                .desired_width(220.0)
                .margin(egui::Margin::symmetric(12, 8));
            let r = ui.add(search);
            r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Search"));
            segmented(ui, &mut self.sort, &[(Sort::Size, "Size"), (Sort::Name, "Name")]);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.busy() {
                    ui.disable();
                }
                let safe = self.items.iter().any(|i| i.group == g && i.safety == Safety::Safe);
                if safe && button(ui, "Select safe items", Kind::Quiet).clicked() {
                    act.push(Action::SelectSafe(Some(g)));
                }
            });
        });
        ui.add_space(6.0);
        let query = self.search.to_lowercase();
        let mut items: Vec<&Item> = self
            .items
            .iter()
            .filter(|i| i.group == g)
            .filter(|i| query.is_empty() || i.name.to_lowercase().contains(&query) || i.path.to_string_lossy().to_lowercase().contains(&query))
            .collect();
        let largest = items.iter().map(|i| i.bytes).max().unwrap_or(1).max(1);
        if self.sort == Sort::Name {
            items.sort_by_key(|i| i.name.to_lowercase());
        }
        if items.is_empty() {
            let message = match () {
                _ if self.scanning => "Scanning…",
                _ if !query.is_empty() => "No matches",
                _ if self.scanned_with.is_none() => "Run a scan to fill this list",
                _ => "Nothing found here",
            };
            ui.add_space(80.0);
            ui.vertical_centered(|ui| ui.label(RichText::new(message).font(semibold(16.0)).color(ink2())));
            return;
        }
        ui.spacing_mut().item_spacing.y = 4.0;
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, items.len(), |ui, range| {
            for i in &items[range] {
                self.item_row(ui, i, largest, act);
            }
        });
    }

    fn item_row(&self, ui: &mut Ui, item: &Item, largest: u64, act: &mut Actions) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width() - 12.0, ROW), Sense::hover());
        let menu = Rect::from_center_size(rect.right_center() - vec2(24.0, 0.0), egui::Vec2::splat(30.0));
        let main = Rect::from_min_max(rect.min, pos2(menu.left() - 4.0, rect.bottom()));
        let selectable = item.safety != Safety::Advice && !self.busy();
        let r = ui.interact(main, Id::unique(("row", &item.path)), Sense::click());
        let on = self.selected.contains(&item.path);
        r.widget_info(|| WidgetInfo::selected(Role::CheckBox, selectable, on, format!("Select {}", item.name)));
        let p = ui.painter();
        let hot = ui.rect_contains_pointer(rect) || r.has_focus();
        p.rect_filled(rect, 10.0, theme::card(if on { 1.0 } else if hot { 0.6 } else { 0.0 }));
        if item.safety != Safety::Advice {
            let t = ui.ctx().animate_bool_responsive(r.id, on);
            check(p, rect.left_center() + vec2(24.0, 0.0), t, selectable);
        }
        let right = menu.left() - 12.0;
        text(p, pos2(right, rect.center().y), Align2::RIGHT_CENTER, human(item.bytes), semibold(14.5), ink());
        let bar = Rect::from_min_size(pos2(right - 190.0, rect.center().y - 3.0), vec2(108.0, 6.0));
        p.rect_filled(bar, 3.0, glass(16));
        let w = (bar.width() * item.bytes as f32 / largest as f32).max(6.0);
        p.rect_filled(Rect::from_min_size(bar.min, vec2(w, 6.0)), 3.0, group_color(item.group));
        status(p, pos2(bar.left() - 92.0, rect.center().y), item.safety);
        let x = rect.left() + 48.0;
        let room = bar.left() - 110.0 - x;
        line(p, pos2(x, rect.center().y - 10.0), &item.name, semibold(13.5), ink(), room);
        line(p, pos2(x, rect.center().y + 10.0), &item.note, regular(12.0), ink2(), room);

        let mut options = |ui: &mut Ui| {
            for (label, action) in [
                ("Show in Finder", Action::Reveal(item.path.clone())),
                ("Copy path", Action::Copy(item.path.clone())),
                ("Always keep this", Action::Exclude(item.path.clone())),
            ] {
                if ui.button(label).clicked() {
                    act.push(action);
                    ui.close();
                }
            }
        };
        let dots = ui.interact(menu, Id::unique(("menu", &item.path)), Sense::click());
        dots.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Options for {}", item.name)));
        if dots.hovered() || dots.has_focus() {
            ui.painter().rect_filled(menu, 8.0, glass(30));
        }
        for dx in [-5.0, 0.0, 5.0] {
            ui.painter().circle_filled(menu.center() + vec2(dx, 0.0), 1.6, ink2());
        }
        egui::Popup::menu(&dots).show(&mut options);
        r.context_menu(&mut options);
        if r.clicked() && selectable {
            act.push(Action::Toggle(item.path.clone()));
        }
        r.on_hover_text(item.path.display().to_string());
    }

    fn action_bar(&self, ui: &mut Ui, rect: Rect, act: &mut Actions) {
        let p = ui.painter();
        p.rect_filled(rect, 16.0, panel());
        p.rect_stroke(rect, 16.0, Stroke::new(1.0, glass(30)), StrokeKind::Inside);
        if self.cleaning {
            let (done, total) = (self.report.done, self.report.total.max(1));
            text(p, rect.left_center() + vec2(22.0, 0.0), Align2::LEFT_CENTER, format!("Cleaning {done} of {total}"), semibold(14.0), ink());
            let track = Rect::from_min_max(pos2(rect.left() + 190.0, rect.center().y - 4.0), pos2(rect.right() - 24.0, rect.center().y + 4.0));
            p.rect_filled(track, 4.0, glass(24));
            let t = ui.ctx().animate_value_with_time(Id::unique("cleaning"), done as f32 / total as f32, 0.2);
            p.rect_filled(Rect::from_min_size(track.min, vec2(track.width() * t, 8.0)), 4.0, ink());
            return;
        }
        let (n, bytes) = self.chosen().fold((0, 0), |(n, b), i| (n + 1, b + i.bytes));
        text(p, rect.left_center() + vec2(22.0, 0.0), Align2::LEFT_CENTER, format!("{} selected, {}", plural(n), human(bytes)), semibold(14.5), ink());
        let inner = rect.shrink2(vec2(12.0, 0.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)), |ui| {
            if self.busy() {
                ui.disable();
            }
            // Clutter is the user's own files, which only go to the Trash.
            if self.page != Page::Sweep && button(ui, "Delete permanently…", Kind::Danger).clicked() {
                act.push(Action::Show(Dialog::Confirm(Mode::Delete)));
            }
            if button(ui, "Move to Trash…", Kind::Primary).clicked() {
                act.push(Action::Show(Dialog::Confirm(Mode::Trash)));
            }
            if button(ui, "Clear", Kind::Quiet).clicked() {
                act.push(Action::ClearSelection);
            }
        });
    }

    /// Asks what to measure, so nothing is read until the user says so.
    fn map_chooser(&self, ui: &mut Ui, body: Rect, act: &mut Actions) {
        title(ui, "Disk map", "What would you like to measure? Nothing is changed or deleted.");
        let places = [
            ("Home folder", self.home.display().to_string(), Icon::Home, SERIES[0], self.home.clone()),
            ("Whole disk", "Everything on this Mac. Takes the longest".into(), Icon::Disk, SERIES[1], crate::WHOLE_DISK.into()),
            ("Applications", "/Applications".into(), Icon::Group(Group::AppCaches), SERIES[2], "/Applications".into()),
            ("Shared Library", "/Library, support files for all users".into(), Icon::Group(Group::Managed), SERIES[3], "/Library".into()),
        ];
        let top = ui.cursor().top() + 20.0;
        let gap = 14.0;
        let size = vec2((body.width() - gap) / 2.0, 104.0);
        let spot = |i: usize| Rect::from_min_size(pos2(body.left() + (i % 2) as f32 * (size.x + gap), top + (i / 2) as f32 * (size.y + gap)), size);
        for (i, (name, about, symbol, color, path)) in places.into_iter().enumerate() {
            if place(ui, spot(i), name, &about, symbol, color) {
                act.push(Action::MapRoot(Some(path)));
            }
        }
        let mut wide = spot(4);
        wide.set_right(body.right());
        if place(ui, wide, "Choose a folder…", "Any folder, including external drives", Icon::Folder, SERIES[4]) {
            act.push(Action::PickMapRoot);
        }
    }

    fn map_page(&mut self, ui: &mut Ui, body: Rect, act: &mut Actions) {
        let Some(root) = self.map_root.clone() else {
            return self.map_chooser(ui, body, act);
        };
        title(ui, "Disk map", "Each ring is one folder deeper. Click a slice to go in, or the centre to go back.");
        ui.add_space(6.0);
        let up = self.map_path.parent().filter(|_| self.map_path != root).map(PathBuf::from);
        ui.horizontal(|ui| {
            if button(ui, "Measure something else", Kind::Quiet).clicked() {
                act.push(Action::MapRoot(None));
            }
            if button(ui, "Measure again", Kind::Quiet).clicked() {
                act.push(Action::RefreshMap);
            }
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
            line(ui.painter(), rect.left_center() + vec2(8.0, 0.0), &disk_label(&self.map_path), regular(13.0), ink2(), rect.width() - 8.0);
        });
        let area = Rect::from_min_max(pos2(body.left(), ui.cursor().top() + 8.0), body.max);
        let split_x = area.left() + area.width() * 0.56;
        let chart = Rect::from_min_max(area.min, pos2(split_x - 12.0, area.bottom()));
        let radius = (chart.width().min(chart.height()) / 2.0 - 6.0).max(80.0);
        let center = chart.center();

        let Some(node) = self.maps.get(&self.map_path) else {
            let ctx = ui.ctx();
            let now = if self.settings.animations { ctx.input(|i| i.time) as f32 } else { 0.0 };
            for i in 0..4 {
                let a = now * (0.35 - i as f32 * 0.06);
                arc(ui.painter(), center, radius * (0.42 + i as f32 * 0.16), radius * 0.09, a, a + 0.55, glass(22));
            }
            text(ui.painter(), center, Align2::CENTER_CENTER, "Measuring…", semibold(16.0), ink());
            if self.settings.animations {
                ctx.request_repaint();
            }
            return;
        };

        let r = ui.interact(chart, Id::unique("sunburst"), Sense::click());
        let core = radius * 0.34;
        let ring = (radius - core) / crate::MAP_DEPTH as f32;
        let hit = r.hover_pos().map(|p| polar(center, p));
        let hovered = hit.filter(|(_, d)| *d > core && *d < radius).and_then(|(t, d)| find(node, t, ((d - core) / ring) as usize));
        let on_core = hit.is_some_and(|(_, d)| d <= core);
        let mut lit = hovered.map(|n| n.path.clone());

        // The list doubles as the legend and as a table of the same data.
        let list = Rect::from_min_max(pos2(split_x + 12.0, area.top()), area.max);
        inside(ui, list, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ScrollArea::vertical().auto_shrink(false).show_rows(ui, 38.0, node.children.len(), |ui, range| {
                for (i, child) in node.children.iter().enumerate().skip(range.start).take(range.len()) {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width() - 12.0, 38.0), Sense::hover());
                    let r = ui.interact(rect, Id::unique(("entry", &child.path)), Sense::click());
                    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}, {}", child.name, human(child.usage.bytes))));
                    if r.hovered() {
                        lit = Some(child.path.clone());
                    }
                    let hot = r.hovered() || r.has_focus() || self.map_hover.as_ref().is_some_and(|h| h.starts_with(&child.path));
                    let p = ui.painter();
                    p.rect_filled(rect, 8.0, glass(if hot { 22 } else { 0 }));
                    p.circle_filled(rect.left_center() + vec2(14.0, 0.0), 5.0, slice_color(i));
                    let label = if child.is_dir { format!("{}/", child.name) } else { child.name.clone() };
                    line(p, rect.left_center() + vec2(30.0, 0.0), &label, regular(13.5), ink(), rect.width() - 130.0);
                    text(p, rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, human(child.usage.bytes), semibold(13.0), ink());
                    r.context_menu(|ui| {
                        if ui.button("Show in Finder").clicked() {
                            act.push(Action::Reveal(child.path.clone()));
                            ui.close();
                        }
                    });
                    if r.clicked() {
                        act.push(if child.is_dir { Action::Map(child.path.clone()) } else { Action::Reveal(child.path.clone()) });
                    }
                }
            });
        });

        let p = ui.painter();
        halo(p, center, radius * 1.25, page_hue(Page::Map).gamma_multiply(0.25));
        for (i, (child, from, to)) in slices(node, 0.0, 1.0).enumerate() {
            slice(p, center, core, ring, child, 0, from, to, slice_color(i), self.map_hover.as_deref());
        }
        let shown = hovered.unwrap_or(node);
        p.circle_filled(center, core - 5.0, glass(if on_core && up.is_some() { 26 } else { 12 }));
        hero(ui, center - vec2(0.0, 8.0), shown.usage.bytes, core * 0.42);
        let p = ui.painter();
        let mut name = if shown.path == Path::new(crate::WHOLE_DISK) { "Whole disk".into() } else { shown.name.clone() };
        if name.chars().count() > 20 {
            name = name.chars().take(19).chain(['…']).collect();
        }
        text(p, center + vec2(0.0, core * 0.38), Align2::CENTER_CENTER, name, semibold(12.5), ink());
        if up.is_some() && on_core {
            text(p, center - vec2(0.0, core * 0.58), Align2::CENTER_CENTER, "Go back", regular(11.5), ink2());
        }
        if node.usage.unreadable > 0 {
            text(p, chart.left_bottom(), Align2::LEFT_BOTTOM, "Some files are private to macOS and not counted.", regular(11.5), ink2());
        }
        if hovered.is_some() || (on_core && up.is_some()) {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if r.clicked() {
            if let Some(n) = hovered {
                act.push(if n.is_dir { Action::Map(n.path.clone()) } else { Action::Reveal(n.path.clone()) });
            } else if on_core && let Some(up) = up {
                act.push(Action::Map(up));
            }
        }
        if lit != self.map_hover {
            self.map_hover = lit;
            ui.ctx().request_repaint();
        }
    }

    fn settings_page(&mut self, ui: &mut Ui, act: &mut Actions) {
        let before = self.settings.clone();
        ui.horizontal(|ui| {
            ui.vertical(|ui| title(ui, "Settings", "Saved as you change them."));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let stale = self.scanned_with.as_ref().is_some_and(|s| *s != self.settings.scan);
                if stale && !self.busy() && button(ui, "Scan with new settings", Kind::Primary).clicked() {
                    act.push(Action::Scan);
                }
            });
        });
        ui.add_space(6.0);
        let mut warning = None;
        let s = &mut self.settings;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 14.0);
            section(ui, "Scheduled scan", |ui| {
                setting(ui, "Scan automatically", "Runs even when ecoba is closed, then opens with the results. It never cleans by itself.", |ui| {
                    segmented(ui, &mut s.schedule.every, &EVERY);
                });
                if s.schedule.every != Every::Off {
                    setting(ui, "When", "If your Mac is asleep, it runs after waking up.", |ui| {
                        let hour = |h: u8| format!("{}:00 {}", if h.is_multiple_of(12) { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" });
                        pick(ui, "Hour", &mut s.schedule.hour, 0..=23, hour);
                        const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
                        match s.schedule.every {
                            Every::Week => pick(ui, "Weekday", &mut s.schedule.weekday, 0..=6, |d| DAYS[d as usize % 7].into()),
                            Every::Month => pick(ui, "Day of month", &mut s.schedule.day, 1..=28, |d| format!("Day {d}")),
                            _ => {}
                        }
                    });
                }
                setting(ui, "Scan when ecoba opens", "", |ui| {
                    toggle(ui, &mut s.scan_on_launch, "Scan when ecoba opens");
                });
            });
            section(ui, "What to look for", |ui| {
                for g in Group::ALL {
                    setting(ui, g.title(), "", |ui| {
                        let mut on = !s.scan.hidden.contains(&g);
                        if toggle(ui, &mut on, g.title()).changed() {
                            if on { s.scan.hidden.retain(|h| *h != g) } else { s.scan.hidden.push(g) }
                        }
                    });
                }
                setting(ui, "Smallest item to list", "", |ui| {
                    let r = ui.add(egui::Slider::new(&mut s.scan.min_item_mb, 1..=500).logarithmic(true).suffix(" MB"));
                    r.widget_info(|| WidgetInfo::labeled(Role::Slider, true, "Smallest item to list"));
                });
                setting(ui, "A personal file is large from", "", |ui| {
                    let r = ui.add(egui::Slider::new(&mut s.scan.min_large_mb, 50..=5000).logarithmic(true).suffix(" MB"));
                    r.widget_info(|| WidgetInfo::labeled(Role::Slider, true, "A personal file is large from"));
                });
            });
            section(ui, "Folders", |ui| {
                folders(ui, "Personal folders", "Searched for large files.", &mut s.scan.personal, Some(&self.home), &mut warning);
                folders(ui, "Project folders", "Searched for build files.", &mut s.scan.projects, Some(&self.home), &mut warning);
                folders(ui, "Always keep", "Never listed or cleaned, along with everything inside.", &mut s.scan.excluded, None, &mut warning);
            });
            section(ui, "Cleaning", |ui| {
                setting(ui, "Clean safe items by", "The Trash can be undone, but frees space only once emptied.", |ui| {
                    segmented(ui, &mut s.default_mode, &[(Mode::Trash, "Moving to Trash"), (Mode::Delete, "Deleting")]);
                });
            });
            section(ui, "Appearance", |ui| {
                setting(ui, "Look", "", |ui| {
                    segmented(ui, &mut s.look, &[(Look::Dark, "Dark"), (Look::Light, "Light"), (Look::Auto, "Match my Mac")]);
                });
                setting(ui, "Animations", "", |ui| {
                    toggle(ui, &mut s.animations, "Animations");
                });
                setting(ui, "Background colour", "", |ui| {
                    let r = ui.add(egui::Slider::new(&mut s.color, 0.0..=1.0).show_value(false));
                    r.widget_info(|| WidgetInfo::labeled(Role::Slider, true, "Background colour"));
                });
            });
            ui.horizontal(|ui| {
                if button(ui, "Restore defaults", Kind::Quiet).clicked() {
                    // Exclusions protect files, so they are not dropped here.
                    let keep = std::mem::take(&mut s.scan.excluded);
                    *s = Settings { welcomed: true, ..Settings::for_home(&self.home) };
                    s.scan.excluded = keep;
                }
                if button(ui, "Show welcome screen", Kind::Quiet).clicked() {
                    act.push(Action::ShowWelcome);
                }
                ui.label(RichText::new("Restoring keeps your Always keep list.").color(ink2()).size(12.0));
            });
            ui.add_space(20.0);
        });
        if warning.is_some() {
            self.warning = warning;
        }
        self.commit(&before, ui.ctx());
    }

    /// Says what ecoba does and lets people choose before the first scan.
    /// Shown on first run, and again from the logo or Settings.
    fn welcome_page(&mut self, ui: &mut Ui, full: Rect, act: &mut Actions) {
        let before = self.settings.clone();
        let mut warning = None;
        let body = full.shrink2(vec2(64.0, 56.0));
        let middle = body.left() + body.width() * 0.40;
        let left = Rect::from_min_max(body.min, pos2(middle - 40.0, body.bottom()));
        let p = ui.painter();
        let mark = pos2(left.left() + 72.0, left.center().y - 170.0);
        halo(p, mark, 190.0, page_hue(Page::Overview).gamma_multiply(0.5));
        logo(p, mark, 66.0);
        inside(ui, Rect::from_min_max(pos2(left.left(), mark.y + 104.0), left.max), |ui| {
            ui.label(RichText::new("Welcome to ecoba").font(display(34.0)));
            ui.label(RichText::new("Short for escoba, Spanish for broom. It finds what is filling up your Mac and helps you sweep it out.").size(15.0).color(ink2()));
            ui.add_space(14.0);
            for promise in ["Nothing is removed until you confirm it", "Your own files only ever go to the Trash", "Everything stays on this Mac"] {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                check(ui.painter(), rect.left_center() + vec2(10.0, 0.0), 1.0, true);
                line(ui.painter(), rect.left_center() + vec2(32.0, 0.0), promise, regular(14.0), ink(), rect.width() - 32.0);
            }
        });

        inside(ui, Rect::from_min_max(pos2(left.left(), left.bottom() - 40.0), left.max), |ui| {
            let link = |ui: &mut Ui, (label, url): (&str, &str)| {
                ui.hyperlink_to(RichText::new(label).size(13.0).color(mix(SERIES[0], ink(), 0.35)), url).on_hover_text(url);
            };
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Developed by").size(13.0).color(ink2()));
                link(ui, AUTHOR);
            });
            link(ui, REPO);
        });

        let right = Rect::from_min_max(pos2(middle, body.top()), body.max);
        let list = Rect::from_min_max(right.min, right.max - vec2(0.0, 60.0));
        let home = self.home.clone();
        let s = &mut self.settings;
        inside(ui, list, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 14.0);
                section(ui, "Look for large files in", |ui| {
                    for name in PERSONAL {
                        setting(ui, name, "", |ui| {
                            let mut on = s.scan.personal.iter().any(|p| p == Path::new(name));
                            if toggle(ui, &mut on, name).changed() {
                                if on { s.scan.personal.push(name.into()) } else { s.scan.personal.retain(|p| p != Path::new(name)) }
                            }
                        });
                    }
                    ui.label(RichText::new("macOS may ask you to allow access to these.").size(12.0).color(ink2()));
                    ui.add_space(8.0);
                });
                section(ui, "If you write code", |ui| {
                    folders(ui, "Project folders", "Searched for build files. Optional.", &mut s.scan.projects, Some(&home), &mut warning);
                });
                section(ui, "When to scan", |ui| {
                    setting(ui, "Scan when ecoba opens", "", |ui| {
                        toggle(ui, &mut s.scan_on_launch, "Scan when ecoba opens");
                    });
                    setting(ui, "Scan on a schedule", "Fine-tune the time in Settings.", |ui| {
                        segmented(ui, &mut s.schedule.every, &EVERY);
                    });
                });
            });
        });
        if warning.is_some() {
            self.warning = warning;
        }
        inside(ui, Rect::from_min_max(pos2(right.left(), right.bottom() - 40.0), right.max), |ui| {
            let row = ui.max_rect();
            if let Some(w) = &self.warning {
                line(ui.painter(), row.left_center(), &format!("⚠ {w}"), regular(12.5), warn(), row.width() - 300.0);
            }
            let (scan, close) = if before.welcomed { ("Scan now", "Close") } else { ("Start first scan", "Not now") };
            buttons(ui, |ui| {
                if !self.busy() && button(ui, scan, Kind::Primary).clicked() {
                    act.push(Action::FinishWelcome(true));
                }
                if button(ui, close, Kind::Quiet).clicked() {
                    act.push(Action::FinishWelcome(false));
                }
            });
        });
        self.commit(&before, ui.ctx());
    }

    fn dialogs(&self, ctx: &egui::Context, act: &mut Actions) {
        let Some(dialog) = self.dialog else { return };
        let age = (ctx.input(|i| i.time) - self.dialog_since) as f32;
        let t = if self.settings.animations { (age / 0.7).clamp(0.0, 1.0) } else { 1.0 };
        let t = 1.0 - (1.0 - t).powi(3);
        if t < 1.0 {
            ctx.request_repaint();
        }
        let frame = Frame::new().fill(panel()).stroke(Stroke::new(1.0, glass(30))).corner_radius(20).inner_margin(28).shadow(egui::Shadow {
            offset: [0, 18],
            blur: 60,
            spread: 0,
            color: Color32::from_black_alpha(if is_light() { 70 } else { 150 }),
        });
        let modal = egui::Modal::new(Id::unique("dialog")).frame(frame).backdrop_color(Color32::from_black_alpha(if is_light() { 80 } else { 140 })).show(ctx, |ui| {
            ui.set_width(520.0);
            match dialog {
                Dialog::Results => self.results(ui, t, act),
                Dialog::Confirm(mode) => self.confirm(ui, mode, act),
                Dialog::Done => self.done(ui, t, act),
                Dialog::Swept => self.swept(ui, t, act),
            }
        });
        if modal.should_close() {
            act.push(Action::CloseDialog);
        }
    }

    fn results(&self, ui: &mut Ui, t: f32, act: &mut Actions) {
        let (count, all) = self.total(|_| true);
        let (safe_count, safe) = self.total(|i| i.safety == Safety::Safe);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Scan complete").font(semibold(15.0)).color(ink2()));
            let (rect, _) = ui.allocate_exact_size(vec2(520.0, 76.0), Sense::hover());
            hero(ui, rect.center(), (safe as f64 * t as f64) as u64, 62.0);
            ui.label(RichText::new(if safe_count > 0 { "safe to clean" } else { "Nothing safe to clean right now" }).font(semibold(16.0)));
            ui.label(RichText::new(format!("{} found in total, {}", human(all), plural(count))).color(ink2()));
        });
        ui.add_space(12.0);
        let (track, _) = ui.allocate_exact_size(vec2(520.0, 14.0), Sense::hover());
        let mut x = track.left();
        for g in Group::ALL {
            let w = (track.width() - 8.0) * t * self.total(|i| i.group == g).1 as f32 / all.max(1) as f32;
            if w >= 1.0 {
                ui.painter().rect_filled(Rect::from_min_size(pos2(x, track.top()), vec2(w, 14.0)), 4.0, group_color(g));
                x += w + 2.0;
            }
        }
        ui.add_space(6.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        for g in Group::ALL {
            let (n, bytes) = self.total(|i| i.group == g);
            if n == 0 {
                continue;
            }
            let (rect, r) = ui.allocate_exact_size(vec2(520.0, 34.0), Sense::click());
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Review {}", g.title())));
            let p = ui.painter();
            p.rect_filled(rect, 8.0, glass(if r.hovered() || r.has_focus() { 20 } else { 0 }));
            p.circle_filled(rect.left_center() + vec2(14.0, 0.0), 5.0, group_color(g));
            text(p, rect.left_center() + vec2(30.0, 0.0), Align2::LEFT_CENTER, g.title(), regular(14.0), ink());
            text(p, rect.right_center() - vec2(110.0, 0.0), Align2::RIGHT_CENTER, plural(n), regular(12.5), ink2());
            text(p, rect.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, human(bytes), semibold(14.0), ink());
            if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                act.push(Action::CloseDialog);
                act.push(Action::Go(Page::Group(g)));
            }
        }
        ui.add_space(18.0);
        buttons(ui, |ui| {
            if safe_count > 0 && button(ui, "Clean safe items…", Kind::Primary).clicked() {
                act.push(Action::SelectSafe(None));
                act.push(Action::Show(Dialog::Confirm(self.settings.default_mode)));
            }
            if button(ui, "Look around first", Kind::Quiet).clicked() {
                act.push(Action::CloseDialog);
            }
        });
    }

    fn confirm(&self, ui: &mut Ui, mode: Mode, act: &mut Actions) {
        let (count, bytes) = self.chosen().fold((0, 0), |(n, b), i| (n + 1, b + i.bytes));
        let verb = if mode == Mode::Delete { "Delete permanently" } else { "Move to Trash" };
        ui.label(RichText::new(format!("{verb}?")).font(display(24.0)));
        ui.label(RichText::new(format!("{}, {}", plural(count), human(bytes))).font(semibold(15.0)));
        ui.label(RichText::new(match mode {
            Mode::Delete => "This cannot be undone.",
            Mode::Trash => "Space is freed once you empty the Trash.",
        }).color(ink2()));
        if mode == Mode::Delete && self.chosen().any(|i| i.safety == Safety::Personal) {
            ui.label(RichText::new("Your own files go to the Trash instead.").color(ink2()));
        }
        let review = self.chosen().filter(|i| i.safety == Safety::Review).count();
        if review > 0 {
            ui.label(RichText::new(format!("⚠ {} marked Review may be hard to get back.", plural(review))).color(warn()));
        }
        ui.add_space(8.0);
        Frame::new().fill(shade(70)).corner_radius(12).inner_margin(12).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let chosen: Vec<&Item> = self.chosen().collect();
            ScrollArea::vertical().max_height(230.0).show_rows(ui, 26.0, chosen.len(), |ui, range| {
                for i in &chosen[range] {
                    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width() - 12.0, 26.0), Sense::hover());
                    line(ui.painter(), rect.left_center(), &i.name, regular(13.0), ink(), rect.width() - 90.0);
                    text(ui.painter(), rect.right_center(), Align2::RIGHT_CENTER, human(i.bytes), regular(13.0), ink2());
                    r.on_hover_text(i.path.display().to_string());
                }
            });
        });
        ui.add_space(14.0);
        buttons(ui, |ui| {
            if button(ui, verb, if mode == Mode::Delete { Kind::Danger } else { Kind::Primary }).clicked() {
                act.push(Action::Clean(mode));
            }
            if button(ui, "Cancel", Kind::Quiet).clicked() {
                act.push(Action::CloseDialog);
            }
        });
    }

    fn done(&self, ui: &mut Ui, t: f32, act: &mut Actions) {
        let report = &self.report;
        let removed = report.deleted + report.trashed;
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(520.0, 170.0), Sense::hover());
            let c = rect.center();
            let p = ui.painter();
            if removed > 0 {
                halo(p, c, 130.0, SERIES[2].gamma_multiply(0.35));
                for i in 0..36 {
                    // Fixed scatter, so every frame agrees on where each fleck flies.
                    let spin = i as f32 * 2.399;
                    let reach = 60.0 + 50.0 * ((i * 7 % 11) as f32 / 10.0) + 60.0 * t;
                    let fade = 1.0 - t;
                    p.circle_filled(c + egui::Vec2::angled(spin) * reach, 3.5 * fade + 0.5, SERIES[i % 5].gamma_multiply(fade));
                }
                arc(p, c, 62.0, 10.0, 0.0, 1.0, glass(16));
                arc(p, c, 62.0, 10.0, 0.0, t, SERIES[2]);
                let k = ((t - 0.4) / 0.6).clamp(0.0, 1.0);
                p.line(vec![c + vec2(-20.0, 1.0) * k, c + vec2(-6.0, 15.0) * k, c + vec2(21.0, -15.0) * k], Stroke::new(6.0, ink()));
            } else {
                text(p, c, Align2::CENTER_CENTER, "Nothing was removed", display(24.0), ink());
            }
            if report.deleted > 0 {
                ui.label(RichText::new(format!("{} deleted", human(report.deleted))).font(display(26.0)));
            }
            if report.trashed > 0 {
                ui.label(RichText::new(format!("{} moved to the Trash", human(report.trashed))).font(display(if report.deleted > 0 { 18.0 } else { 26.0 })));
                ui.label(RichText::new("Empty the Trash to free the space.").color(ink2()));
            }
            if let Some((_, free)) = self.space {
                ui.label(RichText::new(format!("{} free now", human(free))).color(ink2()));
            }
        });
        if !report.errors.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("⚠ {} not fully cleaned", plural(report.errors.len()))).font(semibold(14.0)).color(warn()));
            ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                for e in &report.errors {
                    ui.label(RichText::new(e).color(ink2()));
                }
            });
        }
        ui.add_space(14.0);
        buttons(ui, |ui| {
            if button(ui, "Done", Kind::Primary).clicked() {
                act.push(Action::CloseDialog);
            }
            if report.trashed > 0 && button(ui, "Open Trash", Kind::Quiet).clicked() {
                act.push(Action::OpenTrash);
            }
        });
    }
}

/// A right-aligned row for a dialog's buttons.
fn buttons(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)), add);
}

/// A large button for one place to measure. True when clicked.
fn place(ui: &mut Ui, rect: Rect, name: &str, about: &str, symbol: Icon, color: Color32) -> bool {
    let r = ui.interact(rect, Id::unique(("place", name)), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let hot = ui.ctx().animate_bool_responsive(r.id, r.hovered() || r.has_focus());
    let p = ui.painter();
    let rect = rect.translate(vec2(0.0, -2.0 * hot));
    p.rect_filled(rect, 14.0, theme::card(hot));
    p.rect_stroke(rect, 14.0, Stroke::new(1.0, glass((14.0 + 26.0 * hot) as u8)), StrokeKind::Inside);
    let tile = Rect::from_center_size(rect.left_center() + vec2(44.0, 0.0), egui::Vec2::splat(44.0));
    p.rect_filled(tile, 12.0, color);
    icon(p, tile.center(), symbol, Color32::WHITE);
    let (x, y, room) = (tile.right() + 18.0, rect.center().y, rect.width() - 104.0);
    line(p, pos2(x, y - 11.0), name, semibold(15.0), ink(), room);
    line(p, pos2(x, y + 11.0), about, regular(12.5), ink2(), room);
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// The path as people know it, without the internal volume prefix.
fn disk_label(path: &Path) -> String {
    match path.strip_prefix(crate::WHOLE_DISK) {
        Ok(rest) if rest.as_os_str().is_empty() => "Whole disk".into(),
        Ok(rest) => format!("/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

fn section(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    ui.label(RichText::new(name).font(semibold(15.0)));
    Frame::new().fill(theme::card(0.0)).corner_radius(14).inner_margin(egui::Margin::symmetric(18, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui);
    });
    ui.add_space(12.0);
}

fn setting(ui: &mut Ui, name: &str, about: &str, control: impl FnOnce(&mut Ui)) {
    let height = if about.is_empty() { 42.0 } else { 58.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let used = ui
        .scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            control(ui);
            ui.min_rect().width()
        })
        .inner;
    let room = rect.width() - used - 20.0;
    let y = if about.is_empty() { 0.0 } else { -10.0 };
    line(ui.painter(), rect.left_center() + vec2(0.0, y), name, regular(14.0), ink(), room);
    if !about.is_empty() {
        line(ui.painter(), rect.left_center() + vec2(0.0, 11.0), about, regular(12.0), ink2(), room);
    }
}

fn pick(ui: &mut Ui, name: &str, value: &mut u8, range: std::ops::RangeInclusive<u8>, show: impl Fn(u8) -> String) {
    let r = egui::ComboBox::from_id_salt(name).selected_text(show(*value)).width(120.0).show_ui(ui, |ui| {
        for v in range {
            ui.selectable_value(value, v, show(v));
        }
    });
    r.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, name));
}

/// `within` limits the choice to folders ecoba is able to clean.
fn folders(ui: &mut Ui, name: &str, about: &str, list: &mut Vec<PathBuf>, within: Option<&Path>, warning: &mut Option<String>) {
    setting(ui, name, about, |ui| {
        if button(ui, "Add folder…", Kind::Quiet).clicked()
            && let Some(dir) = rfd::FileDialog::new().pick_folder()
        {
            // Scanned paths have links resolved, so these must too.
            let dir = dir.canonicalize().unwrap_or(dir);
            if within.is_some_and(|home| !dir.starts_with(home)) {
                *warning = Some("ecoba only cleans inside your home folder. Pick a folder there.".into());
            } else if !list.contains(&dir) {
                list.push(dir);
            }
        }
    });
    let mut remove = None;
    for (i, dir) in list.iter().enumerate() {
        setting(ui, &dir.display().to_string(), "", |ui| {
            if button(ui, "Remove", Kind::Quiet).clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        list.remove(i);
    }
}

/// The five largest get their own colour. The rest share a neutral one.
fn slice_color(rank: usize) -> Color32 {
    theme::SERIES.get(rank).copied().unwrap_or(NEUTRAL)
}

/// Each child with the turns it covers inside its parent's span.
fn slices(node: &Node, from: f32, to: f32) -> impl Iterator<Item = (&Node, f32, f32)> {
    let total = node.usage.bytes.max(1) as f32;
    let mut at = from;
    node.children.iter().map(move |c| {
        let start = at;
        at += (to - from) * c.usage.bytes as f32 / total;
        (c, start, at)
    })
}

#[allow(clippy::too_many_arguments)]
fn slice(p: &egui::Painter, center: Pos2, core: f32, ring: f32, node: &Node, level: usize, from: f32, to: f32, color: Color32, lit: Option<&Path>) {
    let radius = core + ring * (level as f32 + 0.5);
    let gap = 1.5 / (radius * std::f32::consts::TAU);
    if to - from < gap * 2.0 {
        return;
    }
    let shade = mix(color, base(), level as f32 * 0.17);
    let shade = match lit {
        Some(path) if path == node.path => mix(shade, Color32::WHITE, 0.28),
        Some(path) if !path.starts_with(&node.path) && !node.path.starts_with(path) => shade.gamma_multiply(0.45),
        _ => shade,
    };
    arc(p, center, radius, ring - 2.0, from + gap / 2.0, to - gap / 2.0, shade);
    if level + 1 < crate::MAP_DEPTH {
        for (child, a, b) in slices(node, from, to) {
            slice(p, center, core, ring, child, level + 1, a, b, color, lit);
        }
    }
}

/// The entry drawn at `turn`, `level` rings out from the centre.
fn find(node: &Node, turn: f32, level: usize) -> Option<&Node> {
    let (mut node, mut from, mut to) = (node, 0.0, 1.0);
    for _ in 0..=level {
        (node, from, to) = slices(node, from, to).find(|(_, a, b)| turn >= *a && turn < *b)?;
    }
    Some(node)
}
