//! The window. It mirrors the Linux one: status, main switch, timer and AI tools on
//! one side, the laptop and the options on the other.

use crate::worker::{Action, View};
use egui::{
    Align, Color32, CornerRadius, FontFamily, FontId, Id, Layout, Pos2, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2, WidgetInfo, accesskit::Role, pos2, vec2,
};
use shutproof_core::{
    heat::{self, Heat, MEMORY_FULL},
    policy::{self, State},
    settings::{self, TIMERS},
    snapshot::Snapshot,
    text,
};
use std::{ops::RangeInclusive, sync::Arc};

/// The size when it does not fill the screen.
pub const SIZE: Vec2 = vec2(1120.0, 800.0);
/// Below this width the two columns become one.
const TWO_COLUMNS: f32 = 820.0;
const WIDEST: f32 = 1200.0;
const WIDEST_COLUMN: f32 = 480.0;
const EDGE: f32 = 20.0;
const GAP: f32 = 30.0;
const LIMIT_STEP: u8 = 5;

struct Palette {
    window: Color32,
    card: Color32,
    line: Color32,
    text: Color32,
    dim: Color32,
    /// For drawings on the window background.
    accent: Color32,
    /// For filled controls with white on top.
    fill: Color32,
    track: Color32,
    button: Color32,
    warn: Color32,
    /// A bar that is too high.
    hot: Color32,
}

const LIGHT: Palette = Palette {
    window: Color32::from_rgb(250, 250, 251),
    card: Color32::WHITE,
    line: Color32::from_rgb(228, 228, 231),
    text: Color32::from_rgb(46, 46, 50),
    dim: Color32::from_rgb(103, 103, 110),
    accent: Color32::from_rgb(4, 97, 190),
    fill: Color32::from_rgb(28, 113, 216),
    track: Color32::from_rgb(142, 142, 150),
    button: Color32::from_rgb(236, 236, 239),
    warn: Color32::from_rgb(170, 70, 0),
    hot: Color32::from_rgb(224, 112, 0),
};

const DARK: Palette = Palette {
    window: Color32::from_rgb(34, 34, 38),
    card: Color32::from_rgb(54, 54, 58),
    line: Color32::from_rgb(72, 72, 77),
    text: Color32::from_rgb(246, 246, 248),
    dim: Color32::from_rgb(178, 178, 186),
    accent: Color32::from_rgb(129, 208, 255),
    fill: Color32::from_rgb(53, 132, 228),
    track: Color32::from_rgb(122, 122, 130),
    button: Color32::from_rgb(76, 76, 82),
    warn: Color32::from_rgb(255, 190, 111),
    hot: Color32::from_rgb(255, 163, 72),
};

fn palette(ui: &Ui) -> &'static Palette {
    if ui.visuals().dark_mode { &DARK } else { &LIGHT }
}

fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

/// Uses the system's own font, so the window looks at home.
pub fn install_fonts(ctx: &egui::Context) {
    let (regular, strong): (&[&str], &[&str]) = if cfg!(windows) {
        (
            &[r"C:\Windows\Fonts\segoeui.ttf"],
            &[r"C:\Windows\Fonts\seguisb.ttf", r"C:\Windows\Fonts\segoeuib.ttf"],
        )
    } else if cfg!(target_os = "macos") {
        (&["/System/Library/Fonts/SFNS.ttf"], &["/System/Library/Fonts/SFNS.ttf"])
    } else {
        (
            &["/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf"],
            &["/usr/share/fonts/truetype/ubuntu/Ubuntu-B.ttf"],
        )
    };
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: &str, paths: &[&str], weight: f32| {
        let found = paths.iter().find_map(|p| std::fs::read(p).ok());
        found.map(|bytes| {
            let mut data = egui::FontData::from_owned(bytes);
            // Some systems ship one file for every weight; others ignore this.
            data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", weight)]);
            fonts.font_data.insert(name.into(), Arc::new(data));
            name.to_owned()
        })
    };
    let regular = add("system", regular, 400.0);
    let strong = add("system-bold", strong, 700.0);
    let base = fonts.families.entry(FontFamily::Proportional).or_default();
    if let Some(name) = regular {
        base.insert(0, name);
    }
    let mut heavy = base.clone();
    if let Some(name) = strong {
        heavy.insert(0, name);
    }
    fonts.families.insert(bold(), heavy);
    ctx.set_fonts(fonts);
}

