//! The saved settings, stored as `key=value` lines.

use crate::{
    heat,
    policy::{DEFAULT_LIMIT, LIMITS},
};
use std::{
    fs, io,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

/// The choices next to the main switch, in hours. Zero means no timer.
pub const TIMERS: [u32; 5] = [0, 1, 2, 4, 8];

/// Turns the main switch off by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timer {
    pub minutes: u32,
    /// Seconds since 1970, so it survives a restart and counts time asleep.
    pub ends: u64,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    pub battery_limit: u8,
    pub skip_password: bool,
    pub timer: Option<Timer>,
    /// Lower the power when the laptop runs hot.
    pub cool: bool,
    pub heat_limit: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            battery_limit: DEFAULT_LIMIT,
            skip_password: true,
            timer: None,
            cool: true,
            heat_limit: heat::DEFAULT_LIMIT,
        }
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
    /// The main switch. A timer belongs to one stretch, so it never outlives it.
    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        self.timer = None;
    }

    /// Stay awake for this long, or without an end when `minutes` is zero.
    pub fn set_timer(&mut self, minutes: u32, now: u64) {
        self.enabled = true;
        self.timer = (minutes > 0).then(|| Timer { minutes, ends: now + u64::from(minutes) * 60 });
    }

    /// Switches off when the time is up, and says so once.
    pub fn timer_ended(&mut self, now: u64) -> bool {
        let ended = self.timer.is_some_and(|t| now >= t.ends);
        if ended {
            self.set_enabled(false);
        }
        ended
    }

    fn parse(text: &str) -> Self {
        let mut s = Self::default();
        let (mut minutes, mut ends) = (0, 0);
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match (key.trim(), value.trim()) {
                ("enabled", v) => s.enabled = v != "false",
                ("skip_password", v) => s.skip_password = v != "false",
                ("battery_limit", v) => {
                    if let Some(n) = v.parse().ok().filter(|n| LIMITS.contains(n)) {
                        s.battery_limit = n;
                    }
                }
                ("cool", v) => s.cool = v != "false",
                ("heat_limit", v) => {
                    if let Some(n) = v.parse().ok().filter(|n| heat::LIMITS.contains(n)) {
                        s.heat_limit = n;
                    }
                }
                ("timer_minutes", v) => minutes = v.parse().unwrap_or(0),
                ("timer_ends", v) => ends = v.parse().unwrap_or(0),
                _ => {}
            }
        }
        s.timer = (s.enabled && minutes > 0 && ends > 0).then_some(Timer { minutes, ends });
        s
    }

    fn render(self) -> String {
        let timer = self.timer.unwrap_or(Timer { minutes: 0, ends: 0 });
        format!(
            "enabled={}\nbattery_limit={}\nskip_password={}\ncool={}\nheat_limit={}\ntimer_minutes={}\ntimer_ends={}\n",
            self.enabled,
            self.battery_limit,
            self.skip_password,
            self.cool,
            self.heat_limit,
            timer.minutes,
            timer.ends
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
        let s = Settings {
            enabled: true,
            battery_limit: 30,
            skip_password: false,
            timer: Some(Timer { minutes: 120, ends: 9000 }),
            cool: false,
            heat_limit: 90,
        };
        assert_eq!(Settings::parse(&s.render()), s);
        let off = Settings { enabled: false, timer: None, ..s };
        assert_eq!(Settings::parse(&off.render()), off);
    }

    #[test]
    fn bad_values_fall_back_to_safe_defaults() {
        assert_eq!(
            Settings::parse("battery_limit=99\nheat_limit=20\nnonsense\nfoo=bar\ntimer_ends=x"),
            Settings::default()
        );
        assert_eq!(Settings::parse(""), Settings::default());
    }

    #[test]
    fn a_timer_switches_off_once_when_it_ends() {
        let mut s = Settings { enabled: false, ..Settings::default() };
        s.set_timer(60, 1000);
        assert!(s.enabled);
        assert!(!s.timer_ended(1000 + 3599));
        assert!(s.timer_ended(1000 + 3600));
        assert!(!s.enabled && s.timer.is_none());
        assert!(!s.timer_ended(99_999));
    }

    #[test]
    fn the_main_switch_and_always_clear_the_timer() {
        let mut s = Settings::default();
        s.set_timer(60, 0);
        s.set_enabled(true);
        assert_eq!(s.timer, None);
        s.set_timer(60, 0);
        s.set_timer(0, 0);
        assert!(s.enabled && s.timer.is_none());
    }
}
