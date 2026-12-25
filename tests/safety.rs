//! Makes sure ecoba cannot remove something the user wants to keep.
//! The promises tested here are listed in `SAFETY_PROMPT.md`.
//!
//! Everything happens in temporary folders, with a stand-in for the Trash. Real
//! paths are only ever given to `check_path`, which cannot change anything.
use ecoba::{
    clean::{Mode, check_path, clean_using, effective_mode},
    scan::{Group, Item, Safety, file_id, scan},
    settings::{ScanOptions, Settings},
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs,
    os::unix::fs::symlink,
    path::{Component, Path, PathBuf},
    process::Command,
    sync::Mutex,
};

const SAFETIES: [Safety; 4] = [Safety::Safe, Safety::Review, Safety::Personal, Safety::Advice];

struct Home {
    _dir: tempfile::TempDir,
    /// Holds the home folder, so tests can put things outside it.
    root: PathBuf,
    path: PathBuf,
    /// What was sent to the stand-in Trash. Nothing is really moved.
    trashed: RefCell<Vec<PathBuf>>,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("me");
        fs::create_dir(&path).unwrap();
        Self { _dir: dir, root, path, trashed: RefCell::default() }
    }

    fn write(&self, rel: &str) -> PathBuf {
        let path = self.path.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("precious: {rel}")).unwrap();
        path
    }

    fn git(&self, project: &str, args: &[&str]) {
        let status = Command::new("git").arg("-C").arg(self.path.join(project)).args(args).status().unwrap();
        assert!(status.success());
    }

    /// Stops the test before `clean` can see a path outside the temporary
    /// folder, so a bug in the checks cannot harm the computer running this.
    fn assert_temporary(&self, path: &Path) {
        let mut plain = PathBuf::new();
        for part in path.components() {
            match part {
                Component::ParentDir => assert!(plain.pop()),
                other => plain.push(other),
            }
        }
        assert!(plain.starts_with(&self.root), "test would touch a real path: {}", path.display());
    }

    fn clean_keeping(&self, item: &Item, keep: &ScanOptions) -> Result<(), String> {
        self.assert_temporary(&item.path);
        clean_using(item, &self.path, Mode::Delete, "", keep, |p| {
            self.trashed.borrow_mut().push(p.into());
            Ok(())
        })
    }

    /// Asks for permanent deletion, the most dangerous mode.
    fn clean(&self, item: &Item) -> Result<(), String> {
        self.clean_keeping(item, &ScanOptions::default())
    }

    /// Cleaning `path` is refused and changes nothing, whatever it is labelled.
    fn assert_refused(&self, path: &Path) {
        let before = snapshot(&self.root);
        for group in Group::ALL {
            for safety in SAFETIES {
                let result = self.clean(&item(path, group, safety));
                assert!(result.is_err(), "{} was accepted as {group:?}, {safety:?}", path.display());
            }
        }
        assert!(self.trashed.borrow().is_empty());
        assert!(snapshot(&self.root) == before, "{} was refused but something changed", path.display());
    }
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
        id: file_id(path).unwrap_or_default(),
    }
}

fn cache(path: &Path) -> Item {
    item(path, Group::AppCaches, Safety::Safe)
}

/// Everything below `dir`: file contents, link targets and folders.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, String> {
    let mut all = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        let content = if kind.is_symlink() {
            format!("link to {}", fs::read_link(&path).unwrap().display())
        } else if kind.is_dir() {
            all.extend(snapshot(&path));
            "folder".into()
        } else {
            String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned()
        };
        all.insert(path, content);
    }
    all
}

/// Offers everything, however small.
fn everything(home: &Home) -> ScanOptions {
    ScanOptions {
        projects: vec![home.path.join("Developer")],
        min_item_mb: 0,
        min_large_mb: 0,
        ..ScanOptions::for_home(&home.path)
    }
}

fn scan_all(home: &Path, options: &ScanOptions) -> Vec<Item> {
    let found = Mutex::new(vec![]);
    scan(home, options, &|i| found.lock().unwrap().push(i), &|_| {});
    found.into_inner().unwrap()
}

