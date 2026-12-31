//! What the background app reports to the window and the command line.

use crate::{
    ai::{Ai, Kind},
    heat::{Heat, Load},
    policy::State,
    settings::{Settings, Timer},
};
use std::{fmt::Write, str::FromStr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub settings: Settings,
    pub state: State,
    pub heat: Heat,
    pub load: Load,
    pub battery: Option<u8>,
    pub on_ac: bool,
    pub ai: Vec<Ai>,
    pub last: Option<LidSession>,
}

/// One finished stretch with the lid closed while Shutproof was on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LidSession {
    pub seconds: u64,
    /// Seconds of that time the laptop was asleep. Zero means it worked.
    pub slept: u64,
    pub battery_from: u8,
    pub battery_to: u8,
}

/// Before the first reading.
impl From<Settings> for Snapshot {
    fn from(settings: Settings) -> Self {
        Self {
            settings,
            state: State::Off,
            heat: Heat::Normal,
            load: Load::default(),
            battery: None,
            on_ac: true,
            ai: Vec::new(),
            last: None,
        }
    }
}

/// Keeps a name from breaking the format, whatever a program calls itself.
fn clean(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).collect()
}

impl Snapshot {
    /// One `key=value` per line; tabs separate the parts of a value. A window and a
    /// background app of different versions still understand each other.
    pub fn render(&self) -> String {
        let mut out = String::new();
        let s = &self.settings;
        let mut line = |key: &str, parts: &[&dyn std::fmt::Display]| {
            let parts: Vec<_> = parts.iter().map(ToString::to_string).collect();
            let _ = writeln!(out, "{key}={}", parts.join("\t"));
        };
        line("enabled", &[&s.enabled]);
        line("battery_limit", &[&s.battery_limit]);
        line("skip_password", &[&s.skip_password]);
        line("cool", &[&s.cool]);
        line("heat_limit", &[&s.heat_limit]);
        if let Some(t) = s.timer {
            line("timer", &[&t.minutes, &t.ends]);
        }
        line("state", &[&(self.state as u8)]);
        line("heat", &[&(self.heat as u8)]);
        line("memory", &[&self.load.memory_used_mb, &self.load.memory_total_mb]);
        for (key, value) in [
            ("temperature", self.load.temperature),
            ("cpu", self.load.cpu.map(i32::from)),
            ("gpu", self.load.gpu.map(i32::from)),
            ("battery", self.battery.map(i32::from)),
        ] {
            if let Some(v) = value {
                line(key, &[&v]);
            }
        }
        line("on_ac", &[&self.on_ac]);
        if let Some(l) = self.last {
            line("last", &[&l.seconds, &l.slept, &l.battery_from, &l.battery_to]);
        }
        for a in &self.ai {
            let models: String = a.models.iter().map(|m| format!("\t{}", clean(m))).collect();
            let kind = a.kind as u8;
            line(
                "ai",
                &[&format_args!(
                    "{}\t{kind}\t{}\t{}\t{}{models}",
                    clean(&a.name),
                    a.sessions,
                    a.cpu,
                    a.memory_mb
                )],
            );
        }
        out
    }

