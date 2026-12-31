//! D-Bus calls to logind (system bus) and GNOME (session bus).

use crate::hardware;
use shutproof_core::{engine::Platform, policy::Power};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use zbus::{Connection, OwnedFd, Variant, block_on};

const DISPLAY: (&str, &str) = ("org.gnome.Mutter.DisplayConfig", "/org/gnome/Mutter/DisplayConfig");
const SESSION: (&str, &str) = ("org.gnome.SessionManager", "/org/gnome/SessionManager");
const PROPS: &str = "org.freedesktop.DBus.Properties";
/// GNOME session-manager flag: do not treat the session as idle.
/// The "suspend" flag (4) is avoided on purpose: with it GNOME locks on lid close.
const INHIBIT_IDLE: u32 = 8;
const POWER_ON: i32 = 0;
const POWER_OFF: i32 = 3;

const SCREENSAVER: (&str, &str) = ("org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver");

/// The new name first; older versions only know the second.
const POWER_PROFILES: [(&str, &str); 2] = [
    ("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles"),
    ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
];

enum IdleLock {
    Gnome(u32),
    Freedesktop(u32),
    Unavailable,
}

pub struct Desktop {
    system: Connection,
    session: Connection,
    notification: u32,
    /// Closing this file descriptor releases the lock.
    sleep_lock: Option<OwnedFd>,
    idle_lock: Option<IdleLock>,
    /// Which service lowered the power for us, and its receipt.
    power_hold: Option<(usize, u32)>,
    started: Instant,
}

impl Desktop {
    pub fn new(session: Connection) -> zbus::Result<Self> {
        let system = block_on(Connection::system())?;
        Ok(Self {
            system,
            session,
            notification: 0,
            sleep_lock: None,
            idle_lock: None,
            power_hold: None,
            started: Instant::now(),
        })
    }

    fn hold_sleep_lock(&mut self, block: bool) -> zbus::Result<()> {
        if !block {
            self.sleep_lock = None;
        } else if self.sleep_lock.is_none() {
            let lock = block_on(async {
                self.system
                    .call_method(
                        Some("org.freedesktop.login1"),
                        "/org/freedesktop/login1",
                        Some("org.freedesktop.login1.Manager"),
                        "Inhibit",
                        &(
                            "sleep:handle-lid-switch",
                            "Shutproof",
                            "Keep working with the lid closed",
                            "block",
                        ),
                    )
                    .await?
                    .body()
                    .deserialize()
            })?;
            self.sleep_lock = Some(lock);
        }
        Ok(())
    }

    fn hold_idle_lock(&mut self, block: bool) -> zbus::Result<()> {
        match (block, self.idle_lock.take()) {
            (true, None) => self.idle_lock = Some(self.inhibit_idle()),
            (false, Some(IdleLock::Gnome(cookie))) => {
                self.session_call(SESSION.0, SESSION.1, "Uninhibit", &(cookie,))?;
            }
            (false, Some(IdleLock::Freedesktop(cookie))) => {
                self.session_call(SCREENSAVER.0, SCREENSAVER.1, "UnInhibit", &(cookie,))?;
            }
            (_, held) => self.idle_lock = held.filter(|_| block),
        }
        Ok(())
    }

    /// GNOME first, then the call other desktops share. Staying awake matters
    /// more than the screen lock, so a desktop with neither only gets a warning.
    fn inhibit_idle(&self) -> IdleLock {
        const REASON: &str = "No screen lock while Shutproof is on";
        let gnome = ("shutproof", 0u32, REASON, INHIBIT_IDLE);
        let cookie = |reply: zbus::Message| reply.body().deserialize::<u32>();
        self.session_call(SESSION.0, SESSION.1, "Inhibit", &gnome)
            .and_then(cookie)
            .map(IdleLock::Gnome)
            .or_else(|_| {
                self.session_call(SCREENSAVER.0, SCREENSAVER.1, "Inhibit", &("shutproof", REASON))
                    .and_then(cookie)
                    .map(IdleLock::Freedesktop)
            })
            .unwrap_or_else(|e| {
                eprintln!("this desktop does not let us stop the idle screen lock: {e}");
                IdleLock::Unavailable
            })
    }

