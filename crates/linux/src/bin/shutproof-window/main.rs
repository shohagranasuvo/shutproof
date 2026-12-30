//! The Shutproof window.

mod client;
#[path = "../../names.rs"]
mod names;
mod picture;

use adw::prelude::*;
use gtk::glib;
use picture::Picture;
use shutproof_core::{
    policy::{LIMITS, State},
    snapshot::Snapshot,
    text,
};
use std::{cell::Cell, future::Future, rc::Rc, time::Duration};

const APP_ID: &str = "io.github.shohagranasuvo.Shutproof";
const REFRESH: Duration = Duration::from_secs(1);

struct Window {
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    banner: adw::Banner,
    content: gtk::Box,
    picture: Picture,
    headline: gtk::Label,
    detail: gtk::Label,
    stay_awake: adw::SwitchRow,
    claude: gtk::Label,
    battery: gtk::Label,
    temperature: gtk::Label,
    last: adw::ActionRow,
    skip_password: adw::SwitchRow,
    battery_limit: adw::SpinRow,
    /// True while we copy the real state into the widgets, so that does not
    /// count as the user changing something.
    syncing: Cell<bool>,
}

fn fact(title: &str, icon: &str) -> (adw::ActionRow, gtk::Label) {
    let value = gtk::Label::builder().css_classes(["dim-label", "numeric"]).build();
    let row = adw::ActionRow::builder().title(title).build();
    row.add_prefix(&gtk::Image::from_icon_name(icon));
    row.add_suffix(&value);
    (row, value)
}

impl Window {
    fn new(app: &adw::Application) -> Rc<Self> {
        let picture = Picture::new();
        let headline = gtk::Label::builder()
            .css_classes(["title-1"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let detail = gtk::Label::builder()
            .css_classes(["dim-label"])
            .wrap(true)
            .justify(gtk::Justification::Center)
            .build();
        let hero = gtk::Box::new(gtk::Orientation::Vertical, 6);
        hero.append(&picture.area);
        hero.append(&headline);
        hero.append(&detail);

        let stay_awake =
            adw::SwitchRow::builder().title("Stay _Awake with Lid Closed").use_underline(true).build();
        let main = adw::PreferencesGroup::new();
        main.add(&stay_awake);

        let (claude_row, claude) = fact("Claude Code", "utilities-terminal-symbolic");
        let (battery_row, battery) = fact("Battery", "battery-symbolic");
        let (temperature_row, temperature) = fact("Processor", "power-profile-performance-symbolic");
        temperature_row.set_subtitle("Keep the laptop in open air, not in a bag");
        let last = adw::ActionRow::builder().title("Last Time").build();
        last.add_prefix(&gtk::Image::from_icon_name("document-open-recent-symbolic"));
        let now = adw::PreferencesGroup::builder().title("Right Now").build();
        for row in [&claude_row, &battery_row, &temperature_row, &last] {
            now.add(row);
        }

        let skip_password =
            adw::SwitchRow::builder().title("Open without _Password").use_underline(true).build();
        let battery_limit = adw::SpinRow::with_range((*LIMITS.start()).into(), (*LIMITS.end()).into(), 5.0);
        battery_limit.set_title("_Battery Limit");
        battery_limit.set_use_underline(true);
        battery_limit.set_subtitle("Sleep at this percentage when unplugged");
        let options = adw::PreferencesGroup::builder().title("Options").build();
        options.add(&skip_password);
        options.add(&battery_limit);

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .margin_top(6)
            .margin_bottom(24)
            .margin_start(12)
            .margin_end(12)
            .build();
        content.append(&hero);
        content.append(&main);
        content.append(&now);
        content.append(&options);

        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&adw::Clamp::builder().maximum_size(480).child(&content).build())
            .build();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&scroller));

