//! The loop body that runs twice a second on every system.

use crate::{
    heat::{Guard, Heat, Load},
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
    /// Lower the power so the laptop cools down, or put it back. Apps keep running.
    fn save_power(&mut self, save: bool) -> Result<(), Self::Error>;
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
    guard: Guard,
    heat: Heat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub state: State,
    pub previous: State,
    pub heat: Heat,
    /// Set once, when a stretch with the lid closed ends.
    pub finished: Option<LidSession>,
}

impl<P: Platform> Engine<P> {
    pub fn new(platform: P) -> Self {
        Self { platform, state: State::Off, stretch: None, guard: Guard::default(), heat: Heat::Normal }
    }

    /// `now` is any clock that only moves forward.
    pub fn step(&mut self, settings: &Settings, load: &Load, now: Duration) -> Result<Step, P::Error> {
        let previous = self.state;
        let power = self.platform.power();
        let state = policy::next_state(settings.enabled, power, settings.battery_limit, previous);
        let on = state == State::On;
        self.platform.block_sleep(on)?;
        self.platform.block_idle_lock(on && settings.skip_password)?;
        self.state = state;
        self.watch_heat(on && settings.cool, load, settings.heat_limit, now);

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
        Ok(Step { state, previous, heat: self.heat, finished })
    }

    /// Never fails the whole step: staying awake matters more than staying cool.
    fn watch_heat(&mut self, watch: bool, load: &Load, limit: u8, now: Duration) {
        let hot = if watch {
            self.guard.next(load, limit, now)
        } else {
            self.guard = Guard::default();
            false
        };
        // Only act when the answer changes, so a system that refuses is asked once.
        if hot != (self.heat != Heat::Normal) {
            self.heat = match (self.platform.save_power(hot), hot) {
                (Ok(()), true) => Heat::Eased,
                (Ok(()), false) => Heat::Normal,
                (Err(e), _) => {
                    eprintln!("cannot change the power: {e}");
                    if hot { Heat::Stuck } else { Heat::Normal }
                }
            };
        }
    }

    /// Puts everything back the way it was.
    pub fn stop(&mut self) -> Result<(), P::Error> {
        if self.stretch.take().is_some() {
            self.platform.lid_opened();
        }
        self.state = State::Off;
        self.watch_heat(false, &Load::default(), 0, Duration::ZERO);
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
        no_power_control: bool,
        saving_power: bool,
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
        fn save_power(&mut self, save: bool) -> Result<(), String> {
            self.log.push(if save { "save power" } else { "full power" });
            if self.no_power_control {
                return Err("not supported".into());
            }
            self.saving_power = save;
            Ok(())
        }
    }

    fn engine(percent: u8) -> (Engine<Fake>, Settings) {
        (Engine::new(Fake { percent, ..Fake::default() }), Settings::default())
    }

    #[test]
    fn normal_day_shut_and_open() {
        let (mut e, s) = engine(80);
        assert_eq!(e.step(&s, &Load::default(), Duration::ZERO).unwrap().state, State::On);
        assert!(e.platform.sleep_blocked && e.platform.idle_blocked);
        e.platform.closed = true;
        for _ in 0..5 {
            assert_eq!(e.step(&s, &Load::default(), Duration::ZERO).unwrap().finished, None);
        }
        e.platform.closed = false;
        e.platform.percent = 71;
        let done =
            e.step(&s, &Load::default(), Duration::ZERO).unwrap().finished.expect("a finished stretch");
        assert_eq!((done.battery_from, done.battery_to), (80, 71));
        assert_eq!(e.step(&s, &Load::default(), Duration::ZERO).unwrap().finished, None);
        assert_eq!(e.platform.log, ["shut", "opened"]);
    }

    #[test]
    fn low_battery_with_the_lid_shut_sleeps_once() {
        let (mut e, s) = engine(16);
        e.platform.closed = true;
        e.step(&s, &Load::default(), Duration::ZERO).unwrap();
        e.platform.percent = 15;
        for _ in 0..5 {
            assert_eq!(e.step(&s, &Load::default(), Duration::ZERO).unwrap().state, State::LowBattery);
        }
        assert!(!e.platform.sleep_blocked && !e.platform.idle_blocked);
        assert_eq!(e.platform.log, ["shut", "opened", "sleep"]);
    }

