//! Disk usage measurement.
use rayon::prelude::*;
use std::{
    collections::HashSet,
    ffi::CString,
    fs,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub bytes: u64,
    /// Entries that could not be read, usually because macOS denied access.
    pub unreadable: u64,
}

struct Walk {
    dev: u64,
    seen: Mutex<HashSet<u64>>,
    unreadable: AtomicU64,
}

/// Space allocated on disk under `path`. Does not follow symlinks or cross
/// volumes, and counts hard-linked files once.
pub fn measure(path: &Path) -> Usage {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Usage { bytes: 0, unreadable: 1 };
    };
    let walk = Walk {
        dev: meta.dev(),
        seen: Mutex::new(HashSet::new()),
        unreadable: AtomicU64::new(0),
    };
    let bytes = visit(path, &meta, &walk);
    Usage { bytes, unreadable: walk.unreadable.load(Ordering::Relaxed) }
}

fn visit(path: &Path, meta: &fs::Metadata, walk: &Walk) -> u64 {
    if meta.dev() != walk.dev {
        return 0;
    }
    if !meta.is_dir() {
        if meta.nlink() > 1 && !walk.seen.lock().unwrap().insert(meta.ino()) {
            return 0;
        }
        return meta.blocks() * 512;
    }
    let unreadable = || {
        walk.unreadable.fetch_add(1, Ordering::Relaxed);
    };
    let Ok(entries) = fs::read_dir(path) else {
        unreadable();
        return 0;
    };
    let entries: Vec<_> = entries.flatten().collect();
    meta.blocks() * 512
        + entries
            .par_iter()
            .map(|e| match e.metadata() {
                Ok(m) => visit(&e.path(), &m, walk),
                Err(_) => {
                    unreadable();
                    0
                }
            })
            .sum::<u64>()
}

/// A folder and its largest contents, for the disk map.
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub path: PathBuf,
    pub name: String,
    pub usage: Usage,
    pub is_dir: bool,
    /// Largest first. Tiny entries are left out, so this can sum to less.
    pub children: Vec<Node>,
}

const MAX_CHILDREN: usize = 200;
const MIN_NODE: u64 = 1_000_000;

/// Measures `path`, keeping `depth` levels of folders below it.
pub fn tree(path: &Path, depth: usize) -> Node {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
    let mut node = Node { path: path.into(), name, ..Node::default() };
    let Ok(meta) = fs::symlink_metadata(path) else {
        node.usage.unreadable = 1;
        return node;
    };
    node.is_dir = meta.is_dir();
    if !node.is_dir || depth == 0 {
        node.usage = measure(path);
        return node;
    }
    let Ok(entries) = fs::read_dir(path) else {
        node.usage.unreadable = 1;
        return node;
    };
    let entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    let same_volume = |p: &PathBuf| fs::symlink_metadata(p).is_ok_and(|m| m.dev() == meta.dev());
    let mut children: Vec<Node> =
        entries.par_iter().filter(|p| same_volume(p)).map(|p| tree(p, depth - 1)).collect();
    node.usage = Usage {
        bytes: meta.blocks() * 512 + children.iter().map(|c| c.usage.bytes).sum::<u64>(),
        unreadable: children.iter().map(|c| c.usage.unreadable).sum(),
    };
    children.retain(|c| c.usage.bytes >= MIN_NODE);
    children.sort_by_key(|c| std::cmp::Reverse(c.usage.bytes));
    children.truncate(MAX_CHILDREN);
    node.children = children;
    node
}

/// (total, available) bytes of the volume holding `path`.
pub fn disk_space(path: &Path) -> Option<(u64, u64)> {
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid C string and `s` is a writable statfs buffer.
    (unsafe { libc::statfs(c.as_ptr(), &mut s) } == 0)
        .then(|| (s.f_blocks * s.f_bsize as u64, s.f_bavail * s.f_bsize as u64))
}

/// Decimal units, matching Finder.
pub fn human(bytes: u64) -> String {
    let b = bytes as f64;
    match bytes {
        0..1_000_000 => format!("{:.0} KB", b / 1e3),
        1_000_000..1_000_000_000 => format!("{:.0} MB", b / 1e6),
        _ => format!("{:.1} GB", b / 1e9),
    }
}
