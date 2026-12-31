//! Runs the engine on its own thread, so the window never waits for the system.

use crate::platform::Native;
use shutproof_core::{
    engine::{Engine, Platform},
    heat::Heat,
    monitor::Monitor,
    policy::State,
    settings::{self, Settings},
    snapshot::Snapshot,
};
use std::{
    fs,
    sync::{
        Arc, Mutex, MutexGuard,
        mpsc::{RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

const POLL: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Enabled(bool),
    /// Stay awake for this many minutes; zero means without an end.
    Timer(u32),
    SkipPassword(bool),
    BatteryLimit(u8),
    Cool(bool),
    HeatLimit(u8),
    StartAtLogin(bool),
}

impl Action {
    fn apply(self, s: &mut Settings) {
        match self {
            Self::Enabled(on) => s.set_enabled(on),
            Self::Timer(minutes) => s.set_timer(minutes, settings::now()),
            Self::SkipPassword(on) => s.skip_password = on,
            Self::BatteryLimit(n) => s.battery_limit = n,
            Self::Cool(on) => s.cool = on,
            Self::HeatLimit(n) => s.heat_limit = n,
            Self::StartAtLogin(_) => {}
        }
    }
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
        action.apply(&mut view.snapshot.settings);
        if let Action::StartAtLogin(on) = action {
            view.start_at_login = on;
        }
        drop(view);
        let _ = self.send.send(Message::Change(action));
    }

    pub fn toggle(&self) {
        let on = !self.lock().snapshot.settings.enabled;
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
    /// Is the window on the screen?
    pub visible: Box<dyn Fn() -> bool + Send>,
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

impl Worker {
    pub fn start(hooks: Hooks) -> Self {
        let (send, receive) = channel();
        let mut settings = Settings::load();
        let view = View {
            snapshot: Snapshot::from(settings),
            problem: None,
            setup_note: None,
            start_at_login: false,
        };
        let remote = Remote { view: Arc::new(Mutex::new(view)), send };
        let shared = remote.clone();
        let thread = std::thread::spawn(move || {
            let mut engine = Engine::new(Native::new());
            let mut monitor = Monitor::default();
            let started = Instant::now();
            let (mut problem, mut last) = (None, None);
            let mut setup = engine.platform.needs_setup();
            if setup {
                // Never open a password prompt that the user did not ask for.
                settings.set_enabled(false);
            }
            let mut login = (hooks.start_at_login)(None).unwrap_or(false);
            loop {
                if settings.timer_ended(settings::now())
                    && let Err(e) = settings.save()
                {
                    problem = Some(format!("Your settings could not be saved: {e}"));
                }
                let load = monitor.load();
                let (state, heat) = match engine.step(&settings, &load, started.elapsed()) {
                    Ok(step) => {
                        last = step.finished.or(last);
                        (step.state, step.heat)
                    }
                    Err(e) => {
                        eprintln!("cannot stay awake: {e}");
                        problem = Some(e);
                        settings.set_enabled(false);
                        if let Err(e) = engine.stop() {
                            eprintln!("cannot release: {e}");
                        }
                        (State::Off, Heat::Normal)
                    }
                };
                if setup && state == State::On {
                    setup = false;
                }
                let power = engine.platform.power();
                let visible = (hooks.visible)();
                let new = View {
                    snapshot: Snapshot {
                        settings,
                        state,
                        heat,
                        load,
                        battery: power.percent,
                        on_ac: power.on_ac,
                        // Listing programs costs some work, so only while someone can see it.
                        ai: if visible { monitor.ai() } else { Vec::new() },
                        last,
                    },
                    problem: problem.clone(),
                    setup_note: Native::SETUP_NOTE.filter(|_| setup),
                    start_at_login: login,
                };
                let old = std::mem::replace(&mut *shared.lock(), new.clone());
                let tray = |v: &View| (v.snapshot.settings.enabled, v.snapshot.state);
                // Drawing costs far more than measuring, so a hidden window only wakes for its tray icon.
                if old != new && (visible || tray(&old) != tray(&new)) {
                    (hooks.changed)();
                }
                if asked_to_show() {
                    (hooks.show)();
                }
                match receive.recv_timeout(POLL) {
                    Ok(Message::Change(action)) => {
                        problem = None;
                        action.apply(&mut settings);
                        if let Action::StartAtLogin(on) = action {
                            match (hooks.start_at_login)(Some(on)) {
                                Ok(now) => login = now,
                                Err(e) => problem = Some(e),
                            }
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
