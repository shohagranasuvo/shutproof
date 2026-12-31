//! Decides when to lower the power, from temperature, processor and graphics use.
//! It never asks to pause or stop an app.

use std::{ops::RangeInclusive, time::Duration};

pub const DEFAULT_LIMIT: u8 = 85;
pub const LIMITS: RangeInclusive<u8> = 70..=95;

/// How hard the laptop is working. Anything the system does not tell us is `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Load {
    /// The hottest of processor and graphics, in °C.
    pub temperature: Option<i32>,
    /// Percent of the whole processor.
    pub cpu: Option<u8>,
    /// Percent of the busiest graphics chip.
    pub gpu: Option<u8>,
    pub memory_used_mb: u64,
    pub memory_total_mb: u64,
}

impl Load {
    fn busy(&self) -> u8 {
        self.cpu.max(self.gpu).unwrap_or(0)
    }

    pub fn memory_percent(&self) -> u8 {
        (self.memory_used_mb * 100).checked_div(self.memory_total_mb).unwrap_or(0).min(100) as u8
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Heat {
    #[default]
    Normal,
    /// The power is lowered so the laptop can cool down.
    Eased,
    /// It is hot, but this system does not let us lower the power.
    Stuck,
}

/// Turns noisy readings into a calm yes or no. `now` is any clock that only moves forward.
#[derive(Debug, Default)]
pub struct Guard {
    eased: bool,
    /// Since when the readings have asked for the other answer.
    since: Option<Duration>,
}

impl Guard {
    pub fn next(&mut self, load: &Load, limit: u8, now: Duration) -> bool {
        let (limit, busy) = (i32::from(limit), load.busy());
        let (change, patience) = if self.eased {
            // Hard work would heat it up again at once, so wait until that is over too.
            let calm = match load.temperature {
                Some(t) => t <= limit - 15 && busy < 70,
                None => busy < 50,
            };
            (calm, 60)
        } else {
            match load.temperature {
                Some(t) if t >= limit => (true, 10),
                // Getting warm under full load: act before it reaches the limit.
                Some(t) => (t >= limit - 8 && busy >= 90, 60),
                None => (busy >= 95, 300),
            }
        };
        if !change {
            self.since = None;
        } else if now.saturating_sub(*self.since.get_or_insert(now)) >= Duration::from_secs(patience) {
            self.eased = !self.eased;
            self.since = None;
        }
        self.eased
    }
}

/// Says once when memory is nearly full, before the system starts to close apps.
#[derive(Debug, Default)]
pub struct MemoryWatch {
    warned: bool,
    since: Option<Duration>,
}

pub const MEMORY_FULL: u8 = 92;

impl MemoryWatch {
    pub fn should_warn(&mut self, percent: u8, now: Duration) -> bool {
        if percent < MEMORY_FULL {
            self.since = None;
            self.warned &= percent >= MEMORY_FULL - 7;
            return false;
        }
        let long = now.saturating_sub(*self.since.get_or_insert(now)) >= Duration::from_secs(10);
        long && !std::mem::replace(&mut self.warned, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(temperature: impl Into<Option<i32>>, cpu: u8, gpu: u8) -> Load {
        Load { temperature: temperature.into(), cpu: Some(cpu), gpu: Some(gpu), ..Load::default() }
    }

    /// Feeds the same reading once a second and returns when the answer changed.
    fn seconds_until(guard: &mut Guard, wanted: bool, load: Load, from: u64) -> Option<u64> {
        (0..1000).find(|s| guard.next(&load, 85, Duration::from_secs(from + s)) == wanted)
    }

    #[test]
    fn too_hot_lowers_the_power_quickly() {
        assert_eq!(seconds_until(&mut Guard::default(), true, load(85, 20, 0), 0), Some(10));
    }

    #[test]
    fn heavy_work_while_warm_acts_before_the_limit() {
        assert_eq!(seconds_until(&mut Guard::default(), true, load(78, 95, 0), 0), Some(60));
        assert_eq!(seconds_until(&mut Guard::default(), true, load(78, 10, 95), 0), Some(60));
        assert_eq!(seconds_until(&mut Guard::default(), true, load(78, 50, 50), 0), None);
        assert_eq!(seconds_until(&mut Guard::default(), true, load(60, 100, 100), 0), None);
    }

    #[test]
    fn without_a_sensor_only_long_full_load_counts() {
        assert_eq!(seconds_until(&mut Guard::default(), true, load(None, 100, 0), 0), Some(300));
        assert_eq!(seconds_until(&mut Guard::default(), true, load(None, 80, 0), 0), None);
        assert_eq!(seconds_until(&mut Guard::default(), true, Load::default(), 0), None);
    }

    #[test]
    fn a_short_spike_changes_nothing() {
        let mut g = Guard::default();
        for s in 0..200 {
            let t = if s % 9 == 0 { 60 } else { 95 };
            assert!(!g.next(&load(t, 100, 0), 85, Duration::from_secs(s)));
        }
    }

    #[test]
    fn stays_lowered_until_cool_and_calm() {
        let mut g = Guard::default();
        seconds_until(&mut g, true, load(90, 100, 0), 0);
        assert_eq!(seconds_until(&mut g, false, load(75, 10, 0), 100), None, "not cool yet");
        assert_eq!(seconds_until(&mut g, false, load(60, 100, 0), 2000), None, "still working hard");
        assert_eq!(seconds_until(&mut g, false, load(60, 20, 0), 4000), Some(60));
    }

    #[test]
    fn memory_warns_once_until_it_recovers() {
        let mut m = MemoryWatch::default();
        let mut warnings = |percent, from: u64| {
            (from..from + 100).filter(|s| m.should_warn(percent, Duration::from_secs(*s))).count()
        };
        assert_eq!(warnings(95, 0), 1);
        assert_eq!(warnings(88, 100), 0);
        assert_eq!(warnings(95, 200), 0, "it never really recovered");
        assert_eq!(warnings(60, 300), 0);
        assert_eq!(warnings(95, 400), 1);
    }

    #[test]
    fn memory_percent_survives_missing_numbers() {
        assert_eq!(Load::default().memory_percent(), 0);
        assert_eq!(Load { memory_used_mb: 7, memory_total_mb: 14, ..Load::default() }.memory_percent(), 50);
    }
}
