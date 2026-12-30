//! What the background app reports to the window and the command line.

use crate::policy::State;

/// D-Bus form of [`Snapshot`]. Unknown numbers travel as -1.
pub type Wire = (bool, u8, i32, bool, i32, u32, bool, u8, bool, u64, u64, u8, u8);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub enabled: bool,
    pub state: State,
    pub battery: Option<u8>,
    pub on_ac: bool,
    /// CPU temperature in °C.
    pub temperature: Option<i32>,
    pub claude_sessions: u32,
    pub lid_closed: bool,
    pub battery_limit: u8,
    pub skip_password: bool,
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

impl From<&Snapshot> for Wire {
    fn from(s: &Snapshot) -> Self {
        let last = s.last.unwrap_or(LidSession { seconds: 0, slept: 0, battery_from: 0, battery_to: 0 });
        (
            s.enabled,
            s.state as u8,
            s.battery.map_or(-1, i32::from),
            s.on_ac,
            s.temperature.unwrap_or(-1),
            s.claude_sessions,
            s.lid_closed,
            s.battery_limit,
            s.skip_password,
            last.seconds,
            last.slept,
            last.battery_from,
            last.battery_to,
        )
    }
}

impl From<Wire> for Snapshot {
    fn from(w: Wire) -> Self {
        Self {
            enabled: w.0,
            state: match w.1 {
                1 => State::On,
                2 => State::LowBattery,
                _ => State::Off,
            },
            battery: u8::try_from(w.2).ok(),
            on_ac: w.3,
            temperature: (w.4 >= 0).then_some(w.4),
            claude_sessions: w.5,
            lid_closed: w.6,
            battery_limit: w.7,
            skip_password: w.8,
            last: (w.9 > 0).then_some(LidSession {
                seconds: w.9,
                slept: w.10,
                battery_from: w.11,
                battery_to: w.12,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_the_trip_over_dbus() {
        for state in [State::Off, State::On, State::LowBattery] {
            let full = Snapshot {
                enabled: true,
                state,
                battery: Some(79),
                on_ac: false,
                temperature: Some(47),
                claude_sessions: 3,
                lid_closed: true,
                battery_limit: 15,
                skip_password: true,
                last: Some(LidSession { seconds: 2520, slept: 0, battery_from: 79, battery_to: 71 }),
            };
            assert_eq!(Snapshot::from(Wire::from(&full)), full);
            let sparse = Snapshot { battery: None, temperature: None, last: None, ..full };
            assert_eq!(Snapshot::from(Wire::from(&sparse)), sparse);
        }
    }
}