/// Files nobody would forgive losing, many of them next to real clutter.
const PRECIOUS: &[&str] = &[
    ".ssh/id_ed25519",
    ".gnupg/private-keys-v1.d/key",
    ".aws/credentials",
    ".zshrc",
    ".config/app/config.toml",
    ".cargo/credentials.toml",
    ".cargo/bin/tool",
    ".npmrc",
    ".m2/settings.xml",
    ".gradle/gradle.properties",
    ".ollama/models/blob",
    "go/src/mine/main.go",
    "go/bin/tool",
    "Documents/thesis.docx",
    "Documents/target/plan.txt",
    "Documents/Library/Caches/notes/f",
    "Pictures/Photos Library.photoslibrary/originals/1.heic",
    "Music/song.m4a",
    "Library/Keychains/login.keychain-db",
    "Library/Mail/V10/message.emlx",
    "Library/Messages/chat.db",
    "Library/Mobile Documents/com~apple~CloudDocs/essay.pages",
    "Library/CloudStorage/Drive/file",
    "Library/Preferences/app.plist",
    "Library/Caches/com.apple.Safari/f",
    "Library/Application Support/Google/Chrome/Default/Bookmarks",
    "Library/Application Support/Slack/storage/data.db",
    "Library/Application Support/Slack/Cache.db",
    "Library/Application Support/MobileSync/Backup/phone/Manifest.db",
    "Library/Application Support/ecoba/settings.json",
    "Library/Containers/com.docker.docker/Data/disk.raw",
    "Developer/app/package.json",
    "Developer/app/package-lock.json",
    "Developer/app/src/index.js",
    "Developer/app/.env",
    "Developer/rust/Cargo.toml",
    "Developer/rust/src/main.rs",
    "Developer/photos/target/wedding.raw",
    "Developer/photos/venv/scan.tiff",
    "Developer/photos/Pods/whales.mov",
    "Developer/photos/node_modules/diagram.png",
    "Developer/photos/.next/draft.txt",
    "Developer/vendored/package.json",
    "Developer/vendored/node_modules/patched/fix.js",
];

const CLUTTER: &[&str] = &[
    "Library/Caches/Spotify/f",
    "Library/Caches/Google/Chrome/f",
    "Library/Logs/App/log",
    "Library/Application Support/Slack/Cache/f",
    "Library/Application Support/Code/CachedData/f",
    "Library/Developer/Xcode/DerivedData/f",
    ".npm/_cacache/f",
    ".cargo/registry/cache/f",
    "go/pkg/mod/f",
    ".m2/repository/f",
    "Developer/app/node_modules/f",
    "Developer/app/.next/f",
    "Developer/app/venv/pyvenv.cfg",
    "Developer/rust/target/CACHEDIR.TAG",
];

fn lived_in_home() -> Home {
    let home = Home::new();
    for file in PRECIOUS.iter().chain(CLUTTER) {
        home.write(file);
    }
    home.git("Developer/vendored", &["init", "-q"]);
    home.git("Developer/vendored", &["add", "-f", "."]);
    home
}

/// The one that matters most: clean everything ecoba ever offers, permanently.
#[test]
fn cleaning_everything_offered_keeps_every_precious_file() {
    let home = lived_in_home();
    let items = scan_all(&home.path, &everything(&home));
    for i in items.iter().filter(|i| i.safety != Safety::Advice) {
        home.clean(i).unwrap_or_else(|e| panic!("{}: {e}", i.path.display()));
    }
    for file in PRECIOUS {
        let left = fs::read_to_string(home.path.join(file)).unwrap_or_default();
        assert_eq!(left, format!("precious: {file}"), "{file} was lost");
    }
    for file in CLUTTER {
        assert!(!home.path.join(file).exists(), "{file} should have been cleaned");
    }
    // Personal files went to the Trash and nowhere else.
    let trashed = home.trashed.borrow();
    assert!(trashed.contains(&home.path.join("Documents/thesis.docx")));
    assert!(trashed.iter().all(|p| p.starts_with(home.path.join("Documents"))), "{trashed:?}");
}

