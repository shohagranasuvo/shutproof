//! The Shutproof window.

mod client;
#[path = "../../names.rs"]
mod names;
mod picture;
mod rows;

use adw::prelude::*;
use gtk::{gio, glib, glib::variant::ToVariant};
use picture::Picture;
use rows::{AiList, Meter, TimerRow};
use shutproof_core::{
    heat::{self, Heat, MEMORY_FULL},
    policy::{self, State},
    settings,
    snapshot::Snapshot,
    text,
};
use std::{cell::Cell, future::Future, ops::RangeInclusive, rc::Rc, time::Duration};

const APP_ID: &str = "io.github.shohagranasuvo.Shutproof";
const REFRESH: Duration = Duration::from_secs(1);
/// Below this width the two columns become one.
const NARROW: &str = "max-width: 820sp";
const CSS: &str = "progressbar.meter > trough { min-width: 90px; }
progressbar.meter.hot > trough > progress { background-color: @warning_bg_color; }";

struct Window {
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    banner: adw::Banner,
    content: gtk::Box,
    picture: Picture,
    headline: gtk::Label,
    detail: gtk::Label,
    stay_awake: adw::SwitchRow,
    timer: TimerRow,
    ai: AiList,
    temperature: Meter,
    cpu: Meter,
    gpu: Meter,
    memory: Meter,
    battery: Meter,
    last: adw::ActionRow,
    cool: adw::SwitchRow,
    heat_limit: adw::SpinRow,
    skip_password: adw::SwitchRow,
    battery_limit: adw::SpinRow,
    /// True while we copy the real state into the widgets, so that does not
    /// count as the user changing something.
    syncing: Cell<bool>,
}

fn switch(title: &str) -> adw::SwitchRow {
    adw::SwitchRow::builder().title(title).use_underline(true).build()
}

fn spin(title: &str, subtitle: &str, range: &RangeInclusive<u8>) -> adw::SpinRow {
    let row = adw::SpinRow::with_range((*range.start()).into(), (*range.end()).into(), 5.0);
    row.set_title(title);
    row.set_use_underline(true);
    row.set_subtitle(subtitle);
    row
}

fn column(children: &[&gtk::Widget]) -> gtk::Box {
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).build();
    for child in children {
        column.append(*child);
    }
    column
}