/// Draws the whole window and returns what the user changed.
pub fn show(ui: &mut Ui, view: &View) -> Vec<Action> {
    let mut actions = Vec::new();
    let p = palette(ui);
    ui.painter().rect_filled(ui.ctx().content_rect(), 0.0, p.window);
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let full = ui.available_width();
        let two = full >= TWO_COLUMNS;
        let width = (full - 2.0 * EDGE).min(if two { WIDEST } else { WIDEST_COLUMN });
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        ui.add_space(EDGE);
        ui.horizontal_top(|ui| {
            ui.add_space((full - width) / 2.0);
            let column = if two { (width - GAP) / 2.0 } else { width };
            ui.vertical(|ui| {
                ui.set_width(column);
                working(ui, p, view, &mut actions);
                if !two {
                    laptop(ui, p, view, &mut actions);
                }
            });
            if two {
                ui.add_space(GAP - 8.0);
                ui.vertical(|ui| {
                    ui.set_width(column);
                    laptop(ui, p, view, &mut actions);
                });
            }
        });
        ui.add_space(EDGE);
    });
    actions
}

/// The status, the main switch with its timer, and the AI tools.
fn working(ui: &mut Ui, p: &Palette, view: &View, actions: &mut Vec<Action>) {
    let s = &view.snapshot;
    ui.vertical_centered(|ui| {
        picture(ui, p, s.state == State::On);
        ui.add_space(14.0);
        ui.label(RichText::new(text::headline(s.state)).font(FontId::new(24.0, bold())).color(p.text));
        ui.add_space(6.0);
        ui.label(RichText::new(text::detail(s)).size(14.0).color(p.dim));
        if let Some(problem) = &view.problem {
            ui.add_space(8.0);
            ui.label(RichText::new(problem).size(14.0).color(p.warn));
        }
    });
    ui.add_space(20.0);

    card(ui, p, |ui| {
        let on = s.settings.enabled;
        switch_row(ui, p, "Stay Awake with Lid Closed", view.setup_note, on, || {
            actions.push(Action::Enabled(!on));
        });
        line(ui, p);
        if let Some(minutes) = timer(ui, p, s) {
            actions.push(Action::Timer(minutes));
        }
    });

    heading(ui, p, "AI Running Now");
    card(ui, p, |ui| {
        if s.ai.is_empty() {
            row(ui, p, text::NO_AI, Some(text::NO_AI_NOTE), 0.0, |_| {});
        }
        for (i, tool) in s.ai.iter().enumerate() {
            if i > 0 {
                line(ui, p);
            }
            row(ui, p, &tool.name, Some(&text::ai_note(tool)), 90.0, |ui| {
                ui.label(RichText::new(text::ai_value(tool)).size(14.0).color(p.dim));
            });
        }
    });
}

