//! Sweeps the loose files in one folder into subfolders. Files are only ever
//! moved, never overwritten or deleted, and every sweep can be undone.
use crate::{
    scan::{Group, Item, Safety, file_id},
    settings::ScanOptions,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    ffi::CString,
    fs,
    io::{self, Read},
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// Into the user's own folders, such as Images or Documents.
    Kind,
    /// One folder per file type, such as PDF or JPG.
    Extension,
    /// One folder per month.
    Date,
    /// Only files that have not changed in a while, into one folder.
    Age,
}

/// A folder to sweep into, and the file types that belong there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bin {
    pub name: String,
    /// As typed, such as "pdf, docx".
    pub types: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tidy {
    pub bins: Vec<Bin>,
    /// Whether files that match no folder go to "Other" or stay put.
    pub other: bool,
    pub old_months: u32,
}

impl Default for Tidy {
    fn default() -> Self {
        let bins = [
            ("Images", "jpg jpeg png gif heic heif webp tif tiff bmp svg raw cr2 cr3 nef arw dng psd ai ico"),
            ("Documents", "pdf doc docx pages txt rtf md odt xls xlsx numbers csv ppt pptx key epub ics"),
            ("Videos", "mp4 mov m4v avi mkv webm mpg mpeg wmv flv"),
            ("Music", "mp3 m4a wav aif aiff flac ogg aac mid midi"),
            ("Archives", "zip rar 7z tar gz tgz bz2 xz"),
            ("Installers", "dmg pkg iso exe msi"),
            ("Code", "py js ts jsx tsx html css json xml yaml yml toml sql sh rb go rs java c cpp h swift kt php ipynb"),
        ];
        Self {
            bins: bins.map(|(name, types)| Bin { name: name.into(), types: types.replace(' ', ", ") }).into(),
            other: true,
            old_months: 6,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
    pub bytes: u64,
    /// Device and inode, so a file replaced meanwhile is left alone.
    pub id: (u64, u64),
}

impl Move {
    pub fn folder(&self) -> String {
        name_of(self.to.parent().unwrap_or(&self.to))
    }

    pub fn renamed(&self) -> bool {
        self.from.file_name() != self.to.file_name()
    }
}

/// A file that is not moved, and why.
pub type Staying = (String, &'static str);

/// What a sweep would do. Making one changes nothing.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub root: PathBuf,
    pub moves: Vec<Move>,
    /// Files that stay, and why.
    pub staying: Vec<Staying>,
}

/// A finished sweep, kept so it can be undone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sweep {
    pub root: PathBuf,
    pub moves: Vec<Move>,
    /// Folders the sweep made, removed again by an undo if they are empty.
    pub created: Vec<PathBuf>,
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub moved: usize,
    pub errors: Vec<String>,
}

const OTHER: &str = "Other";
const OLD: &str = "Old";
/// Sweeps that can still be undone.
const HISTORY: usize = 20;
const DAY: u64 = 86_400;

/// Files browsers and other apps are still writing.
const UNFINISHED: &[&str] = &["crdownload", "download", "part", "partial", "opdownload", "aria2", "tmp"];

/// Any of these makes a folder a project, whose files belong where they are.
const PROJECT_FILES: &[&str] = &[
    ".git", ".hg", ".svn", "package.json", "Cargo.toml", "go.mod", "pyproject.toml", "requirements.txt",
    "setup.py", "Gemfile", "pom.xml", "build.gradle", "build.gradle.kts", "composer.json", "Makefile",
    "CMakeLists.txt", "Package.swift", "Podfile", "Dockerfile", "docker-compose.yml",
];

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn extension(name: &str) -> String {
    Path::new(name).extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// Refuses folders where moving files around would break something.
pub fn check_root(root: &Path, home: &Path) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("ecoba does not sweep {why}."));
    let Ok(rel) = root.strip_prefix(home) else { return refuse("outside your home folder") };
    if rel.as_os_str().is_empty() {
        return refuse("the home folder itself. Pick a folder inside it");
    }
    if fs::canonicalize(root).map_err(|e| e.to_string())? != root || !root.is_dir() {
        return refuse("folders reached through a link");
    }
    let parts: Vec<String> = rel.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    if parts[0].eq_ignore_ascii_case("Library") || parts.iter().any(|p| p.starts_with('.')) {
        return refuse("folders that apps and macOS depend on");
    }
    for dir in root.ancestors().take_while(|d| *d != home) {
        // Apps, photo libraries and the like are folders made to look like a file.
        let name = name_of(dir);
        let package = ["app", "bundle", "framework", "photoslibrary", "musiclibrary", "tvlibrary", "imovielibrary", "fcpbundle", "logicx", "band", "xcodeproj", "xcworkspace", "sparsebundle"];
        if package.contains(&extension(&name).as_str()) || dir.join("Contents/Info.plist").exists() {
            return refuse("inside apps or libraries");
        }
        let project = PROJECT_FILES.iter().any(|f| dir.join(f).exists());
        // A lone project file among downloads does not make Downloads a project.
        let everyday = dir.parent() == Some(home) && ["Downloads", "Desktop", "Documents"].contains(&name.as_str());
        if if everyday { dir.join(".git").exists() } else { project } {
            return refuse("code projects, because their files must stay in place");
        }
    }
    Ok(())
}

