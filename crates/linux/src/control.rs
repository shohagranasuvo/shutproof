//! State shared by the tray, the D-Bus interface and the main loop.

use crate::hardware;
use shutproof_core::{
    heat::{self, Heat, Load},
    monitor::Monitor,
    policy::{LIMITS, State},
    settings::{self, Settings},
    snapshot::{LidSession, Snapshot},
};
use std::{
    ops::RangeInclusive,
    sync::{Arc, Mutex, MutexGuard, mpsc::Sender},
};

pub enum Wake {
    Changed,
    Quit,
}

pub struct Shared {
    pub settings: Settings,
    pub state: State,
    pub heat: Heat,
    pub last: Option<LidSession>,
}

#[derive(Clone)]
pub struct Control {
    shared: Arc<Mutex<Shared>>,
    /// Apart from `shared`, because a reading can take a moment.
    monitor: Arc<Mutex<Monitor>>,
    wake: Sender<Wake>,
}

impl Control {
    pub fn new(settings: Settings, wake: Sender<Wake>) -> Self {
        let shared = Shared { settings, state: State::Off, heat: Heat::Normal, last: None };
        Self { shared: Arc::new(Mutex::new(shared)), monitor: Arc::default(), wake }
    }

    pub fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn monitor(&self) -> MutexGuard<'_, Monitor> {
        self.monitor.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn load(&self) -> Load {
        self.monitor().load()
    }

    pub fn change(&self, edit: impl FnOnce(&mut Settings)) -> Settings {
        let settings = {
            let mut shared = self.lock();
            edit(&mut shared.settings);
            shared.settings
        };
        self.send(Wake::Changed);
        settings
    }

    pub fn toggle(&self) -> bool {
        self.change(|s| s.set_enabled(!s.enabled)).enabled
    }

    pub fn quit(&self) {
        self.send(Wake::Quit);
    }

    fn send(&self, wake: Wake) {
        // Fails only when the main loop has already ended.
        let _ = self.wake.send(wake);
    }
}

#[zbus::interface(name = "io.github.shohagranasuvo.shutproof.Control1")]
impl Control {
    #[zbus(name = "Toggle")]
    fn dbus_toggle(&self) -> bool {
        self.toggle()
    }

    fn set_enabled(&self, on: bool) {
        self.change(|s| s.set_enabled(on));
    }

    fn set_skip_password(&self, on: bool) {
        self.change(|s| s.skip_password = on);
    }

    /// Stay awake for this many minutes; zero means without an end.
    fn set_timer(&self, minutes: u32) {
        self.change(|s| s.set_timer(minutes, settings::now()));
    }

    fn set_cool(&self, on: bool) {
        self.change(|s| s.cool = on);
    }

    fn set_battery_limit(&self, percent: u8) -> zbus::fdo::Result<()> {
        check("battery limit", percent, &LIMITS)?;
        self.change(|s| s.battery_limit = percent);
        Ok(())
    }

    fn set_heat_limit(&self, celsius: u8) -> zbus::fdo::Result<()> {
        check("heat limit", celsius, &heat::LIMITS)?;
        self.change(|s| s.heat_limit = celsius);
        Ok(())
    }

    fn snapshot(&self) -> String {
        let power = hardware::power();
        let (load, ai) = {
            let mut monitor = self.monitor();
            (monitor.load(), monitor.ai())
        };
        let shared = self.lock();
        Snapshot {
            settings: shared.settings,
            state: shared.state,
            heat: shared.heat,
            load,
            battery: power.percent,
            on_ac: power.on_ac,
            ai,
            last: shared.last,
        }
        .render()
    }
}

fn check(what: &str, value: u8, allowed: &RangeInclusive<u8>) -> zbus::fdo::Result<()> {
    if allowed.contains(&value) {
        return Ok(());
    }
    let text = format!("{what} must be {} to {}", allowed.start(), allowed.end());
    Err(zbus::fdo::Error::InvalidArgs(text))
}
