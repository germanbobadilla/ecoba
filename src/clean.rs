//! The only module that removes anything.
use crate::{
    scan::{Group, Item, Safety, classify_artifact, file_id, is_cleanup_folder, tracked_by_git},
    settings::ScanOptions,
};
use objc2_foundation::{NSFileManager, NSString, NSURL};
use std::{
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Component, Path},
    process::Command,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    Trash,
    Delete,
}

/// Starts the message when deleting began but could not finish, so part of the
/// folder may be gone.
pub const UNFINISHED: &str = "Not finished";

/// Folders whose contents are never touched, whatever the scanner says.
const PROTECTED: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".Trash",
    "Library/Keychains",
    "Library/Mail",
    "Library/Messages",
    "Library/Mobile Documents",
    "Library/CloudStorage",
    "Library/Preferences",
];

/// Refuses anything that is not strictly inside `home`, is a top-level or
/// protected folder, or is reached through a symlink.
pub fn check_path(path: &Path, home: &Path) -> Result<(), String> {
    let rel = path.strip_prefix(home).map_err(|_| "outside your home folder")?;
    let parts: Vec<_> = rel.components().collect();
    if parts.iter().any(|c| !matches!(c, Component::Normal(_))) {
        return Err("unusual path".into());
    }
    if parts.len() < 2 || (rel.starts_with("Library") && parts.len() < 3) {
        return Err("a top-level folder".into());
    }
    if PROTECTED.iter().any(|p| rel.starts_with(p)) {
        return Err("a protected folder".into());
    }
    if fs::symlink_metadata(path).map_err(|e| e.to_string())?.is_symlink() {
        return Err("a symbolic link".into());
    }
    let parent = path.parent().ok_or("no parent folder")?;
    if fs::canonicalize(parent).map_err(|e| e.to_string())? != parent {
        return Err("reached through a symbolic link".into());
    }
    Ok(())
}

/// The mode actually used: personal files always go to the Trash.
pub fn effective_mode(item: &Item, mode: Mode) -> Mode {
    if item.safety == Safety::Personal || item.group == Group::LargeFiles { Mode::Trash } else { mode }
}

/// Removes `item`, unless anything about it is in doubt. The scanner is not
/// trusted: every rule is checked again here.
pub fn clean(item: &Item, home: &Path, mode: Mode, processes: &str, keep: &ScanOptions) -> Result<(), String> {
    clean_using(item, home, mode, processes, keep, trash)
}

/// `clean` with a replaceable Trash, so tests can leave the real one alone.
pub fn clean_using(
    item: &Item,
    home: &Path,
    mode: Mode,
    processes: &str,
    keep: &ScanOptions,
    trash: impl Fn(&Path) -> Result<(), String>,
) -> Result<(), String> {
    if item.safety == Safety::Advice {
        return Err("Managed by another app".into());
    }
    check_path(&item.path, home).map_err(|why| format!("Refused: {why}"))?;
    if keep.excludes(&item.path) {
        return Err("Refused: on your Always keep list".into());
    }
    if file_id(&item.path) != Some(item.id) {
        return Err("Changed since the scan. Scan again".into());
    }
    if item.group == Group::LargeFiles {
        if !item.path.is_file() {
            return Err("Refused: not a file".into());
        }
    } else if item.group == Group::Projects {
        let project = item.path.parent().unwrap_or(home);
        let name = item.path.file_name().unwrap_or_default().to_string_lossy();
        if classify_artifact(project, &name).is_none() {
            return Err("No longer looks like a build folder".into());
        }
        if tracked_by_git(project, &name) {
            return Err("Refused: may be committed to git".into());
        }
    } else if !is_cleanup_folder(&item.path, home) {
        return Err("Refused: not a known cache or log".into());
    }
    if let Some(app) = &item.app
        && is_running(app, processes)
    {
        return Err(format!("{app} is running. Quit it and try again"));
    }
    let parent = item.path.parent().unwrap_or(home);
    let volume = fs::symlink_metadata(parent).map_err(|e| e.to_string())?.dev();
    if !on_one_volume(&item.path, volume).map_err(|e| format!("Could not be checked. {e}"))? {
        return Err("Refused: another disk is mounted inside".into());
    }
    match effective_mode(item, mode) {
        Mode::Trash => trash(&item.path),
        Mode::Delete => delete(&item.path).map_err(|e| match e.kind() {
            io::ErrorKind::DirectoryNotEmpty => {
                format!("{UNFINISHED}. Something is still adding files to it. Quit what is using it and try again")
            }
            _ => format!("{UNFINISHED}. {e}"),
        }),
    }
}

/// Full command paths of running programs, one per line.
pub fn running_processes() -> Result<String, String> {
    let out = Command::new("/bin/ps").args(["-axo", "comm="]).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("Could not list running apps".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn is_running(app: &str, processes: &str) -> bool {
    processes.to_lowercase().contains(&format!("/{}.app/", app.to_lowercase()))
}

/// False if `path` is on another volume or has one mounted anywhere inside.
fn on_one_volume(path: &Path, volume: u64) -> io::Result<bool> {
    let meta = fs::symlink_metadata(path)?;
    if meta.dev() != volume {
        return Ok(false);
    }
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            // Only folders can be mount points.
            if entry.file_type()?.is_dir() && !on_one_volume(&entry.path(), volume)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn trash(path: &Path) -> Result<(), String> {
    let text = path.to_str().ok_or("Unsupported file name")?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(text));
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|e| e.localizedDescription().to_string())
}

fn delete(path: &Path) -> io::Result<()> {
    if !path.is_dir() {
        return fs::remove_file(path);
    }
    match fs::remove_dir_all(path) {
        // Go marks its module cache read-only, which blocks deletion.
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            make_dirs_writable(path)?;
            fs::remove_dir_all(path)
        }
        other => other,
    }
}

fn make_dirs_writable(dir: &Path) -> io::Result<()> {
    let mode = fs::symlink_metadata(dir)?.permissions().mode();
    fs::set_permissions(dir, fs::Permissions::from_mode(mode | 0o700))?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            make_dirs_writable(&entry.path())?;
        }
    }
    Ok(())
}
