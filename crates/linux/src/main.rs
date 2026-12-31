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
    heat::{Heat, MemoryWatch},
    policy::State,
    settings::{self, Settings},
    snapshot::Snapshot,
    text,
};
use std::{
    error::Error,
    process::{Command, ExitCode},
    sync::mpsc::{RecvTimeoutError, channel},
    time::{Duration, Instant},
};
use zbus::{Connection, block_on};

const POLL: Duration = Duration::from_millis(500);

const HELP: &str = "\
Shutproof: keep this laptop working with the lid closed

  shutproof on|off|toggle   change the switch
  shutproof for 2h          stay awake for this long (30m, 2h, 1h30m)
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
        "for" => stay_for(&std::env::args().nth(2).unwrap_or_default()),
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

/// Reads `30m`, `2h` or `1h30m`. A plain number means hours.
fn minutes(text: &str) -> Option<u32> {
    let (hours, rest) = match text.split_once('h') {
        Some((h, rest)) => (h.parse().ok()?, rest),
        None if text.ends_with('m') => (0, text),
        None => (text.parse().ok()?, ""),
    };
    let rest = if rest.is_empty() { 0 } else { rest.strip_suffix('m')?.parse().ok()? };
    let total = u32::checked_mul(hours, 60)?.checked_add(rest)?;
    (1..=7 * 24 * 60).contains(&total).then_some(total)
}

fn stay_for(text: &str) -> Result<()> {
    let minutes = minutes(text).ok_or("say how long, up to 7 days: shutproof for 2h")?;
    call("SetTimer", &(minutes,))?;
    println!("on for {}", text::duration(u64::from(minutes) * 60));
    Ok(())
}

fn status() -> Result<()> {
    let answer: String = call("Snapshot", &())?.body().deserialize()?;
    let s = Snapshot::parse(&answer);
    println!("{}. {}", text::headline(s.state), text::detail(&s));
    println!("Timer: {}", text::timer(&s, settings::now()));
    if s.ai.is_empty() {
        println!("AI tools: {}", text::NO_AI);
    }
    for tool in &s.ai {
        println!("{}: {}. {}", tool.name, text::ai_value(tool), text::ai_note(tool));
    }
    println!("Temperature: {}. {}", text::temperature(s.load.temperature), text::cooling(&s));
    println!("Processor: {}", text::percent(s.load.cpu));
    println!("Graphics: {}", text::percent(s.load.gpu));
    println!("Memory: {}, {}", text::memory(&s.load), text::memory_note(&s.load));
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

    let started = Instant::now();
    let mut memory = MemoryWatch::default();
    let mut heat = Heat::Normal;
    let mut first = true;
    loop {
        if control.lock().settings.timer_ended(settings::now()) {
            println!("the timer ended");
            engine.platform.notify("The timer ended", "Closing the lid will sleep again.");
        }
        let wanted = control.lock().settings;
        if wanted != settings {
            settings = wanted;
            if let Err(e) = settings.save() {
                eprintln!("cannot save settings: {e}");
            }
        }

        let load = control.load();
        // An error here ends the program; systemd starts it again a few seconds later.
        let step = engine.step(&settings, &load, started.elapsed())?;
        {
            let mut shared = control.lock();
            shared.state = step.state;
            shared.heat = step.heat;
        }
        if first || step.state != step.previous {
            println!("{}", text::headline(step.state));
            if let Some(tray) = &tray {
                tray.update(|t| t.state = step.state);
            }
            // The switch gives its own feedback; only speak up for automatic changes.
            if !first && (step.state == State::LowBattery || step.previous == State::LowBattery) {
                let s = Snapshot { state: step.state, ..Snapshot::from(settings) };
                engine.platform.notify(text::headline(step.state), &text::detail(&s));
            }
        }
        if step.heat != heat {
            heat = step.heat;
            println!("heat: {heat:?} at {}", text::temperature(load.temperature));
            if heat != Heat::Normal {
                let s = Snapshot { state: step.state, heat, ..Snapshot::from(settings) };
                engine.platform.notify("Your laptop is running hot", &text::cooling(&s));
            }
        }
        if memory.should_warn(load.memory_percent(), started.elapsed()) {
            println!("memory is almost full: {}", text::memory_note(&load));
            engine.platform.notify(
                "Memory is almost full",
                "Close something you do not need, or the system may close an app for you.",
            );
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

#[cfg(test)]
mod tests {
    use super::minutes;

    #[test]
    fn reads_how_long() {
        for (text, wanted) in [("2h", 120), ("30m", 30), ("1h30m", 90), ("3", 180), ("168h", 10080)] {
            assert_eq!(minutes(text), Some(wanted), "{text}");
        }
        for text in ["", "h", "m", "0", "-1", "2x", "1h30", "169h", "99999999999h"] {
            assert_eq!(minutes(text), None, "{text}");
        }
    }
}
