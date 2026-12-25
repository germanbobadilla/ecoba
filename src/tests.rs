use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use std::{fs, time::Duration};

type H = Harness<'static, Ecoba>;

fn start(home: PathBuf) -> H {
    Harness::builder()
        .with_size(egui::vec2(1180.0, 780.0))
        .with_pixels_per_point(1.5)
        .build_eframe(move |cc| Ecoba::new(home, None, &cc.egui_ctx))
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