/// Live readings, and the options.
fn laptop(ui: &mut Ui, p: &Palette, view: &View, actions: &mut Vec<Action>) {
    let s = &view.snapshot;
    let (load, set) = (&s.load, &s.settings);
    heading(ui, p, "This Laptop");
    card(ui, p, |ui| {
        let part = |v: Option<u8>| v.map(|v| f32::from(v) / 100.0);
        let hot = load.temperature.is_some_and(|t| t >= i32::from(set.heat_limit)) || s.heat != Heat::Normal;
        // 30 °C is an idle laptop and 100 °C is where chips stop, so that is the scale.
        let share = load.temperature.map(|t| (t - 30) as f32 / 70.0);
        meter(ui, p, "Temperature", None, &text::temperature(load.temperature), share, hot);
        line(ui, p);
        meter(ui, p, "Processor", None, &text::percent(load.cpu), part(load.cpu), false);
        line(ui, p);
        meter(ui, p, "Graphics", None, &text::percent(load.gpu), part(load.gpu), false);
        line(ui, p);
        let used = load.memory_percent();
        let note = text::memory_note(load);
        meter(ui, p, "Memory", Some(&note), &text::memory(load), part(Some(used)), used >= MEMORY_FULL);
        line(ui, p);
        let low = !s.on_ac && s.battery.is_some_and(|b| b <= set.battery_limit);
        let charge = part(s.battery);
        meter(ui, p, "Battery", Some(text::plug(s.on_ac)), &text::percent(s.battery), charge, low);
        line(ui, p);
        row(ui, p, "Last Time", Some(&text::last_session(s.last)), 0.0, |_| {});
    });

    heading(ui, p, "Options");
    card(ui, p, |ui| {
        switch_row(ui, p, "Heat Protection", Some(&text::cooling(s)), set.cool, || {
            actions.push(Action::Cool(!set.cool));
        });
        line(ui, p);
        let note = "Lower the power from this temperature";
        row(ui, p, "Heat Limit", Some(note), 122.0, |ui| {
            if let Some(limit) = stepper(ui, p, "heat limit", set.heat_limit, " °C", &heat::LIMITS) {
                actions.push(Action::HeatLimit(limit));
            }
        });
        line(ui, p);
        let note = text::password(set.skip_password);
        switch_row(ui, p, "Open without Password", Some(note), set.skip_password, || {
            actions.push(Action::SkipPassword(!set.skip_password));
        });
        line(ui, p);
        let note = "Sleep at this level when unplugged";
        row(ui, p, "Battery Limit", Some(note), 122.0, |ui| {
            if let Some(limit) = stepper(ui, p, "battery limit", set.battery_limit, "%", &policy::LIMITS) {
                actions.push(Action::BatteryLimit(limit));
            }
        });
        line(ui, p);
        switch_row(ui, p, "Start at Login", None, view.start_at_login, || {
            actions.push(Action::StartAtLogin(!view.start_at_login));
        });
    });
    ui.add_space(12.0);
    ui.vertical_centered(|ui| ui.label(RichText::new(text::TIP).size(12.5).color(p.dim)));
}

/// "Always, 1 h, 2 h…" in one strip. Returns the minutes of the one that was clicked.
fn timer(ui: &mut Ui, p: &Palette, s: &Snapshot) -> Option<u32> {
    let now = s.settings.timer.map_or(0, |t| t.minutes);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 82.0), Sense::hover());
    let strip = Rect::from_min_size(rect.min + vec2(14.0, 14.0), vec2(rect.width() - 28.0, 32.0));
    ui.painter().rect_filled(strip, 8.0, p.button);
    let each = strip.width() / TIMERS.len() as f32;
    let mut clicked = None;
    for (i, hours) in TIMERS.into_iter().enumerate() {
        let cell = Rect::from_min_size(strip.min + vec2(each * i as f32, 0.0), vec2(each, strip.height()));
        let (label, chosen) = (text::timer_choice(hours), s.settings.enabled && now == hours * 60);
        let response = ui
            .interact(cell, Id::unique(("timer", hours)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let name = if hours == 0 { "No timer".into() } else { format!("Timer {label}") };
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, &name));
        if chosen {
            ui.painter().rect_filled(cell.shrink(2.0), 6.0, p.fill);
        } else if response.hovered() {
            ui.painter().rect_filled(cell.shrink(2.0), 6.0, p.button.lerp_to_gamma(p.dim, 0.25));
        }
        let ink = if chosen { Color32::WHITE } else { p.text };
        ui.painter().text(cell.center(), egui::Align2::CENTER_CENTER, label, FontId::new(13.5, bold()), ink);
        focus_ring(ui, p, &response, cell, 8);
        if response.clicked() {
            clicked = Some(hours * 60);
        }
    }
    let note =
        ui.painter().layout_no_wrap(text::timer(s, settings::now()), FontId::proportional(12.5), p.dim);
    let place = Rect::from_min_size(pos2(strip.left(), strip.bottom() + 8.0), note.size());
    ui.put(place, egui::Label::new(note));
    clicked
}

