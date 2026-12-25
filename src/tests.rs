use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use ecoba::settings::Look;
use std::{fs, time::Duration};

type H = Harness<'static, Ecoba>;

fn start(home: PathBuf) -> H {
    let h = Harness::builder()
        .with_size(egui::vec2(1180.0, 780.0))
        .with_pixels_per_point(1.5)
        .build_eframe(move |cc| Ecoba::new(home, None, &cc.egui_ctx));
    // The test window sets its own theme after the app starts.
    theme::set_look(&h.ctx, h.state().settings.look);
    h
}

/// Lets animations finish.
fn settle(h: &mut H) {
    h.run_steps(8);
}

fn step_until(h: &mut H, tries: u32, done: impl Fn(&Ecoba) -> bool) {
    for _ in 0..tries {
        h.step();
        if done(h.state()) {
            return settle(h);
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out");
}

/// Saves pictures of the window when ECOBA_SHOTS names a folder.
fn shot(h: &mut H, name: &str) {
    if let Some(dir) = std::env::var_os("ECOBA_SHOTS") {
        h.render().unwrap().save(Path::new(&dir).join(name)).unwrap();
    }
}

fn click(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    settle(h);
}

fn fake_home() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    for f in ["Library/Caches/demo/f", ".m2/repository/f", "Downloads/keep.zip"] {
        let p = home.join(f);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![1u8; 120_000_000]).unwrap();
    }
    Settings { welcomed: true, ..Settings::for_home(&home) }.save(&home).unwrap();
    (tmp, home)
}

#[test]
fn scan_pops_up_then_clean_asks_first() {
    let (_tmp, home) = fake_home();
    // Written straight to disk so the scan uses deletion by default.
    let mut settings = Settings::load(&home).0;
    settings.default_mode = Mode::Delete;
    settings.save(&home).unwrap();
    let mut h = start(home.clone());
    step_until(&mut h, 500, |a| !a.scanning);
    assert!(h.state().dialog == Some(Dialog::Results), "results pop up after a scan");
    assert!(h.state().items.len() == 3 && h.state().selected.is_empty());

    click(&mut h, "Clean safe items…");
    assert_eq!(h.state().selected.len(), 1);
    click(&mut h, "Cancel");
    assert!(h.state().dialog.is_none() && home.join("Library/Caches/demo").exists());

    shot(&mut h, "overview.png");
    click(&mut h, "Delete permanently…");
    shot(&mut h, "confirm.png");
    click(&mut h, "Delete permanently");
    step_until(&mut h, 500, |a| a.dialog == Some(Dialog::Done));
    h.run_steps(60);
    shot(&mut h, "done.png");
    assert!(h.state().report.deleted > 0 && h.state().report.errors.is_empty());
    assert!(!home.join("Library/Caches/demo").exists());
    assert!(home.join(".m2/repository/f").exists() && home.join("Downloads/keep.zip").exists());
}

#[test]
fn settings_are_saved_and_exclusions_hold() {
    let (_tmp, home) = fake_home();
    let mut h = start(home.clone());
    step_until(&mut h, 500, |a| !a.scanning);
    click(&mut h, "Look around first");
    let ctx = h.ctx.clone();
    h.state_mut().apply(Action::Exclude(home.join("Library/Caches/demo")), &ctx);
    assert_eq!(h.state().items.len(), 2);

    click(&mut h, "Settings");
    click(&mut h, "Scan when ecoba opens");
    let saved = Settings::load(&home).0;
    assert!(!saved.scan_on_launch && saved.scan.excluded == [home.join("Library/Caches/demo")]);

    h.state_mut().apply(Action::Scan, &ctx);
    step_until(&mut h, 500, |a| !a.scanning);
    assert_eq!(h.state().items.len(), 2, "still excluded after a new scan");
}

