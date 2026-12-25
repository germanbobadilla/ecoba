mod theme;
mod views;

use eframe::egui;
use ecoba::{
    clean::{self, Mode, effective_mode},
    scan::{self, Group, Item, Safety},
    settings::{ScanOptions, Settings},
    size::{Node, disk_space, human, measure, tree},
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

/// Where macOS keeps everything but its own sealed system files. Used in place
/// of "/", where the same files also appear under this path and count twice.
const WHOLE_DISK: &str = "/System/Volumes/Data";

/// Rings shown on the disk map.
const MAP_DEPTH: usize = 4;

enum Event {
    Found(Item),
    /// How far the scan is, from 0 to 1.
    Progress(f32),
    ScanDone,
    /// With the bytes left behind if deleting did not finish.
    Cleaned(PathBuf, Mode, Result<(), String>, Option<u64>),
    CleanDone,
    Mapped(Node),
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Overview,
    Group(Group),
    Map,
    Settings,
}

#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    Results,
    Confirm(Mode),
    Done,
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Size,
    Name,
}

/// What a screen asks for. Applied after drawing.
enum Action {
    Go(Page),
    Scan,
    SelectSafe(Option<Group>),
    Toggle(PathBuf),
    ClearSelection,
    Show(Dialog),
    CloseDialog,
    Clean(Mode),
    Reveal(PathBuf),
    OpenTrash,
    Copy(PathBuf),
    ShowWelcome,
    /// Leaves the welcome screen, with or without a first scan.
    FinishWelcome(bool),
    Exclude(PathBuf),
    Map(PathBuf),
    /// Starts a map at a folder, or goes back to choosing one.
    MapRoot(Option<PathBuf>),
    PickMapRoot,
    RefreshMap,
}

#[derive(Default)]
struct Report {
    deleted: u64,
    trashed: u64,
    errors: Vec<String>,
    done: usize,
    total: usize,
}

struct Ecoba {
    home: PathBuf,
    settings: Settings,
    page: Page,
    welcome: bool,
    dialog: Option<Dialog>,
    /// When the current dialog opened, for its animation.
    dialog_since: f64,
    items: Vec<Item>,
    selected: HashSet<PathBuf>,
    scanning: bool,
    progress: f32,
    /// Counts scans, so each one animates from the start.
    scans: u32,
    cleaning: bool,
    /// The current "Always keep" list, shared with a cleanup in progress.
    keep: Arc<Mutex<ScanOptions>>,
    /// Options used by the last scan, to notice when settings have changed.
    scanned_with: Option<ScanOptions>,
    report: Report,
    space: Option<(u64, u64)>,
    warning: Option<String>,
    search: String,
    sort: Sort,
    /// The folder the user chose to map. Nothing is measured before that.
    map_root: Option<PathBuf>,
    map_path: PathBuf,
    maps: HashMap<PathBuf, Node>,
    mapping: HashSet<PathBuf>,
    map_hover: Option<PathBuf>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
}

impl Ecoba {
    /// `found` holds the results of a scheduled scan that already ran.
    fn new(home: PathBuf, found: Option<Vec<Item>>, ctx: &egui::Context) -> Self {
        theme::install(ctx);
        let (settings, warning) = Settings::load(&home);
        let (tx, rx) = channel();
        let mut app = Self {
            page: Page::Overview,
            welcome: false,
            dialog: None,
            dialog_since: 0.0,
            items: vec![],
            selected: HashSet::new(),
            scanning: false,
            progress: 0.0,
            scans: 0,
            cleaning: false,
            keep: Arc::new(Mutex::new(settings.scan.clone())),
            scanned_with: None,
            report: Report::default(),
            space: disk_space(&home),
            warning,
            search: String::new(),
            sort: Sort::Size,
            map_root: None,
            map_path: home.clone(),
            maps: HashMap::new(),
            mapping: HashSet::new(),
            map_hover: None,
            settings,
            home,
            tx,
            rx,
        };
        app.apply_motion(ctx);
        if let Some(items) = found {
            app.scanned_with = Some(app.settings.scan.clone());
            items.into_iter().for_each(|i| app.add(i));
            app.dialog = Some(Dialog::Results);
        } else if !app.settings.welcomed {
            app.welcome = true;
        } else if app.settings.scan_on_launch {
            app.start_scan(ctx);
        }
        app
    }

    fn busy(&self) -> bool {
        self.scanning || self.cleaning
    }

    fn apply_motion(&self, ctx: &egui::Context) {
        let time = if self.settings.animations { 0.18 } else { 0.0 };
        ctx.all_styles_mut(|s| s.animation_time = time);
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(&self.home) {
            self.warning = Some(format!("Your settings could not be saved. {e}"));
        }
    }

