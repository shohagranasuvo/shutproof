//! Lets the window be built and looked at on Linux. Changes nothing on the system.

use shutproof_core::{engine::Platform, policy::Power};
use std::time::{Duration, Instant};

pub struct Native {
    started: Instant,
}

impl Native {
    pub const SETUP_NOTE: Option<&str> = None;

    pub fn new() -> Self {
        Self { started: Instant::now() }
    }

    pub fn needs_setup(&self) -> bool {
        false
    }

    pub fn restore() -> Result<(), String> {
        Ok(())
    }

    pub fn is_blocking(&self) -> bool {
        false
    }

    pub fn is_saving_power(&self) -> bool {
        false
    }
}

impl Default for Native {
    fn default() -> Self {
        Self::new()
    }
}

impl Platform for Native {
    type Error = String;

    fn power(&mut self) -> Power {
        Power { on_ac: false, percent: Some(74) }
    }
    fn lid_closed(&mut self) -> bool {
        false
    }
    fn awake_clock(&self) -> Duration {
        self.started.elapsed()
    }
    fn block_sleep(&mut self, _block: bool) -> Result<(), String> {
        Ok(())
    }
    fn block_idle_lock(&mut self, _block: bool) -> Result<(), String> {
        Ok(())
    }
    fn lid_shut(&mut self, _lock: bool) {}
    fn lid_opened(&mut self) {}
    fn save_power(&mut self, _save: bool) -> Result<(), String> {
        Ok(())
    }
}
