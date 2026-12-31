//! Windows: two settings of the power plan, plus an execution-state request that
//! stops idle sleep. None of them needs administrator rights on Windows 10 or 11.

use super::undo;
use shutproof_core::{engine::Platform, policy::Power};
use std::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, LocalFree},
        Security::{
            AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
            TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
        },
        System::{
            Power::{
                DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
                GetSystemPowerStatus, POWERBROADCAST_SETTING, PowerGetActiveScheme, PowerReadACValueIndex,
                PowerReadDCValueIndex, PowerSetActiveScheme, PowerSettingRegisterNotification,
                PowerWriteACValueIndex, PowerWriteDCValueIndex, SYSTEM_POWER_STATUS, SetSuspendState,
                SetThreadExecutionState,
            },
            Shutdown::LockWorkStation,
            SystemServices::{
                GUID_LIDCLOSE_ACTION, GUID_LIDSWITCH_STATE_CHANGE, GUID_PROCESSOR_SETTINGS_SUBGROUP,
                GUID_PROCESSOR_THROTTLE_MAXIMUM, GUID_SYSTEM_BUTTON_SUBGROUP,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
            WindowsProgramming::QueryUnbiasedInterruptTime,
        },
        UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_POWERSETTINGCHANGE},
    },
    core::GUID,
};

const DO_NOTHING: u32 = 0;
/// Percent of full speed while cooling down. It also ends the short boosts that heat up most.
const COOL_SPEED: u32 = 70;
static LID_CLOSED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Setting {
    Lid,
    Speed,
}

impl Setting {
    fn ids(self) -> (&'static GUID, &'static GUID) {
        match self {
            Self::Lid => (&GUID_SYSTEM_BUTTON_SUBGROUP, &GUID_LIDCLOSE_ACTION),
            Self::Speed => (&GUID_PROCESSOR_SETTINGS_SUBGROUP, &GUID_PROCESSOR_THROTTLE_MAXIMUM),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Lid => "lid",
            Self::Speed => "speed",
        }
    }
}

/// A setting of one power plan, plugged in (`ac`) and on battery (`dc`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Value {
    setting: Setting,
    scheme: u128,
    ac: u32,
    dc: u32,
}

fn check(what: &str, code: u32) -> Result<(), String> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("{what}: {}", std::io::Error::from_raw_os_error(code as i32)))
    }
}

fn number(g: &GUID) -> u128 {
    u128::from(g.data1) << 96
        | u128::from(g.data2) << 80
        | u128::from(g.data3) << 64
        | u128::from(u64::from_be_bytes(g.data4))
}

fn active_scheme() -> Result<u128, String> {
    let mut found: *mut GUID = ptr::null_mut();
    // SAFETY: on success Windows allocates the GUID, which we copy and then free.
    unsafe {
        check("cannot read the power plan", PowerGetActiveScheme(ptr::null_mut(), &mut found))?;
        let scheme = number(&*found);
        LocalFree(found.cast());
        Ok(scheme)
    }
}

impl Value {
    fn read(setting: Setting, scheme: u128) -> Result<Self, String> {
        let plan = GUID::from_u128(scheme);
        let (group, id) = setting.ids();
        let what = format!("cannot read the {} setting", setting.name());
        let (mut ac, mut dc) = (0, 0);
        // SAFETY: every pointer is to a live local or constant.
        unsafe {
            check(&what, PowerReadACValueIndex(ptr::null_mut(), &plan, group, id, &mut ac))?;
            check(&what, PowerReadDCValueIndex(ptr::null_mut(), &plan, group, id, &mut dc))?;
        }
        Ok(Self { setting, scheme, ac, dc })
    }

    fn write(self) -> Result<(), String> {
        let plan = GUID::from_u128(self.scheme);
        let (group, id) = self.setting.ids();
        let what = format!("cannot change the {} setting", self.setting.name());
        // SAFETY: every pointer is to a live local or constant.
        unsafe {
            check(&what, PowerWriteACValueIndex(ptr::null_mut(), &plan, group, id, self.ac))?;
            check(&what, PowerWriteDCValueIndex(ptr::null_mut(), &plan, group, id, self.dc))?;
            // Changes only take effect when the plan is made active again.
            if active_scheme()? == self.scheme {
                check(&what, PowerSetActiveScheme(ptr::null_mut(), &plan))?;
            }
        }
        Ok(())
    }

