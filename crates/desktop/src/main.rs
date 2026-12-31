//! Starts the window, the tray icon and the worker.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui;
use shutproof_core::{engine::Platform, settings};
use shutproof_desktop::{
    platform::Native,
    ui,
    worker::{self, Hooks, Worker},
};
use std::{
    fs::File,
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Passed when the system starts us at login: stay in the tray, show no window.
const BACKGROUND: &str = "--background";

/// Is the window on the screen? If not, there is no need to look for AI tools.
static VISIBLE: AtomicBool = AtomicBool::new(false);

struct App {
    worker: Worker,
    quitting: Arc<AtomicBool>,
    /// Hide once at the start: eframe always shows the window after its first frame.
    hide: bool,
    #[cfg(any(windows, target_os = "macos"))]
    tray: Option<tray::Tray>,
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.hide) {
            hide_window(ctx);
        }
        // Closing the window keeps Shutproof working in the tray; Quit really ends it.
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            hide_window(ctx);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
        }
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(tray) = &mut self.tray {
            tray.update(&self.worker.remote.view());
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        for action in ui::show(ui, &self.worker.remote.view()) {
            self.worker.remote.change(action);
            ui.ctx().request_repaint();
        }
    }

    fn on_exit(&mut self) {
        self.worker.stop();
    }
}

/// Started hidden, so the window still has to fill the screen when it first opens.
static FILL_SCREEN: AtomicBool = AtomicBool::new(false);

fn hide_window(ctx: &egui::Context) {
    VISIBLE.store(false, Ordering::SeqCst);
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
}

fn show_window(ctx: &egui::Context) {
    VISIBLE.store(true, Ordering::SeqCst);
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    if FILL_SCREEN.swap(false, Ordering::SeqCst) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

#[cfg(any(windows, target_os = "macos"))]
fn start_at_login(change: Option<bool>) -> Result<bool, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut builder = auto_launch::AutoLaunchBuilder::new();
    builder.set_app_name("Shutproof").set_app_path(&exe.to_string_lossy()).set_args(&[BACKGROUND]);
    // The other way needs a permission prompt to control System Events.
    #[cfg(target_os = "macos")]
    builder.set_macos_launch_mode(auto_launch::MacOSLaunchMode::LaunchAgent);
    // The default would write for all users when run by an administrator.
    #[cfg(windows)]
    builder.set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser);
    let login = builder.build().map_err(|e| e.to_string())?;
    match change {
        Some(true) => login.enable(),
        Some(false) => login.disable(),
        None => Ok(()),
    }
    .map_err(|e| format!("Start at login could not be changed: {e}"))?;
    login.is_enabled().map_err(|e| e.to_string())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn start_at_login(change: Option<bool>) -> Result<bool, String> {
    Ok(change.unwrap_or(false))
}

/// Held while we run, so a second copy can tell. The system frees it if we crash.
fn only_copy() -> Option<File> {
    let dir = settings::folder()?;
    std::fs::create_dir_all(&dir).ok()?;
    let file = File::create(dir.join("lock")).ok()?;
    file.try_lock().is_ok().then_some(file)
}

fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon.png")).unwrap_or_default()
}

/// Turns the block on and off again, asking the system each time. Used by our tests.
fn self_test() -> Result<(), String> {
    let mut native = Native::new();
    println!("power: {:?}", native.power());
    println!("lid closed: {}", native.lid_closed());
    println!("needs setup: {}", native.needs_setup());
    let before = native.is_blocking();
    println!("blocking before: {before}");
    let mut monitor = shutproof_core::monitor::Monitor::default();
    for _ in 0..3 {
        let start = std::time::Instant::now();
        let load = monitor.load();
        let middle = std::time::Instant::now();
        let tools = monitor.ai().len();
        println!("load: {load:?} in {:?}", middle - start);
        println!("AI tools: {tools} in {:?}", middle.elapsed());
        std::thread::sleep(Duration::from_millis(3100));
    }
    for round in 1..=3 {
        native.block_sleep(true)?;
        native.block_idle_lock(true)?;
        let during = native.is_blocking();
        native.block_idle_lock(false)?;
        native.block_sleep(false)?;
        let after = native.is_blocking();
        println!("round {round}: blocking {during}, after release {after}");
        if !during || after != before {
            return Err("the system did not follow".into());
        }
    }
    // Cooling down: some systems do not have it, and then we must say so.
    let speed_before = native.is_saving_power();
    let cooling = native.save_power(true);
    match &cooling {
        Ok(()) if !native.is_saving_power() => return Err("the power was not lowered".into()),
        Ok(()) => println!("lower power: works"),
        Err(e) => println!("lower power: not available ({e})"),
    }
    // A crash: change both, never release, then recover the way the next start does.
    native.block_sleep(true)?;
    Native::restore()?;
    let after = Native::new();
    let recovered = after.is_blocking() == before && after.is_saving_power() == speed_before;
    println!("recovered after a crash: {recovered}");
    if recovered { Ok(()) } else { Err("a crash would leave the setting changed".into()) }
}