#[test]
fn made_up_items_cannot_remove_precious_files() {
    let home = lived_in_home();
    let before = snapshot(&home.path);
    for file in PRECIOUS {
        // The file itself and every folder above it, up to the home folder.
        for path in home.path.join(file).ancestors().take_while(|p| p.starts_with(&home.path)) {
            for group in Group::ALL {
                for safety in SAFETIES {
                    // May be sent to the Trash as a personal file, never deleted.
                    let _ = home.clean(&item(path, group, safety));
                    assert!(path.exists(), "{} was deleted as {group:?}, {safety:?}", path.display());
                }
            }
        }
    }
    assert!(snapshot(&home.path) == before);
    for path in home.trashed.borrow().iter() {
        assert!(path.is_file(), "a whole folder was trashed: {}", path.display());
    }
}

#[test]
fn nothing_outside_home_is_removed() {
    let home = Home::new();
    let outside = home.root.join("other/Library/Caches/app");
    fs::create_dir_all(&outside).unwrap();
    // Starts with the same letters as the home folder, but is not inside it.
    let lookalike = home.root.join("me2/Library/Caches/app");
    fs::create_dir_all(&lookalike).unwrap();
    home.write("Library/Caches/app/f");
    for path in [
        outside,
        lookalike,
        home.path.join("../other/Library/Caches/app"),
        home.path.join("Library/Caches/../../../other/Library/Caches/app"),
        home.path.join("Library/Caches/app/.."),
        home.path.clone(),
        home.root.clone(),
    ] {
        home.assert_refused(&path);
    }
    // Real places, so only asked about.
    for path in ["/", "/Library/Caches", "/System/Library/Caches", "/Applications", "Library/Caches/app", ""] {
        assert!(check_path(Path::new(path), &home.path).is_err(), "{path:?} was allowed");
    }
}

/// Several checks often stop the same path. This makes sure each still works
/// by itself, by looking at which one answered.
#[test]
fn every_check_does_its_own_part() {
    let home = lived_in_home();
    let other = home.root.join("other/Library/Caches/app");
    fs::create_dir_all(&other).unwrap();
    let inside = |rel: &str| home.path.join(rel);
    symlink(inside("Documents"), inside("Library/Caches/link")).unwrap();
    symlink(inside("Library/Caches"), inside("shortcut")).unwrap();
    for (path, reason) in [
        (other, "outside your home folder"),
        (inside("Library/Caches/Spotify/../Spotify"), "unusual path"),
        (inside("Documents"), "a top-level folder"),
        (inside("Library/Caches"), "a top-level folder"),
        (home.path.clone(), "a top-level folder"),
        (inside(".ssh/id_ed25519"), "a protected folder"),
        (inside("Library/Caches/link"), "a symbolic link"),
        (inside("shortcut/Spotify"), "reached through a symbolic link"),
    ] {
        assert_eq!(check_path(&path, &home.path).unwrap_err(), reason, "{}", path.display());
    }
    let advice = item(&inside(".ollama/models"), Group::Managed, Safety::Advice);
    assert_eq!(home.clean(&advice).unwrap_err(), "Managed by another app");
}

#[test]
fn protected_folders_are_refused_even_for_personal_files() {
    let home = Home::new();
    for file in [
        ".ssh/id",
        ".gnupg/key",
        ".aws/credentials",
        ".Trash/f",
        "Library/Keychains/k/f",
        "Library/Mail/V10/f",
        "Library/Messages/a/f",
        "Library/Mobile Documents/a/f",
        "Library/CloudStorage/a/f",
        "Library/Preferences/a/f",
    ] {
        let path = home.write(file);
        home.assert_refused(&path);
        home.assert_refused(path.parent().unwrap());
        // macOS opens these too, so they must not get around the check.
        home.assert_refused(&home.path.join(file.to_uppercase()));
        if file != file.to_lowercase() {
            home.assert_refused(&home.path.join(file.to_lowercase()));
        }
    }
}

