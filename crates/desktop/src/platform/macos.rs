//! macOS: `pmset disablesleep` is the only switch that also covers the lid.
//! It needs root, so the first time we ask for the password once and add a rule
//! that allows the exact commands in [`ALLOWED`] and nothing else.

use super::undo;
use shutproof_core::{engine::Platform, policy::Power};
use std::{
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const PMSET: &str = "/usr/bin/pmset";
/// Everything we may ever run as root. `-a` is always, `-b` on battery, `-c` plugged in.
const ALLOWED: [&str; 7] = [
    "-a disablesleep 0",
    "-a disablesleep 1",
    "-a lowpowermode 1",
    "-b lowpowermode 0",
    "-b lowpowermode 1",
    "-c lowpowermode 0",
    "-c lowpowermode 1",
];
const RULE_FILE: &str = "/etc/sudoers.d/shutproof";
const LID_EVERY: Duration = Duration::from_secs(1);
const POWER_EVERY: Duration = Duration::from_secs(10);

fn output(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// Runs one of the [`ALLOWED`] commands as root.
fn pmset(command: &str) -> Result<(), String> {
    let mut args = vec!["-n", PMSET];
    args.extend(command.split(' '));
    output("/usr/bin/sudo", &args).map(drop)
}

fn disable_sleep(on: bool) -> Result<(), String> {
    pmset(if on { "-a disablesleep 1" } else { "-a disablesleep 0" })
}

/// Low Power Mode on battery and plugged in, from `pmset -g custom`. Macs without it say nothing.
fn low_power(custom: &str) -> Vec<(char, bool)> {
    let mut source = None;
    let mut found = Vec::new();
    for line in custom.lines() {
        match line.trim() {
            "Battery Power:" => source = Some('b'),
            "AC Power:" => source = Some('c'),
            other => {
                if let (Some(s), Some(value)) = (source, other.strip_prefix("lowpowermode")) {
                    found.push((s, value.trim() == "1"));
                }
            }
        }
    }
    found
}

/// The commands that bring back what [`low_power`] found.
fn put_back(modes: &[(char, bool)]) -> Vec<String> {
    modes.iter().map(|(source, on)| format!("-{source} lowpowermode {}", u8::from(*on))).collect()
}

fn sleep_disabled(pmset: &str) -> bool {
    pmset.lines().filter_map(|l| l.trim().strip_prefix("SleepDisabled")).any(|v| v.trim() == "1")
}

fn parse_power(batt: &str) -> Power {
    let percent = batt.split('%').next().and_then(|before| {
        let digits = before.rsplit(|c: char| !c.is_ascii_digit()).next()?;
        digits.parse().ok()
    });
    Power { on_ac: !batt.contains("'Battery Power'"), percent: percent.filter(|_| batt.contains('%')) }
}

fn parse_lid(ioreg: &str) -> bool {
    ioreg.lines().any(|l| l.contains("\"AppleClamshellState\"") && l.trim_end().ends_with("Yes"))
}

/// The whole rule: this user may run these commands without a password.
fn rule(user: &str) -> Result<String, String> {
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    if user.is_empty() || !user.chars().all(safe) {
        return Err(format!("cannot set up for the user name '{user}'"));
    }
    let commands = ALLOWED.map(|c| format!("{PMSET} {c}")).join(", ");
    Ok(format!("{user} ALL=(root) NOPASSWD: {commands}"))
}

fn setup_script(user: &str) -> Result<String, String> {
    let rule = rule(user)?;
    // visudo checks the rule before it is put in place, so a mistake cannot break sudo.
    Ok(format!(
        "f=$(/usr/bin/mktemp) && /bin/echo '{rule}' > $f && /usr/sbin/visudo -cf $f && \
         /bin/mkdir -p /etc/sudoers.d && /usr/bin/install -m 0440 -o root -g wheel $f {RULE_FILE}; \
         r=$?; /bin/rm -f $f; exit $r"
    ))
}

fn set_up() -> Result<(), String> {
    let shell = setup_script(output("/usr/bin/id", &["-un"])?.trim())?;
    let prompt = "Shutproof needs your password once, to keep this Mac awake with the lid closed.";
    let script =
        format!("do shell script \"{shell}\" with prompt \"{prompt}\" with administrator privileges");
    output("/usr/bin/osascript", &["-e", &script])
        .map(drop)
        .map_err(|_| "Your password is needed once to turn this on.".to_owned())
}

pub struct Native {
    started: Instant,
    blocking: bool,
    /// How to undo Low Power Mode, while we have it on.
    power_undo: Vec<String>,
    caffeinate: Option<Child>,
    lid: (Option<Instant>, bool),
    power: (Option<Instant>, Power),
}

impl Native {
    pub const SETUP_NOTE: Option<&str> = Some("macOS asks for your password the first time");

    pub fn new() -> Self {
        if let Err(e) = Self::restore() {
            eprintln!("cannot restore the sleep setting: {e}");
        }
        Self {
            started: Instant::now(),
            blocking: false,
            power_undo: Vec::new(),
            caffeinate: None,
            lid: (None, false),
            power: (None, Power { on_ac: true, percent: None }),
        }
    }

    pub fn needs_setup(&self) -> bool {
        output("/usr/bin/sudo", &["-n", "-l", PMSET, "-a", "disablesleep", "1"]).is_err()
    }

    /// Puts the settings back after a crash or a forced shutdown.
    pub fn restore() -> Result<(), String> {
        let note = undo::load().unwrap_or_default();
        // The note is a plain file, so only ever run what is on the list.
        let commands = note.lines().filter(|l| ALLOWED.contains(l));
        let results: Vec<_> = commands.map(pmset).collect();
        results.into_iter().collect::<Result<(), _>>()?;
        undo::clear();
        Ok(())
    }

    /// Writes down how to undo everything that we have changed now.
    fn save_note(&self, blocking: bool) -> Result<(), String> {
        let mut note = self.power_undo.clone();
        if blocking {
            note.push("-a disablesleep 0".into());
        }
        if note.is_empty() {
            undo::clear();
            return Ok(());
        }
        undo::save(&note.join("\n")).map_err(|e| format!("cannot save the power settings: {e}"))
    }

    /// Asks macOS itself whether Low Power Mode is on right now.
    pub fn is_saving_power(&self) -> bool {
        output(PMSET, &["-g", "custom"]).is_ok_and(|o| {
            let modes = low_power(&o);
            !modes.is_empty() && modes.iter().all(|(_, on)| *on)
        })
    }

    /// Asks macOS itself whether sleep is switched off right now.
    pub fn is_blocking(&self) -> bool {
        output(PMSET, &["-g"]).is_ok_and(|o| sleep_disabled(&o))
    }
}

impl Default for Native {
    fn default() -> Self {
        Self::new()
    }
}

impl Platform for Native {
    type Error = String;

    fn power(&mut self) -> Power {
        if self.power.0.is_none_or(|t| t.elapsed() >= POWER_EVERY)
            && let Ok(batt) = output(PMSET, &["-g", "batt"])
        {
            self.power = (Some(Instant::now()), parse_power(&batt));
        }
        self.power.1
    }

    fn lid_closed(&mut self) -> bool {
        if self.lid.0.is_none_or(|t| t.elapsed() >= LID_EVERY) {
            let found = output("/usr/sbin/ioreg", &["-r", "-k", "AppleClamshellState", "-d", "1"]);
            self.lid = (Some(Instant::now()), found.is_ok_and(|o| parse_lid(&o)));
        }
        self.lid.1
    }

    fn awake_clock(&self) -> Duration {
        // On macOS this clock stops while the Mac sleeps.
        self.started.elapsed()
    }

    fn block_sleep(&mut self, block: bool) -> Result<(), String> {
        if self.blocking == block {
            return Ok(());
        }
        if block {
            if self.needs_setup() {
                set_up()?;
            }
            self.save_note(true)?;
            disable_sleep(true)?;
            if !self.is_blocking() {
                disable_sleep(false)?;
                self.save_note(false)?;
                return Err("This version of macOS did not accept the setting.".into());
            }
        } else {
            disable_sleep(false)?;
            self.save_note(false)?;
        }
        self.blocking = block;
        Ok(())
    }

    fn save_power(&mut self, save: bool) -> Result<(), String> {
        if !save {
            for command in &self.power_undo {
                pmset(command)?;
            }
            self.power_undo.clear();
            return self.save_note(self.blocking);
        }
        let modes = low_power(&output(PMSET, &["-g", "custom"])?);
        if modes.is_empty() {
            return Err("this Mac has no Low Power Mode".into());
        }
        self.power_undo = put_back(&modes);
        self.save_note(self.blocking)?;
        pmset("-a lowpowermode 1")
    }

    fn block_idle_lock(&mut self, block: bool) -> Result<(), String> {
        if !block {
            if let Some(mut child) = self.caffeinate.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        } else if self.caffeinate.is_none() {
            // -w makes it end with us, even if we are killed.
            let pid = std::process::id().to_string();
            let child = Command::new("/usr/bin/caffeinate").args(["-d", "-i", "-w", &pid]).spawn();
            self.caffeinate = Some(child.map_err(|e| format!("cannot run caffeinate: {e}"))?);
        }
        Ok(())
    }

    fn lid_shut(&mut self, lock: bool) {
        // Turning the display off also locks it, if macOS is set to ask for a password.
        if lock && let Err(e) = output(PMSET, &["displaysleepnow"]) {
            eprintln!("cannot turn the display off: {e}");
        }
    }

    fn lid_opened(&mut self) {}

    fn sleep_now(&mut self) {
        if let Err(e) = output(PMSET, &["sleepnow"]) {
            eprintln!("cannot sleep: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_battery_text() {
        let on_battery = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=123)\t74%; discharging; 3:10 remaining present: true\n";
        assert_eq!(parse_power(on_battery), Power { on_ac: false, percent: Some(74) });
        let charging = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=123)\t100%; charged; 0:00 remaining present: true\n";
        assert_eq!(parse_power(charging), Power { on_ac: true, percent: Some(100) });
        assert_eq!(parse_power("Now drawing from 'AC Power'\n"), Power { on_ac: true, percent: None });
    }

    #[test]
    fn reads_lid_text() {
        assert!(parse_lid("  |   \"AppleClamshellState\" = Yes\n"));
        assert!(!parse_lid("  |   \"AppleClamshellState\" = No\n"));
        assert!(!parse_lid("  |   \"AppleClamshellCausesSleep\" = Yes\n"));
    }

    #[test]
    fn reads_sleep_setting() {
        assert!(sleep_disabled("System-wide power settings:\n SleepDisabled\t\t1\n"));
        assert!(!sleep_disabled("System-wide power settings:\n SleepDisabled\t\t0\n"));
        assert!(!sleep_disabled("Currently in use:\n sleep 1\n"));
    }

    #[test]
    fn reads_low_power_mode_and_knows_how_to_undo_it() {
        let custom = "Battery Power:\n sleep  1\n lowpowermode         1\nAC Power:\n lowpowermode         0\n sleep 1\n";
        let modes = low_power(custom);
        assert_eq!(modes, [('b', true), ('c', false)]);
        let undo = put_back(&modes);
        assert_eq!(undo, ["-b lowpowermode 1", "-c lowpowermode 0"]);
        assert!(undo.iter().all(|c| ALLOWED.contains(&c.as_str())));
        assert!(low_power("AC Power:\n sleep 1\n").is_empty());
    }

    #[test]
    fn rule_allows_only_the_list_and_rejects_odd_names() {
        let text = rule("me").unwrap();
        assert_eq!(text.matches(PMSET).count(), ALLOWED.len());
        assert!(!text.contains('*'));
        for bad in ["", "a b", "x'; rm -rf /", "me\nroot", "%admin", "ALL,me"] {
            assert!(rule(bad).is_err(), "{bad:?}");
        }
    }

    /// Changes this Mac, so it only runs when asked for: `cargo test -- --ignored`.
    #[test]
    #[ignore = "adds and removes a real sudo rule"]
    fn setup_script_installs_a_rule_that_sudo_accepts() {
        let user = output("/usr/bin/id", &["-un"]).unwrap();
        let script = setup_script(user.trim()).unwrap();
        assert!(!script.contains(['"', '\\']), "would break out of the AppleScript text");
        output("/usr/bin/sudo", &["-n", "/bin/sh", "-c", &script]).unwrap();
        let installed = output("/usr/bin/sudo", &["-n", "/bin/cat", RULE_FILE]).unwrap();
        assert_eq!(installed.trim(), rule(user.trim()).unwrap());
        output("/usr/bin/sudo", &["-n", "/usr/sbin/visudo", "-c"]).unwrap();
        output("/usr/bin/sudo", &["-n", "/bin/rm", RULE_FILE]).unwrap();
    }
}
