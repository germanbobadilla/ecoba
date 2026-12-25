//! Decides what is offered for cleanup. Nothing here modifies the disk.
use crate::{settings::ScanOptions, size::measure};
use rayon::prelude::*;
use std::{
    collections::HashSet,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    time::SystemTime,
};

const MAX_PROJECT_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum Group {
    AppCaches,
    DevCaches,
    Projects,
    LargeFiles,
    Managed,
}

impl Group {
    pub const ALL: [Group; 5] =
        [Group::AppCaches, Group::DevCaches, Group::Projects, Group::LargeFiles, Group::Managed];

    pub fn title(self) -> &'static str {
        match self {
            Group::AppCaches => "App caches and logs",
            Group::DevCaches => "Developer caches",
            Group::Projects => "Project build files",
            Group::LargeFiles => "Large personal files",
            Group::Managed => "Managed by other apps",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Group::AppCaches => "Temporary copies your apps keep to load faster. They refill as you use each app.",
            Group::DevCaches => "Packages and build data kept by developer tools. They download again when needed.",
            Group::Projects => "Dependencies and build output inside your projects. Reinstall or rebuild to get them back.",
            Group::LargeFiles => "Your own files. These only ever go to the Trash.",
            Group::Managed => "Shown so you know where the space went. Use the tool named on each row to reclaim it.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Safety {
    /// Rebuilt or downloaded again automatically.
    Safe,
    /// May be hard to get back.
    Review,
    /// The user's own file: only ever moved to the Trash.
    Personal,
    /// Shown for information. Must be reclaimed with its own tool.
    Advice,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub note: String,
    pub group: Group,
    pub safety: Safety,
    pub bytes: u64,
    /// The app bundle that must not be running while this is cleaned.
    pub app: Option<String>,
    /// Device and inode at scan time, so a replaced path is not deleted.
    pub id: (u64, u64),
}

pub fn file_id(path: &Path) -> Option<(u64, u64)> {
    fs::symlink_metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

struct Candidate {
    path: PathBuf,
    name: String,
    note: String,
    group: Group,
    safety: Safety,
    app: Option<String>,
}

impl Candidate {
    fn measure(self, min_bytes: u64) -> Option<Item> {
        let meta = fs::symlink_metadata(&self.path).ok()?;
        if meta.is_symlink() {
            return None;
        }
        let bytes = measure(&self.path).bytes;
        (bytes >= min_bytes).then(|| Item {
            id: (meta.dev(), meta.ino()),
            bytes,
            path: self.path,
            name: self.name,
            note: self.note,
            group: self.group,
            safety: self.safety,
            app: self.app,
        })
    }
}

type Rule = (&'static str, &'static str, Group, Safety, Option<&'static str>, &'static str);

#[rustfmt::skip]
const RULES: &[Rule] = {
    use Group::*;
    use Safety::*;
    &[
    ("Library/Caches/Google/Chrome", "Chrome cache", AppCaches, Safe, Some("Google Chrome"), "Web pages load slower once, then it refills"),
    ("Library/Application Support/Google/Chrome/OptGuideOnDeviceModel", "Chrome on-device AI model", AppCaches, Review, Some("Google Chrome"), "Chrome may download it again"),
    ("Library/Application Support/Google/GoogleUpdater/crx_cache", "Google updater downloads", AppCaches, Safe, None, "Old update packages"),
    (".cache/uv", "uv (Python) cache", DevCaches, Safe, None, "Packages download again when needed"),
    (".npm/_cacache", "npm cache", DevCaches, Safe, None, "Packages download again when needed"),
    (".npm/_npx", "npx cache", DevCaches, Safe, None, "Tools download again when needed"),
    (".cargo/registry/cache", "Cargo downloads", DevCaches, Safe, None, "Crates download again when needed"),
    (".cargo/registry/src", "Cargo unpacked sources", DevCaches, Safe, None, "Unpacked again when needed"),
    (".gradle/caches", "Gradle cache", DevCaches, Safe, Some("Android Studio"), "Next Android or Java build is slower"),
    (".gradle/wrapper/dists", "Gradle versions", DevCaches, Safe, Some("Android Studio"), "Downloaded again when needed"),
    (".m2/repository", "Maven repository", DevCaches, Review, None, "May hold packages you installed locally"),
    ("go/pkg/mod", "Go module cache", DevCaches, Safe, None, "Modules download again when needed"),
    (".cache/prisma", "Prisma engines", DevCaches, Safe, None, "Downloaded again when needed"),
    (".cache/huggingface", "Hugging Face models", DevCaches, Review, None, "Models can be large to download again"),
    ("Library/pnpm/store", "pnpm store", DevCaches, Safe, None, "Packages download again when needed"),
    ("Library/Developer/Xcode/DerivedData", "Xcode DerivedData", DevCaches, Safe, Some("Xcode"), "Next Xcode build is slower"),
    ("Library/Developer/Xcode/iOS DeviceSupport", "Xcode device support", DevCaches, Safe, Some("Xcode"), "Copied again when a device connects"),
    ("Library/Developer/Xcode/Archives", "Xcode archives", DevCaches, Review, Some("Xcode"), "Needed to read crash reports from shipped builds"),
    ("Library/Developer/CoreSimulator/Devices", "iOS simulators", Managed, Advice, None, "Run: xcrun simctl delete unavailable"),
    (".android/avd", "Android emulators", Managed, Advice, None, "Delete in Android Studio > Device Manager"),
    ("Library/Android/sdk", "Android SDK", Managed, Advice, None, "Remove old versions in Android Studio > SDK Manager"),
    ("Library/Application Support/Claude/vm_bundles", "Claude desktop VM", Managed, Advice, None, "Used by the Claude desktop app, may hold session data"),
    ("Library/Containers/com.docker.docker", "Docker data", Managed, Advice, None, "Run: docker system prune"),
    (".ollama/models", "Ollama models", Managed, Advice, None, "Run: ollama list, then ollama rm <model>"),
    ("Library/Application Support/MobileSync/Backup", "iPhone backups", Managed, Advice, None, "Delete in Finder > your iPhone > Manage Backups"),
    ]
};

const APP_CACHE_DIRS: &[&str] = &["Cache", "Code Cache", "GPUCache", "CachedData", "CachedExtensionVSIXs"];

/// Whether `path` is one of the caches or logs that `known_folders` offers for
/// cleanup. Checked again before anything is removed.
pub fn is_cleanup_folder(path: &Path, home: &Path) -> bool {
    let Some(rel) = path.strip_prefix(home).ok().and_then(Path::to_str) else { return false };
    if let Some(rule) = RULES.iter().find(|r| r.0 == rel) {
        return rule.3 != Safety::Advice;
    }
    match rel.split('/').collect::<Vec<_>>()[..] {
        ["Library", "Caches", name] => offers_cache(name),
        ["Library", "Logs", _] => true,
        ["Library", "Application Support", _, sub] => APP_CACHE_DIRS.contains(&sub),
        _ => false,
    }
}

/// Apple's own caches are left to macOS. Google is covered by RULES.
fn offers_cache(name: &str) -> bool {
    !name.to_lowercase().starts_with("com.apple.") && name != "Google"
}

/// Share of a scan spent finding things, before measuring them.
const FINDING: f32 = 0.40;

/// Reports `from..to` as `total` steps finish, from any thread.
struct Steps<'a> {
    done: AtomicUsize,
    total: usize,
    from: f32,
    to: f32,
    report: &'a (dyn Fn(f32) + Sync),
}

impl<'a> Steps<'a> {
    fn new(total: usize, from: f32, to: f32, report: &'a (dyn Fn(f32) + Sync)) -> Self {
        Self { done: AtomicUsize::new(0), total, from, to, report }
    }