#[test]
fn links_are_never_followed() {
    let home = Home::new();
    let kept = home.write("Documents/album/photo");
    let album = kept.parent().unwrap();
    let caches = home.path.join("Library/Caches");
    fs::create_dir_all(caches.join("app/deep")).unwrap();

    // The item itself is a link.
    symlink(album, caches.join("linked")).unwrap();
    home.assert_refused(&caches.join("linked"));
    symlink("missing", caches.join("broken")).unwrap();
    home.assert_refused(&caches.join("broken"));

    // A folder above the item is a link.
    fs::create_dir_all(home.path.join("Library/Application Support")).unwrap();
    home.write("Documents/profile/Cache/f");
    symlink(home.path.join("Documents/profile"), home.path.join("Library/Application Support/App")).unwrap();
    home.assert_refused(&home.path.join("Library/Application Support/App/Cache"));
    let offered = scan_all(&home.path, &everything(&home));
    assert!(offered.iter().all(|i| i.name != "linked cache"), "links are not offered");

    // Links inside the item: only the links go.
    symlink(album, caches.join("app/folder")).unwrap();
    symlink(&kept, caches.join("app/deep/file")).unwrap();
    symlink("../../../Documents", caches.join("app/relative")).unwrap();
    home.clean(&cache(&caches.join("app"))).unwrap();
    assert!(!caches.join("app").exists());
    assert_eq!(fs::read_to_string(&kept).unwrap(), "precious: Documents/album/photo");
}

#[test]
fn a_link_swapped_in_after_the_scan_is_refused() {
    let home = Home::new();
    home.write("Documents/album/photo");
    let path = home.path.join("Library/Caches/app");
    home.write("Library/Caches/app/f");
    let scanned = cache(&path);
    fs::rename(&path, home.path.join("old")).unwrap();
    symlink(home.path.join("Documents/album"), &path).unwrap();
    assert!(home.clean(&scanned).is_err());
    assert!(home.path.join("Documents/album/photo").exists() && path.is_symlink());
}

#[test]
fn a_folder_replaced_after_the_scan_is_refused() {
    let home = Home::new();
    let path = home.path.join("Library/Caches/app");
    home.write("Library/Caches/app/f");
    let scanned = cache(&path);
    // Kept, so the new folder cannot be given the same id.
    fs::rename(&path, home.path.join("old")).unwrap();
    let new = home.write("Library/Caches/app/new");
    assert!(home.clean(&scanned).unwrap_err().contains("Changed"));
    assert!(new.exists());
}

/// Ejects the test disk even if the test fails.
struct Mounted(PathBuf);

impl Drop for Mounted {
    fn drop(&mut self) {
        let _ = Command::new("hdiutil").args(["detach", "-quiet"]).arg(&self.0).status();
    }
}

#[test]
fn a_disk_mounted_inside_a_cache_is_left_alone() {
    let home = Home::new();
    let app = home.path.join("Library/Caches/app");
    let mount = app.join("deep/disk");
    fs::create_dir_all(&mount).unwrap();
    let image = home.root.join("disk.dmg");
    let hdiutil = |args: &[&str]| {
        assert!(Command::new("hdiutil").args(args).arg(&image).status().unwrap().success());
    };
    hdiutil(&["create", "-quiet", "-size", "2m", "-fs", "HFS+", "-volname", "safety"]);
    hdiutil(&["attach", "-quiet", "-nobrowse", "-mountpoint", mount.to_str().unwrap()]);
    let _mounted = Mounted(mount);
    let kept = home.write("Library/Caches/app/deep/disk/photo");
    let beside = home.write("Library/Caches/app/beside");

    assert!(home.clean(&cache(&app)).unwrap_err().contains("another disk"));
    assert!(kept.exists() && beside.exists());
}

#[test]
fn personal_files_are_never_permanently_deleted() {
    let home = Home::new();
    let path = home.write("Downloads/movie.mov");
    // A wrong label on either field must not be enough to delete one.
    for safety in [Safety::Safe, Safety::Review, Safety::Personal] {
        let i = item(&path, Group::LargeFiles, safety);
        assert_eq!(effective_mode(&i, Mode::Delete), Mode::Trash);
        home.clean(&i).unwrap();
        assert!(path.exists());
    }
    assert_eq!(home.trashed.borrow().len(), 3);
    // Only single files are offered, so a folder means something went wrong.
    fs::create_dir(home.path.join("Downloads/folder")).unwrap();
    assert!(home.clean(&item(&home.path.join("Downloads/folder"), Group::LargeFiles, Safety::Personal)).is_err());
}

