//! Reads lid and power state from the kernel.

use shutproof_core::policy::Power;
use std::{fs, path::Path};

fn read(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}

fn entries(dir: &str) -> impl Iterator<Item = std::path::PathBuf> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
}

pub fn lid_closed() -> bool {
    entries("/proc/acpi/button/lid").filter_map(|p| read(p.join("state"))).any(|s| s.ends_with("closed"))
}

pub fn power() -> Power {
    let mut power = Power { on_ac: false, percent: None };
    for supply in entries("/sys/class/power_supply") {
        match read(supply.join("type")).as_deref() {
            Some("Mains" | "USB") => {
                power.on_ac |= read(supply.join("online")).is_some_and(|v| v != "0");
            }
            // scope=Device marks mice, headsets and similar, not the laptop.
            Some("Battery") if read(supply.join("scope")).as_deref() != Some("Device") => {
                power.percent = read(supply.join("capacity")).and_then(|v| v.parse().ok());
            }
            _ => {}
        }
    }
    power
}

pub fn temperature() -> Option<i32> {
    let cpu = entries("/sys/class/hwmon")
        .find(|p| matches!(read(p.join("name")).as_deref(), Some("k10temp" | "coretemp")))?;
    read(cpu.join("temp1_input"))?.parse::<i32>().ok().map(|milli| milli / 1000)
}

pub fn claude_sessions() -> u32 {
    entries("/proc").filter(|p| read(p.join("comm")).as_deref() == Some("claude")).count() as u32
}