    pub fn parse(text: &str) -> Self {
        fn get<T: FromStr>(parts: &[&str], i: usize) -> Option<T> {
            parts.get(i)?.parse().ok()
        }
        let mut new = Self::from(Settings::default());
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let v: Vec<&str> = value.split('\t').collect();
            let s = &mut new.settings;
            match key {
                "enabled" => s.enabled = value == "true",
                "skip_password" => s.skip_password = value == "true",
                "cool" => s.cool = value == "true",
                "battery_limit" => s.battery_limit = get(&v, 0).unwrap_or(s.battery_limit),
                "heat_limit" => s.heat_limit = get(&v, 0).unwrap_or(s.heat_limit),
                "timer" => {
                    s.timer = get(&v, 0).zip(get(&v, 1)).map(|(minutes, ends)| Timer { minutes, ends });
                }
                "state" => {
                    new.state = match value {
                        "1" => State::On,
                        "2" => State::LowBattery,
                        _ => State::Off,
                    };
                }
                "heat" => {
                    new.heat = match value {
                        "1" => Heat::Eased,
                        "2" => Heat::Stuck,
                        _ => Heat::Normal,
                    };
                }
                "memory" => {
                    new.load.memory_used_mb = get(&v, 0).unwrap_or(0);
                    new.load.memory_total_mb = get(&v, 1).unwrap_or(0);
                }
                "temperature" => new.load.temperature = get(&v, 0),
                "cpu" => new.load.cpu = get(&v, 0),
                "gpu" => new.load.gpu = get(&v, 0),
                "battery" => new.battery = get(&v, 0),
                "on_ac" => new.on_ac = value == "true",
                "last" => {
                    new.last = (|| {
                        Some(LidSession {
                            seconds: get(&v, 0)?,
                            slept: get(&v, 1)?,
                            battery_from: get(&v, 2)?,
                            battery_to: get(&v, 3)?,
                        })
                    })();
                }
                "ai" => new.ai.extend((|| {
                    Some(Ai {
                        name: (*v.first()?).to_owned(),
                        kind: match *v.get(1)? {
                            "0" => Kind::Agent,
                            "2" => Kind::Local,
                            _ => Kind::App,
                        },
                        sessions: get(&v, 2)?,
                        cpu: get(&v, 3)?,
                        memory_mb: get(&v, 4)?,
                        models: v[5..].iter().map(|m| (*m).to_owned()).collect(),
                    })
                })()),
                _ => {}
            }
        }
        new
    }
}

/// A busy laptop, for tests and pictures.
pub fn example() -> Snapshot {
    let tool = |name: &str, kind, sessions, cpu, memory_mb, models: &[&str]| Ai {
        name: name.into(),
        kind,
        sessions,
        cpu,
        memory_mb,
        models: models.iter().map(|m| (*m).to_owned()).collect(),
    };
    Snapshot {
        settings: Settings::default(),
        state: State::On,
        heat: Heat::Normal,
        load: Load {
            temperature: Some(58),
            cpu: Some(34),
            gpu: Some(12),
            memory_used_mb: 9_800,
            memory_total_mb: 16_000,
        },
        battery: Some(74),
        on_ac: false,
        ai: vec![
            tool("Claude Code", Kind::Agent, 3, 9, 1_240, &[]),
            tool("Codex", Kind::Agent, 1, 4, 310, &[]),
            tool("Cursor", Kind::App, 1, 2, 1_100, &[]),
            tool("Ollama", Kind::Local, 1, 14, 5_200, &["qwen3:8b"]),
        ],
        last: Some(LidSession { seconds: 2520, slept: 0, battery_from: 79, battery_to: 71 }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_the_trip_to_the_window() {
        for state in [State::Off, State::On, State::LowBattery] {
            for heat in [Heat::Normal, Heat::Eased, Heat::Stuck] {
                let mut full = Snapshot { state, heat, ..example() };
                full.settings.timer = Some(Timer { minutes: 60, ends: 123_456 });
                full.settings.skip_password = false;
                assert_eq!(Snapshot::parse(&full.render()), full);
            }
        }
        let sparse = Snapshot { on_ac: false, ..Snapshot::from(Settings::default()) };
        assert_eq!(Snapshot::parse(&sparse.render()), sparse);
    }

    #[test]
    fn strange_names_and_broken_lines_do_no_harm() {
        let mut s = example();
        s.ai[0].models = vec!["evil\nenabled=false\tx".into()];
        let back = Snapshot::parse(&s.render());
        assert!(back.settings.enabled);
        assert_eq!(back.ai.len(), s.ai.len());
        assert_eq!(Snapshot::parse("ai=x\nlast=1\ntimer=\n=\n\u{0}"), Snapshot::from(Settings::default()));
    }
}