#[test]
fn a_failed_trash_never_turns_into_a_deletion() {
    let home = Home::new();
    let movie = home.write("Downloads/movie.mov");
    let app = home.write("Library/Caches/app/f");
    let cases = [
        (item(&movie, Group::LargeFiles, Safety::Personal), Mode::Delete),
        (cache(app.parent().unwrap()), Mode::Trash),
    ];
    for (i, mode) in cases {
        home.assert_temporary(&i.path);
        let result = clean_using(&i, &home.path, mode, "", &ScanOptions::default(), |_| Err("Trash is full".into()));
        assert_eq!(result.unwrap_err(), "Trash is full");
    }
    assert!(movie.exists() && app.exists());
}

#[test]
fn always_keep_wins_when_cleaning() {
    let home = Home::new();
    let file = home.write("Library/Caches/app/deep/f");
    let app = home.path.join("Library/Caches/app");
    symlink(&app, home.path.join("shortcut")).unwrap();
    for kept in [
        app.clone(),
        home.path.join("Library/Caches"),
        app.join("deep"),
        file.clone(),
        home.path.join("shortcut"),
        home.path.join("library/caches/APP"),
    ] {
        let keep = ScanOptions { excluded: vec![kept.clone()], ..everything(&home) };
        assert!(home.clean_keeping(&cache(&app), &keep).is_err(), "{} was ignored", kept.display());
        assert!(scan_all(&home.path, &keep).iter().all(|i| i.path != app), "{} was offered", kept.display());
        assert!(file.exists());
    }
    // A similar name is not the same folder.
    let keep = ScanOptions { excluded: vec![home.path.join("Library/Caches/ap")], ..everything(&home) };
    home.clean_keeping(&cache(&app), &keep).unwrap();
}

#[test]
fn look_alike_build_folders_are_refused() {
    let home = Home::new();
    for name in ["target", "node_modules", "venv", ".venv", "Pods", ".next", "build", "dist"] {
        let path = home.write(&format!("Developer/photos/{name}/wedding.raw"));
        home.assert_refused(path.parent().unwrap());
    }
    assert!(scan_all(&home.path, &everything(&home)).is_empty());
}

#[test]
fn a_build_folder_that_lost_its_project_is_refused() {
    let home = Home::new();
    let manifest = home.write("Developer/app/package.json");
    let modules = home.path.join("Developer/app/node_modules");
    home.write("Developer/app/node_modules/f");
    let scanned = item(&modules, Group::Projects, Safety::Safe);
    fs::rename(manifest, home.path.join("Developer/app/old.json")).unwrap();
    assert!(home.clean(&scanned).is_err());
    assert!(modules.join("f").exists());
}

#[test]
fn files_in_git_are_never_build_output() {
    let home = Home::new();
    for project in ["committed", "broken", "ignored"] {
        home.write(&format!("Developer/{project}/web/package.json"));
        home.write(&format!("Developer/{project}/web/node_modules/f"));
    }
    home.git("Developer/committed", &["init", "-q"]);
    home.git("Developer/ignored", &["init", "-q"]);
    // git cannot read this one, so it cannot say what is committed.
    fs::write(home.path.join("Developer/broken/.git"), "damaged").unwrap();

    let modules = |project: &str| home.path.join(format!("Developer/{project}/web/node_modules"));
    // Committed only after the scan.
    let scanned = item(&modules("committed"), Group::Projects, Safety::Safe);
    home.git("Developer/committed", &["add", "-f", "."]);
    assert!(home.clean(&scanned).is_err());
    assert!(home.clean(&item(&modules("broken"), Group::Projects, Safety::Safe)).is_err());
    assert!(modules("committed").join("f").exists() && modules("broken").join("f").exists());

    let offered: Vec<_> = scan_all(&home.path, &everything(&home)).into_iter().map(|i| i.path).collect();
    assert_eq!(offered, [modules("ignored")]);
}

#[test]
fn advice_is_never_cleaned() {
    let home = lived_in_home();
    let offered = scan_all(&home.path, &everything(&home));
    let advice: Vec<_> = offered.into_iter().filter(|i| i.safety == Safety::Advice).collect();
    assert_eq!(advice.len(), 3, "Docker, Ollama and iPhone backups");
    for mut i in advice {
        assert!(home.clean(&i).is_err());
        // Even with the wrong label.
        i.safety = Safety::Safe;
        i.group = Group::DevCaches;
        assert!(home.clean(&i).is_err());
        assert!(i.path.exists());
    }
}