/// A folder name safe to create, or None.
fn folder_name(name: &str) -> Option<String> {
    let name = name.trim();
    let ok = !name.is_empty() && name.len() <= 100 && !name.starts_with('.') && !name.contains(['/', ':', '\0', '\n']);
    ok.then(|| name.to_string())
}

/// "2026-12", in local time.
fn month(time: SystemTime) -> Option<String> {
    let secs = time.duration_since(UNIX_EPOCH).ok()?.as_secs() as libc::time_t;
    // SAFETY: both pointers are valid for the call, and `tm` is plain data.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        (!libc::localtime_r(&secs, &mut tm).is_null()).then_some(tm)?
    };
    Some(format!("{}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1))
}

/// The folder a file belongs in, or why it stays.
fn destination(name: &str, meta: &fs::Metadata, by: By, options: &Tidy, now: SystemTime) -> Result<String, &'static str> {
    let ext = extension(name);
    match by {
        By::Kind => {
            let fits = |b: &&Bin| {
                b.types.split([',', ' ', ';']).any(|t| !ext.is_empty() && t.trim().trim_start_matches('.').eq_ignore_ascii_case(&ext))
            };
            match options.bins.iter().find(fits) {
                Some(bin) => folder_name(&bin.name).ok_or("its folder has no usable name"),
                None if options.other => Ok(OTHER.into()),
                None => Err("matches none of your folders"),
            }
        }
        By::Extension => {
            let usual = (1..=8).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric());
            Ok(if usual { ext.to_uppercase() } else { OTHER.into() })
        }
        By::Date => meta.modified().ok().and_then(month).ok_or("has no date"),
        By::Age => {
            // A fresh download can carry an old change date, so both count.
            let latest = [meta.modified().ok(), meta.created().ok()].into_iter().flatten().max().ok_or("has no date")?;
            let age = now.duration_since(latest).unwrap_or_default();
            let limit = Duration::from_secs(options.old_months.max(1) as u64 * 30 * DAY);
            if age > limit { Ok(OLD.into()) } else { Err("is recent") }
        }
    }
}

/// `name` in `dir`, or "name 2" and so on if that is taken.
fn free_path(dir: &Path, name: &str, taken: &HashSet<String>) -> PathBuf {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    (1..)
        .map(|n| dir.join(if n == 1 { name.to_string() } else { format!("{stem} {n}{ext}") }))
        .find(|p| fs::symlink_metadata(p).is_err() && !taken.contains(&key(p)))
        .expect("an unused name exists")
}

/// macOS treats names that differ only in case as the same.
fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// A file's path, name and details.
type Loose = (PathBuf, String, fs::Metadata);

/// Loose files in `root` that may be moved, and the ones that stay.
fn loose_files(root: &Path, keep: &ScanOptions, now: SystemTime) -> io::Result<(Vec<Loose>, Vec<Staying>)> {
    let (mut files, mut staying) = (vec![], vec![]);
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let (path, meta) = (entry.path(), entry.metadata()?);
        // Folders, links and hidden files are not clutter on the floor.
        let Ok(name) = entry.file_name().into_string() else { continue };
        if !meta.is_file() || name.starts_with(['.', '~']) || name == "Icon\r" {
            continue;
        }
        let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
        let new = meta.modified().is_ok_and(|m| now.duration_since(m).unwrap_or_default() < Duration::from_secs(60));
        let reason = match () {
            _ if keep.excludes(&path) => "is on your Always keep list",
            _ if UNFINISHED.contains(&extension(&name).as_str()) => "is still downloading",
            _ if new => "changed a moment ago",
            _ if root.join(format!("{stem}_files")).is_dir() => "goes with the folder next to it",
            _ => {
                files.push((path, name, meta));
                continue;
            }
        };
        staying.push((name, reason));
    }
    files.sort_by_key(|f| f.1.to_lowercase());
    staying.sort();
    Ok((files, staying))
}

