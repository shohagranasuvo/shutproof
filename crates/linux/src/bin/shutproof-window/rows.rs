//! The parts of the window that show live values.

use adw::prelude::*;
use shutproof_core::{
    ai::{Ai, Kind},
    settings::TIMERS,
    snapshot::Snapshot,
    text,
};
use std::cell::RefCell;

/// A name, a bar and a value.
pub struct Meter {
    pub row: adw::ActionRow,
    bar: gtk::ProgressBar,
    value: gtk::Label,
}

impl Meter {
    pub fn new(title: &str, icon: &str) -> Self {
        let bar = gtk::ProgressBar::builder()
            .valign(gtk::Align::Center)
            .css_classes(["meter"])
            // The value next to it already says the same to a screen reader.
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let value = gtk::Label::builder().css_classes(["numeric"]).xalign(1.0).width_chars(6).build();
        let row = adw::ActionRow::builder().title(title).build();
        row.add_prefix(&gtk::Image::from_icon_name(icon));
        row.add_suffix(&bar);
        row.add_suffix(&value);
        Self { row, bar, value }
    }

    pub fn show(&self, value: &str, share: Option<f64>, hot: bool) {
        self.value.set_label(value);
        self.bar.set_visible(share.is_some());
        self.bar.set_fraction(share.unwrap_or(0.0).clamp(0.0, 1.0));
        if hot {
            self.bar.add_css_class("hot");
        } else {
            self.bar.remove_css_class("hot");
        }
    }
}

/// "Always, 1 h, 2 h…" under the main switch.
pub struct TimerRow {
    pub row: adw::PreferencesRow,
    note: gtk::Label,
    buttons: Vec<(u32, gtk::ToggleButton)>,
}

impl TimerRow {
    pub fn new() -> Self {
        let strip = gtk::Box::builder().homogeneous(true).css_classes(["linked"]).build();
        let buttons: Vec<_> = TIMERS
            .iter()
            .map(|hours| {
                let button = gtk::ToggleButton::with_label(&text::timer_choice(*hours));
                strip.append(&button);
                (hours * 60, button)
            })
            .collect();
        let note = gtk::Label::builder().css_classes(["dim-label", "caption"]).xalign(0.0).wrap(true).build();
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        content.append(&strip);
        content.append(&note);
        let row = adw::PreferencesRow::builder()
            .title("Timer")
            .activatable(false)
            .focusable(false)
            .child(&content)
            .build();
        Self { row, note, buttons }
    }

    pub fn connect(&self, chosen: impl Fn(u32) + Clone + 'static) {
        for (minutes, button) in &self.buttons {
            let (minutes, chosen) = (*minutes, chosen.clone());
            button.connect_clicked(move |_| chosen(minutes));
        }
    }

    pub fn show(&self, s: &Snapshot, note: &str) {
        let now = s.settings.timer.map_or(0, |t| t.minutes);
        for (minutes, button) in &self.buttons {
            button.set_active(s.settings.enabled && *minutes == now);
        }
        self.note.set_label(note);
    }
}

/// One row for each AI tool that is running.
pub struct AiList {
    pub group: adw::PreferencesGroup,
    rows: RefCell<Vec<(String, adw::ActionRow, gtk::Label)>>,
    empty: adw::ActionRow,
}

fn plain_row(title: &str, icon: &str) -> adw::ActionRow {
    // Names come from other programs, so they are never read as markup.
    let row = adw::ActionRow::builder().use_markup(false).title(title).build();
    row.add_prefix(&gtk::Image::from_icon_name(icon));
    row
}

impl AiList {
    pub fn new() -> Self {
        let group = adw::PreferencesGroup::builder().title("AI Running Now").build();
        let empty = plain_row(text::NO_AI, "utilities-terminal-symbolic");
        empty.set_subtitle(text::NO_AI_NOTE);
        group.add(&empty);
        Self { group, rows: RefCell::default(), empty }
    }

    pub fn show(&self, tools: &[Ai]) {
        let mut rows = self.rows.borrow_mut();
        if !rows.iter().map(|r| &r.0).eq(tools.iter().map(|t| &t.name)) {
            for (_, row, _) in rows.drain(..) {
                self.group.remove(&row);
            }
            for tool in tools {
                let icon = match tool.kind {
                    Kind::Agent => "utilities-terminal-symbolic",
                    Kind::App => "application-x-executable-symbolic",
                    Kind::Local => "computer-symbolic",
                };
                let row = plain_row(&tool.name, icon);
                let value = gtk::Label::builder().css_classes(["dim-label", "numeric"]).build();
                row.add_suffix(&value);
                self.group.add(&row);
                rows.push((tool.name.clone(), row, value));
            }
        }
        self.empty.set_visible(tools.is_empty());
        for ((_, row, value), tool) in rows.iter().zip(tools) {
            row.set_subtitle(&text::ai_note(tool));
            value.set_label(&text::ai_value(tool));
        }
    }
}
