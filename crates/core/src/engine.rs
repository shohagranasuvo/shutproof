//! The loop body that runs twice a second on every system.

use crate::{
    policy::{self, Power, State},
    settings::Settings,
    snapshot::LidSession,
};
use std::time::{Duration, SystemTime};

/// What each operating system has to provide.
pub trait Platform {
    type Error: std::fmt::Display;

    fn power(&mut self) -> Power;
    fn lid_closed(&mut self) -> bool;
    /// Time since some fixed point that does NOT count time spent asleep.
    fn awake_clock(&self) -> Duration;
    /// Stop (or allow again) sleep, including sleep from closing the lid.
    /// Called every time round, so it must be cheap when nothing changes.
    fn block_sleep(&mut self, block: bool) -> Result<(), Self::Error>;
    /// Stop (or allow again) the idle screen lock. Same rule as above.
    fn block_idle_lock(&mut self, block: bool) -> Result<(), Self::Error>;
    /// The lid just closed and we keep working: turn the screen off, and lock
    /// it when `lock` is set.
    fn lid_shut(&mut self, lock: bool);
    /// The lid opened again, or we stopped holding the laptop awake.
    fn lid_opened(&mut self);
    /// Protection ended while the lid is closed, so the laptop should sleep now.
    /// Systems that do this by themselves can leave it empty.
    fn sleep_now(&mut self) {}
}

struct Stretch {
    awake: Duration,
    wall: SystemTime,
    battery: u8,
}

pub struct Engine<P> {
    pub platform: P,
    state: State,
    stretch: Option<Stretch>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub state: State,
    pub previous: State,
    /// Set once, when a stretch with the lid closed ends.
    pub finished: Option<LidSession>,
}

impl<P: Platform> Engine<P> {
    pub fn new(platform: P) -> Self {
        Self { platform, state: State::Off, stretch: None }
    }

    pub fn step(&mut self, settings: &Settings) -> Result<Step, P::Error> {
        let previous = self.state;
        let power = self.platform.power();
        let state = policy::next_state(settings.enabled, power, settings.battery_limit, previous);
        let on = state == State::On;
        self.platform.block_sleep(on)?;
        self.platform.block_idle_lock(on && settings.skip_password)?;
        self.state = state;

        let closed = self.platform.lid_closed();
        let battery = power.percent.unwrap_or(0);
        let mut finished = None;
        if on && closed && self.stretch.is_none() {
            self.stretch =
                Some(Stretch { awake: self.platform.awake_clock(), wall: SystemTime::now(), battery });
            self.platform.lid_shut(!settings.skip_password);
        } else if !(on && closed)
            && let Some(start) = self.stretch.take()
        {
            self.platform.lid_opened();
            finished = Some(self.measure(&start, battery));
            if closed {
                self.platform.sleep_now();
            }
        }
        Ok(Step { state, previous, finished })
    }

    /// Puts everything back the way it was.
    pub fn stop(&mut self) -> Result<(), P::Error> {
        if self.stretch.take().is_some() {
            self.platform.lid_opened();
        }
        self.state = State::Off;
        let idle = self.platform.block_idle_lock(false);
        self.platform.block_sleep(false)?;
        idle
    }

    fn measure(&self, start: &Stretch, battery: u8) -> LidSession {
        let awake = self.platform.awake_clock().saturating_sub(start.awake).as_secs();
        let total = start.wall.elapsed().map_or(awake, |d| d.as_secs()).max(awake);
        // A second or two of difference is rounding and clock adjustment.
        let slept = Some(total - awake).filter(|s| *s > 2).unwrap_or(0);
        LidSession { seconds: total.max(1), slept, battery_from: start.battery, battery_to: battery }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        percent: u8,
        on_ac: bool,
        closed: bool,
        fail: bool,
        sleep_blocked: bool,
        idle_blocked: bool,
        log: Vec<&'static str>,
    }

