use ecoba::{
    clean::{Mode, check_path, clean, effective_mode},
    scan::{Group, Item, Safety, file_id, scan},
    schedule::{Every, Schedule},
    settings::{ScanOptions, Settings},
    size::{human, measure, tree},
};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    sync::Mutex,
};

fn home() -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().canonicalize().unwrap();
    (t, p)
}

fn write(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![1u8; bytes]).unwrap();
}

fn item(path: &Path, group: Group, safety: Safety) -> Item {
    Item {
        path: path.into(),
        name: "x".into(),
        note: String::new(),
        group,
        safety,
        bytes: 0,
        app: None,
        id: file_id(path).unwrap(),
    }
}

fn scan_all(home: &Path) -> Vec<Item> {
    let options = ScanOptions { projects: vec![home.join("dev")], ..ScanOptions::for_home(home) };
    scan_with(home, &options)
}

fn scan_with(home: &Path, options: &ScanOptions) -> Vec<Item> {
    let found = Mutex::new(vec![]);
    scan(home, options, &|i| found.lock().unwrap().push(i), &|_| {});
    found.into_inner().unwrap()
}

const BIG: usize = 11_000_000;

#[test]
fn guard_refuses_dangerous_paths() {
    let (_t, h) = home();
    for p in ["Documents/x", "Library/Caches/app", ".ssh/id", "real/inner/f"] {
        write(&h.join(p), 1);
    }
    symlink(h.join("real"), h.join("link")).unwrap();
    symlink(h.join("real"), h.join("Documents/link")).unwrap();
    for bad in [
        "", "Documents", "Library", "Library/Caches", ".ssh/id", "link/inner", "Documents/link",
        "Documents/../real/inner", "Documents/missing",
    ] {
        assert!(check_path(&h.join(bad), &h).is_err(), "{bad} was allowed");
    }
    assert!(check_path(Path::new("/usr/local/bin"), &h).is_err());
    assert!(check_path(&h.join("Library/Caches/app"), &h).is_ok());
}

#[test]
fn scan_only_offers_real_build_folders() {
    let (_t, h) = home();
    let d = h.join("dev");
    write(&d.join("web/node_modules/a/f"), BIG);
    write(&d.join("web/package.json"), 1);
    write(&d.join("web/package-lock.json"), 1);
    write(&d.join("nolock/node_modules/f"), BIG);
    write(&d.join("nolock/package.json"), 1);
    write(&d.join("photos/target/f"), BIG); // same name, not Rust
    write(&d.join("photos/venv/f"), BIG); // same name, not Python
    write(&d.join("committed/node_modules/f"), BIG);
    write(&d.join("committed/package.json"), 1);
    for args in [&["init", "-q"][..], &["add", "-f", "."]] {
        let mut git = std::process::Command::new("git");
        assert!(git.arg("-C").arg(d.join("committed")).args(args).status().unwrap().success());
    }
    write(&h.join("Library/Caches/com.apple.x/f"), BIG);
    write(&h.join("Library/Caches/other/f"), BIG);

    let mut got: Vec<_> = scan_all(&h).into_iter().map(|i| (i.name, i.safety)).collect();
    got.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        got,
        [
            ("nolock: node_modules".to_string(), Safety::Review),
            ("other cache".to_string(), Safety::Safe),
            ("web: node_modules".to_string(), Safety::Safe),
        ]
    );
}

#[test]
fn delete_removes_only_the_item_and_does_not_follow_links() {
    let (_t, h) = home();
    write(&h.join("keep/file"), 1);
    let cache = h.join("go/pkg/mod");
    write(&cache.join("m/f"), 1);
    symlink(h.join("keep"), cache.join("m/link")).unwrap();
    // Read-only like the real Go module cache.
    fs::set_permissions(cache.join("m"), fs::Permissions::from_mode(0o555)).unwrap();
    clean(&item(&cache, Group::DevCaches, Safety::Safe), &h, Mode::Delete, "", &ScanOptions::default()).unwrap();
    assert!(!cache.exists());
    assert!(h.join("go/pkg").exists() && h.join("keep/file").exists());
}

#[test]
fn clean_refuses_when_things_changed_or_app_is_open() {
    let (_t, h) = home();
    let p = h.join("Library/Caches/app");
    write(&p.join("f"), 1);
    let mut i = item(&p, Group::AppCaches, Safety::Safe);

    i.app = Some("Discord".into());
    let ps = "/Applications/Discord.app/Contents/MacOS/Discord\n";
    assert!(clean(&i, &h, Mode::Delete, ps, &ScanOptions::default()).unwrap_err().contains("running"));
    i.app = None;

    i.safety = Safety::Advice;
    assert!(clean(&i, &h, Mode::Delete, "", &ScanOptions::default()).is_err());
    i.safety = Safety::Safe;

    i.group = Group::Projects;
    assert!(clean(&i, &h, Mode::Delete, "", &ScanOptions::default()).is_err());
    i.group = Group::AppCaches;

    fs::rename(&p, h.join("Library/Caches/moved")).unwrap();
    write(&p.join("new"), 1);
    assert!(clean(&i, &h, Mode::Delete, "", &ScanOptions::default()).unwrap_err().contains("Changed"));
    assert!(p.join("new").exists());
}

