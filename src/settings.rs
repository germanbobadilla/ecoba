//! User preferences, saved as JSON in the app's support folder.
use crate::{clean::Mode, scan::Group, schedule::Schedule, tidy::Tidy};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Look {
    Dark,
    Light,
    /// Follows macOS.
    Auto,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// False until the welcome screen is finished. Nothing is scanned before that.
    pub welcomed: bool,
    pub scan: ScanOptions,
    pub scan_on_launch: bool,
    pub schedule: Schedule,
    pub default_mode: Mode,
    pub tidy: Tidy,
    pub look: Look,
    pub animations: bool,
    /// Strength of the background colour, 0 to 1.
    pub color: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanOptions {
    pub projects: Vec<PathBuf>,
    /// Searched for large files. Relative paths are inside the home folder.
    pub personal: Vec<PathBuf>,
    pub min_item_mb: u64,
    pub min_large_mb: u64,
    pub hidden: Vec<Group>,
    pub excluded: Vec<PathBuf>,
}

/// Offered on the welcome screen.
pub const PERSONAL: [&str; 4] = ["Downloads", "Desktop", "Documents", "Movies"];

/// Where people commonly keep code. Folders macOS protects are left out, since
/// just looking inside them would bring up a permission prompt.
const CODE: [&str; 8] = ["Developer", "Projects", "Code", "dev", "src", "repos", "GitHub", "workspace"];

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            projects: vec![],
            personal: PERSONAL.map(PathBuf::from).to_vec(),
            min_item_mb: 10,
            min_large_mb: 100,
            hidden: vec![],
            excluded: vec![],
        }
    }
}

impl ScanOptions {
    pub fn for_home(home: &Path) -> Self {
        let projects = CODE.iter().map(|d| home.join(d)).filter(|d| d.is_dir()).collect();
        Self { projects, ..Self::default() }
    }

    /// True if removing `path` would touch anything the user excluded.
    pub fn excludes(&self, path: &Path) -> bool {
        let hit = |e: &Path| path.starts_with(e) || e.starts_with(path);
        // Also resolved, in case it was saved through a link or in another case.
        self.excluded.iter().any(|e| hit(e) || e.canonicalize().is_ok_and(|e| hit(&e)))
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            welcomed: false,
            scan: ScanOptions::default(),
            scan_on_launch: true,
            schedule: Schedule::default(),
            default_mode: Mode::Trash,
            tidy: Tidy::default(),
            look: Look::Dark,
            animations: true,
            color: 0.7,
        }
    }
}

impl Settings {
    pub fn for_home(home: &Path) -> Self {
        Self { scan: ScanOptions::for_home(home), ..Self::default() }
    }

    fn file(home: &Path) -> PathBuf {
        home.join("Library/Application Support/ecoba/settings.json")
    }

    /// Saved settings, or defaults. An unreadable file is reported, because
    /// falling back silently would drop the user's exclusions.
    pub fn load(home: &Path) -> (Self, Option<String>) {
        let result = match fs::read(Self::file(home)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (Self::for_home(home), None),
            Err(e) => Err(e.to_string()),
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        };
        match result {
            Ok(settings) => (settings, None),
            Err(e) => (
                Self { welcomed: true, scan_on_launch: false, ..Self::for_home(home) },
                Some(format!("Your settings could not be read, so exclusions are off. {e}")),
            ),
        }
    }

    pub fn save(&self, home: &Path) -> io::Result<()> {
        let file = Self::file(home);
        fs::create_dir_all(file.parent().expect("settings file has a parent"))?;
        // Written aside then renamed, so a crash cannot leave half a file.
        let temp = file.with_extension("tmp");
        fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temp, file)
    }
}