impl Window {
    fn new(app: &adw::Application) -> Rc<Self> {
        let picture = Picture::new();
        let label = |class: &str| {
            gtk::Label::builder().css_classes([class]).wrap(true).justify(gtk::Justification::Center).build()
        };
        let (headline, detail) = (label("title-1"), label("dim-label"));
        let hero = gtk::Box::new(gtk::Orientation::Vertical, 6);
        hero.append(&picture.area);
        hero.append(&headline);
        hero.append(&detail);

        let stay_awake = switch("Stay _Awake with Lid Closed");
        let timer = TimerRow::new();
        let main = adw::PreferencesGroup::new();
        main.add(&stay_awake);
        main.add(&timer.row);

        let ai = AiList::new();

        let temperature = Meter::new("Temperature", "power-profile-performance-symbolic");
        let cpu = Meter::new("Processor", "system-run-symbolic");
        let gpu = Meter::new("Graphics", "video-display-symbolic");
        let memory = Meter::new("Memory", "drive-harddisk-solidstate-symbolic");
        let battery = Meter::new("Battery", "battery-symbolic");
        let last = adw::ActionRow::builder().title("Last Time").build();
        last.add_prefix(&gtk::Image::from_icon_name("document-open-recent-symbolic"));
        let laptop = adw::PreferencesGroup::builder().title("This Laptop").build();
        for meter in [&temperature, &cpu, &gpu, &memory, &battery] {
            laptop.add(&meter.row);
        }
        laptop.add(&last);

        let cool = switch("_Heat Protection");
        let heat_limit = spin("Heat _Limit", "Lower the power from this temperature, in °C", &heat::LIMITS);
        let skip_password = switch("Open without _Password");
        let battery_limit =
            spin("_Battery Limit", "Sleep at this percentage when unplugged", &policy::LIMITS);
        let options = adw::PreferencesGroup::builder().title("Options").description(text::TIP).build();
        options.add(&cool);
        options.add(&heat_limit);
        options.add(&skip_password);
        options.add(&battery_limit);

        let content = gtk::Box::builder()
            .spacing(30)
            .homogeneous(true)
            .margin_top(12)
            .margin_bottom(24)
            .margin_start(12)
            .margin_end(12)
            .build();
        content.append(&column(&[hero.upcast_ref(), main.upcast_ref(), ai.group.upcast_ref()]));
        content.append(&column(&[laptop.upcast_ref(), options.upcast_ref()]));

        let clamp =
            adw::Clamp::builder().maximum_size(1240).tightening_threshold(1000).child(&content).build();
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&clamp)
            .build();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&scroller));

        let button = |icon: &str, tip: &str| gtk::Button::builder().icon_name(icon).tooltip_text(tip).build();
        let about = button("help-about-symbolic", "About Shutproof");
        let full_screen = button("view-fullscreen-symbolic", "Full Screen (F11)");
        full_screen.set_action_name(Some("win.full-screen"));
        let header = adw::HeaderBar::new();
        header.pack_end(&about);
        header.pack_end(&full_screen);
        let banner = adw::Banner::builder().title("Shutproof is not running").button_label("_Start").build();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.add_top_bar(&banner);
        view.set_content(Some(&toasts));

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Shutproof")
            .default_width(1120)
            .default_height(820)
            .width_request(340)
            .height_request(300)
            .maximized(true)
            .content(&view)
            .build();
        if let Ok(condition) = adw::BreakpointCondition::parse(NARROW) {
            let narrow = adw::Breakpoint::new(condition);
            narrow.add_setter(&content, "orientation", Some(&gtk::Orientation::Vertical.to_value()));
            narrow.add_setter(&content, "homogeneous", Some(&false.to_value()));
            narrow.add_setter(&content, "spacing", Some(&18i32.to_value()));
            narrow.add_setter(&clamp, "maximum-size", Some(&520i32.to_value()));
            window.add_breakpoint(narrow);
        }
        let toggle = gio::ActionEntry::builder("full-screen")
            .activate(|w: &adw::ApplicationWindow, _, _| w.set_fullscreened(!w.is_fullscreen()))
            .build();
        window.add_action_entries([toggle]);
        app.set_accels_for_action("win.full-screen", &["F11"]);
        app.set_accels_for_action("window.close", &["<Control>w", "<Control>q"]);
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
            timer,
            ai,
            temperature,
            cpu,
            gpu,
            memory,
            battery,
            last,
            cool,
            heat_limit,
            skip_password,
            battery_limit,
            syncing: Cell::new(false),
        });
        ui.connect();
        ui
    }

    fn connect(self: &Rc<Self>) {
        for (row, method) in [
            (&self.stay_awake, "SetEnabled"),
            (&self.cool, "SetCool"),
            (&self.skip_password, "SetSkipPassword"),
        ] {
            let ui = Rc::downgrade(self);
            row.connect_active_notify(move |row| {
                if let Some(ui) = ui.upgrade() {
                    ui.set(method, row.is_active());
                }
            });
        }
        for (row, method) in [(&self.battery_limit, "SetBatteryLimit"), (&self.heat_limit, "SetHeatLimit")] {
            let ui = Rc::downgrade(self);
            row.connect_value_notify(move |row| {
                if let Some(ui) = ui.upgrade() {
                    ui.set(method, row.value() as u8);
                }
            });
        }
        let ui = Rc::downgrade(self);
        self.timer.connect(move |minutes| {
            if let Some(ui) = ui.upgrade() {
                ui.set("SetTimer", minutes);
            }
        });
        let ui = Rc::downgrade(self);
        self.banner.connect_button_clicked(move |_| {
            if let Some(ui) = ui.upgrade() {
                ui.apply(client::start_service());
            }
        });
    }

    fn set(self: &Rc<Self>, method: &'static str, value: impl ToVariant + 'static) {
        self.apply(client::set(method, value));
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
                self.detail.set_label("Start Shutproof to keep your apps running.");
                self.stay_awake.set_active(false);
            }
        }
        self.syncing.set(false);
    }

    fn show(&self, s: &Snapshot) {
        let (load, set) = (&s.load, &s.settings);
        self.picture.set_awake(s.state == State::On);
        self.headline.set_label(text::headline(s.state));
        self.detail.set_label(&text::detail(s));
        self.stay_awake.set_active(set.enabled);
        self.timer.show(s, &text::timer(s, settings::now()));
        self.ai.show(&s.ai);

        let limit = i32::from(set.heat_limit);
        let hot = load.temperature.is_some_and(|t| t >= limit) || s.heat != Heat::Normal;
        // 30 °C is an idle laptop and 100 °C is where chips stop, so that is the scale.
        let share = load.temperature.map(|t| f64::from(t - 30) / 70.0);
        self.temperature.show(&text::temperature(load.temperature), share, hot);
        let part = |p: Option<u8>| p.map(|p| f64::from(p) / 100.0);
        self.cpu.show(&text::percent(load.cpu), part(load.cpu), false);
        self.gpu.show(&text::percent(load.gpu), part(load.gpu), false);
        let used = load.memory_percent();
        self.memory.show(&text::memory(load), part(Some(used)), used >= MEMORY_FULL);
        self.memory.row.set_subtitle(&text::memory_note(load));
        let low = !s.on_ac && s.battery.is_some_and(|b| b <= set.battery_limit);
        self.battery.show(&text::percent(s.battery), part(s.battery), low);
        self.battery.row.set_subtitle(text::plug(s.on_ac));
        self.last.set_subtitle(&text::last_session(s.last));

        self.cool.set_active(set.cool);
        self.cool.set_subtitle(&text::cooling(s));
        self.heat_limit.set_sensitive(set.cool);
        self.heat_limit.set_value(set.heat_limit.into());
        self.skip_password.set_active(set.skip_password);
        self.skip_password.set_subtitle(text::password(set.skip_password));
        self.battery_limit.set_value(set.battery_limit.into());
    }

    async fn run(self: Rc<Self>) {
        if client::snapshot().await.is_none()
            && let Err(e) = client::start_service().await
        {
            eprintln!("cannot start the background app: {e}");
        }
        while self.window.is_visible() {
            // Nobody can see it when it is minimized, covered or the screen is off.
            if !self.window.is_suspended() {
                self.refresh().await;
            }
            glib::timeout_future(REFRESH).await;
        }
    }
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|_| {
        let css = gtk::CssProvider::new();
        css.load_from_string(CSS);
        if let Some(display) = gtk::gdk::Display::default() {
            let priority = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;
            gtk::style_context_add_provider_for_display(&display, &css, priority);
        }
    });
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