    fn render(self) -> String {
        format!("{} {:032x} {} {}\n", self.setting.name(), self.scheme, self.ac, self.dc)
    }

    fn parse(line: &str) -> Option<Self> {
        let mut parts = line.split_whitespace();
        Some(Self {
            setting: match parts.next()? {
                "lid" => Setting::Lid,
                "speed" => Setting::Speed,
                _ => return None,
            },
            scheme: u128::from_str_radix(parts.next()?, 16).ok()?,
            ac: parts.next()?.parse().ok()?,
            dc: parts.next()?.parse().ok()?,
        })
    }
}

unsafe extern "system" fn on_power_event(_: *const c_void, kind: u32, data: *const c_void) -> u32 {
    if kind == PBT_POWERSETTINGCHANGE && !data.is_null() {
        // SAFETY: Windows passes this struct for this event; the lid value is one u32.
        unsafe {
            let event = data.cast::<POWERBROADCAST_SETTING>();
            if number(&(*event).PowerSetting) == number(&GUID_LIDSWITCH_STATE_CHANGE) {
                let open = ptr::addr_of!((*event).Data).cast::<u32>().read_unaligned();
                LID_CLOSED.store(open == 0, Ordering::SeqCst);
            }
        }
    }
    0
}

fn watch_lid() {
    // Both live as long as the program, because Windows keeps pointers to them.
    let params = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(on_power_event),
        Context: ptr::null_mut(),
    }));
    let mut handle = ptr::null_mut();
    let recipient: HANDLE = ptr::from_mut(params).cast();
    // SAFETY: `params` is leaked, so it outlives the registration.
    let code = unsafe {
        PowerSettingRegisterNotification(
            &GUID_LIDSWITCH_STATE_CHANGE,
            DEVICE_NOTIFY_CALLBACK,
            recipient,
            &mut handle,
        )
    };
    if let Err(e) = check("cannot watch the lid", code) {
        eprintln!("{e}");
    }
}

/// Asking Windows to sleep needs a privilege that users have but that starts switched off.
fn allow_sleep_request() -> bool {
    let name: Vec<u16> = "SeShutdownPrivilege\0".encode_utf16().collect();
    let mut token = ptr::null_mut();
    // SAFETY: plain Win32 calls with live locals; the token is closed once.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut wanted = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES { Attributes: SE_PRIVILEGE_ENABLED, ..Default::default() }],
        };
        let ok = LookupPrivilegeValueW(ptr::null(), name.as_ptr(), &mut wanted.Privileges[0].Luid) != 0
            && AdjustTokenPrivileges(token, 0, &wanted, 0, ptr::null_mut(), ptr::null_mut()) != 0;
        CloseHandle(token);
        ok
    }
}

pub struct Native {
    /// What to put back, for each setting that we have changed now.
    before: Vec<Value>,
    idle_blocked: bool,
}

impl Native {
    pub const SETUP_NOTE: Option<&str> = None;

    pub fn new() -> Self {
        if let Err(e) = Self::restore() {
            eprintln!("cannot restore the power settings: {e}");
        }
        watch_lid();
        Self { before: Vec::new(), idle_blocked: false }
    }

    pub fn needs_setup(&self) -> bool {
        false
    }

    /// Puts the settings back after a crash or a forced shutdown.
    pub fn restore() -> Result<(), String> {
        let note = undo::load().unwrap_or_default();
        // Try all of them, even if one fails.
        let results: Vec<_> = note.lines().filter_map(Value::parse).map(Value::write).collect();
        results.into_iter().collect::<Result<(), _>>()?;
        undo::clear();
        Ok(())
    }

    /// Asks Windows itself whether closing the lid does nothing right now.
    pub fn is_blocking(&self) -> bool {
        active_scheme()
            .and_then(|s| Value::read(Setting::Lid, s))
            .is_ok_and(|v| v.ac == DO_NOTHING && v.dc == DO_NOTHING)
    }

    /// Asks Windows itself whether the processor is held back right now.
    pub fn is_saving_power(&self) -> bool {
        active_scheme()
            .and_then(|s| Value::read(Setting::Speed, s))
            .is_ok_and(|v| v.ac <= COOL_SPEED && v.dc <= COOL_SPEED)
    }

    fn changed(&self, setting: Setting) -> Option<Value> {
        self.before.iter().copied().find(|v| v.setting == setting)
    }