    fn step(&self) {
        let done = self.done.fetch_add(1, Ordering::Relaxed) + 1;
        // Cubed because the many small items finish first and the few big ones last.
        let share = (done as f32 / self.total.max(1) as f32).powi(3);
        (self.report)(self.from + (self.to - self.from) * share);
    }
}

/// Scans `home` plus the project folders, reporting items as they are measured
/// and progress from 0 to 1. Progress may arrive slightly out of order.
pub fn scan(home: &Path, options: &ScanOptions, found: &(dyn Fn(Item) + Sync), progress: &(dyn Fn(f32) + Sync)) {
    let shown = |g: Group| !options.hidden.contains(&g);
    let mut all = known_folders(home);
    if shown(Group::LargeFiles) {
        all.extend(large_files(home, &options.personal, options.min_large_mb * 1_000_000));
    }
    if shown(Group::Projects) {
        let roots: Vec<_> = options.projects.iter().filter(|r| r.is_absolute()).collect();
        let share = FINDING / roots.len().max(1) as f32;
        for (i, root) in roots.into_iter().enumerate() {
            let from = share * i as f32;
            all.extend(project_artifacts(root, from, from + share, progress));
        }
    }
    // Project folders may overlap, which would list the same item twice.
    let mut seen = HashSet::new();
    all.retain(|c| {
        shown(c.group) && c.path.exists() && !options.excludes(&c.path) && seen.insert(c.path.clone())
    });
    let steps = Steps::new(all.len(), FINDING, 1.0, progress);
    all.into_par_iter().for_each(|c| {
        let min = if c.group == Group::LargeFiles { 0 } else { options.min_item_mb * 1_000_000 };
        if let Some(item) = c.measure(min) {
            found(item);
        }
        steps.step();
    });
}

fn children(dir: &Path) -> Vec<(PathBuf, String)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (e.path(), e.file_name().to_string_lossy().into_owned()))
        .collect()
}

