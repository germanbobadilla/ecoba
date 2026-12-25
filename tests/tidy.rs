//! Sweeping a folder moves files and nothing else: it never overwrites,
//! deletes or loses one. Everything happens in temporary folders.
use ecoba::{
    settings::ScanOptions,
    tidy::{Bin, By, Plan, Tidy, check_root, clutter, last_sweep, plan, same_contents, sweep, undo},
};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

struct Home {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        fs::create_dir(path.join("Downloads")).unwrap();
        Self { _dir: dir, path }
    }

    fn downloads(&self) -> PathBuf {
        self.path.join("Downloads")
    }

    fn write(&self, rel: &str) -> PathBuf {
        let path = self.path.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("contents of {rel}")).unwrap();
        path
    }

    fn plan(&self, by: By) -> Plan {
        plan(&self.downloads(), &self.path, by, &Tidy::default(), &ScanOptions::default(), later()).unwrap()
    }

    fn sweep(&self, by: By) -> ecoba::tidy::Outcome {
        sweep(&self.plan(by), &self.path, &ScanOptions::default()).unwrap()
    }
}

/// Files written by a test are seconds old, which would keep them in place.
fn later() -> SystemTime {
    SystemTime::now() + Duration::from_secs(3600)
}

/// Every file and folder in Downloads, with contents.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, String> {
    let mut all = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let (path, kind) = (entry.path(), entry.file_type().unwrap());
        let content = if kind.is_dir() {
            all.extend(snapshot(&path));
            "folder".into()
        } else if kind.is_symlink() {
            "link".into()
        } else {
            fs::read_to_string(&path).unwrap()
        };
        all.insert(path, content);
    }
    all
}

/// Contents only, to prove no file was lost, changed or merged.
fn contents(dir: &Path) -> Vec<String> {
    let mut all: Vec<_> = snapshot(dir).into_values().filter(|c| c != "folder").collect();
    all.sort();
    all
}

const MESS: &[&str] = &[
    "photo.jpg", "PHOTO.HEIC", "report.pdf", "clip.mov", "song.mp3", "backup.tar.gz", "app.dmg", "script.py",
    "notes", "odd.xyzzy", "ñandú 🧹.png", "with space.docx", "-rf.txt", "semi;colon.csv",
];

fn messy() -> Home {
    let home = Home::new();
    for name in MESS {
        home.write(&format!("Downloads/{name}"));
    }
    home
}

#[test]
fn sweeping_and_undoing_loses_nothing() {
    for by in [By::Kind, By::Extension, By::Date] {
        let home = messy();
        home.write("Downloads/Project/keep.jpg");
        let before = snapshot(&home.downloads());
        let out = home.sweep(by);
        assert!(out.errors.is_empty() && out.moved == MESS.len(), "{by:?}: {out:?}");
        assert_eq!(contents(&home.downloads()), contents_of(&before), "{by:?} changed a file");
        for name in MESS {
            assert!(!home.downloads().join(name).exists(), "{by:?} left {name}");
        }
        assert!(home.downloads().join("Project/keep.jpg").exists(), "existing folders stay as they are");

        let out = undo(&home.path).unwrap();
        assert!(out.errors.is_empty() && out.moved == MESS.len());
        assert!(snapshot(&home.downloads()) == before, "{by:?} was not fully undone");
        assert!(last_sweep(&home.path).is_none());
    }
}

fn contents_of(all: &BTreeMap<PathBuf, String>) -> Vec<String> {
    let mut all: Vec<_> = all.values().filter(|c| *c != "folder").cloned().collect();
    all.sort();
    all
}

#[test]
fn files_go_where_expected() {
    let home = messy();
    home.sweep(By::Kind);
    for file in [
        "Images/photo.jpg", "Images/PHOTO.HEIC", "Documents/report.pdf", "Videos/clip.mov", "Music/song.mp3",
        "Archives/backup.tar.gz", "Installers/app.dmg", "Code/script.py", "Other/notes", "Other/odd.xyzzy",
    ] {
        assert!(home.downloads().join(file).exists(), "{file}");
    }
    undo(&home.path).unwrap();
    home.sweep(By::Extension);
    for file in ["JPG/photo.jpg", "PDF/report.pdf", "GZ/backup.tar.gz", "Other/notes"] {
        assert!(home.downloads().join(file).exists(), "{file}");
    }
}