    #[test]
    fn low_battery_with_the_lid_open_does_not_sleep() {
        let (mut e, s) = engine(10);
        assert_eq!(e.step(&s, &Load::default(), Duration::ZERO).unwrap().state, State::LowBattery);
        assert!(e.platform.log.is_empty());
    }

    #[test]
    fn keeping_the_password_locks_on_shut() {
        let (mut e, mut s) = engine(80);
        s.skip_password = false;
        e.platform.closed = true;
        e.step(&s, &Load::default(), Duration::ZERO).unwrap();
        assert!(e.platform.sleep_blocked && !e.platform.idle_blocked);
        assert_eq!(e.platform.log, ["shut+lock"]);
    }

    #[test]
    fn turning_off_and_stopping_release_everything() {
        let (mut e, mut s) = engine(80);
        e.step(&s, &Load::default(), Duration::ZERO).unwrap();
        s.enabled = false;
        assert_eq!(e.step(&s, &Load::default(), Duration::ZERO).unwrap().state, State::Off);
        assert!(!e.platform.sleep_blocked && !e.platform.idle_blocked);
        s.enabled = true;
        e.platform.closed = true;
        e.step(&s, &Load::default(), Duration::ZERO).unwrap();
        e.stop().unwrap();
        assert!(!e.platform.sleep_blocked && !e.platform.idle_blocked);
        assert_eq!(e.platform.log, ["shut", "opened"]);
    }

    #[test]
    fn never_claims_to_be_on_when_the_system_refuses() {
        let (mut e, s) = engine(80);
        e.platform.fail = true;
        assert!(e.step(&s, &Load::default(), Duration::ZERO).is_err());
        assert_eq!(e.state, State::Off);
        e.platform.fail = false;
        assert_eq!(e.step(&s, &Load::default(), Duration::ZERO).unwrap().state, State::On);
    }

    /// Two minutes at this temperature, starting at minute `from`.
    fn run_at(e: &mut Engine<Fake>, s: &Settings, temperature: i32, from: u64) -> Heat {
        let load = Load { temperature: Some(temperature), cpu: Some(30), ..Load::default() };
        (0..120).map(|t| e.step(s, &load, Duration::from_secs(from * 60 + t)).unwrap().heat).last().unwrap()
    }

    #[test]
    fn heat_lowers_the_power_and_never_the_protection() {
        let (mut e, s) = engine(80);
        e.platform.closed = true;
        assert_eq!(run_at(&mut e, &s, 60, 0), Heat::Normal);
        assert_eq!(run_at(&mut e, &s, 99, 2), Heat::Eased);
        assert!(e.platform.saving_power && e.platform.sleep_blocked);
        assert_eq!(e.state, State::On, "apps are never paused because of heat");
        assert_eq!(run_at(&mut e, &s, 60, 4), Heat::Normal);
        assert!(!e.platform.saving_power);
        assert_eq!(e.platform.log, ["shut", "save power", "full power"]);
    }

    #[test]
    fn turning_off_or_stopping_gives_the_power_back() {
        let (mut e, mut s) = engine(80);
        run_at(&mut e, &s, 99, 0);
        s.cool = false;
        assert_eq!(run_at(&mut e, &s, 99, 2), Heat::Normal);
        assert!(!e.platform.saving_power);
        s.cool = true;
        run_at(&mut e, &s, 99, 4);
        assert!(e.platform.saving_power);
        e.stop().unwrap();
        assert!(!e.platform.saving_power);
    }

    #[test]
    fn says_so_when_the_power_cannot_be_lowered() {
        let (mut e, s) = engine(80);
        e.platform.no_power_control = true;
        assert_eq!(run_at(&mut e, &s, 99, 0), Heat::Stuck);
        assert_eq!(e.state, State::On);
        assert_eq!(e.platform.log, ["save power"], "asked once, not twice a second");
    }
}