fn known_folders(home: &Path) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = RULES
        .iter()
        .map(|&(path, name, group, safety, app, note)| Candidate {
            path: home.join(path),
            name: name.into(),
            note: note.into(),
            group,
            safety,
            app: app.map(Into::into),
        })
        .collect();

    for (path, name) in children(&home.join("Library/Caches")) {
        if !offers_cache(&name) || !path.is_dir() {
            continue;
        }
        out.push(Candidate {
            path,
            name: format!("{name} cache"),
            note: "Refills as you use the app. Quit the app first".into(),
            group: Group::AppCaches,
            safety: Safety::Safe,
            app: None,
        });
    }
    for (path, name) in children(&home.join("Library/Logs")) {
        out.push(Candidate {
            path,
            name: format!("{name} logs"),
            note: "Only useful for troubleshooting past problems".into(),
            group: Group::AppCaches,
            safety: Safety::Safe,
            app: None,
        });
    }
    for (dir, name) in children(&home.join("Library/Application Support")) {
        for sub in APP_CACHE_DIRS {
            let app = if name == "Code" { "Visual Studio Code" } else { &name };
            out.push(Candidate {
                path: dir.join(sub),
                name: format!("{app}: {sub}"),
                note: "Refills as you use the app".into(),
                group: Group::AppCaches,
                safety: Safety::Safe,
                app: Some(app.into()),
            });
        }
    }
    out
}

fn large_files(home: &Path, dirs: &[PathBuf], min_bytes: u64) -> Vec<Candidate> {
    fn walk(dir: &Path, depth: usize, min_bytes: u64, out: &mut Vec<Candidate>) {
        for (path, name) in children(dir) {
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            // Folders with an extension are usually packages (apps, photo and
            // video libraries); taking files out of one would break it.
            if meta.is_dir() && depth < 5 && !name.contains('.') && name != "node_modules" {
                walk(&path, depth + 1, min_bytes, out);
            } else if meta.is_file() && meta.blocks() * 512 >= min_bytes {
                out.push(Candidate {
                    path,
                    name,
                    note: format!("Changed {}", ago(meta.modified().ok())),
                    group: Group::LargeFiles,
                    safety: Safety::Personal,
                    app: None,
                });
            }
        }
    }
    let mut out = Vec::new();
    for dir in dirs {
        walk(&home.join(dir), 0, min_bytes, &mut out);
    }
    out
}

