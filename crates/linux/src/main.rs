//! Shutproof background app and command line.

mod control;
mod desktop;
mod hardware;
mod names;
mod tray;

use control::{Control, Wake};
use desktop::Desktop;
use ksni::blocking::TrayMethods;
use names::{IFACE, NAME, PATH};
use shutproof_core::{
    engine::Engine,
    policy::State,
    settings::Settings,
    snapshot::{Snapshot, Wire},
    text,
};
use std::{
    error::Error,
    process::{Command, ExitCode},
    sync::mpsc::{RecvTimeoutError, channel},
    time::Duration,
};
use zbus::{Connection, block_on};

const POLL: Duration = Duration::from_millis(500);

const HELP: &str = "\
Shutproof: keep this laptop working with the lid closed

  shutproof on|off|toggle   change the switch
  shutproof status          show what it is doing
  shutproof daemon          run in the foreground (systemd uses this)";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    let command = std::env::args().nth(1).unwrap_or_else(|| "status".into());
    let result = match command.as_str() {
        "daemon" => daemon(),
        "on" => set(true),
        "off" => set(false),
        "toggle" => toggle(),
        "status" => status(),
        "version" | "-V" | "--version" => {
            println!("shutproof {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "help" | "-h" | "--help" => {
            println!("{HELP}");
            Ok(())
        }
        other => Err(format!("unknown command '{other}'\n\n{HELP}").into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("shutproof: {e}");
            ExitCode::FAILURE
        }
    }
}

// ---- command line -------------------------------------------------------

fn call<B>(method: &str, body: &B) -> Result<zbus::Message>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    block_on(async {
        let bus = Connection::session().await?;
        bus.call_method(Some(NAME), PATH, Some(IFACE), method, body).await
    })
    .map_err(|e| format!("not running? start it with: systemctl --user start shutproof\n({e})").into())
}

fn set(on: bool) -> Result<()> {
    call("SetEnabled", &(on,))?;
    println!("{}", if on { "on" } else { "off" });
    Ok(())
}

fn toggle() -> Result<()> {
    let on: bool = call("Toggle", &())?.body().deserialize()?;
    println!("{}", if on { "on" } else { "off" });
    Ok(())
}

fn status() -> Result<()> {
    let wire: Wire = call("Snapshot", &())?.body().deserialize()?;
    let s = Snapshot::from(wire);
    println!("{}. {}", text::headline(s.state), text::detail(s.state, s.battery_limit));
    println!("Claude Code: {}", text::claude(s.claude_sessions));
    println!("Battery: {}", text::battery(&s));
    println!("Last time: {}", text::last_session(s.last));
    Ok(())
}

// ---- background app -----------------------------------------------------

/// Opens the window outside this service, so quitting one leaves the other.
fn open_window() {
    let opened = std::env::current_exe().and_then(|exe| {
        Command::new("systemd-run")
            .args(["--user", "--quiet", "--collect"])
            .arg(exe.with_file_name("shutproof-window"))
            .status()
    });
    match opened {
        Ok(status) if status.success() => {}
        Ok(status) => eprintln!("cannot open the window: {status}"),
        Err(e) => eprintln!("cannot open the window: {e}"),
    }
}

fn daemon() -> Result<()> {
    let (wake, woken) = channel();
    let mut settings = Settings::load();
    let control = Control::new(settings, wake);

    // Without these two flags a second copy would silently take over the first.
    let session = block_on(async {
        zbus::connection::Builder::session()
            .allow_name_replacements(false)
            .replace_existing_names(false)
            .name(NAME)
            .serve_at(PATH, control.clone())
            .build()
            .await
    })
    .map_err(|e| format!("cannot start, it may already be running: {e}"))?;
    let mut engine = Engine::new(Desktop::new(session)?);

    let mut signals =
        signal_hook::iterator::Signals::new([signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT])?;
    let on_signal = control.clone();
    std::thread::spawn(move || {
        if signals.forever().next().is_some() {
            on_signal.quit();
        }
    });

    let tray = tray::Tray { control: control.clone(), state: State::Off }
        .assume_sni_available(true)
        .spawn()
        .inspect_err(|e| eprintln!("no tray icon: {e}"))
        .ok();

    let mut first = true;
    loop {
        let wanted = control.lock().settings;
        if wanted != settings {
            settings = wanted;
            if let Err(e) = settings.save() {
                eprintln!("cannot save settings: {e}");
            }
        }

        // An error here ends the program; systemd starts it again a few seconds later.
        let step = engine.step(&settings)?;
        if first || step.state != step.previous {
            control.lock().state = step.state;
            println!("{}", text::headline(step.state));
            if let Some(tray) = &tray {
                tray.update(|t| t.state = step.state);
            }
            // The switch gives its own feedback; only speak up for automatic changes.
            if !first && (step.state == State::LowBattery || step.previous == State::LowBattery) {
                let detail = text::detail(step.state, settings.battery_limit);
                engine.platform.notify(text::headline(step.state), &detail);
            }
        }
        if step.finished.is_some() {
            println!("{}", text::last_session(step.finished));
            control.lock().last = step.finished;
        }
        first = false;

        match woken.recv_timeout(POLL) {
            Ok(Wake::Quit) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Wake::Changed) | Err(RecvTimeoutError::Timeout) => {}
        }
    }
    engine.stop()?;
    Ok(())
}