/// A name, a bar and a value.
fn meter(
    ui: &mut Ui,
    p: &Palette,
    title: &str,
    note: Option<&str>,
    value: &str,
    share: Option<f32>,
    hot: bool,
) {
    row(ui, p, title, note, 176.0, |ui| {
        let (rect, response) = ui.allocate_exact_size(vec2(64.0, 20.0), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{title}: {value}")));
        let place = rect.right_center();
        ui.painter().text(place, egui::Align2::RIGHT_CENTER, value, FontId::proportional(14.0), p.text);
        if let Some(share) = share {
            let (bar, _) = ui.allocate_exact_size(vec2(100.0, 8.0), Sense::hover());
            ui.painter().rect_filled(bar, 4.0, p.button);
            let width = bar.width() * share.clamp(0.0, 1.0);
            if width >= 1.0 {
                let color = if hot { p.hot } else { p.fill };
                ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(width.max(8.0), 8.0)), 4.0, color);
            }
        }
    });
}

fn heading(ui: &mut Ui, p: &Palette, title: &str) {
    if ui.min_rect().height() > 1.0 {
        ui.add_space(18.0);
    }
    ui.label(RichText::new(title).font(FontId::new(14.0, bold())).color(p.text));
    ui.add_space(8.0);
}

fn card(ui: &mut Ui, p: &Palette, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

fn line(ui: &mut Ui, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, p.line);
}

/// Title and optional note on the left; `trailing` points are kept for the right side.
fn row(
    ui: &mut Ui,
    p: &Palette,
    title: &str,
    note: Option<&str>,
    trailing: f32,
    right: impl FnOnce(&mut Ui),
) -> Rect {
    const EDGE: f32 = 14.0;
    const NOTE_GAP: f32 = 2.0;
    let full = ui.available_width();
    let width = full - 2.0 * EDGE - trailing;
    let layout = |text: &str, size: f32, color: Color32| {
        ui.painter().layout(text.to_owned(), FontId::proportional(size), color, width)
    };
    let title = layout(title, 14.5, p.text);
    let note = note.map(|n| layout(n, 12.5, p.dim));
    let text_height = title.size().y + note.as_ref().map_or(0.0, |n| NOTE_GAP + n.size().y);
    let (rect, _) = ui.allocate_exact_size(vec2(full, (text_height + 20.0).max(52.0)), Sense::hover());

    let inner = rect.shrink2(vec2(EDGE, 0.0));
    let mut top = rect.center().y - text_height / 2.0;
    for galley in [Some(title), note].into_iter().flatten() {
        let size = galley.size();
        ui.put(Rect::from_min_size(pos2(inner.left(), top), size), egui::Label::new(galley));
        top += size.y + NOTE_GAP;
    }
    let side = Rect::from_min_max(pos2(inner.right() - trailing, rect.top()), inner.right_bottom());
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(side).layout(Layout::right_to_left(Align::Center)),
        right,
    );
    rect
}

/// The whole row is the switch, so it is easy to hit.
fn switch_row(ui: &mut Ui, p: &Palette, title: &str, note: Option<&str>, on: bool, changed: impl FnOnce()) {
    let mut knob = Rect::NOTHING;
    let rect = row(ui, p, title, note, 60.0, |ui| {
        knob = ui.allocate_exact_size(vec2(46.0, 26.0), Sense::hover()).0;
    });
    let response =
        ui.interact(rect, Id::unique(title), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::selected(Role::Switch, true, on, title));
    let t = ui.ctx().animate_bool_with_easing(response.id, on, egui::emath::easing::cubic_out);
    let painter = ui.painter();
    painter.rect_filled(knob, 13.0, p.track.lerp_to_gamma(p.fill, t));
    let x = egui::lerp(knob.left() + 13.0..=knob.right() - 13.0, t);
    painter.circle_filled(pos2(x, knob.center().y), 10.0, Color32::WHITE);
    focus_ring(ui, p, &response, rect, 12);
    if response.clicked() {
        changed();
    }
}