#[test]
fn first_run_asks_before_scanning() {
    let (_tmp, home) = fake_home();
    let file = home.join("Library/Application Support/ecoba/settings.json");
    fs::remove_file(&file).unwrap();
    fs::create_dir(home.join("Projects")).unwrap();
    let mut h = start(home.clone());
    settle(&mut h);
    assert!(h.state().welcome && !h.state().scanning && h.state().scanned_with.is_none());
    assert_eq!(h.state().settings.scan.projects, [home.join("Projects")]);
    shot(&mut h, "welcome.png");

    click(&mut h, "Downloads");
    click(&mut h, "Start first scan");
    step_until(&mut h, 500, |a| a.dialog == Some(Dialog::Results));
    assert!(h.state().items.iter().all(|i| i.group != Group::LargeFiles), "Downloads was turned off");

    let saved = Settings::load(&home).0;
    assert!(saved.welcomed && !saved.scan.personal.contains(&"Downloads".into()));
    assert!(!start(home).state().welcome, "only shown once");
}

#[test]
fn logo_opens_the_welcome_screen() {
    let (_tmp, home) = fake_home();
    let mut h = start(home);
    step_until(&mut h, 500, |a| !a.scanning);
    click(&mut h, "Look around first");
    click(&mut h, "Settings");
    click(&mut h, "Welcome screen");
    assert!(h.state().welcome);
    shot(&mut h, "welcome-again.png");
    click(&mut h, "Close");
    assert!(!h.state().welcome && h.state().page == Page::Settings, "back where it was");
    assert_eq!(h.state().items.len(), 3, "results are kept");

    click(&mut h, "Welcome screen");
    click(&mut h, "Scan now");
    step_until(&mut h, 500, |a| a.dialog == Some(Dialog::Results));
    assert!(h.state().page == Page::Overview);
}

#[test]
fn welcome_credits_link_to_the_author_and_repo() {
    let (_tmp, home) = fake_home();
    let mut h = start(home);
    step_until(&mut h, 500, |a| !a.scanning);
    click(&mut h, "Look around first");
    click(&mut h, "Welcome screen");
    for (label, url) in [views::AUTHOR, views::REPO] {
        h.get_by_label(label).click();
        // The test window only records the request, so no browser opens.
        let opened = (0..8).any(|_| {
            h.step();
            h.output().platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::OpenUrl(o) if o.url == url))
        });
        assert!(opened, "{label} opens {url}");
    }
    // The smallest window allowed: the credit must not cover the text above it.
    h.set_size(egui::vec2(1040.0, 700.0));
    settle(&mut h);
    shot(&mut h, "welcome-small.png");
    let above = h.get_by_label_contains("Short for escoba").rect().bottom() + 14.0 + 3.0 * 34.0;
    assert!(above < h.get_by_label("Developed by").rect().top());
}

#[test]
fn only_safe_items_are_ever_selected_for_the_user() {
    let (_tmp, home) = fake_home();
    let mut h = start(home.clone());
    step_until(&mut h, 500, |a| !a.scanning);
    assert!(h.state().selected.is_empty(), "nothing is selected by default");
    let ctx = h.ctx.clone();
    h.state_mut().apply(Action::Clean(Mode::Delete), &ctx);
    assert!(!h.state().cleaning, "nothing selected, nothing cleaned");
    for group in Group::ALL.into_iter().map(Some).chain([None]) {
        h.state_mut().apply(Action::SelectSafe(group), &ctx);
    }
    assert_eq!(h.state().selected, HashSet::from([home.join("Library/Caches/demo")]));
}

#[test]
fn keys_cannot_skip_the_confirmation() {
    let (_tmp, home) = fake_home();
    let mut h = start(home.clone());
    step_until(&mut h, 500, |a| !a.scanning);
    for key in [egui::Key::Escape, egui::Key::Enter, egui::Key::Space] {
        let ctx = h.ctx.clone();
        h.state_mut().apply(Action::SelectSafe(None), &ctx);
        h.state_mut().apply(Action::Show(Dialog::Confirm(Mode::Delete)), &ctx);
        settle(&mut h);
        h.key_press(key);
        settle(&mut h);
        assert!(!h.state().cleaning && h.state().report.total == 0, "{key:?} started a cleanup");
    }
    assert!(home.join("Library/Caches/demo/f").exists());
}

