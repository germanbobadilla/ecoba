//! The "Sweep a folder" page.
use super::*;
use crate::{SweepTab, SweepWork};
use ecoba::tidy::{Bin, Clutter, Move, Staying, Tidy};
use std::collections::BTreeMap;

const LINE: f32 = 42.0;

const TABS: [(SweepTab, &str); 5] = [
    (SweepTab::Kind, "By kind"),
    (SweepTab::Extension, "By file type"),
    (SweepTab::Date, "By date"),
    (SweepTab::Age, "Old files"),
    (SweepTab::Clutter, "Clutter"),
];

enum Line<'a> {
    Folder { name: &'a str, files: &'a [&'a Move], rank: usize },
    File(&'a Move),
    StayingCount(usize),
    Stays(&'a Staying),
}

fn files(n: usize) -> String {
    format!("{n} file{}", if n == 1 { "" } else { "s" })
}

impl Ecoba {
    pub(super) fn sweep_page(&mut self, ui: &mut Ui, body: Rect, act: &mut Actions) {
        let Some(root) = self.sweep.root.clone() else {
            return self.sweep_chooser(ui, body, act);
        };
        let name = root.file_name().unwrap_or_default().to_string_lossy().into_owned();
        title(ui, &format!("Sweep {name}"), match self.sweep.tab {
            SweepTab::Kind => "Tidies loose files into folders by what they are. Folders already there stay as they are.",
            SweepTab::Extension => "One folder for each file type, such as PDF or JPG.",
            SweepTab::Date => "One folder for each month, by when a file last changed.",
            SweepTab::Age => "Puts files you have not touched in a while into one folder named Old.",
            SweepTab::Clutter => "Exact copies and installers you may not need. These only ever go to the Trash.",
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if self.busy() {
                ui.disable();
            }
            if segmented(ui, &mut self.sweep.tab, &TABS) {
                self.sweep.editing = false;
                act.push(Action::Replan);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(ui, "Another folder", Kind::Quiet).clicked() {
                    act.push(Action::SweepRoot(None));
                }
                if self.sweep.tab == SweepTab::Kind {
                    let label = if self.sweep.editing { "Done editing" } else { "Edit folders" };
                    if button(ui, label, Kind::Quiet).clicked() {
                        self.sweep.editing = !self.sweep.editing;
                        act.push(Action::Replan);
                    }
                }
            });
        });
        if self.sweep.tab == SweepTab::Age {
            let before = self.settings.clone();
            ui.horizontal(|ui| {
                ui.label(RichText::new("Not changed in").color(ink2()));
                let options = [(3, "3 months"), (6, "6 months"), (12, "1 year"), (24, "2 years")];
                if segmented(ui, &mut self.settings.tidy.old_months, &options) {
                    act.push(Action::Replan);
                }
            });
            self.commit(&before, ui.ctx());
        }
        ui.add_space(4.0);
        let area = Rect::from_min_max(pos2(body.left(), ui.cursor().top()), body.max);
        if self.sweep.editing {
            return self.folder_editor(ui, area);
        }
        match &self.sweep.work {
            None => note(ui, "Looking…"),
            Some(Err(e)) => note(ui, e),
            Some(Ok(SweepWork::Clutter(found))) => self.clutter_list(ui, found, act),
            Some(Ok(SweepWork::Plan(_))) => self.sweep_preview(ui, area, act),
        }
    }

    /// Asks which folder, so nothing is read until the user says so.
    fn sweep_chooser(&self, ui: &mut Ui, body: Rect, act: &mut Actions) {
        title(ui, "Sweep a folder", "Tidies a messy folder. You see where everything goes first, and you can undo it.");
        let top = ui.cursor().top() + 20.0;
        let gap = 14.0;
        let spot = |i: usize| Rect::from_min_size(pos2(body.left(), top + i as f32 * (92.0 + gap)), vec2(body.width(), 92.0));
        let places = [
            ("Downloads", "Usually the messiest", SERIES[0]),
            ("Desktop", "Screenshots and loose files", SERIES[1]),
            ("Documents", "Only files outside of any folder", SERIES[2]),
        ];
        for (i, (name, about, color)) in places.into_iter().enumerate() {
            if place(ui, spot(i), name, about, Icon::Folder, color) {
                act.push(Action::SweepRoot(Some(self.home.join(name))));
            }
        }
        if place(ui, spot(3), "Choose a folder…", "Any folder inside your home folder", Icon::Broom, SERIES[4]) {
            act.push(Action::PickSweepRoot);
        }
        inside(ui, Rect::from_min_size(spot(4).min, vec2(body.width(), 44.0)), |ui| self.undo_button(ui, act));
    }

    fn undo_button(&self, ui: &mut Ui, act: &mut Actions) {
        let Some(last) = &self.sweep.last else { return };
        ui.horizontal(|ui| {
            if self.busy() {
                ui.disable();
            }
            if button(ui, "Undo last sweep", Kind::Quiet).clicked() {
                act.push(Action::UndoSweep);
            }
            let name = last.root.file_name().unwrap_or_default().to_string_lossy();
            ui.label(RichText::new(format!("Puts {} back in {name}", files(last.moves.len()))).color(ink2()));
        });
    }

    fn sweep_preview(&self, ui: &mut Ui, area: Rect, act: &mut Actions) {
        let Some(Ok(SweepWork::Plan(plan))) = &self.sweep.work else { return };
        let mut by_folder: BTreeMap<String, Vec<&Move>> = BTreeMap::new();
        for m in &plan.moves {
            by_folder.entry(m.folder()).or_default().push(m);
        }
        let mut folders: Vec<(String, Vec<&Move>)> = by_folder.into_iter().collect();
        if self.sweep.tab != SweepTab::Date {
            folders.sort_by_key(|(_, f)| std::cmp::Reverse(f.len()));
        }

        let bar = Rect::from_min_max(pos2(area.left(), area.bottom() - 60.0), area.max);
        let list = Rect::from_min_max(area.min, pos2(area.right(), bar.top() - 12.0));
        let mut lines = vec![];
        for (rank, (name, files)) in folders.iter().enumerate() {
            lines.push(Line::Folder { name, files, rank });
            if self.sweep.open.contains(name) {
                lines.extend(files.iter().map(|m| Line::File(m)));
            }
        }
        if !plan.staying.is_empty() {
            lines.push(Line::StayingCount(plan.staying.len()));
            if self.sweep.show_staying {
                lines.extend(plan.staying.iter().map(Line::Stays));
            }
        }
        inside(ui, list, |ui| {
            if plan.moves.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Nothing to sweep here").font(display(24.0)));
                    ui.label(RichText::new("There are no loose files to move.").color(ink2()));
                });
                ui.add_space(20.0);
            }
            ui.spacing_mut().item_spacing.y = 4.0;
            ScrollArea::vertical().auto_shrink(false).show_rows(ui, LINE, lines.len(), |ui, range| {
                for l in &lines[range] {
                    self.sweep_line(ui, l, act);
                }
            });
        });

        let going: Vec<&(String, Vec<&Move>)> = folders.iter().filter(|(n, _)| !self.sweep.off.contains(n)).collect();
        let n: usize = going.iter().map(|(_, f)| f.len()).sum();
        let p = ui.painter();
        p.rect_filled(bar, 16.0, panel());
        p.rect_stroke(bar, 16.0, Stroke::new(1.0, glass(30)), StrokeKind::Inside);
        let into = format!("{} into {} folder{}", files(n), going.len(), if going.len() == 1 { "" } else { "s" });
        let label = match n {
            _ if self.sweep.sweeping => "Sweeping…".into(),
            0 if plan.moves.is_empty() => "Nothing to sweep".into(),
            0 => "No folders ticked".into(),
            _ => into,
        };
        text(p, bar.left_center() + vec2(22.0, 0.0), Align2::LEFT_CENTER, label, semibold(14.5), ink());
        ui.scope_builder(UiBuilder::new().max_rect(bar.shrink2(vec2(12.0, 0.0))).layout(Layout::right_to_left(Align::Center)), |ui| {
            if self.busy() {
                ui.disable();
            }
            if n > 0 && button(ui, &format!("Sweep {}", files(n)), Kind::Primary).clicked() {
                act.push(Action::Sweep);
            }
            if self.sweep.last.is_some() && button(ui, "Undo last sweep", Kind::Quiet).clicked() {
                act.push(Action::UndoSweep);
            }
        });
    }

    fn sweep_line(&self, ui: &mut Ui, line_: &Line, act: &mut Actions) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width() - 12.0, LINE), Sense::hover());
        let y = rect.center().y;
        match line_ {
            Line::Folder { name, files: moves, rank } => {
                let on = !self.sweep.off.contains(*name);
                let open = self.sweep.open.contains(*name);
                let r = ui.interact(rect, Id::unique(("folder", name)), Sense::click());
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Show files for {name}")));
                let hot = r.hovered() || r.has_focus();
                let tick = Rect::from_center_size(rect.left_center() + vec2(24.0, 0.0), egui::Vec2::splat(34.0));
                let c = ui.interact(tick, Id::unique(("tick", name)), Sense::click());
                c.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, format!("Include {name}")));
                let t = ui.ctx().animate_bool_responsive(c.id, on);
                let p = ui.painter();
                p.rect_filled(rect, 10.0, theme::card(if hot { 0.7 } else { 0.0 }));
                check(p, tick.center(), t, true);
                let tile = Rect::from_center_size(pos2(rect.left() + 62.0, y), egui::Vec2::splat(28.0));
                p.rect_filled(tile, 8.0, slice_color(*rank));
                icon(p, tile.center(), Icon::Folder, Color32::WHITE);
                let color = if on { ink() } else { ink2() };
                line(p, pos2(tile.right() + 12.0, y), name, semibold(14.5), color, rect.width() - 330.0);
                let bytes = moves.iter().map(|m| m.bytes).sum();
                text(p, pos2(rect.right() - 130.0, y), Align2::RIGHT_CENTER, files(moves.len()), regular(13.0), ink2());
                text(p, pos2(rect.right() - 42.0, y), Align2::RIGHT_CENTER, human(bytes), semibold(13.5), color);
                chevron(p, pos2(rect.right() - 22.0, y), open);
                if c.clicked() {
                    act.push(Action::ToggleBin(name.to_string()));
                } else if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    act.push(Action::OpenBin(name.to_string()));
                }
            }
            Line::File(m) => {
                let name = m.from.file_name().unwrap_or_default().to_string_lossy();
                let p = ui.painter();
                line(p, pos2(rect.left() + 88.0, y), &name, regular(13.0), ink(), rect.width() * 0.5);
                if m.renamed() {
                    let new = m.to.file_name().unwrap_or_default().to_string_lossy();
                    let (x, room) = (rect.left() + 100.0 + rect.width() * 0.5, rect.width() * 0.5 - 200.0);
                    line(p, pos2(x, y), &format!("becomes {new}"), regular(12.0), ink2(), room);
                }
                text(p, pos2(rect.right() - 42.0, y), Align2::RIGHT_CENTER, human(m.bytes), regular(13.0), ink2());
            }
            Line::StayingCount(n) => {
                let r = ui.interact(rect, Id::unique("staying"), Sense::click());
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Show files that stay"));
                let p = ui.painter();
                if r.hovered() || r.has_focus() {
                    p.rect_filled(rect, 10.0, glass(14));
                }
                line(p, pos2(rect.left() + 48.0, y), &format!("{} staying where {}", files(*n), if *n == 1 { "it is" } else { "they are" }), regular(13.5), ink2(), 400.0);
                chevron(p, pos2(rect.right() - 22.0, y), self.sweep.show_staying);
                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    act.push(Action::ShowStaying);
                }
            }
            Line::Stays((name, why)) => {
                let p = ui.painter();
                line(p, pos2(rect.left() + 88.0, y), name, regular(13.0), ink(), rect.width() * 0.5);
                line(p, pos2(rect.left() + 100.0 + rect.width() * 0.5, y), why, regular(12.5), ink2(), rect.width() * 0.5 - 120.0);
            }
        }
    }

    fn clutter_list(&self, ui: &mut Ui, found: &[Clutter], act: &mut Actions) {
        if found.is_empty() {
            return note(ui, "No copies or installers here");
        }
        let largest = found.iter().map(|c| c.item.bytes).max().unwrap_or(1).max(1);
        ui.spacing_mut().item_spacing.y = 4.0;
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, found.len(), |ui, range| {
            for c in &found[range] {
                self.item_row(ui, &c.item, largest, act);
            }
        });
    }

    /// Lets people make their own folders and say which file types go in each.
    fn folder_editor(&mut self, ui: &mut Ui, area: Rect) {
        let before = self.settings.clone();
        let tidy = &mut self.settings.tidy;
        inside(ui, area, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 14.0);
                section(ui, "Your folders", |ui| {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Name a folder and list the file types that belong in it, such as pdf, docx. If a type is in two folders, the first one gets it.").size(12.5).color(ink2()));
                    ui.add_space(8.0);
                    let mut remove = None;
                    for (i, bin) in tidy.bins.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            let field = |text, width: f32, hint: &str| {
                                egui::TextEdit::singleline(text).hint_text(hint.to_string()).desired_width(width).margin(egui::Margin::symmetric(10, 7))
                            };
                            let r = ui.add(field(&mut bin.name, 150.0, "Folder name"));
                            r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, format!("Folder {} name", i + 1)));
                            let width = ui.available_width() - 118.0;
                            let r = ui.add(field(&mut bin.types, width, "File types"));
                            r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, format!("Folder {} file types", i + 1)));
                            ui.push_id(i, |ui| {
                                if button(ui, "Remove", Kind::Quiet).clicked() {
                                    remove = Some(i);
                                }
                            });
                        });
                        ui.add_space(6.0);
                    }
                    if let Some(i) = remove {
                        tidy.bins.remove(i);
                    }
                    ui.horizontal(|ui| {
                        if button(ui, "Add a folder", Kind::Quiet).clicked() {
                            tidy.bins.insert(0, Bin { name: "New folder".into(), types: String::new() });
                        }
                        if button(ui, "Restore the usual folders", Kind::Quiet).clicked() {
                            tidy.bins = Tidy::default().bins;
                        }
                    });
                    ui.add_space(8.0);
                });
                section(ui, "Everything else", |ui| {
                    setting(ui, "Put other files in a folder named Other", "When off, files that match no folder stay where they are.", |ui| {
                        toggle(ui, &mut tidy.other, "Put other files in a folder named Other");
                    });
                });
            });
        });
        self.commit(&before, ui.ctx());
    }

    pub(super) fn swept(&self, ui: &mut Ui, t: f32, act: &mut Actions) {
        let Some(report) = &self.sweep.report else { return };
        let done = &report.outcome;
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(520.0, 150.0), Sense::hover());
            let c = rect.center();
            let p = ui.painter();
            halo(p, c, 130.0, SERIES[0].gamma_multiply(0.35));
            // The broom swings once, flicking dust ahead of it.
            let swing = (t * std::f32::consts::TAU).sin() * 26.0 * (1.0 - t);
            if done.moved > 0 {
                for i in 0..22 {
                    let reach = 40.0 + (i * 7 % 11) as f32 * 9.0 + 70.0 * t;
                    let at = c + vec2(-reach, 44.0 - (i * 5 % 9) as f32 * 7.0 * t);
                    p.circle_filled(at, 3.2 * (1.0 - t) + 0.4, SERIES[i % 5].gamma_multiply(1.0 - t));
                }
            }
            logo(p, c + vec2(swing, 0.0), 44.0);
            let heading = match (done.moved, report.undone) {
                (0, _) => "Nothing was moved".into(),
                (n, true) => format!("{} back where {}", files(n), if n == 1 { "it was" } else { "they were" }),
                (n, false) => format!("{} swept up", files(n)),
            };
            ui.label(RichText::new(heading).font(display(26.0)));
            if !report.undone && done.moved > 0 {
                ui.label(RichText::new("Nothing was deleted. You can undo this now or later.").color(ink2()));
            }
        });
        if !done.errors.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("⚠ {} not moved", files(done.errors.len()))).font(semibold(14.0)).color(warn()));
            ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                for e in &done.errors {
                    ui.label(RichText::new(e).color(ink2()));
                }
            });
        }
        ui.add_space(14.0);
        buttons(ui, |ui| {
            if button(ui, "Done", Kind::Primary).clicked() {
                act.push(Action::CloseDialog);
            }
            if done.moved > 0 && button(ui, "Show in Finder", Kind::Quiet).clicked() {
                act.push(Action::Reveal(report.root.clone()));
            }
            if !report.undone && done.moved > 0 && button(ui, "Undo", Kind::Quiet).clicked() {
                act.push(Action::CloseDialog);
                act.push(Action::UndoSweep);
            }
        });
    }
}

fn note(ui: &mut Ui, message: &str) {
    ui.add_space(80.0);
    ui.vertical_centered(|ui| ui.label(RichText::new(message).font(semibold(16.0)).color(ink2())));
}

fn chevron(p: &egui::Painter, c: Pos2, open: bool) {
    let points = if open { [(-4.5, -2.0), (0.0, 2.5), (4.5, -2.0)] } else { [(-2.0, -4.5), (2.5, 0.0), (-2.0, 4.5)] };
    p.line(points.iter().map(|&(x, y)| c + vec2(x, y)).collect(), Stroke::new(1.6, ink2()));
}
