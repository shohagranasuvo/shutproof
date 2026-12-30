//! Renders the real window in every state and clicks through it.
//! Pictures are saved to `target/ui/`.

use egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable};
use shutproof_core::{
    policy::State,
    snapshot::{LidSession, Snapshot},
};
use shutproof_desktop::{
    ui,
    worker::{Action, View},
};

fn view(state: State) -> View {
    View {
        snapshot: Snapshot {
            enabled: state != State::Off,
            state,
            battery: Some(if state == State::LowBattery { 12 } else { 74 }),
            on_ac: false,
            temperature: None,
            claude_sessions: 3,
            lid_closed: false,
            battery_limit: 15,
            skip_password: true,
            last: Some(LidSession { seconds: 2520, slept: 0, battery_from: 79, battery_to: 71 }),
        },
        problem: None,
        setup_note: None,
        start_at_login: true,
    }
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
    save(&mut page(view(State::On), Light, egui::vec2(340.0, 420.0)), "small");
}

#[test]
fn every_control_reports_the_right_change() {
    let mut harness = page(view(State::On), egui::Theme::Light, ui::SIZE);
    for (role, label, expected) in [
        (Role::Switch, "Stay Awake with Lid Closed", Action::Enabled(false)),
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
fn battery_limit_stops_at_both_ends() {
    for (limit, label) in [(5, "Lower battery limit"), (50, "Raise battery limit")] {
        let mut v = view(State::On);
        v.snapshot.battery_limit = limit;
        let mut harness = page(v, egui::Theme::Light, ui::SIZE);
        harness.get_by_label(label).click();
        harness.run_steps(3);
        assert!(harness.state().actions.is_empty(), "{label} at {limit}");
    }
}