/// Works out a sweep of `root` without changing anything.
pub fn plan(root: &Path, home: &Path, by: By, options: &Tidy, keep: &ScanOptions, now: SystemTime) -> Result<Plan, String> {
    check_root(root, home)?;
    let (files, mut staying) = loose_files(root, keep, now).map_err(|e| e.to_string())?;
    let mut taken = HashSet::new();
    let mut moves = vec![];
    for (from, name, meta) in files {
        let folder = match destination(&name, &meta, by, options, now) {
            // No "Documents" inside Documents.
            Ok(folder) if folder.eq_ignore_ascii_case(&name_of(root)) => {
                staying.push((name, "is already in the right folder"));
                continue;
            }
            Ok(folder) => root.join(folder),
            Err(why) => {
                staying.push((name, why));
                continue;
            }
        };
        if fs::symlink_metadata(&folder).is_ok_and(|m| !m.is_dir()) {
            staying.push((name, "its folder's name is taken by a file or link"));
            continue;
        }
        // A folder already there keeps its own spelling, such as "documents".
        let folder = fs::canonicalize(&folder).unwrap_or(folder);
        let to = free_path(&folder, &name, &taken);
        taken.insert(key(&to));
        moves.push(Move { from, to, bytes: meta.blocks() * 512, id: (meta.dev(), meta.ino()) });
    }
    Ok(Plan { root: root.into(), moves, staying })
}

/// Moves `from` to `to`, failing if anything is already there.
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other);
    let (from, to) = (c(from)?, c(to)?);
    // SAFETY: both are valid C strings for the length of the call.
    match unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Checks that `path` is still the same plain file, in a real folder.
fn check_file(path: &Path, id: (u64, u64)) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|_| "is no longer there")?;
    let parent = path.parent().ok_or("has no folder")?;
    if !meta.is_file() || file_id(path) != Some(id) {
        return Err("changed since the preview".into());
    }
    // Compared by identity, since one folder can be spelled in several ways.
    let real = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    let above = parent.parent().ok_or("has no folder")?;
    if !real(parent) || fs::canonicalize(above).map_err(|e| e.to_string())? != above {
        return Err("is reached through a link".into());
    }
    Ok(())
}

/// Carries out `plan`. The undo list is saved first, so even a crash halfway
/// can be undone.
pub fn sweep(plan: &Plan, home: &Path, keep: &ScanOptions) -> Result<Outcome, String> {
    check_root(&plan.root, home)?;
    let mut history = load_history(home);
    let folders: HashSet<PathBuf> = plan.moves.iter().filter_map(|m| m.to.parent().map(Into::into)).collect();
    let created = folders.into_iter().filter(|f| !f.exists()).collect();
    history.push(Sweep { root: plan.root.clone(), moves: plan.moves.clone(), created });
    let extra = history.len().saturating_sub(HISTORY);
    history.drain(..extra);
    save_history(home, &history).map_err(|e| format!("Nothing was moved, because the undo list could not be saved. {e}"))?;

    let mut out = Outcome::default();
    let mut done = vec![];
    for m in &plan.moves {
        match sweep_one(m, &plan.root, keep) {
            Ok(to) => done.push(Move { to, ..m.clone() }),
            Err(e) => out.errors.push(format!("{} {e}", name_of(&m.from))),
        }
    }
    out.moved = done.len();
    let last = history.last_mut().expect("just added");
    last.moves = done;
    if last.moves.is_empty() {
        remove_empty(&last.created);
        history.pop();
    }
    if let Err(e) = save_history(home, &history) {
        out.errors.push(format!("The undo list could not be updated. {e}"));
    }
    Ok(out)
}

fn sweep_one(m: &Move, root: &Path, keep: &ScanOptions) -> Result<PathBuf, String> {
    let folder = m.to.parent().ok_or("has nowhere to go")?;
    if m.from.parent() != Some(root) || folder.parent() != Some(root) {
        return Err("is outside the folder being swept".into());
    }
    if keep.excludes(&m.from) {
        return Err("is on your Always keep list".into());
    }
    check_file(&m.from, m.id)?;
    match fs::create_dir(folder) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.to_string()),
        _ if !fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir()) => return Err("has no real folder to go to".into()),
        _ => {}
    }
    let name = name_of(&m.from);
    let mut to = m.to.clone();
    // Something may have taken the name since the preview.
    for _ in 0..5 {
        match move_file(&m.from, &to) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => to = free_path(folder, &name, &HashSet::new()),
            other => return other.map(|()| to).map_err(|e| format!("could not be moved. {e}")),
        }
    }
    Err("could not be given a free name".into())
}

/// The latest sweep that can be undone.
pub fn last_sweep(home: &Path) -> Option<Sweep> {
    load_history(home).pop()
}

