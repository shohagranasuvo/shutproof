//! Runs the engine on its own thread, so the window never waits for the system.

use crate::{claude::Sessions, platform::Native};
use shutproof_core::{
    engine::{Engine, Platform},
    policy::State,
    settings::{self, Settings},
    snapshot::{LidSession, Snapshot},
};
use std::{
    fs,
    sync::{
        Arc, Mutex, MutexGuard,
        mpsc::{RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::Duration,
};

const POLL: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Enabled(bool),
    SkipPassword(bool),
    BatteryLimit(u8),
    StartAtLogin(bool),
}

/// Everything the window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub snapshot: Snapshot,
    /// Something went wrong, in words for the user.
    pub problem: Option<String>,
    /// Shown under the main switch until the first-time setup is done.
    pub setup_note: Option<&'static str>,
    pub start_at_login: bool,
}

enum Message {
    Change(Action),
    Quit,
}

#[derive(Clone)]
pub struct Remote {
    view: Arc<Mutex<View>>,
    send: Sender<Message>,
}

impl Remote {
    fn lock(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn view(&self) -> View {
        self.lock().clone()
    }

    pub fn change(&self, action: Action) {
        // Show the new value at once; the worker corrects it if it did not work.
        let mut view = self.lock();
        match action {
            Action::Enabled(on) => view.snapshot.enabled = on,
            Action::SkipPassword(on) => view.snapshot.skip_password = on,
            Action::BatteryLimit(n) => view.snapshot.battery_limit = n,
            Action::StartAtLogin(on) => view.start_at_login = on,
        }
        drop(view);
        let _ = self.send.send(Message::Change(action));
    }

    pub fn toggle(&self) {
        let on = !self.lock().snapshot.enabled;
        self.change(Action::Enabled(on));
    }
}

pub struct Worker {
    pub remote: Remote,
    thread: Option<JoinHandle<()>>,
}

/// How the worker reaches the rest of the app.
pub struct Hooks {
    /// The view changed.
    pub changed: Box<dyn Fn() + Send>,
    /// A second copy was started, so bring this one to the front.
    pub show: Box<dyn Fn() + Send>,
    /// Turns starting at login on or off, and says whether it is on now.
    pub start_at_login: Box<dyn Fn(Option<bool>) -> Result<bool, String> + Send>,
}

/// Asks the copy that is already running to show its window.
pub fn ask_to_show() {
    if let Some(dir) = settings::folder() {
        let _ = fs::write(dir.join("show"), "");
    }
}

fn asked_to_show() -> bool {
    settings::folder().is_some_and(|d| fs::remove_file(d.join("show")).is_ok())
}

fn snapshot(
    platform: &mut Native,
    sessions: &mut Sessions,
    settings: &Settings,
    state: State,
    last: Option<LidSession>,
) -> Snapshot {
    let power = platform.power();
    Snapshot {
        enabled: settings.enabled,
        state,
        battery: power.percent,
        on_ac: power.on_ac,
        temperature: None,
        claude_sessions: sessions.count(),
        lid_closed: platform.lid_closed(),
        battery_limit: settings.battery_limit,
        skip_password: settings.skip_password,
        last,
    }
}

impl Worker {
    pub fn start(hooks: Hooks) -> Self {
        let (send, receive) = channel();
        let mut settings = Settings::load();
        let view = View {
            snapshot: Snapshot {
                enabled: settings.enabled,
                state: State::Off,
                battery: None,
                on_ac: true,
                temperature: None,
                claude_sessions: 0,
                lid_closed: false,
                battery_limit: settings.battery_limit,
                skip_password: settings.skip_password,
                last: None,
            },
            problem: None,
            setup_note: None,
            start_at_login: false,
        };
        let remote = Remote { view: Arc::new(Mutex::new(view)), send };
        let shared = remote.clone();
        let thread = std::thread::spawn(move || {
            let mut engine = Engine::new(Native::new());
            let mut sessions = Sessions::default();
            let (mut problem, mut last) = (None, None);
            let mut setup = engine.platform.needs_setup();
            if setup {
                // Never open a password prompt that the user did not ask for.
                settings.enabled = false;
            }
            let mut login = (hooks.start_at_login)(None).unwrap_or(false);
            loop {
                let state = match engine.step(&settings) {
                    Ok(step) => {
                        last = step.finished.or(last);
                        step.state
                    }
                    Err(e) => {
                        eprintln!("cannot stay awake: {e}");
                        problem = Some(e);
                        settings.enabled = false;
                        if let Err(e) = engine.stop() {
                            eprintln!("cannot release: {e}");
                        }
                        State::Off
                    }
                };
                if setup && state == State::On {
                    setup = false;
                }
                let new = View {
                    snapshot: snapshot(&mut engine.platform, &mut sessions, &settings, state, last),
                    problem: problem.clone(),
                    setup_note: Native::SETUP_NOTE.filter(|_| setup),
                    start_at_login: login,
                };
                if *shared.lock() != new {
                    *shared.lock() = new;
                    (hooks.changed)();
                }
                if asked_to_show() {
                    (hooks.show)();
                }
                match receive.recv_timeout(POLL) {
                    Ok(Message::Change(action)) => {
                        problem = None;
                        match action {
                            Action::Enabled(on) => settings.enabled = on,
                            Action::SkipPassword(on) => settings.skip_password = on,
                            Action::BatteryLimit(n) => settings.battery_limit = n,
                            Action::StartAtLogin(on) => match (hooks.start_at_login)(Some(on)) {
                                Ok(now) => login = now,
                                Err(e) => problem = Some(e),
                            },
                        }
                        if let Err(e) = settings.save() {
                            problem = Some(format!("Your settings could not be saved: {e}"));
                        }
                    }
                    Ok(Message::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
            if let Err(e) = engine.stop() {
                eprintln!("cannot restore the system settings: {e}");
            }
        });
        Self { remote, thread: Some(thread) }
    }

    /// Puts every system setting back, and waits until that is done.
    pub fn stop(&mut self) {
        let _ = self.remote.send.send(Message::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
