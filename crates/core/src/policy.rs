//! Pure decision logic: given what the laptop is doing, what should we hold?

use std::ops::RangeInclusive;

/// On battery at or below the limit we let the laptop sleep.
pub const DEFAULT_LIMIT: u8 = 15;
pub const LIMITS: RangeInclusive<u8> = 5..=50;

/// After a low-battery pause, resume on battery only from this charge up.
pub fn resume_at(limit: u8) -> u8 {
    limit + 5
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Power {
    pub on_ac: bool,
    /// `None` when there is no readable battery.
    pub percent: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Off,
    On,
    /// Switched on, but paused to protect the battery.
    LowBattery,
}

pub fn next_state(enabled: bool, power: Power, limit: u8, previous: State) -> State {
    if !enabled {
        return State::Off;
    }
    let limit = if previous == State::LowBattery { resume_at(limit) - 1 } else { limit };
    match power.percent {
        Some(p) if !power.on_ac && p <= limit => State::LowBattery,
        _ => State::On,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(p: u8) -> Power {
        Power { on_ac: false, percent: Some(p) }
    }

    #[test]
    fn disabled_is_always_off() {
        assert_eq!(next_state(false, battery(80), 15, State::On), State::Off);
        assert_eq!(next_state(false, battery(5), 15, State::LowBattery), State::Off);
    }

    #[test]
    fn pauses_at_the_low_battery_limit() {
        assert_eq!(next_state(true, battery(16), 15, State::On), State::On);
        assert_eq!(next_state(true, battery(15), 15, State::On), State::LowBattery);
    }

    #[test]
    fn does_not_flap_around_the_limit() {
        assert_eq!(next_state(true, battery(16), 15, State::LowBattery), State::LowBattery);
        assert_eq!(next_state(true, battery(19), 15, State::LowBattery), State::LowBattery);
        assert_eq!(next_state(true, battery(20), 15, State::LowBattery), State::On);
    }

    #[test]
    fn respects_a_custom_limit() {
        assert_eq!(next_state(true, battery(40), 40, State::On), State::LowBattery);
        assert_eq!(next_state(true, battery(41), 40, State::On), State::On);
    }

    #[test]
    fn charging_resumes_immediately() {
        let charging = Power { on_ac: true, percent: Some(3) };
        assert_eq!(next_state(true, charging, 15, State::LowBattery), State::On);
    }

    #[test]
    fn unknown_battery_does_not_pause() {
        let unknown = Power { on_ac: false, percent: None };
        assert_eq!(next_state(true, unknown, 15, State::On), State::On);
    }
}
