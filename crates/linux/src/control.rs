//! State shared by the tray, the D-Bus interface and the main loop.

use crate::hardware;
use shutproof_core::{
    policy::{LIMITS, State},
    settings::Settings,
    snapshot::{LidSession, Snapshot, Wire},
};
use std::sync::{Arc, Mutex, MutexGuard, mpsc::Sender};

pub enum Wake {
    Changed,
    Quit,
}

pub struct Shared {
    pub settings: Settings,
    pub state: State,
    pub last: Option<LidSession>,
}

#[derive(Clone)]
pub struct Control {
    shared: Arc<Mutex<Shared>>,
    wake: Sender<Wake>,
}

impl Control {
    pub fn new(settings: Settings, wake: Sender<Wake>) -> Self {
        let shared = Shared { settings, state: State::Off, last: None };
        Self { shared: Arc::new(Mutex::new(shared)), wake }
    }

    pub fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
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
        self.change(|s| s.enabled = !s.enabled).enabled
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
        self.change(|s| s.enabled = on);
    }

    fn set_skip_password(&self, on: bool) {
        self.change(|s| s.skip_password = on);
    }

    fn set_battery_limit(&self, percent: u8) -> zbus::fdo::Result<()> {
        if !LIMITS.contains(&percent) {
            let text = format!("battery limit must be {} to {}", LIMITS.start(), LIMITS.end());
            return Err(zbus::fdo::Error::InvalidArgs(text));
        }
        self.change(|s| s.battery_limit = percent);
        Ok(())
    }

    fn snapshot(&self) -> Wire {
        let power = hardware::power();
        let shared = self.lock();
        Wire::from(&Snapshot {
            enabled: shared.settings.enabled,
            state: shared.state,
            battery: power.percent,
            on_ac: power.on_ac,
            temperature: hardware::temperature(),
            claude_sessions: hardware::claude_sessions(),
            lid_closed: hardware::lid_closed(),
            battery_limit: shared.settings.battery_limit,
            skip_password: shared.settings.skip_password,
            last: shared.last,
        })
    }
}