    impl Platform for Fake {
        type Error = String;
        fn power(&mut self) -> Power {
            Power { on_ac: self.on_ac, percent: Some(self.percent) }
        }
        fn lid_closed(&mut self) -> bool {
            self.closed
        }
        fn awake_clock(&self) -> Duration {
            Duration::ZERO
        }
        fn block_sleep(&mut self, block: bool) -> Result<(), String> {
            if self.fail && block {
                return Err("denied".into());
            }
            self.sleep_blocked = block;
            Ok(())
        }
        fn block_idle_lock(&mut self, block: bool) -> Result<(), String> {
            self.idle_blocked = block;
            Ok(())
        }
        fn lid_shut(&mut self, lock: bool) {
            self.log.push(if lock { "shut+lock" } else { "shut" });
        }
        fn lid_opened(&mut self) {
            self.log.push("opened");
        }
        fn sleep_now(&mut self) {
            self.log.push("sleep");
        }
    }

    fn engine(percent: u8) -> (Engine<Fake>, Settings) {
        (Engine::new(Fake { percent, ..Fake::default() }), Settings::default())
    }

    #[test]
    fn normal_day_shut_and_open() {
        let (mut e, s) = engine(80);
        assert_eq!(e.step(&s).unwrap().state, State::On);
        assert!(e.platform.sleep_blocked && e.platform.idle_blocked);
        e.platform.closed = true;
        for _ in 0..5 {
            assert_eq!(e.step(&s).unwrap().finished, None);
        }
        e.platform.closed = false;
        e.platform.percent = 71;
        let done = e.step(&s).unwrap().finished.expect("a finished stretch");
        assert_eq!((done.battery_from, done.battery_to), (80, 71));
        assert_eq!(e.step(&s).unwrap().finished, None);
        assert_eq!(e.platform.log, ["shut", "opened"]);
    }

    #[test]
    fn low_battery_with_the_lid_shut_sleeps_once() {
        let (mut e, s) = engine(16);
        e.platform.closed = true;
        e.step(&s).unwrap();
        e.platform.percent = 15;
        for _ in 0..5 {
            assert_eq!(e.step(&s).unwrap().state, State::LowBattery);
        }
        assert!(!e.platform.sleep_blocked && !e.platform.idle_blocked);
        assert_eq!(e.platform.log, ["shut", "opened", "sleep"]);
    }

    #[test]
    fn low_battery_with_the_lid_open_does_not_sleep() {
        let (mut e, s) = engine(10);
        assert_eq!(e.step(&s).unwrap().state, State::LowBattery);
        assert!(e.platform.log.is_empty());
    }

    #[test]
    fn keeping_the_password_locks_on_shut() {
        let (mut e, mut s) = engine(80);
        s.skip_password = false;
        e.platform.closed = true;
        e.step(&s).unwrap();
        assert!(e.platform.sleep_blocked && !e.platform.idle_blocked);
        assert_eq!(e.platform.log, ["shut+lock"]);
    }

    #[test]
    fn turning_off_and_stopping_release_everything() {
        let (mut e, mut s) = engine(80);
        e.step(&s).unwrap();
        s.enabled = false;
        assert_eq!(e.step(&s).unwrap().state, State::Off);
        assert!(!e.platform.sleep_blocked && !e.platform.idle_blocked);
        s.enabled = true;
        e.platform.closed = true;
        e.step(&s).unwrap();
        e.stop().unwrap();
        assert!(!e.platform.sleep_blocked && !e.platform.idle_blocked);
        assert_eq!(e.platform.log, ["shut", "opened"]);
    }

    #[test]
    fn never_claims_to_be_on_when_the_system_refuses() {
        let (mut e, s) = engine(80);
        e.platform.fail = true;
        assert!(e.step(&s).is_err());
        assert_eq!(e.state, State::Off);
        e.platform.fail = false;
        assert_eq!(e.step(&s).unwrap().state, State::On);
    }
}