#[test]
fn an_unfinished_deletion_is_reported_honestly() {
    let (_tmp, home) = fake_home();
    let demo = home.join("Library/Caches/demo");
    for i in 0..20 {
        fs::write(demo.join(format!("part{i}")), vec![1u8; 1_000_000]).unwrap();
    }
    // A locked file cannot be deleted, so the folder is left half empty.
    let lock = |flag: &str| assert!(Command::new("chflags").arg(flag).arg(demo.join("part10")).status().unwrap().success());
    lock("uchg");
    let mut h = start(home.clone());
    step_until(&mut h, 500, |a| !a.scanning);
    let ctx = h.ctx.clone();
    let before = h.state().items.iter().find(|i| i.path == demo).unwrap().bytes;
    h.state_mut().apply(Action::SelectSafe(None), &ctx);
    h.state_mut().apply(Action::Clean(Mode::Delete), &ctx);
    step_until(&mut h, 500, |a| a.dialog == Some(Dialog::Done));
    h.run_steps(60);
    shot(&mut h, "unfinished.png");
    lock("nouchg");
    let app = h.state();
    let left = measure(&demo).bytes;
    assert!(left > 0 && app.report.errors.len() == 1 && app.report.errors[0].contains("Not finished"));
    assert_eq!(app.report.deleted, before - left, "counts what was really freed");
    assert_eq!(app.items.iter().find(|i| i.path == demo).unwrap().bytes, left, "still listed, at its new size");
}

#[test]
fn always_keep_applies_to_items_already_listed() {
    let (_tmp, home) = fake_home();
    let mut h = start(home.clone());
    step_until(&mut h, 500, |a| !a.scanning);
    let ctx = h.ctx.clone();
    h.state_mut().apply(Action::SelectSafe(None), &ctx);
    // What adding a folder in Settings does.
    let before = h.state().settings.clone();
    h.state_mut().settings.scan.excluded.push(home.join("Library/Caches"));
    h.state_mut().commit(&before, &ctx);
    assert!(h.state().selected.is_empty() && h.state().items.len() == 2);
    // A cleanup already running checks this list before each item.
    assert!(h.state().keep.lock().unwrap().excludes(&home.join("Library/Caches/demo")));
}

#[test]
fn a_scheduled_scan_never_cleans() {
    let (_tmp, home) = fake_home();
    let found = collect(&home, &Settings::load(&home).0.scan);
    let at = home.clone();
    let mut h: H = Harness::builder().build_eframe(move |cc| Ecoba::new(at, Some(found), &cc.egui_ctx));
    settle(&mut h);
    let app = h.state();
    assert!(app.dialog == Some(Dialog::Results) && app.selected.is_empty() && !app.cleaning);
    for f in ["Library/Caches/demo/f", ".m2/repository/f", "Downloads/keep.zip"] {
        assert!(home.join(f).exists());
    }
}

#[test]
fn colour_closes_in_as_the_scan_progresses() {
    let (_tmp, home) = fake_home();
    let mut h = start(home);
    step_until(&mut h, 500, |a| !a.scanning);
    assert_eq!(h.state().progress, 1.0, "a finished scan reports all of it");
    click(&mut h, "Look around first");
    for (scan, progress) in [0.0, 0.5, 0.9].into_iter().enumerate() {
        let app = h.state_mut();
        (app.scanning, app.progress, app.scans) = (true, progress, 10 + scan as u32);
        h.run_steps(20);
        shot(&mut h, &format!("sweep-{}.png", (progress * 100.0) as u32));
    }
}