    /// Calls a method on a service whose main interface has the service's name.
    fn session_call<B>(&self, name: &str, path: &str, method: &str, body: &B) -> zbus::Result<zbus::Message>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        block_on(self.session.call_method(Some(name), path, Some(name), method, body))
    }

    fn profiles_call<B>(&self, service: usize, method: &str, body: &B) -> zbus::Result<zbus::Message>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        let (name, path) = POWER_PROFILES[service];
        block_on(self.system.call_method(Some(name), path, Some(name), method, body))
    }

    fn lock_screen(&self) -> zbus::Result<()> {
        self.session_call("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver", "Lock", &())
            .or_else(|_| self.session_call(SCREENSAVER.0, SCREENSAVER.1, "Lock", &()))
            .map(drop)
    }

    fn has_external_monitor(&self) -> bool {
        block_on(async {
            let reply = self
                .session
                .call_method(
                    Some(DISPLAY.0),
                    DISPLAY.1,
                    Some(PROPS),
                    "Get",
                    &(DISPLAY.0, "HasExternalMonitor"),
                )
                .await?;
            let body = reply.body();
            let value: Variant<'_> = body.deserialize()?;
            zbus::Result::Ok(matches!(value, Variant::Bool(true)))
        })
        .unwrap_or(false)
    }

    fn set_screen(&self, on: bool) -> zbus::Result<()> {
        let mode = Variant::from(if on { POWER_ON } else { POWER_OFF });
        block_on(self.session.call_method(
            Some(DISPLAY.0),
            DISPLAY.1,
            Some(PROPS),
            "Set",
            &(DISPLAY.0, "PowerSaveMode", mode),
        ))?;
        Ok(())
    }

    pub fn notify(&mut self, title: &str, text: &str) {
        let hints: HashMap<&str, Variant<'_>> = HashMap::new();
        let actions: Vec<&str> = Vec::new();
        let result = block_on(async {
            self.session
                .call_method(
                    Some("org.freedesktop.Notifications"),
                    "/org/freedesktop/Notifications",
                    Some("org.freedesktop.Notifications"),
                    "Notify",
                    &(
                        "Shutproof",
                        self.notification,
                        "io.github.shohagranasuvo.Shutproof",
                        title,
                        text,
                        actions,
                        hints,
                        4000i32,
                    ),
                )
                .await?
                .body()
                .deserialize::<u32>()
        });
        match result {
            Ok(id) => self.notification = id,
            Err(e) => eprintln!("cannot show notification: {e}"),
        }
    }
}

impl Platform for Desktop {
    type Error = zbus::Error;

    fn power(&mut self) -> Power {
        hardware::power()
    }

    fn lid_closed(&mut self) -> bool {
        hardware::lid_closed()
    }

    fn awake_clock(&self) -> Duration {
        // On Linux this clock stops while the laptop sleeps.
        self.started.elapsed()
    }

    fn block_sleep(&mut self, block: bool) -> zbus::Result<()> {
        self.hold_sleep_lock(block)
    }

    fn block_idle_lock(&mut self, block: bool) -> zbus::Result<()> {
        self.hold_idle_lock(block)
    }

    fn lid_shut(&mut self, lock: bool) {
        if lock {
            self.lock_screen().unwrap_or_else(|e| eprintln!("cannot lock the screen: {e}"));
        }
        // Nobody sees the panel now, so save the power and heat.
        if !self.has_external_monitor() {
            self.set_screen(false).unwrap_or_else(|e| eprintln!("cannot turn the screen off: {e}"));
        }
    }

    fn lid_opened(&mut self) {
        self.set_screen(true).unwrap_or_else(|e| eprintln!("cannot turn the screen on: {e}"));
    }

    /// A hold, not a change: it ends by itself if we crash or if the user picks
    /// another power mode, and then the user's own mode is back.
    fn save_power(&mut self, save: bool) -> zbus::Result<()> {
        if let Some((service, receipt)) = self.power_hold.take()
            && let Err(e) = self.profiles_call(service, "ReleaseProfile", &(receipt,))
        {
            // Happens when the user changed the power mode, which already ended it.
            eprintln!("the power mode was already released: {e}");
        }
        if !save {
            return Ok(());
        }
        let hold = ("power-saver", "The laptop is running hot", "io.github.shohagranasuvo.Shutproof");
        let mut result = Ok(());
        for service in 0..POWER_PROFILES.len() {
            match self
                .profiles_call(service, "HoldProfile", &hold)
                .and_then(|reply| reply.body().deserialize::<u32>())
            {
                Ok(receipt) => {
                    self.power_hold = Some((service, receipt));
                    return Ok(());
                }
                Err(e) => result = Err(e),
            }
        }
        result
    }

    // sleep_now stays empty: logind sees the closed lid and sleeps by itself
    // as soon as our lock is gone.
}
