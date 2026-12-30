//! macOS: `pmset disablesleep` is the only switch that also covers the lid.
//! It needs root, so the first time we ask for the password once and add a rule
//! that allows exactly two commands and nothing else.

use super::undo;
use shutproof_core::{engine::Platform, policy::Power};
use std::{
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const PMSET: &str = "/usr/bin/pmset";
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

fn disable_sleep(on: bool) -> Result<(), String> {
    let value = if on { "1" } else { "0" };
    output("/usr/bin/sudo", &["-n", PMSET, "-a", "disablesleep", value]).map(drop)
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

/// The whole rule: this user may turn this one setting on or off without a password.
fn rule(user: &str) -> Result<String, String> {
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    if user.is_empty() || !user.chars().all(safe) {
        return Err(format!("cannot set up for the user name '{user}'"));
    }
    Ok(format!("{user} ALL=(root) NOPASSWD: {PMSET} -a disablesleep 0, {PMSET} -a disablesleep 1"))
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
            caffeinate: None,
            lid: (None, false),
            power: (None, Power { on_ac: true, percent: None }),
        }
    }

    pub fn needs_setup(&self) -> bool {
        output("/usr/bin/sudo", &["-n", "-l", PMSET, "-a", "disablesleep", "1"]).is_err()
    }

    /// Allows sleep again after a crash or a forced shutdown.
    pub fn restore() -> Result<(), String> {
        if undo::load().is_some() {
            disable_sleep(false)?;
            undo::clear();
        }
        Ok(())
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
            undo::save("disablesleep").map_err(|e| format!("cannot save the sleep setting: {e}"))?;
            disable_sleep(true)?;
            if !self.is_blocking() {
                disable_sleep(false)?;
                undo::clear();
                return Err("This version of macOS did not accept the setting.".into());
            }
        } else {
            disable_sleep(false)?;
            undo::clear();
        }
        self.blocking = block;
        Ok(())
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
    fn rule_allows_two_commands_and_rejects_odd_names() {
        let text = rule("me").unwrap();
        assert_eq!(text.matches(PMSET).count(), 2);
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