/// A messy Downloads folder with files old enough to sweep.
fn messy_home() -> (tempfile::TempDir, PathBuf) {
    let (tmp, home) = fake_home();
    let names = [
        "Screenshot 2026-11-02.png", "beach.jpg", "beach (1).jpg", "logo.svg", "invoice-0412.pdf", "contract.docx",
        "budget.xlsx", "talk.mov", "voice memo.m4a", "fonts.zip", "Zoom.dmg", "notes.md", "export.csv", "unknown.qqq", "half.crdownload",
    ];
    for (i, name) in names.iter().enumerate() {
        let text = if name.starts_with("beach") { "same photo".into() } else { format!("{name} contents") };
        fs::write(home.join("Downloads").join(name), text.repeat(5000 * (i + 1) / if name.starts_with("beach") { i } else { 1 })).unwrap();
    }
    fs::write(home.join("Downloads/beach (1).jpg"), fs::read(home.join("Downloads/beach.jpg")).unwrap()).unwrap();
    for (i, f) in fs::read_dir(home.join("Downloads")).unwrap().flatten().enumerate() {
        let age = Duration::from_secs(86_400 * 20 * (i as u64 + 1));
        fs::File::options().write(true).open(f.path()).unwrap().set_modified(std::time::SystemTime::now() - age).unwrap();
    }
    (tmp, home)
}

fn sweep_page(home: &Path, look: Look) -> H {
    let mut settings = Settings::load(home).0;
    (settings.scan_on_launch, settings.look) = (false, look);
    settings.save(home).unwrap();
    let mut h = start(home.into());
    settle(&mut h);
    click(&mut h, "Sweep a folder");
    shot(&mut h, &format!("sweep-choose-{look:?}.png"));
    assert!(h.state().sweep.root.is_none() && h.state().sweep.work.is_none(), "nothing is read before a choice");
    click(&mut h, "Downloads");
    step_until(&mut h, 200, |a| a.sweep.work.is_some());
    h
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut all: Vec<_> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
    all.sort();
    all
}

#[test]
fn a_folder_is_previewed_swept_and_put_back() {
    let (_tmp, home) = messy_home();
    let downloads = home.join("Downloads");
    let before = names_in(&downloads);
    let mut h = sweep_page(&home, Look::Dark);
    click(&mut h, "Show files for Images");
    shot(&mut h, "sweep-preview.png");
    assert_eq!(names_in(&downloads), before, "a preview moves nothing");

    click(&mut h, "Include Documents");
    click(&mut h, "Sweep 10 files");
    step_until(&mut h, 300, |a| a.dialog == Some(Dialog::Swept));
    h.run_steps(60);
    shot(&mut h, "swept.png");
    assert!(downloads.join("Images/beach.jpg").exists());
    assert!(downloads.join("contract.docx").exists(), "a folder left out is not swept");
    assert!(downloads.join("half.crdownload").exists());

    click(&mut h, "Undo");
    step_until(&mut h, 300, |a| a.dialog == Some(Dialog::Swept) && !a.sweep.sweeping);
    assert_eq!(names_in(&downloads), before);
    assert!(h.state().sweep.last.is_none());
}

#[test]
fn a_copy_is_kept_when_its_twin_changed() {
    let (_tmp, home) = messy_home();
    let mut h = sweep_page(&home, Look::Light);
    click(&mut h, "Clutter");
    step_until(&mut h, 200, |a| !a.clutter().is_empty());
    shot(&mut h, "clutter.png");
    assert_eq!(h.state().clutter().len(), 2, "one copy and one installer");
    assert!(h.state().selected.is_empty());
    let copy = home.join("Downloads/beach (1).jpg");
    fs::write(home.join("Downloads/beach.jpg"), "edited since").unwrap();
    click(&mut h, "Select beach (1).jpg");
    let ctx = h.ctx.clone();
    h.state_mut().apply(Action::Clean(Mode::Trash), &ctx);
    step_until(&mut h, 500, |a| a.dialog == Some(Dialog::Done));
    assert!(h.state().report.errors[0].contains("other copy changed") && copy.exists());
    assert!(h.state().items.is_empty(), "clutter does not leak into the scan's list");
}

#[test]
fn people_can_make_their_own_folders() {
    let (_tmp, home) = messy_home();
    let mut h = sweep_page(&home, Look::Light);
    click(&mut h, "Edit folders");
    shot(&mut h, "sweep-edit.png");
    click(&mut h, "Add a folder");
    h.get_by_label("Folder 1 file types").focus();
    settle(&mut h);
    h.get_by_label("Folder 1 file types").type_text("qqq");
    settle(&mut h);
    click(&mut h, "Done editing");
    step_until(&mut h, 200, |a| a.sweep.work.is_some());
    assert!(h.query_by_label("Show files for New folder").is_some());
    assert_eq!(Settings::load(&home).0.tidy.bins[0].types, "qqq", "remembered");
}

