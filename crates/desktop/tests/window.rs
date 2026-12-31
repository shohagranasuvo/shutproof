//! Renders the real window in every state and clicks through it.
//! Pictures are saved to `target/ui/`.

use egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable};
use shutproof_core::{
    heat::Heat,
    policy::State,
    settings::{Settings, Timer, now},
    snapshot::{Snapshot, example},
};
use shutproof_desktop::{
    ui,
    worker::{Action, View},
};

fn view(state: State) -> View {
    let mut snapshot = Snapshot { state, ..example() };
    snapshot.settings.enabled = state != State::Off;
    if state == State::LowBattery {
        snapshot.battery = Some(12);
    }
    View { snapshot, problem: None, setup_note: None, start_at_login: true }
}

fn hot() -> View {
    let mut v = view(State::On);
    v.snapshot.heat = Heat::Eased;
    v.snapshot.load.temperature = Some(91);
    v.snapshot.load.cpu = Some(97);
    v.snapshot.load.memory_used_mb = 15_100;
    v.snapshot.settings.timer = Some(Timer { minutes: 120, ends: now() + 6121 });
    v
}

fn quiet() -> View {
    View { snapshot: Snapshot::from(Settings { enabled: false, ..Settings::default() }), ..view(State::Off) }
}

struct Page {
    view: View,
    actions: Vec<Action>,
    ready: bool,
}

fn page(view: View, theme: egui::Theme, size: egui::Vec2) -> Harness<'static, Page> {
    let mut harness = Harness::builder().with_size(size).with_pixels_per_point(2.0).wgpu().build_ui_state(
        move |ui, page: &mut Page| {
            if !page.ready {
                ui::install_fonts(ui.ctx());
                ui.ctx().set_theme(theme);
                page.ready = true;
                return;
            }
            page.actions.extend(ui::show(ui, &page.view));
        },
        Page { view, actions: vec![], ready: false },
    );
    harness.run_steps(40);
    harness
}

fn save(harness: &mut Harness<'_, Page>, name: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui");
    std::fs::create_dir_all(&dir).unwrap();
    harness.render().expect("the window renders").save(dir.join(format!("{name}.png"))).unwrap();
}

#[test]
fn renders_every_state() {
    use egui::Theme::{Dark, Light};
    for (name, view, theme) in [
        ("on-light", view(State::On), Light),
        ("on-dark", view(State::On), Dark),
        ("off-light", view(State::Off), Light),
        ("low-battery-dark", view(State::LowBattery), Dark),
        ("hot-dark", hot(), Dark),
        ("quiet-light", quiet(), Light),
        (
            "first-run",
            View {
                setup_note: Some("macOS asks for your password the first time"),
                problem: Some("Your password is needed once to turn this on.".into()),
                ..view(State::Off)
            },
            Light,
        ),
    ] {
        save(&mut page(view, theme, ui::SIZE), name);
    }
    save(&mut page(hot(), Dark, egui::vec2(1536.0, 900.0)), "full-screen");
    save(&mut page(view(State::On), Light, egui::vec2(440.0, 1500.0)), "narrow");
    save(&mut page(view(State::On), Light, egui::vec2(340.0, 420.0)), "small");
}

#[test]
fn every_control_reports_the_right_change() {
    let mut harness = page(view(State::On), egui::Theme::Light, ui::SIZE);
    for (role, label, expected) in [
        (Role::Switch, "Stay Awake with Lid Closed", Action::Enabled(false)),
        (Role::RadioButton, "Timer 2 h", Action::Timer(120)),
        (Role::RadioButton, "No timer", Action::Timer(0)),
        (Role::Switch, "Heat Protection", Action::Cool(false)),
        (Role::Button, "Raise heat limit", Action::HeatLimit(90)),
        (Role::Button, "Lower heat limit", Action::HeatLimit(80)),
        (Role::Switch, "Open without Password", Action::SkipPassword(false)),
        (Role::Button, "Raise battery limit", Action::BatteryLimit(20)),
        (Role::Button, "Lower battery limit", Action::BatteryLimit(10)),
        (Role::Switch, "Start at Login", Action::StartAtLogin(false)),
    ] {
        harness.get_by_role_and_label(role, label).click();
        harness.run_steps(3);
        assert_eq!(std::mem::take(&mut harness.state_mut().actions), [expected], "{label}");
    }
}

#[test]
fn works_with_the_keyboard_alone() {
    let mut harness = page(view(State::Off), egui::Theme::Light, ui::SIZE);
    harness.key_press(egui::Key::Tab);
    harness.run_steps(2);
    harness.key_press(egui::Key::Space);
    harness.run_steps(2);
    assert_eq!(harness.state().actions, [Action::Enabled(true)]);
}

#[test]
fn limits_stop_at_both_ends() {
    for (limit, label) in [
        (5, "Lower battery limit"),
        (50, "Raise battery limit"),
        (70, "Lower heat limit"),
        (95, "Raise heat limit"),
    ] {
        let mut v = view(State::On);
        v.snapshot.settings.battery_limit = limit;
        v.snapshot.settings.heat_limit = limit;
        let mut harness = page(v, egui::Theme::Light, ui::SIZE);
        harness.get_by_label(label).click();
        harness.run_steps(3);
        assert!(harness.state().actions.is_empty(), "{label} at {limit}");
    }
}

#[test]
fn every_ai_tool_and_model_is_named() {
    let harness = page(view(State::On), egui::Theme::Light, ui::SIZE);
    for text in ["Claude Code", "Codex", "Cursor", "Ollama", "3 sessions"] {
        harness.get_by_label(text);
    }
    harness.get_by_label_contains("qwen3:8b");
}