        let about =
            gtk::Button::builder().icon_name("help-about-symbolic").tooltip_text("About Shutproof").build();
        let header = adw::HeaderBar::new();
        header.pack_end(&about);
        let banner = adw::Banner::builder().title("Shutproof is not running").button_label("_Start").build();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.add_top_bar(&banner);
        view.set_content(Some(&toasts));

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Shutproof")
            .default_width(440)
            .default_height(780)
            .width_request(320)
            .height_request(300)
            .content(&view)
            .build();
        about.connect_clicked({
            let window = window.clone();
            move |_| {
                adw::AboutDialog::builder()
                    .application_name("Shutproof")
                    .application_icon(APP_ID)
                    .version(env!("CARGO_PKG_VERSION"))
                    .comments("Shut the lid. The work keeps going.")
                    .developer_name("Shohag Rana")
                    .website(env!("CARGO_PKG_REPOSITORY"))
                    .issue_url(concat!(env!("CARGO_PKG_REPOSITORY"), "/issues"))
                    .license_type(gtk::License::MitX11)
                    .build()
                    .present(Some(&window));
            }
        });

        let ui = Rc::new(Self {
            window,
            toasts,
            banner,
            content,
            picture,
            headline,
            detail,
            stay_awake,
            claude,
            battery,
            temperature,
            last,
            skip_password,
            battery_limit,
            syncing: Cell::new(false),
        });
        ui.connect();
        ui
    }

    fn connect(self: &Rc<Self>) {
        let ui = Rc::downgrade(self);
        self.stay_awake.connect_active_notify({
            let ui = ui.clone();
            move |row| {
                let on = row.is_active();
                if let Some(ui) = ui.upgrade() {
                    ui.apply(client::set_enabled(on));
                }
            }
        });
        self.skip_password.connect_active_notify({
            let ui = ui.clone();
            move |row| {
                let on = row.is_active();
                if let Some(ui) = ui.upgrade() {
                    ui.apply(client::set_skip_password(on));
                }
            }
        });
        self.battery_limit.connect_value_notify({
            let ui = ui.clone();
            move |row| {
                let percent = row.value() as u8;
                if let Some(ui) = ui.upgrade() {
                    ui.apply(client::set_battery_limit(percent));
                }
            }
        });
        self.banner.connect_button_clicked(move |_| {
            if let Some(ui) = ui.upgrade() {
                ui.apply(client::start_service());
            }
        });
    }

    /// Sends a change made by the user, then shows what really happened.
    fn apply(self: &Rc<Self>, change: impl Future<Output = Result<(), glib::Error>> + 'static) {
        if self.syncing.get() {
            return;
        }
        let ui = self.clone();
        glib::spawn_future_local(async move {
            if let Err(e) = change.await {
                eprintln!("change failed: {e}");
                ui.toasts.add_toast(adw::Toast::new("That did not work. Please try again."));
            }
            // The background app applies changes within a few milliseconds.
            glib::timeout_future(Duration::from_millis(80)).await;
            ui.refresh().await;
        });
    }

    async fn refresh(&self) {
        let snapshot = client::snapshot().await;
        self.banner.set_revealed(snapshot.is_none());
        self.content.set_sensitive(snapshot.is_some());
        self.syncing.set(true);
        match snapshot {
            Some(s) => self.show(&s),
            None => {
                self.picture.set_awake(false);
                self.headline.set_label(text::headline(State::Off));
                self.detail.set_label("Start Shutproof to keep Claude Code running.");
                self.stay_awake.set_active(false);
            }
        }
        self.syncing.set(false);
    }

    fn show(&self, s: &Snapshot) {
        self.picture.set_awake(s.state == State::On);
        self.headline.set_label(text::headline(s.state));
        self.detail.set_label(&text::detail(s.state, s.battery_limit));
        self.stay_awake.set_active(s.enabled);
        self.claude.set_label(&text::claude(s.claude_sessions));
        self.battery.set_label(&text::battery(s));
        self.temperature.set_label(&s.temperature.map_or_else(|| "Unknown".into(), |t| format!("{t} °C")));
        self.last.set_subtitle(&text::last_session(s.last));
        self.skip_password.set_active(s.skip_password);
        self.skip_password.set_subtitle(text::password(s.skip_password));
        self.battery_limit.set_value(s.battery_limit.into());
    }

    async fn run(self: Rc<Self>) {
        if client::snapshot().await.is_none()
            && let Err(e) = client::start_service().await
        {
            eprintln!("cannot start the background app: {e}");
        }
        while self.window.is_visible() {
            self.refresh().await;
            glib::timeout_future(REFRESH).await;
        }
    }
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(|app| {
        if let Some(window) = app.active_window() {
            return window.present();
        }
        let ui = Window::new(app);
        ui.window.present();
        glib::spawn_future_local(ui.run());
    });
    app.run()
}