#[test]
fn every_screen_works_in_the_light_look() {
    let (_tmp, home) = fake_home();
    let mut settings = Settings::load(&home).0;
    settings.look = Look::Light;
    settings.save(&home).unwrap();
    let mut h = start(home);
    step_until(&mut h, 500, |a| !a.scanning);
    assert!(theme::is_light());
    h.run_steps(60);
    shot(&mut h, "light-results.png");
    click(&mut h, "Look around first");
    h.run_steps(60);
    shot(&mut h, "light-overview.png");
    let app = h.state_mut();
    (app.scanning, app.progress, app.scans) = (true, 0.6, 9);
    h.run_steps(20);
    shot(&mut h, "light-scanning.png");
    h.state_mut().scanning = false;
    h.run_steps(60);
    click(&mut h, "Developer caches");
    shot(&mut h, "light-list.png");
    click(&mut h, "Settings");
    h.run_steps(30);
    shot(&mut h, "light-settings.png");
    click(&mut h, "Welcome screen");
    shot(&mut h, "light-welcome.png");
}

#[test]
fn disk_map_waits_for_a_choice() {
    let (_tmp, home) = fake_home();
    let mut h = start(home.clone());
    step_until(&mut h, 500, |a| !a.scanning);
    click(&mut h, "Look around first");
    click(&mut h, "Disk map");
    assert!(h.state().mapping.is_empty() && h.state().maps.is_empty());
    shot(&mut h, "map-choose.png");

    click(&mut h, "Home folder");
    step_until(&mut h, 500, |a| a.mapping.is_empty());
    assert!(h.state().maps[&home].usage.bytes >= 360_000_000);
    shot(&mut h, "map-home.png");
    click(&mut h, "Measure something else");
    assert!(h.state().map_root.is_none());

    // What the folder picker sends.
    let ctx = h.ctx.clone();
    h.state_mut().apply(Action::MapRoot(Some(home.join("Downloads"))), &ctx);
    step_until(&mut h, 500, |a| a.mapping.is_empty());
    assert!(h.state().maps.contains_key(&home.join("Downloads")));
}

/// Speed and reach of the whole-disk choice. Read-only.
#[test]
#[ignore]
fn whole_disk_includes_users() {
    let since = std::time::Instant::now();
    let node = tree(Path::new(WHOLE_DISK), MAP_DEPTH);
    println!("{} in {:?}", human(node.usage.bytes), since.elapsed());
    assert!(node.children.iter().any(|c| c.name == "Users"));
}

/// Pictures of this Mac's real data. Read-only.
#[test]
#[ignore]
fn real_pictures() {
    let home = std::env::home_dir().unwrap().canonicalize().unwrap();
    let mut h = start(home);
    if h.state().welcome {
        // Skipped in memory only, so the real settings stay untouched.
        let ctx = h.ctx.clone();
        h.state_mut().welcome = false;
        h.state_mut().apply(Action::Scan, &ctx);
    }
    h.run_steps(60);
    shot(&mut h, "1-scanning.png");
    step_until(&mut h, 6000, |a| !a.scanning);
    h.run_steps(60);
    shot(&mut h, "2-results.png");
    click(&mut h, "Look around first");
    h.run_steps(60);
    shot(&mut h, "3-overview.png");
    click(&mut h, "Developer caches");
    click(&mut h, "Select safe items");
    h.run_steps(40);
    shot(&mut h, "4-list.png");
    click(&mut h, "Settings");
    // Set directly: clicking would install a real schedule.
    h.state_mut().settings.schedule.every = ecoba::schedule::Every::Week;
    h.run_steps(40);
    shot(&mut h, "5-settings.png");
    click(&mut h, "Disk map");
    click(&mut h, "Home folder");
    step_until(&mut h, 6000, |a| a.mapping.is_empty());
    h.run_steps(40);
    shot(&mut h, "6-map.png");
}
