//! Every sentence that depends on state, in one place so it can be tested.

use crate::{
    policy::State,
    snapshot::{LidSession, Snapshot},
};

pub fn headline(state: State) -> &'static str {
    match state {
        State::On => "Safe to close the lid",
        State::Off => "Closing the lid will sleep",
        State::LowBattery => "Paused to save battery",
    }
}

pub fn detail(state: State, limit: u8) -> String {
    match state {
        State::On => "Claude Code and your other apps keep running.".into(),
        State::Off => "Turn this on to keep Claude Code running.".into(),
        State::LowBattery => {
            format!(
                "The battery is low, so closing the lid sleeps. Plug in or charge to {}% to resume.",
                crate::policy::resume_at(limit)
            )
        }
    }
}

pub fn password(skip: bool) -> &'static str {
    if skip { "Anyone who opens the lid can use this laptop" } else { "The screen locks when the lid closes" }
}

pub fn claude(sessions: u32) -> String {
    match sessions {
        0 => "Not running".into(),
        1 => "1 session open".into(),
        n => format!("{n} sessions open"),
    }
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
    fn claude_count_uses_the_right_plural() {
        assert_eq!(claude(0), "Not running");
        assert_eq!(claude(1), "1 session open");
        assert_eq!(claude(3), "3 sessions open");
    }
}