#[test]
fn a_folder_is_not_swept_into_itself() {
    let home = Home::new();
    home.write("Documents/letter.pdf");
    home.write("Documents/scan.jpg");
    let root = home.path.join("Documents");
    let planned = plan(&root, &home.path, By::Kind, &Tidy::default(), &ScanOptions::default(), later()).unwrap();
    assert!(planned.moves.len() == 1 && planned.moves[0].folder() == "Images");
    assert_eq!(planned.staying[0].0, "letter.pdf");
}

#[test]
fn a_preview_changes_nothing() {
    let home = messy();
    let before = snapshot(&home.path);
    for by in [By::Kind, By::Extension, By::Date, By::Age] {
        home.plan(by);
    }
    clutter(&home.downloads(), &home.path, &ScanOptions::default(), later()).unwrap();
    assert!(snapshot(&home.path) == before);
}

#[test]
fn nothing_is_ever_overwritten() {
    let home = Home::new();
    home.write("Downloads/photo.jpg");
    home.write("Downloads/Images/photo.jpg");
    home.write("Downloads/Images/PHOTO 2.JPG"); // the same name to macOS
    let planned = home.plan(By::Kind);
    assert!(planned.moves[0].to.ends_with("Images/photo 3.jpg") && planned.moves[0].renamed());
    // The free name is taken between the preview and the sweep.
    home.write("Downloads/Images/photo 3.jpg");
    let before = contents(&home.downloads());
    let out = sweep(&planned, &home.path, &ScanOptions::default()).unwrap();
    assert_eq!((out.moved, contents(&home.downloads())), (1, before));
    assert!(home.downloads().join("Images/photo 4.jpg").exists());

    // The old place is taken before the undo.
    let new = home.write("Downloads/photo.jpg");
    fs::write(&new, "newer").unwrap();
    let out = undo(&home.path).unwrap();
    assert!(out.moved == 0 && out.errors[0].contains("old place is taken"), "{out:?}");
    assert_eq!(fs::read_to_string(new).unwrap(), "newer");
    assert!(home.downloads().join("Images/photo 4.jpg").exists());
}

#[test]
fn some_files_always_stay() {
    let home = Home::new();
    let kept = home.write("Downloads/kept.pdf");
    for name in [".hidden.pdf", "~$lock.docx", "movie.mp4.crdownload", "big.zip.part", "page.html", "page_files/x.js"] {
        home.write(&format!("Downloads/{name}"));
    }
    symlink(&kept, home.downloads().join("link.pdf")).unwrap();
    let keep = ScanOptions { excluded: vec![kept], ..Default::default() };
    let planned = plan(&home.downloads(), &home.path, By::Kind, &Tidy::default(), &keep, later()).unwrap();
    assert!(planned.moves.is_empty(), "{:?}", planned.moves);
    assert_eq!(planned.staying.len(), 4);

    // Written seconds ago, so it may still be in use.
    let fresh = plan(&home.downloads(), &home.path, By::Kind, &Tidy::default(), &ScanOptions::default(), SystemTime::now());
    assert!(fresh.unwrap().moves.is_empty());
}

#[test]
fn always_keep_added_after_the_preview_wins() {
    let home = messy();
    let planned = home.plan(By::Kind);
    let keep = ScanOptions { excluded: vec![home.downloads()], ..Default::default() };
    let before = snapshot(&home.downloads());
    assert_eq!(sweep(&planned, &home.path, &keep).unwrap().moved, 0);
    assert!(snapshot(&home.downloads()) == before && last_sweep(&home.path).is_none());
}

#[test]
fn risky_folders_are_refused() {
    let home = Home::new();
    for file in [
        "Library/Application Support/App/data.db", ".ssh/id", "Documents/.secret/f", "code/app/package.json",
        "code/app/src/deep/main.js", "Pictures/Mine.photoslibrary/originals/1.jpg", "Applications/Tool.app/Contents/Info.plist",
        "site/.git/HEAD", "Music/ok.mp3",
    ] {
        home.write(file);
    }
    symlink(home.path.join("Library"), home.path.join("shortcut")).unwrap();
    for bad in [
        "", "Library", "library", "Library/Application Support/App", ".ssh", "Documents/.secret", "code/app", "code/app/src/deep",
        "Pictures/Mine.photoslibrary/originals", "Applications/Tool.app/Contents", "site", "shortcut", "shortcut/Application Support",
        "Downloads/../Library", "missing",
    ] {
        assert!(check_root(&home.path.join(bad), &home.path).is_err(), "{bad:?} was allowed");
    }
    for bad in ["/", "/Applications", "/Users", "/tmp"] {
        assert!(check_root(Path::new(bad), &home.path).is_err(), "{bad} was allowed");
    }
    // One stray project file does not turn Downloads into a project.
    home.write("Downloads/package.json");
    for good in ["Downloads", "Music"] {
        check_root(&home.path.join(good), &home.path).unwrap();
    }
}