#[test]
fn unusual_names_remove_only_themselves() {
    let home = Home::new();
    let names = ["with space", "line\nbreak", "-rf", "*", "~", "$HOME", "ñandú", "quote\"'", "emoji 🧹", "a;b"];
    for name in names {
        home.write(&format!("Library/Caches/{name}/f"));
    }
    let caches = home.path.join("Library/Caches");
    for (i, name) in names.iter().enumerate() {
        home.clean(&cache(&caches.join(name))).unwrap_or_else(|e| panic!("{name:?}: {e}"));
        assert_eq!(fs::read_dir(&caches).unwrap().count(), names.len() - i - 1, "{name:?} removed something else");
    }
}

#[test]
fn hostile_settings_cannot_reach_outside_home() {
    let home = Home::new();
    fs::create_dir_all(home.root.join("other/app/node_modules")).unwrap();
    for file in ["other/secret", "other/app/package.json", "other/app/node_modules/f"] {
        fs::write(home.root.join(file), "precious").unwrap();
    }
    let options = ScanOptions {
        projects: vec![home.root.join("other"), "relative".into(), home.path.join("../other")],
        personal: vec!["../other".into(), home.root.join("other")],
        ..everything(&home)
    };
    let before = snapshot(&home.root);
    let offered = scan_all(&home.path, &options);
    assert!(!offered.is_empty(), "the scan did look there");
    for i in offered {
        assert!(home.clean(&i).is_err(), "{}", i.path.display());
    }
    assert!(home.trashed.borrow().is_empty() && snapshot(&home.root) == before);
}

#[test]
fn damaged_or_missing_settings_fall_back_to_the_trash() {
    let home = Home::new();
    assert_eq!(Settings::load(&home.path).0.default_mode, Mode::Trash);
    let file = home.write("Library/Application Support/ecoba/settings.json");
    for text in ["", "{", r#"{"default_mode":"Shred"}"#, r#"{"scan":{"excluded":"x"}}"#] {
        fs::write(&file, text).unwrap();
        let (settings, warning) = Settings::load(&home.path);
        assert!(warning.is_some(), "no warning for {text:?}");
        assert!(settings.default_mode == Mode::Trash && !settings.scan_on_launch);
    }
}

#[test]
fn scanning_changes_nothing() {
    let home = lived_in_home();
    let before = snapshot(&home.path);
    assert!(!scan_all(&home.path, &everything(&home)).is_empty());
    assert!(snapshot(&home.path) == before);
}

/// Everything that can remove or overwrite files, and the only places allowed to.
#[test]
fn only_clean_rs_removes_files() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let risky = [
        "remove_file", "remove_dir", "renamex_np(", "trashItem", "removeItem", "fs::rename", "fs::write", "fs::copy", "set_len",
        "set_permissions", "File::create", "OpenOptions", "unlink", "Command::new",
    ];
    let allowed = [
        ("settings.rs", "fs::write(&temp,"),
        ("settings.rs", "fs::rename(temp, file)"),
        ("schedule.rs", "fs::write(&file, plist)"),
        ("schedule.rs", "fs::remove_file(&file)"),
        ("schedule.rs", "Command::new(\"/bin/launchctl\")"),
        // Sweeping saves its undo list, and removes only folders that are empty.
        ("tidy.rs", "fs::write(&temp,"),
        ("tidy.rs", "fs::rename(temp, file)"),
        ("tidy.rs", "fs::remove_dir(folder)"),
        ("tidy.rs", "libc::RENAME_EXCL"),
        ("scan.rs", "Command::new(\"git\")"),
        ("main.rs", "Command::new(\"/usr/bin/open\")"),
    ];
    let files = [src.clone(), src.join("views")].into_iter().flat_map(|d| fs::read_dir(d).unwrap().flatten());
    for entry in files.filter(|e| e.path().is_file()) {
        let name = entry.file_name().into_string().unwrap();
        if name == "clean.rs" || name == "tests.rs" {
            continue;
        }
        for (n, line) in fs::read_to_string(entry.path()).unwrap().lines().enumerate() {
            let ok = allowed.iter().any(|(file, code)| *file == name && line.contains(code));
            assert!(ok || !risky.iter().any(|r| line.contains(r)), "{name}:{}: {}", n + 1, line.trim());
        }
    }
}
