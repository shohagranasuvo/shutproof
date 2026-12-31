//! Every sentence that depends on state, in one place so it can be tested.

use crate::{
    ai::{Ai, Kind},
    heat::{Heat, Load, MEMORY_FULL},
    policy::{State, resume_at},
    snapshot::{LidSession, Snapshot},
};

pub const TIP: &str = "Keep a running laptop in open air, never in a bag.";

pub fn headline(state: State) -> &'static str {
    match state {
        State::On => "Safe to close the lid",
        State::Off => "Closing the lid will sleep",
        State::LowBattery => "Paused to save battery",
    }
}

pub fn detail(s: &Snapshot) -> String {
    match (s.state, s.heat) {
        (State::Off, _) => "Turn this on to keep your AI tools and apps running.".into(),
        (State::LowBattery, _) => format!(
            "The battery is low, so closing the lid sleeps. Plug in or charge to {}% to resume.",
            resume_at(s.settings.battery_limit)
        ),
        (State::On, Heat::Eased) => {
            "Running hot, so the power is lowered. All your apps keep running.".into()
        }
        (State::On, _) => "Your AI tools and all your apps keep running.".into(),
    }
}

pub fn password(skip: bool) -> &'static str {
    if skip { "Anyone who opens the lid can use this laptop" } else { "The screen locks when the lid closes" }
}

/// The label of a timer choice.
pub fn timer_choice(hours: u32) -> String {
    if hours == 0 { "Always".into() } else { format!("{hours} h") }
}

pub fn timer(s: &Snapshot, now: u64) -> String {
    match s.settings.timer {
        Some(t) => format!("Turns off in {}", duration(t.ends.saturating_sub(now).max(1))),
        None if s.settings.enabled => "Stays on until you turn it off".into(),
        None => "Pick a time to turn it on for that long".into(),
    }
}

pub fn ai_value(a: &Ai) -> String {
    match (a.kind, a.sessions) {
        (Kind::Agent, 1) => "1 session".into(),
        (Kind::Agent, n) => format!("{n} sessions"),
        _ => "Open".into(),
    }
}

pub fn ai_note(a: &Ai) -> String {
    let usage = format!("CPU {}%, memory {}", a.cpu, gigabytes(a.memory_mb));
    match (a.models.is_empty(), a.kind) {
        (false, _) => format!("{}. {usage}", a.models.join(", ")),
        (true, Kind::Local) => format!("No model loaded. {usage}"),
        (true, _) => usage,
    }
}

pub const NO_AI: &str = "No AI tools are running";
pub const NO_AI_NOTE: &str = "Start Claude Code, Codex, Ollama or another one and it shows here";

pub fn gigabytes(mb: u64) -> String {
    if mb < 1000 { format!("{mb} MB") } else { format!("{}.{} GB", mb / 1000, mb % 1000 / 100) }
}

pub fn percent(value: Option<u8>) -> String {
    value.map_or_else(|| "Unknown".into(), |v| format!("{v}%"))
}

pub fn temperature(value: Option<i32>) -> String {
    value.map_or_else(|| "Unknown".into(), |t| format!("{t} °C"))
}

pub fn memory(load: &Load) -> String {
    if load.memory_total_mb == 0 { "Unknown".into() } else { format!("{}%", load.memory_percent()) }
}

pub fn memory_note(load: &Load) -> String {
    let use_of = format!("{} of {}", gigabytes(load.memory_used_mb), gigabytes(load.memory_total_mb));
    if load.memory_percent() >= MEMORY_FULL { format!("Almost full. {use_of}") } else { use_of }
}

/// Under "Heat Protection".
pub fn cooling(s: &Snapshot) -> String {
    match (s.settings.cool, s.heat) {
        (false, _) => "The power is never lowered".into(),
        (true, Heat::Eased) => "Power lowered until it cools down".into(),
        (true, Heat::Stuck) => "Too hot, but this system does not let apps lower the power".into(),
        (true, Heat::Normal) => "Lowers the power when hot. Never pauses your apps".into(),
    }
}

pub fn plug(on_ac: bool) -> &'static str {
    if on_ac { "Plugged in" } else { "On battery" }
}

pub fn battery(s: &Snapshot) -> String {
    match (s.battery, s.on_ac) {
        (Some(p), true) => format!("{p}%, plugged in"),
        (Some(p), false) => format!("{p}%, on battery"),
        (None, true) => "Plugged in".into(),
        (None, false) => "Unknown".into(),
    }
}

pub fn duration(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60, seconds) {
        (0, 0, s) => format!("{s} sec"),
        (0, m, _) => format!("{m} min"),
        (h, 0, _) => format!("{h} h"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}

pub fn last_session(last: Option<LidSession>) -> String {
    let Some(l) = last else { return "Close the lid once and the result shows here".into() };
    let sleep = match l.slept {
        0 => "never slept".into(),
        s => format!("but slept for {}", duration(s)),
    };
    format!(
        "Lid closed for {}, {sleep}. Battery {}% to {}%.",
        duration(l.seconds),
        l.battery_from,
        l.battery_to
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::example;

    #[test]
    fn durations_read_naturally() {
        assert_eq!(duration(9), "9 sec");
        assert_eq!(duration(60), "1 min");
        assert_eq!(duration(3600), "1 h");
        assert_eq!(duration(3600 * 2 + 125), "2 h 2 min");
    }

    #[test]
    fn last_session_is_honest_about_sleep() {
        let ok = LidSession { seconds: 2520, slept: 0, battery_from: 79, battery_to: 71 };
        assert_eq!(last_session(Some(ok)), "Lid closed for 42 min, never slept. Battery 79% to 71%.");
        let bad = LidSession { slept: 600, ..ok };
        assert!(last_session(Some(bad)).contains("but slept for 10 min"));
    }

    #[test]
    fn describes_ai_tools() {
        let s = example();
        assert_eq!(ai_value(&s.ai[0]), "3 sessions");
        assert_eq!(ai_value(&s.ai[1]), "1 session");
        assert_eq!(ai_note(&s.ai[0]), "CPU 9%, memory 1.2 GB");
        assert_eq!(ai_note(&s.ai[3]), "qwen3:8b. CPU 14%, memory 5.2 GB");
        let empty = Ai { models: vec![], ..s.ai[3].clone() };
        assert!(ai_note(&empty).starts_with("No model loaded"));
    }

    #[test]
    fn heat_never_sounds_like_a_pause() {
        let hot = Snapshot { heat: Heat::Eased, ..example() };
        assert!(detail(&hot).contains("keep running"));
        assert_eq!(headline(hot.state), "Safe to close the lid");
    }

    #[test]
    fn timer_counts_down() {
        let mut s = example();
        assert_eq!(timer(&s, 0), "Stays on until you turn it off");
        s.settings.set_timer(120, 1000);
        assert_eq!(timer(&s, 1000 + 1080), "Turns off in 1 h 42 min");
        assert_eq!(timer(&s, 1_000_000), "Turns off in 1 sec");
    }
}