/// Whether `name` in `project` is a build folder, and how safe it is to remove.
/// A matching name alone is never enough: the project file must be there too.
pub fn classify_artifact(project: &Path, name: &str) -> Option<Safety> {
    let has = |files: &[&str]| files.iter().any(|f| project.join(f).exists());
    let safe_if = |ok: bool| Some(if ok { Safety::Safe } else { Safety::Review });
    match name {
        "node_modules" if has(&["package.json"]) => safe_if(has(&[
            "package-lock.json",
            "yarn.lock",
            "pnpm-lock.yaml",
            "bun.lock",
            "bun.lockb",
        ])),
        ".next" if has(&["package.json"]) => Some(Safety::Safe),
        "target" if has(&["Cargo.toml"]) && has(&["target/CACHEDIR.TAG", "target/.rustc_info.json"]) => {
            // Compiled programs may be in use from here, but can be rebuilt.
            Some(Safety::Safe)
        }
        ".venv" | "venv" if project.join(name).join("pyvenv.cfg").exists() => {
            safe_if(has(&["requirements.txt", "uv.lock", "poetry.lock", "Pipfile.lock"]))
        }
        "Pods" if has(&["Podfile"]) => safe_if(has(&["Podfile.lock"])),
        _ => None,
    }
}

fn project_artifacts(root: &Path, from: f32, to: f32, progress: &(dyn Fn(f32) + Sync)) -> Vec<Candidate> {
    type Found = Vec<(PathBuf, String, Safety)>;
    // Each folder splits its share of the progress between the folders in it.
    fn walk(dir: &Path, depth: usize, from: f32, to: f32, progress: &(dyn Fn(f32) + Sync), out: &mut Found) {
        let entries = children(dir);
        let share = (to - from) / entries.len().max(1) as f32;
        for (i, (path, name)) in entries.into_iter().enumerate() {
            let at = from + share * i as f32;
            if share > 0.001 {
                progress(at);
            }
            if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
                continue;
            }
            if let Some(safety) = classify_artifact(dir, &name) {
                out.push((path, name, safety));
            } else if depth < MAX_PROJECT_DEPTH && !name.starts_with('.') && name != "node_modules" {
                walk(&path, depth + 1, at, at + share, progress, out);
            }
        }
    }
    let mut found = Vec::new();
    let checking = from + (to - from) * 0.85;
    walk(root, 0, from, checking, progress, &mut found);
    let steps = Steps::new(found.len(), checking, to, progress);
    found
        .into_par_iter()
        .filter_map(|(path, name, safety)| {
            let project = path.parent()?;
            let tracked = tracked_by_git(project, &name);
            steps.step();
            if tracked {
                return None;
            }
            let label = project.strip_prefix(root).ok()?.display().to_string();
            let label = if label.is_empty() { ".".into() } else { label };
            let rebuild = if safety == Safety::Safe {
                "can be rebuilt"
            } else {
                "no lock file, so a rebuild may differ"
            };
            Some(Candidate {
                note: format!("Project changed {}, {rebuild}", ago(last_change(project, &name))),
                name: format!("{label}: {name}"),
                path,
                group: Group::Projects,
                safety,
                app: None,
            })
        })
        .collect()
}

/// Committed files are source, not build output, whatever the folder is called.
/// Inside a repository, no clear answer from git counts as committed.
pub(crate) fn tracked_by_git(project: &Path, name: &str) -> bool {
    if !project.ancestors().any(|d| fs::symlink_metadata(d.join(".git")).is_ok()) {
        return false;
    }
    Command::new("git")
        .args(["-c", "core.fsmonitor=false", "-C"])
        .arg(project)
        .args(["ls-files", "--", name])
        .output()
        .map_or(true, |o| !o.status.success() || !o.stdout.is_empty())
}

fn last_change(project: &Path, skip: &str) -> Option<SystemTime> {
    children(project)
        .iter()
        .filter(|(_, n)| n != skip && n != ".DS_Store")
        .filter_map(|(p, _)| fs::symlink_metadata(p).ok()?.modified().ok())
        .max()
}

fn ago(time: Option<SystemTime>) -> String {
    match time.map(|t| t.elapsed().unwrap_or_default().as_secs() / 86_400) {
        None => "at an unknown date".into(),
        Some(0) => "today".into(),
        Some(1) => "yesterday".into(),
        Some(d @ 2..60) => format!("{d} days ago"),
        Some(d @ 60..730) => format!("{} months ago", d / 30),
        Some(d) => format!("{} years ago", d / 365),
    }
}