#[test]
fn files_swapped_after_the_preview_are_left_alone() {
    let home = Home::new();
    let file = home.write("Downloads/a.pdf");
    let secret = home.write("Private/secret.pdf");
    let planned = home.plan(By::Kind);
    fs::rename(&file, home.path.join("moved.pdf")).unwrap();
    symlink(&secret, &file).unwrap();
    let out = sweep(&planned, &home.path, &ScanOptions::default()).unwrap();
    assert!(out.moved == 0 && file.is_symlink() && secret.exists());

    // The destination folder turns out to be a link to somewhere else.
    let home = Home::new();
    home.write("Downloads/a.pdf");
    fs::create_dir(home.path.join("Elsewhere")).unwrap();
    let planned = home.plan(By::Kind);
    symlink(home.path.join("Elsewhere"), home.downloads().join("Documents")).unwrap();
    assert_eq!(sweep(&planned, &home.path, &ScanOptions::default()).unwrap().moved, 0);
    assert_eq!(fs::read_dir(home.path.join("Elsewhere")).unwrap().count(), 0);
    assert!(home.plan(By::Kind).moves.is_empty(), "not offered either");
}

#[test]
fn your_own_folders_decide() {
    let home = messy();
    home.write("Downloads/invoice.pdf");
    let bin = |name: &str, types: &str| Bin { name: name.into(), types: types.into() };
    let mut options = Tidy { bins: vec![bin(" Papers ", ".PDF; docx"), bin("../../escape", "jpg"), bin("", "mp3"), bin(".hidden", "mov")], other: false, ..Default::default() };
    let make = |o: &Tidy| plan(&home.downloads(), &home.path, By::Kind, o, &ScanOptions::default(), later()).unwrap();
    let planned = make(&options);
    let folders: Vec<_> = planned.moves.iter().map(|m| m.folder()).collect();
    assert_eq!(folders, ["Papers"; 3], "only valid names are used");
    options.other = true;
    assert!(make(&options).moves.iter().any(|m| m.folder() == "Other"));
}

#[test]
fn only_old_files_are_put_aside() {
    let home = messy();
    assert!(home.plan(By::Age).moves.is_empty());
    let next_year = SystemTime::now() + Duration::from_secs(365 * 86_400);
    let planned = plan(&home.downloads(), &home.path, By::Age, &Tidy::default(), &ScanOptions::default(), next_year).unwrap();
    assert!(planned.moves.len() == MESS.len() && planned.moves.iter().all(|m| m.folder() == "Old"));
    // Downloaded today, but last changed years ago by whoever made it.
    let file = fs::File::options().write(true).open(home.downloads().join("report.pdf")).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(900 * 86_400)).unwrap();
    let created = fs::metadata(home.downloads().join("report.pdf")).unwrap().created().unwrap();
    let old = home.plan(By::Age).moves.len();
    // macOS moves the creation date back too when the change date is earlier.
    assert_eq!(old, usize::from(created < SystemTime::now() - Duration::from_secs(200 * 86_400)));
}

#[test]
fn a_sweep_cut_short_can_still_be_undone() {
    let home = messy();
    let before = snapshot(&home.downloads());
    home.sweep(By::Kind);
    // As if ecoba stopped before moving these two.
    for (folder, name) in [("Images", "photo.jpg"), ("Music", "song.mp3")] {
        fs::rename(home.downloads().join(folder).join(name), home.downloads().join(name)).unwrap();
    }
    let out = undo(&home.path).unwrap();
    assert!(out.errors.is_empty(), "{out:?}");
    assert!(snapshot(&home.downloads()) == before);
}

#[test]
fn undo_keeps_folders_that_are_in_use() {
    let home = messy();
    home.sweep(By::Kind);
    let added = home.write("Downloads/Images/added later.jpg");
    undo(&home.path).unwrap();
    assert!(added.exists() && !home.downloads().join("Music").exists());
}

#[test]
fn sweeps_are_undone_one_at_a_time() {
    let home = messy();
    let first = snapshot(&home.downloads());
    home.sweep(By::Kind);
    let second = home.write("Downloads/late.pdf");
    home.sweep(By::Kind);
    undo(&home.path).unwrap();
    assert!(second.exists());
    undo(&home.path).unwrap();
    fs::rename(second, home.path.join("late.pdf")).unwrap();
    assert!(snapshot(&home.downloads()) == first);
    assert!(undo(&home.path).is_err());
}