/// Minus, plus and the value. Steps to the next multiple of five.
fn stepper(
    ui: &mut Ui,
    p: &Palette,
    name: &str,
    value: u8,
    unit: &str,
    range: &RangeInclusive<u8>,
) -> Option<u8> {
    let plus = round_button(ui, p, &format!("Raise {name}"), true, value < *range.end());
    let minus = round_button(ui, p, &format!("Lower {name}"), false, value > *range.start());
    ui.label(RichText::new(format!("{value}{unit}")).size(14.0).color(p.text));
    if plus {
        Some((value / LIMIT_STEP * LIMIT_STEP + LIMIT_STEP).min(*range.end()))
    } else if minus {
        Some(value.div_ceil(LIMIT_STEP).saturating_sub(1).saturating_mul(LIMIT_STEP).max(*range.start()))
    } else {
        None
    }
}

fn round_button(ui: &mut Ui, p: &Palette, name: &str, plus: bool, enabled: bool) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let fill = if response.hovered() && enabled { p.button.lerp_to_gamma(p.dim, 0.25) } else { p.button };
    let ink = Stroke::new(2.0, if enabled { p.text } else { p.track });
    let (c, r) = (rect.center(), 5.0);
    ui.painter().circle_filled(c, 15.0, fill);
    ui.painter().hline(c.x - r..=c.x + r, c.y, ink);
    if plus {
        ui.painter().vline(c.x, c.y - r..=c.y + r, ink);
    }
    focus_ring(ui, p, &response, rect, 15);
    response.clicked()
}

fn focus_ring(ui: &Ui, p: &Palette, response: &Response, rect: Rect, radius: u8) {
    if response.has_focus() {
        let ring = Stroke::new(2.0, p.fill);
        ui.painter().rect_stroke(rect, CornerRadius::same(radius), ring, StrokeKind::Inside);
    }
}

/// A closed laptop: bars when it keeps working, a moon when it sleeps.
fn picture(ui: &mut Ui, p: &Palette, awake: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(200.0, 96.0), Sense::hover());
    let t = ui.ctx().animate_bool_with_time_and_easing(
        Id::unique("picture"),
        awake,
        0.4,
        egui::emath::easing::cubic_out,
    );
    // One leaves before the other arrives, so they never overlap.
    let (bars, asleep) = ((2.0 * t - 1.0).max(0.0), (1.0 - 2.0 * t).max(0.0));
    let painter = ui.painter();
    let mid = rect.center().x;
    for (i, height) in [16.0, 32.0, 44.0, 26.0, 12.0].into_iter().enumerate() {
        let h = height * bars;
        if h >= 8.0 {
            let x = mid + 16.0 * (i as f32 - 2.0);
            let bar =
                Rect::from_min_max(pos2(x - 4.0, rect.top() + 62.0 - h), pos2(x + 4.0, rect.top() + 62.0));
            painter.rect_filled(bar, 4.0, p.accent.gamma_multiply(bars));
        }
    }
    if asleep > 0.0 {
        let color = p.dim.gamma_multiply(0.7 * asleep);
        painter.add(egui::Shape::mesh(moon(pos2(mid + 9.0, rect.top() + 38.0), 20.0, color)));
    }
    let bar = |x: f32, y: f32, h: f32| {
        Rect::from_min_size(pos2(rect.left() + x, rect.top() + y), vec2(200.0 - 2.0 * x, h))
    };
    painter.rect_filled(bar(28.0, 72.0, 6.0), 3.0, p.window.lerp_to_gamma(p.text, 0.5));
    painter.rect_filled(bar(20.0, 81.0, 9.0), 4.5, p.window.lerp_to_gamma(p.text, 0.8));
}

/// A crescent, as a strip between its outer and inner edge.
fn moon(center: Pos2, radius: f32, color: Color32) -> egui::Mesh {
    use std::f32::consts::PI;
    const STEPS: u32 = 48;
    let mut mesh = egui::Mesh::default();
    let tilt = -PI / 5.0;
    let turn =
        |x: f32, y: f32| center + vec2(x * tilt.cos() - y * tilt.sin(), x * tilt.sin() + y * tilt.cos());
    for i in 0..=STEPS {
        // From the top tip, round the left side, to the bottom tip.
        let a = PI * i as f32 / STEPS as f32;
        let (x, y) = (-a.sin() * radius, -a.cos() * radius);
        mesh.colored_vertex(turn(x, y), color);
        mesh.colored_vertex(turn(x * 0.45, y), color);
        if i > 0 {
            let n = 2 * i;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    mesh
}