    fn save_note(&self) -> Result<(), String> {
        if self.before.is_empty() {
            undo::clear();
            return Ok(());
        }
        let note: String = self.before.iter().map(|v| v.render()).collect();
        undo::save(&note).map_err(|e| format!("cannot save the power settings: {e}"))
    }

    /// Changes one setting in the active plan, and first writes down how to undo it.
    fn change(&mut self, setting: Setting, new: impl Fn(u32) -> u32) -> Result<(), String> {
        let scheme = active_scheme()?;
        if self.changed(setting).is_some_and(|b| b.scheme == scheme) {
            return Ok(());
        }
        // First time, or the user picked another power plan: put the old one back first.
        self.put_back(setting)?;
        let before = Value::read(setting, scheme)?;
        self.before.push(before);
        self.save_note()?;
        let result = Value { ac: new(before.ac), dc: new(before.dc), ..before }.write();
        if result.is_err() {
            // Refused, perhaps after the first half: undo that and forget about it.
            let _ = before.write();
            self.before.retain(|v| v.setting != setting);
            self.save_note()?;
        }
        result
    }

    fn put_back(&mut self, setting: Setting) -> Result<(), String> {
        if let Some(before) = self.changed(setting) {
            before.write()?;
            self.before.retain(|v| v.setting != setting);
            self.save_note()?;
        }
        Ok(())
    }

    fn update_request(&self) {
        let mut flags = ES_CONTINUOUS;
        if self.changed(Setting::Lid).is_some() {
            flags |= ES_SYSTEM_REQUIRED;
        }
        if self.idle_blocked {
            flags |= ES_DISPLAY_REQUIRED;
        }
        // SAFETY: takes only flags. It lasts as long as this thread, which is the worker.
        unsafe { SetThreadExecutionState(flags) };
    }
}

impl Default for Native {
    fn default() -> Self {
        Self::new()
    }
}

impl Platform for Native {
    type Error = String;

    fn power(&mut self) -> Power {
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: fills in the local struct.
        if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
            return Power { on_ac: true, percent: None };
        }
        Power {
            on_ac: status.ACLineStatus != 0,
            percent: Some(status.BatteryLifePercent).filter(|p| *p <= 100),
        }
    }

    fn lid_closed(&mut self) -> bool {
        LID_CLOSED.load(Ordering::SeqCst)
    }

    fn awake_clock(&self) -> Duration {
        let mut ticks = 0;
        // SAFETY: fills in the local number, in units of 100 ns.
        unsafe { QueryUnbiasedInterruptTime(&mut ticks) };
        Duration::from_micros(ticks / 10)
    }

    fn block_sleep(&mut self, block: bool) -> Result<(), String> {
        let had = self.changed(Setting::Lid);
        if block {
            self.change(Setting::Lid, |_| DO_NOTHING)?;
        } else {
            self.put_back(Setting::Lid)?;
        }
        if self.changed(Setting::Lid) != had {
            self.update_request();
        }
        Ok(())
    }

    fn save_power(&mut self, save: bool) -> Result<(), String> {
        if save {
            self.change(Setting::Speed, |speed| speed.min(COOL_SPEED))
        } else {
            self.put_back(Setting::Speed)
        }
    }

    fn block_idle_lock(&mut self, block: bool) -> Result<(), String> {
        if self.idle_blocked != block {
            self.idle_blocked = block;
            self.update_request();
        }
        Ok(())
    }

    fn lid_shut(&mut self, lock: bool) {
        // SAFETY: takes no arguments.
        if lock && unsafe { LockWorkStation() } == 0 {
            eprintln!("cannot lock the screen: {}", std::io::Error::last_os_error());
        }
    }

    fn lid_opened(&mut self) {}

    fn sleep_now(&mut self) {
        // SAFETY: takes only flags.
        if !allow_sleep_request() || unsafe { SetSuspendState(0, 0, 0) } == 0 {
            eprintln!("cannot sleep: {}", std::io::Error::last_os_error());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_note_round_trips() {
        let lid = Value { setting: Setting::Lid, scheme: number(&GUID_LIDCLOSE_ACTION), ac: 1, dc: 2 };
        assert_eq!(lid.scheme, 0x5ca83367_6e45_459f_a27b_476b1d01c936);
        let speed = Value { setting: Setting::Speed, ac: 100, dc: 80, ..lid };
        let note = lid.render() + &speed.render();
        assert_eq!(note.lines().filter_map(Value::parse).collect::<Vec<_>>(), [lid, speed]);
        assert_eq!(Value::parse("garbage"), None);
    }
}