fn run(hidden: bool) -> Result<(), String> {
    let Some(_lock) = only_copy() else {
        worker::ask_to_show();
        return Ok(());
    };
    VISIBLE.store(!hidden, Ordering::SeqCst);
    FILL_SCREEN.store(hidden, Ordering::SeqCst);
    let first_run = settings::folder().is_some_and(|d| !d.join("settings").exists());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Shutproof")
            .with_inner_size(ui::SIZE)
            .with_min_inner_size([340.0, 320.0])
            .with_clamp_size_to_monitor_size(true)
            .with_icon(icon())
            .with_maximized(!hidden)
            .with_visible(!hidden),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Shutproof",
        options,
        Box::new(move |cc| {
            ui::install_fonts(&cc.egui_ctx);
            let (changed, show) = (cc.egui_ctx.clone(), cc.egui_ctx.clone());
            let worker = Worker::start(Hooks {
                // `request_repaint` would draw everything twice.
                changed: Box::new(move || changed.request_repaint_after(Duration::from_millis(1))),
                visible: Box::new(|| VISIBLE.load(Ordering::SeqCst)),
                show: Box::new(move || show_window(&show)),
                start_at_login: Box::new(start_at_login),
            });
            if first_run {
                // Without this, a laptop that restarts would quietly lose its protection.
                worker.remote.change(worker::Action::StartAtLogin(true));
            }
            let quitting = Arc::new(AtomicBool::new(false));
            Ok(Box::new(App {
                #[cfg(any(windows, target_os = "macos"))]
                tray: tray::Tray::new(&cc.egui_ctx, &worker.remote, &quitting),
                worker,
                quitting,
                hide: hidden,
            }))
        }),
    )
    .map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let argument = std::env::args().nth(1);
    let result = match argument.as_deref() {
        None => run(false),
        Some(BACKGROUND) => run(true),
        Some("--restore") => Native::restore(),
        Some("--self-test") => self_test(),
        Some("--version") => {
            println!("shutproof {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(other) => Err(format!("unknown option {other}. Use {BACKGROUND}, --restore or --version.")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("shutproof: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod tray {
    use super::*;
    use shutproof_core::{policy::State, text};
    use shutproof_desktop::worker::{Remote, View};
    use tray_icon::{
        Icon, TrayIcon, TrayIconAttributes, TrayIconEvent,
        menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    };

    const SIZE: u32 = 44;

    pub struct Tray {
        icon: TrayIcon,
        awake: CheckMenuItem,
        shown: Option<(bool, State)>,
    }

    /// The same picture as in the window: bars over a closed laptop, or only the laptop.
    fn draw(on: bool) -> Option<Icon> {
        let color = if cfg!(target_os = "macos") {
            [0, 0, 0] // a template: macOS picks the real colour
        } else if on {
            [98, 180, 255]
        } else {
            [160, 160, 168]
        };
        let mut rects = vec![(3, 36, 41, 41), (6, 30, 38, 33)];
        if on {
            rects.extend([
                (6, 18, 10, 27),
                (13, 11, 17, 27),
                (20, 4, 24, 27),
                (27, 13, 31, 27),
                (34, 20, 38, 27),
            ]);
        }
        let mut pixels = vec![0; (SIZE * SIZE * 4) as usize];
        for (left, top, right, bottom) in rects {
            for y in top..bottom {
                for x in left..right {
                    let i = ((y * SIZE + x) * 4) as usize;
                    pixels[i..i + 3].copy_from_slice(&color);
                    pixels[i + 3] = 255;
                }
            }
        }
        Icon::from_rgba(pixels, SIZE, SIZE).ok()
    }

    impl Tray {
        pub fn new(ctx: &egui::Context, remote: &Remote, quitting: &Arc<AtomicBool>) -> Option<Self> {
            Self::build(ctx, remote, quitting).inspect_err(|e| eprintln!("no tray icon: {e}")).ok()
        }

        fn build(
            ctx: &egui::Context,
            remote: &Remote,
            quitting: &Arc<AtomicBool>,
        ) -> Result<Self, Box<dyn std::error::Error>> {
            let awake = CheckMenuItem::new("Stay Awake with Lid Closed", true, false, None);
            let open = MenuItem::new("Open Shutproof", true, None);
            let quit = MenuItem::new("Quit", true, None);
            let menu = Menu::with_items(&[&awake, &PredefinedMenuItem::separator(), &open, &quit])?;
            let look = TrayIconAttributes {
                menu: Some(Box::new(menu)),
                icon: draw(false),
                icon_is_template: cfg!(target_os = "macos"),
                tooltip: Some("Shutproof".into()),
                // On Windows a left click opens the window, as people expect there.
                menu_on_left_click: cfg!(target_os = "macos"),
                ..Default::default()
            };
            let icon = TrayIcon::new(look)?;

            let (awake_id, open_id, quit_id) = (awake.id().clone(), open.id().clone(), quit.id().clone());
            let (menu_ctx, remote, quitting) = (ctx.clone(), remote.clone(), quitting.clone());
            MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
                if event.id == awake_id {
                    remote.toggle();
                    menu_ctx.request_repaint();
                } else if event.id == open_id {
                    show_window(&menu_ctx);
                } else if event.id == quit_id {
                    quitting.store(true, Ordering::SeqCst);
                    menu_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    menu_ctx.request_repaint();
                }
            })));
            if cfg!(windows) {
                let click_ctx = ctx.clone();
                TrayIconEvent::set_event_handler(Some(move |event| {
                    if let TrayIconEvent::Click {
                        button: tray_icon::MouseButton::Left,
                        button_state: tray_icon::MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_window(&click_ctx);
                    }
                }));
            }
            Ok(Self { icon, awake, shown: None })
        }

        pub fn update(&mut self, view: &View) {
            let now = (view.snapshot.settings.enabled, view.snapshot.state);
            // A click flips the check mark by itself, so always set it to the truth.
            self.awake.set_checked(now.0);
            if self.shown == Some(now) {
                return;
            }
            self.shown = Some(now);
            let icon = draw(now.1 == State::On);
            #[cfg(target_os = "macos")]
            let done = self.icon.set_icon_templated(icon);
            #[cfg(windows)]
            let done = self.icon.set_icon(icon);
            let tip = self.icon.set_tooltip(Some(format!("Shutproof: {}", text::headline(now.1))));
            if let Err(e) = done.and(tip) {
                eprintln!("cannot update the tray icon: {e}");
            }
        }
    }
}
