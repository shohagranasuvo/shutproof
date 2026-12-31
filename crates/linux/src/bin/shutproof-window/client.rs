//! Talks to the background app without ever blocking the window.

use crate::names::{IFACE, NAME, PATH};
use gtk::{gio, glib, glib::variant::ToVariant};
use shutproof_core::snapshot::Snapshot;

const SERVICE: &str = "shutproof.service";

const TIMEOUT_MS: i32 = 3000;

async fn call(method: &str, args: Option<glib::Variant>) -> Result<glib::Variant, glib::Error> {
    let bus = gio::bus_get_future(gio::BusType::Session).await?;
    bus.call_future(
        Some(NAME),
        PATH,
        IFACE,
        method,
        args.as_ref(),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        TIMEOUT_MS,
    )
    .await
}

pub async fn snapshot() -> Option<Snapshot> {
    let (text,) = call("Snapshot", None).await.ok()?.get::<(String,)>()?;
    Some(Snapshot::parse(&text))
}

/// Asks for one change, such as `SetEnabled` with `true`.
pub async fn set(method: &'static str, value: impl ToVariant) -> Result<(), glib::Error> {
    call(method, Some((value,).to_variant())).await.map(drop)
}

pub async fn start_service() -> Result<(), glib::Error> {
    gio::Subprocess::newv(
        &["systemctl", "--user", "start", SERVICE].map(std::ffi::OsStr::new),
        gio::SubprocessFlags::NONE,
    )?
    .wait_check_future()
    .await
}
