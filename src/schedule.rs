//! Scheduled scans, run by launchd so they work while the app is closed.
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const LABEL: &str = "local.ecoba.scan";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Every {
    #[default]
    Off,
    Day,
    Week,
    Month,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Schedule {
    pub every: Every,
    /// 0 is Sunday, as in launchd.
    pub weekday: u8,
    /// 1 to 28, so that every month has it.
    pub day: u8,
    pub hour: u8,
}

impl Default for Schedule {
    fn default() -> Self {
        Self { every: Every::Off, weekday: 1, day: 1, hour: 10 }
    }
}

impl Schedule {
    pub fn plist(&self, exe: &Path) -> Option<String> {
        let mut when = format!("<key>Hour</key><integer>{}</integer><key>Minute</key><integer>0</integer>", self.hour.min(23));
        match self.every {
            Every::Off => return None,
            Every::Day => {}
            Every::Week => when += &format!("<key>Weekday</key><integer>{}</integer>", self.weekday.min(6)),
            Every::Month => when += &format!("<key>Day</key><integer>{}</integer>", self.day.clamp(1, 28)),
        }
        let exe = exe.to_str()?.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        Some(format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{LABEL}</string>
<key>ProgramArguments</key><array><string>{exe}</string><string>--scheduled</string></array>
<key>StartCalendarInterval</key><dict>{when}</dict>
<key>ProcessType</key><string>Interactive</string>
</dict></plist>
"#
        ))
    }

    fn file(home: &Path) -> PathBuf {
        home.join("Library/LaunchAgents").join(format!("{LABEL}.plist"))
    }

    /// Makes launchd match this schedule. Does nothing if it already does.
    pub fn apply(&self, home: &Path, exe: &Path) -> Result<(), String> {
        let file = Self::file(home);
        let wanted = self.plist(exe);
        if fs::read_to_string(&file).ok() == wanted {
            return Ok(());
        }
        // SAFETY: getuid has no preconditions.
        let domain = format!("gui/{}", unsafe { libc::getuid() });
        // Fails when nothing was loaded, which is fine.
        let _ = Command::new("/bin/launchctl").args(["bootout", &format!("{domain}/{LABEL}")]).output();
        let Some(plist) = wanted else {
            return match fs::remove_file(&file) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        };
        fs::create_dir_all(file.parent().expect("plist has a parent")).map_err(|e| e.to_string())?;
        fs::write(&file, plist).map_err(|e| e.to_string())?;
        let out = Command::new("/bin/launchctl")
            .args(["bootstrap", &domain])
            .arg(&file)
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            return Ok(());
        }
        // Removed so that the next attempt does not think it is installed.
        let _ = fs::remove_file(&file);
        Err(format!("macOS refused the schedule: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}