    /// Saves and applies whatever changed since `before`.
    fn commit(&mut self, before: &Settings, ctx: &egui::Context) {
        if self.settings.schedule != before.schedule {
            let result = std::env::current_exe()
                .map_err(|e| e.to_string())
                .and_then(|exe| self.settings.schedule.apply(&self.home, &exe));
            if let Err(e) = result {
                self.settings.schedule = before.schedule.clone();
                self.warning = Some(e);
            }
        }
        if self.settings.scan.excluded != before.scan.excluded {
            self.drop_excluded();
        }
        if self.settings != *before {
            self.apply_motion(ctx);
            self.save_settings();
        }
    }

    /// Applies the "Always keep" list to what is already listed.
    fn drop_excluded(&mut self) {
        let options = self.settings.scan.clone();
        self.items.retain(|i| !options.excludes(&i.path));
        self.selected.retain(|p| !options.excludes(p));
        *self.keep.lock().unwrap() = options;
    }

    fn add(&mut self, item: Item) {
        // May have been excluded after this scan started.
        if self.settings.scan.excludes(&item.path) {
            return;
        }
        let at = self.items.partition_point(|i| i.bytes >= item.bytes);
        self.items.insert(at, item);
    }

    fn start_scan(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        self.items.clear();
        self.selected.clear();
        self.dialog = None;
        self.scanning = true;
        self.progress = 0.0;
        self.scans += 1;
        self.scanned_with = Some(self.settings.scan.clone());
        let (home, options) = (self.home.clone(), self.settings.scan.clone());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        thread::spawn(move || {
            let send = |event| {
                let _ = tx.send(event);
                ctx.request_repaint();
            };
            scan::scan(&home, &options, &|item| send(Event::Found(item)), &|p| send(Event::Progress(p)));
            let _ = tx.send(Event::ScanDone);
            ctx.request_repaint();
        });
    }

    fn start_clean(&mut self, mode: Mode, ctx: &egui::Context) {
        let items: Vec<Item> = self.chosen().cloned().collect();
        if self.busy() || items.is_empty() {
            return;
        }
        self.dialog = None;
        self.cleaning = true;
        self.report = Report { total: items.len(), ..Report::default() };
        let (home, tx, ctx) = (self.home.clone(), self.tx.clone(), ctx.clone());
        let keep = self.keep.clone();
        thread::spawn(move || {
            for item in items {
                let keep = keep.lock().unwrap().clone();
                // Checked per item, since an app may be opened meanwhile.
                let result = clean::running_processes()
                    .and_then(|ps| clean::clean(&item, &home, mode, &ps, &keep));
                let unfinished = result.as_ref().is_err_and(|e| e.starts_with(clean::UNFINISHED));
                let left = unfinished.then(|| measure(&item.path).bytes);
                let _ = tx.send(Event::Cleaned(item.path.clone(), effective_mode(&item, mode), result, left));
                ctx.request_repaint();
            }
            let _ = tx.send(Event::CleanDone);
            ctx.request_repaint();
        });
    }

    fn start_map(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.map_path = path.clone();
        self.map_hover = None;
        if self.maps.contains_key(&path) || !self.mapping.insert(path.clone()) {
            return;
        }
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        thread::spawn(move || {
            let _ = tx.send(Event::Mapped(tree(&path, MAP_DEPTH)));
            ctx.request_repaint();
        });
    }