#[test]
fn nothing_moves_if_it_could_not_be_undone() {
    let home = messy();
    let planned = home.plan(By::Kind);
    // A file where the support folder should be makes saving fail.
    home.write("Library/Application Support");
    let before = snapshot(&home.downloads());
    assert!(sweep(&planned, &home.path, &ScanOptions::default()).unwrap_err().contains("Nothing was moved"));
    assert!(snapshot(&home.downloads()) == before);
}

#[test]
fn a_tampered_undo_list_cannot_reach_other_folders() {
    let home = messy();
    home.sweep(By::Kind);
    let list = home.path.join("Library/Application Support/ecoba/sweeps.json");
    let target = home.path.join("Private");
    fs::create_dir(&target).unwrap();
    let text = fs::read_to_string(&list).unwrap();
    let from = home.downloads().join("photo.jpg");
    fs::write(&list, text.replace(&format!("\"from\":\"{}\"", from.display()), &format!("\"from\":\"{}/photo.jpg\"", target.display()))).unwrap();
    let out = undo(&home.path).unwrap();
    assert_eq!(out.errors.len(), 1);
    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
}

#[test]
fn clutter_is_exact_copies_and_installers() {
    let home = Home::new();
    let write = |name: &str, text: &str| fs::write(home.downloads().join(name), text).unwrap();
    write("a.pdf", "same");
    write("a (1).pdf", "same");
    write("a (2).pdf", "same");
    write("b.pdf", "diff"); // the same size, different contents
    write("empty1.txt", "");
    write("empty2.txt", "");
    write("tool.dmg", "installer");
    fs::hard_link(home.downloads().join("b.pdf"), home.downloads().join("b twin.pdf")).unwrap();
    let found = clutter(&home.downloads(), &home.path, &ScanOptions::default(), later()).unwrap();
    let mut names: Vec<_> = found.iter().map(|c| c.item.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["a (1).pdf", "a (2).pdf", "tool.dmg"], "one copy is always left");
    for c in &found {
        assert_eq!(c.item.safety, ecoba::scan::Safety::Personal);
        if let Some(twin) = &c.twin {
            assert!(twin.ends_with("a.pdf") && same_contents(twin, &c.item.path).unwrap());
        }
    }
}

// Sweeping the same folder again and again, as people do with Downloads.

const EVERY_WAY: [By; 3] = [By::Kind, By::Extension, By::Date];

