//! The three saved settings, stored as `key=value` lines.

use crate::policy::{DEFAULT_LIMIT, LIMITS};
use std::{fs, io, path::PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    pub battery_limit: u8,
    pub skip_password: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { enabled: true, battery_limit: DEFAULT_LIMIT, skip_password: true }
    }
}

/// The folder that holds our files, following each system's convention.
pub fn folder() -> Option<PathBuf> {
    let home = std::env::home_dir;
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Shutproof"))
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support/Shutproof"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".config")))
            .map(|d| d.join("shutproof"))
    }
}

fn file() -> Option<PathBuf> {
    folder().map(|d| d.join("settings"))
}

impl Settings {
    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match (key.trim(), value.trim()) {
                ("enabled", v) => s.enabled = v != "false",
                ("skip_password", v) => s.skip_password = v != "false",
                ("battery_limit", v) => {
                    if let Some(n) = v.parse().ok().filter(|n| LIMITS.contains(n)) {
                        s.battery_limit = n;
                    }
                }
                _ => {}
            }
        }
        s
    }

    fn render(self) -> String {
        format!(
            "enabled={}\nbattery_limit={}\nskip_password={}\n",
            self.enabled, self.battery_limit, self.skip_password
        )
    }

    pub fn load() -> Self {
        file().and_then(|p| fs::read_to_string(p).ok()).map_or_else(Self::default, |t| Self::parse(&t))
    }

    pub fn save(self) -> io::Result<()> {
        let path = file().ok_or_else(|| io::Error::other("no home folder"))?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, self.render())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let s = Settings { enabled: false, battery_limit: 30, skip_password: false };
        assert_eq!(Settings::parse(&s.render()), s);
    }

    #[test]
    fn bad_values_fall_back_to_safe_defaults() {
        assert_eq!(Settings::parse("battery_limit=99\nnonsense\nfoo=bar"), Settings::default());
        assert_eq!(Settings::parse(""), Settings::default());
    }
}