#[test]
fn personal_files_always_go_to_trash() {
    let (_t, h) = home();
    write(&h.join("Downloads/movie"), 1);
    let i = item(&h.join("Downloads/movie"), Group::LargeFiles, Safety::Personal);
    assert_eq!(effective_mode(&i, Mode::Delete), Mode::Trash);
}

#[test]
fn hard_links_are_counted_once() {
    let (_t, h) = home();
    write(&h.join("d/a"), 1_000_000);
    let before = measure(&h.join("d")).bytes;
    fs::hard_link(h.join("d/a"), h.join("d/b")).unwrap();
    assert!(before >= 1_000_000);
    assert_eq!(measure(&h.join("d")).bytes, before);
}

#[test]
fn sizes_are_readable() {
    assert_eq!(human(1_500_000_000), "1.5 GB");
    assert_eq!(human(20_000_000), "20 MB");
}

/// Leaves one tiny file in the real Trash: `cargo test -- --ignored`.
#[test]
#[ignore]
fn trash_moves_the_file() {
    let home = std::env::home_dir().unwrap().canonicalize().unwrap();
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/ecoba-trash-test.txt");
    write(&p, 1);
    clean(&item(&p, Group::LargeFiles, Safety::Personal), &home, Mode::Delete, "", &ScanOptions::default()).unwrap();
    assert!(!p.exists());
}

#[test]
fn scan_options_are_respected() {
    let (_t, h) = home();
    write(&h.join("Library/Caches/a/f"), BIG);
    write(&h.join("Library/Caches/b/deep/f"), BIG);
    write(&h.join("dev/web/venv/pyvenv.cfg"), BIG);
    let base = ScanOptions { projects: vec![h.join("dev"), h.join("dev/web")], ..ScanOptions::for_home(&h) };
    assert_eq!(scan_with(&h, &base).len(), 3, "overlapping project folders list items once");

    // Excluding something inside an item must protect the whole item.
    let excluded = ScanOptions { excluded: vec![h.join("Library/Caches/b/deep")], ..base.clone() };
    assert!(scan_with(&h, &excluded).iter().all(|i| !i.path.ends_with("b")));
    let hidden = ScanOptions { hidden: vec![Group::AppCaches], ..base.clone() };
    assert_eq!(scan_with(&h, &hidden).len(), 1);
    let big = ScanOptions { min_item_mb: 50, ..base };
    assert!(scan_with(&h, &big).is_empty());
}

#[test]
fn settings_round_trip_and_report_damage() {
    let (_t, h) = home();
    let mut s = Settings::load(&h).0;
    s.default_mode = Mode::Delete;
    s.scan.excluded = vec![h.join("x/y")];
    s.save(&h).unwrap();
    assert_eq!(Settings::load(&h), (s, None));
    let file = h.join("Library/Application Support/ecoba/settings.json");
    // Files from older versions lack newer fields.
    fs::write(&file, r#"{"scan":{"min_item_mb":20}}"#).unwrap();
    let (old, warning) = Settings::load(&h);
    assert!(warning.is_none() && old.scan.min_item_mb == 20 && old.scan.personal.len() == 4);
    fs::write(&file, "{oops").unwrap();
    let (damaged, warning) = Settings::load(&h);
    assert!(warning.is_some() && !damaged.scan_on_launch);
}

#[test]
fn tree_adds_up() {
    let (_t, h) = home();
    write(&h.join("a/b/f"), 5_000_000);
    write(&h.join("c"), 2_000_000);
    let t = tree(&h, 2);
    assert_eq!(t.usage.bytes, measure(&h).bytes);
    assert_eq!(t.children.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["a", "c"]);
}

#[test]
fn schedule_is_a_valid_launchd_file() {
    let (_t, h) = home();
    let exe = Path::new("/Apps & <Tools>/ecoba");
    assert!(Schedule::default().plist(exe).is_none());
    for every in [Every::Day, Every::Week, Every::Month] {
        let f = h.join("s.plist");
        fs::write(&f, Schedule { every, ..Default::default() }.plist(exe).unwrap()).unwrap();
        let ok = std::process::Command::new("plutil").arg("-lint").arg(&f).status().unwrap();
        assert!(ok.success(), "{every:?}");
    }
}
