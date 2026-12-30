//! The top-bar icon and its menu.

use crate::control::Control;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};
use shutproof_core::{policy::State, text};

pub struct Tray {
    pub control: Control,
    pub state: State,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "shutproof".into()
    }
    fn title(&self) -> String {
        "Shutproof".into()
    }
    fn icon_name(&self) -> String {
        match self.state {
            State::On => "my-caffeine-on-symbolic",
            State::Off | State::LowBattery => "my-caffeine-off-symbolic",
        }
        .into()
    }
    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        crate::open_window();
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem { label: text::headline(self.state).into(), enabled: false, ..Default::default() }
                .into(),
            CheckmarkItem {
                label: "Stay Awake with Lid Closed".into(),
                checked: self.state != State::Off,
                activate: Box::new(|t: &mut Self, _| {
                    t.control.toggle();
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Open Shutproof".into(),
                activate: Box::new(|_: &mut Self, _| crate::open_window()),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|t: &mut Self, _| t.control.quit()),
                ..Default::default()
            }
            .into(),
        ]
    }
}
