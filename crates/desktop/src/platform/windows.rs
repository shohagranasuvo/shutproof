//! Windows: the "when I close the lid" power setting, plus an execution-state
//! request that stops idle sleep. Neither needs administrator rights.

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
                GUID_LIDCLOSE_ACTION, GUID_LIDSWITCH_STATE_CHANGE, GUID_SYSTEM_BUTTON_SUBGROUP,
            },
            Threading::{GetCurrentProcess, OpenProcessToken},
            WindowsProgramming::QueryUnbiasedInterruptTime,
        },
        UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_POWERSETTINGCHANGE},
    },
    core::GUID,
};

const DO_NOTHING: u32 = 0;
static LID_CLOSED: AtomicBool = AtomicBool::new(false);

/// What the lid did before we changed it, and in which power plan.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lid {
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

impl Lid {
    fn read(scheme: u128) -> Result<Self, String> {
        let plan = GUID::from_u128(scheme);
        let (group, setting) = (&GUID_SYSTEM_BUTTON_SUBGROUP, &GUID_LIDCLOSE_ACTION);
        let (mut ac, mut dc) = (0, 0);
        // SAFETY: every pointer is to a live local or constant.
        unsafe {
            let code = PowerReadACValueIndex(ptr::null_mut(), &plan, group, setting, &mut ac);
            check("cannot read the lid setting", code)?;
            let code = PowerReadDCValueIndex(ptr::null_mut(), &plan, group, setting, &mut dc);
            check("cannot read the lid setting", code)?;
        }
        Ok(Self { scheme, ac, dc })
    }

    fn write(self) -> Result<(), String> {
        let plan = GUID::from_u128(self.scheme);
        let (group, setting) = (&GUID_SYSTEM_BUTTON_SUBGROUP, &GUID_LIDCLOSE_ACTION);
        // SAFETY: every pointer is to a live local or constant.
        unsafe {
            let code = PowerWriteACValueIndex(ptr::null_mut(), &plan, group, setting, self.ac);
            check("cannot change the lid setting", code)?;
            let code = PowerWriteDCValueIndex(ptr::null_mut(), &plan, group, setting, self.dc);
            check("cannot change the lid setting", code)?;
            // Changes only take effect when the plan is made active again.
            if active_scheme()? == self.scheme {
                check("cannot apply the lid setting", PowerSetActiveScheme(ptr::null_mut(), &plan))?;
            }
        }
        Ok(())
    }

    fn render(self) -> String {
        format!("{:032x} {} {}", self.scheme, self.ac, self.dc)
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split_whitespace();
        Some(Self {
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
    /// The lid setting to put back, while we are holding the laptop awake.
    before: Option<Lid>,
    idle_blocked: bool,
}

impl Native {
    pub const SETUP_NOTE: Option<&str> = None;

    pub fn new() -> Self {
        if let Err(e) = Self::restore() {
            eprintln!("cannot restore the lid setting: {e}");
        }
        watch_lid();
        Self { before: None, idle_blocked: false }
    }

    pub fn needs_setup(&self) -> bool {
        false
    }

    /// Puts the lid setting back after a crash or a forced shutdown.
    pub fn restore() -> Result<(), String> {
        if let Some(lid) = undo::load().as_deref().and_then(Lid::parse) {
            lid.write()?;
        }
        undo::clear();
        Ok(())
    }

    /// Asks Windows itself whether closing the lid does nothing right now.
    pub fn is_blocking(&self) -> bool {
        active_scheme().and_then(Lid::read).is_ok_and(|l| l.ac == DO_NOTHING && l.dc == DO_NOTHING)
    }

    fn update_request(&self) {
        let mut flags = ES_CONTINUOUS;
        if self.before.is_some() {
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
        if !block {
            if let Some(before) = self.before {
                before.write()?;
                self.before = None;
                undo::clear();
                self.update_request();
            }
            return Ok(());
        }
        let scheme = active_scheme()?;
        if self.before.is_some_and(|b| b.scheme == scheme) {
            return Ok(());
        }
        // First time, or the user picked another power plan: put the old one back first.
        if let Some(old) = self.before.take() {
            old.write()?;
        }
        let before = Lid::read(scheme)?;
        undo::save(&before.render()).map_err(|e| format!("cannot save the lid setting: {e}"))?;
        self.before = Some(before);
        Lid { ac: DO_NOTHING, dc: DO_NOTHING, ..before }.write()?;
        self.update_request();
        Ok(())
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
        let lid = Lid { scheme: number(&GUID_LIDCLOSE_ACTION), ac: 1, dc: 2 };
        assert_eq!(lid.scheme, 0x5ca83367_6e45_459f_a27b_476b1d01c936);
        assert_eq!(Lid::parse(&lid.render()), Some(lid));
        assert_eq!(Lid::parse("garbage"), None);
    }
}