fn folders_in(dir: &Path) -> Vec<String> {
    let mut all: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

#[test]
fn a_new_file_joins_the_folder_from_the_last_sweep() {
    for by in EVERY_WAY {
        let home = messy();
        home.sweep(by);
        let folders = folders_in(&home.downloads());
        let new = home.write("Downloads/new.pdf");
        let out = home.sweep(by);
        assert!(out.moved == 1 && out.errors.is_empty(), "{by:?}: {out:?}");
        assert!(!new.exists());
        assert_eq!(folders_in(&home.downloads()), folders, "{by:?} made another folder");
        let together = home.downloads().join(match by {
            By::Kind => "Documents".into(),
            By::Extension => "PDF".into(),
            _ => folders[0].clone(),
        });
        assert!(together.join("new.pdf").exists() && together.join("report.pdf").exists(), "{by:?}");
    }
}

#[test]
fn sweeping_a_tidy_folder_does_nothing() {
    for by in EVERY_WAY {
        let home = messy();
        home.sweep(by);
        let tidy = snapshot(&home.downloads());
        for _ in 0..3 {
            assert!(home.plan(by).moves.is_empty());
            assert_eq!(home.sweep(by).moved, 0);
        }
        assert!(snapshot(&home.downloads()) == tidy, "{by:?} changed a tidy folder");
        // Empty sweeps must not push the real one out of the undo list.
        assert_eq!(undo(&home.path).unwrap().moved, MESS.len());
    }
}

#[test]
fn the_same_name_again_and_again_keeps_every_version() {
    let home = Home::new();
    for version in 1..=12 {
        fs::write(home.downloads().join("report.pdf"), format!("version {version}")).unwrap();
        assert_eq!(home.sweep(By::Kind).moved, 1);
    }
    assert_eq!(folders_in(&home.downloads()), ["Documents"]);
    let documents = home.downloads().join("Documents");
    let read = |name: &str| fs::read_to_string(documents.join(name)).unwrap();
    assert_eq!((read("report.pdf"), read("report 2.pdf"), read("report 12.pdf")), ("version 1".into(), "version 2".into(), "version 12".into()));
    let mut expected: Vec<_> = (1..=12).map(|v| format!("version {v}")).collect();
    expected.sort();
    assert_eq!(contents(&home.downloads()), expected);
}

#[test]
fn a_folder_you_already_had_is_used_however_it_is_written() {
    // macOS sees these as the same name: other case, and "á" stored as "a" plus an accent.
    for (yours, bin) in [("documents", "Documents"), ("DOCUMENTS", "Documents"), ("Pa\u{301}ginas", "P\u{e1}ginas")] {
        let home = Home::new();
        home.write(&format!("Downloads/{yours}/mine.txt"));
        home.write("Downloads/new.pdf");
        let before = snapshot(&home.downloads());
        let options = Tidy { bins: vec![Bin { name: bin.into(), types: "pdf".into() }], ..Default::default() };
        let planned = plan(&home.downloads(), &home.path, By::Kind, &options, &ScanOptions::default(), later()).unwrap();
        let out = sweep(&planned, &home.path, &ScanOptions::default()).unwrap();
        assert!(out.moved == 1 && out.errors.is_empty(), "{yours}: {out:?}");
        assert_eq!(folders_in(&home.downloads()).len(), 1, "{yours}: made a second folder");
        assert!(home.downloads().join(yours).join("new.pdf").exists());

        let out = undo(&home.path).unwrap();
        assert!(out.moved == 1 && out.errors.is_empty(), "{yours}: {out:?}");
        assert!(snapshot(&home.downloads()) == before, "{yours}: your own folder must stay");
    }
}

#[test]
fn undoing_a_later_sweep_leaves_the_earlier_one() {
    let home = messy();
    home.sweep(By::Kind);
    let first = snapshot(&home.downloads());
    home.write("Downloads/new.pdf");
    home.sweep(By::Kind);
    assert_eq!(undo(&home.path).unwrap().moved, 1);
    fs::rename(home.downloads().join("new.pdf"), home.path.join("new.pdf")).unwrap();
    assert!(snapshot(&home.downloads()) == first);
}

#[test]
fn a_different_way_of_sweeping_leaves_earlier_folders_alone() {
    let home = messy();
    home.sweep(By::Kind);
    let before = snapshot(&home.downloads());
    home.write("Downloads/new.pdf");
    home.sweep(By::Extension);
    let after = snapshot(&home.downloads());
    assert!(before.iter().all(|(path, content)| after.get(path) == Some(content)));
    assert!(home.downloads().join("PDF/new.pdf").exists());
}

#[test]
fn hundreds_of_files_all_arrive() {
    let home = Home::new();
    for i in 0..600 {
        home.write(&format!("Downloads/file {i}.{}", ["pdf", "jpg", "mp3", "zip", "odd"][i % 5]));
    }
    let before = snapshot(&home.downloads());
    let out = home.sweep(By::Kind);
    assert!(out.moved == 600 && out.errors.is_empty());
    assert_eq!(contents(&home.downloads()), contents_of(&before));
    assert_eq!(folders_in(&home.downloads()), ["Archives", "Documents", "Images", "Music", "Other"]);
    undo(&home.path).unwrap();
    assert!(snapshot(&home.downloads()) == before);
}

#[test]
fn undo_understands_another_spelling_of_the_folder() {
    // Version 0.5.0 saved "Documents" even when the folder was "documents".
    let home = Home::new();
    home.write("Downloads/documents/mine.txt");
    home.write("Downloads/new.pdf");
    let before = snapshot(&home.downloads());
    home.sweep(By::Kind);
    let list = home.path.join("Library/Application Support/ecoba/sweeps.json");
    let text = fs::read_to_string(&list).unwrap();
    assert!(text.contains("/documents/new.pdf"));
    fs::write(&list, text.replace("/documents/", "/Documents/")).unwrap();
    assert_eq!(undo(&home.path).unwrap().moved, 1);
    assert!(snapshot(&home.downloads()) == before);
}

#[test]
fn undo_does_not_follow_a_folder_replaced_by_a_link() {
    let home = Home::new();
    home.write("Downloads/new.pdf");
    home.sweep(By::Kind);
    let documents = home.downloads().join("Documents");
    fs::rename(&documents, home.path.join("Elsewhere")).unwrap();
    symlink(home.path.join("Elsewhere"), &documents).unwrap();
    assert_eq!(undo(&home.path).unwrap().moved, 0);
    assert!(home.path.join("Elsewhere/new.pdf").exists() && documents.is_symlink());
}