/// Puts the files of the latest sweep back.
pub fn undo(home: &Path) -> Result<Outcome, String> {
    let mut history = load_history(home);
    let last = history.pop().ok_or("There is nothing to undo.")?;
    let mut out = Outcome::default();
    for m in last.moves.iter().rev() {
        // After a crash, some files may never have been moved.
        if file_id(&m.from) == Some(m.id) {
            continue;
        }
        let inside = m.from.parent() == Some(&last.root) && m.to.parent().and_then(Path::parent) == Some(&last.root);
        let result = match () {
            _ if !inside || !last.root.starts_with(home) => Err("is outside the folder that was swept".into()),
            // Any plain file will do: an app may have saved over it since.
            _ => check_file(&m.to, file_id(&m.to).unwrap_or_default()).and_then(|()| {
                move_file(&m.to, &m.from).map_err(|e| match e.kind() {
                    io::ErrorKind::AlreadyExists => "stays, because its old place is taken".into(),
                    _ => format!("could not be moved back. {e}"),
                })
            }),
        };
        match result {
            Ok(()) => out.moved += 1,
            Err(e) => out.errors.push(format!("{} {e}", name_of(&m.to))),
        }
    }
    let ours: Vec<PathBuf> = last.created.iter().filter(|c| c.parent() == Some(&last.root) && last.root.starts_with(home)).cloned().collect();
    remove_empty(&ours);
    save_history(home, &history).map_err(|e| format!("The undo list could not be updated. {e}"))?;
    Ok(out)
}

/// Removes folders a sweep made. macOS refuses if anything is inside.
fn remove_empty(folders: &[PathBuf]) {
    for folder in folders {
        let _ = fs::remove_dir(folder);
    }
}

fn history_file(home: &Path) -> PathBuf {
    home.join("Library/Application Support/ecoba/sweeps.json")
}

fn load_history(home: &Path) -> Vec<Sweep> {
    fs::read(history_file(home)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_history(home: &Path, history: &[Sweep]) -> io::Result<()> {
    let file = history_file(home);
    fs::create_dir_all(file.parent().expect("history file has a parent"))?;
    let temp = file.with_extension("tmp");
    fs::write(&temp, serde_json::to_vec(history)?)?;
    fs::rename(temp, file)
}

/// A file that is probably not needed. Only ever offered for the Trash.
#[derive(Clone, Debug)]
pub struct Clutter {
    pub item: Item,
    /// For a duplicate, the copy that stays.
    pub twin: Option<PathBuf>,
}

/// Exact copies and installers among the loose files in `root`. Read-only.
pub fn clutter(root: &Path, home: &Path, keep: &ScanOptions, now: SystemTime) -> Result<Vec<Clutter>, String> {
    check_root(root, home)?;
    let (files, _) = loose_files(root, keep, now).map_err(|e| e.to_string())?;
    let item = |path: &Path, name: &str, meta: &fs::Metadata, note: String| Item {
        path: path.into(),
        name: name.into(),
        note,
        group: Group::LargeFiles,
        safety: Safety::Personal,
        bytes: meta.blocks() * 512,
        app: None,
        id: (meta.dev(), meta.ino()),
    };
    let mut same_size: HashMap<u64, Vec<&Loose>> = HashMap::new();
    for f in files.iter().filter(|f| f.2.len() > 0) {
        same_size.entry(f.2.len()).or_default().push(f);
    }
    let mut out = vec![];
    for mut group in same_size.into_values().filter(|g| g.len() > 1) {
        // The original usually has the shortest name: "a.pdf", not "a (1).pdf".
        group.sort_by_key(|f| (f.1.len(), f.1.clone()));
        let mut originals: Vec<&Loose> = vec![];
        for f in group {
            match originals.iter().find(|o| same_contents(&o.0, &f.0).unwrap_or(false)) {
                Some(o) => out.push(Clutter {
                    item: item(&f.0, &f.1, &f.2, format!("Exact copy of {}", o.1)),
                    twin: Some(o.0.clone()),
                }),
                None => originals.push(f),
            }
        }
    }
    let copies: HashSet<PathBuf> = out.iter().map(|c| c.item.path.clone()).collect();
    for f in files.iter().filter(|f| ["dmg", "pkg"].contains(&extension(&f.1).as_str()) && !copies.contains(&f.0)) {
        out.push(Clutter { item: item(&f.0, &f.1, &f.2, "Installer. Not needed once its app is installed".into()), twin: None });
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.item.bytes));
    Ok(out)
}

/// Compares every byte. Two names for one file on disk are not copies.
pub fn same_contents(a: &Path, b: &Path) -> io::Result<bool> {
    let (ma, mb) = (fs::symlink_metadata(a)?, fs::symlink_metadata(b)?);
    if !ma.is_file() || !mb.is_file() || ma.len() != mb.len() || (ma.dev(), ma.ino()) == (mb.dev(), mb.ino()) {
        return Ok(false);
    }
    let (mut a, mut b) = (fs::File::open(a)?, fs::File::open(b)?);
    let (mut x, mut y) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    let mut left = ma.len();
    while left > 0 {
        let n = left.min(x.len() as u64) as usize;
        a.read_exact(&mut x[..n])?;
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
        left -= n as u64;
    }
    Ok(true)
}