    fn open_dialog(&mut self, dialog: Dialog, ctx: &egui::Context) {
        self.dialog = Some(dialog);
        self.dialog_since = ctx.input(|i| i.time);
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Found(item) => self.add(item),
                Event::Progress(p) => self.progress = self.progress.max(p),
                Event::ScanDone => {
                    self.scanning = false;
                    self.space = disk_space(&self.home);
                    self.open_dialog(Dialog::Results, ctx);
                }
                Event::Cleaned(path, mode, result, left) => {
                    self.report.done += 1;
                    let Some(at) = self.items.iter().position(|i| i.path == path) else { continue };
                    match result {
                        Ok(()) => {
                            let item = self.items.remove(at);
                            self.selected.remove(&path);
                            match mode {
                                Mode::Delete => self.report.deleted += item.bytes,
                                Mode::Trash => self.report.trashed += item.bytes,
                            }
                        }
                        Err(e) => {
                            self.report.errors.push(format!("{}: {e}", self.items[at].name));
                            if let Some(left) = left {
                                let mut item = self.items.remove(at);
                                self.report.deleted += item.bytes.saturating_sub(left);
                                item.bytes = left;
                                self.add(item);
                            }
                        }
                    }
                    self.space = disk_space(&self.home);
                }
                Event::CleanDone => {
                    self.cleaning = false;
                    self.space = disk_space(&self.home);
                    self.maps.clear();
                    self.open_dialog(Dialog::Done, ctx);
                }
                Event::Mapped(node) => {
                    self.mapping.remove(&node.path);
                    self.maps.insert(node.path.clone(), node);
                }
            }
        }
    }

    fn chosen(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|i| self.selected.contains(&i.path))
    }

    fn total(&self, keep: impl Fn(&Item) -> bool) -> (usize, u64) {
        self.items.iter().filter(|i| keep(i)).fold((0, 0), |(n, b), i| (n + 1, b + i.bytes))
    }

    fn apply(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Go(page) => {
                if page != self.page {
                    self.search.clear();
                }
                self.page = page;
                if page == Page::Map && self.map_root.is_some() {
                    self.start_map(self.map_path.clone(), ctx);
                }
            }
            Action::Scan => self.start_scan(ctx),
            // The selection is frozen while cleaning.
            Action::SelectSafe(group) if !self.busy() => {
                let safe = self.items.iter().filter(|i| {
                    i.safety == Safety::Safe && group.is_none_or(|g| g == i.group)
                });
                self.selected.extend(safe.map(|i| i.path.clone()));
            }
            Action::Toggle(path) if !self.busy() => {
                if !self.selected.remove(&path) {
                    self.selected.insert(path);
                }
            }
            Action::ClearSelection if !self.busy() => self.selected.clear(),
            Action::Exclude(path) if !self.busy() => {
                self.settings.scan.excluded.push(path);
                self.drop_excluded();
                if let Some(last) = &mut self.scanned_with {
                    last.excluded = self.settings.scan.excluded.clone();
                }
                self.save_settings();
            }
            Action::SelectSafe(_) | Action::Toggle(_) | Action::ClearSelection | Action::Exclude(_) => {}
            Action::Show(dialog) => self.open_dialog(dialog, ctx),
            Action::CloseDialog => self.dialog = None,
            Action::Clean(mode) => self.start_clean(mode, ctx),
            Action::Reveal(path) => open(&["-R".as_ref(), path.as_os_str()]),
            Action::OpenTrash => open(&[self.home.join(".Trash").as_os_str()]),
            Action::Copy(path) => ctx.copy_text(path.display().to_string()),
            Action::Map(path) => self.start_map(path, ctx),
            Action::ShowWelcome => self.welcome = true,
            Action::FinishWelcome(scan) => {
                self.welcome = false;
                self.settings.welcomed = true;
                self.save_settings();
                if scan {
                    self.page = Page::Overview;
                    self.start_scan(ctx);
                }
            }
            Action::MapRoot(root) => {
                let root = root.map(|r| if r == Path::new("/") { WHOLE_DISK.into() } else { r });
                self.map_root = root.clone();
                if let Some(root) = root {
                    self.start_map(root, ctx);
                }
            }
            Action::PickMapRoot => {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.apply(Action::MapRoot(Some(dir)), ctx);
                }
            }
            Action::RefreshMap => {
                self.maps.clear();
                self.start_map(self.map_path.clone(), ctx);
            }
        }
    }
}

fn open(args: &[&std::ffi::OsStr]) {
    // Waited for on a thread so no zombie process is left behind.
    let mut command = Command::new("/usr/bin/open");
    command.args(args);
    thread::spawn(move || command.status());
}

impl eframe::App for Ecoba {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        let mut actions = vec![];
        if self.dialog.is_none() && !self.welcome {
            ctx.input_mut(|i| {
                if i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma) {
                    actions.push(Action::Go(Page::Settings));
                }
                if i.consume_key(egui::Modifiers::COMMAND, egui::Key::R) {
                    actions.push(Action::Scan);
                }
            });
        }
        self.draw(ui, &mut actions);
        for action in actions {
            self.apply(action, &ctx);
            ctx.request_repaint();
        }
    }
}

fn collect(home: &Path, options: &ScanOptions) -> Vec<Item> {
    let found = Mutex::new(vec![]);
    scan::scan(home, options, &|i| found.lock().unwrap().push(i), &|_| {});
    found.into_inner().unwrap()
}

fn main() -> eframe::Result {
    let home = std::env::home_dir().and_then(|h| h.canonicalize().ok()).expect("no home folder");
    let settings = Settings::load(&home).0;
    let mut found = None;
    match std::env::args().nth(1).as_deref() {
        // Prints what would be offered. Changes nothing.
        Some("--scan") => {
            let mut items = collect(&home, &settings.scan);
            items.sort_by_key(|i| (i.group, std::cmp::Reverse(i.bytes)));
            for i in items {
                println!("{:>8}  {:<8}  {}  [{}]", human(i.bytes), format!("{:?}", i.safety), i.name, i.path.display());
            }
            return Ok(());
        }
        // Scans first, so the window only appears once there are results.
        Some("--scheduled") => found = Some(collect(&home, &settings.scan)),
        _ => {
            // Follows the app if it was moved since the schedule was set.
            if let Ok(exe) = std::env::current_exe()
                && exe.to_string_lossy().contains(".app/")
                && let Err(e) = settings.schedule.apply(&home, &exe)
            {
                eprintln!("{e}");
            }
        }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ecoba")
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([1040.0, 700.0])
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false),
        ..Default::default()
    };
    eframe::run_native("ecoba", options, Box::new(|cc| Ok(Box::new(Ecoba::new(home, found, &cc.egui_ctx)))))
}

#[cfg(test)]
mod tests;
