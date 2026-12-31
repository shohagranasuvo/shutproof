//! Reads how hard the laptop is working and which AI tools are running.
//! Every reading is kept for a moment, so asking often costs nothing.

use crate::{
    ai::{self, Ai, Program},
    heat::Load,
};
use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const LOAD_EVERY: Duration = Duration::from_secs(3);
/// Looking through every program costs far more than the rest: about 50 ms of
/// processor time. A little under three loads, so it always goes with the third.
const AI_EVERY: Duration = Duration::from_secs(8);

pub struct Monitor {
    /// `None` when the system tells us nothing; then we report nothing.
    system: Option<System>,
    graphics: graphics::Graphics,
    sensor: sensor::Sensor,
    load: (Option<Instant>, Load),
    ai: (Option<Instant>, Vec<Ai>),
    /// Use is measured between two looks, so the second look comes quickly.
    ai_measured: bool,
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            system: System::new().ok(),
            graphics: graphics::Graphics::new(),
            sensor: sensor::Sensor::new(),
            load: (None, Load::default()),
            ai: (None, Vec::new()),
            ai_measured: false,
        }
    }
}

fn due(last: Option<Instant>, every: Duration) -> bool {
    last.is_none_or(|t| t.elapsed() >= every)
}

fn percent(value: f32) -> u8 {
    value.round().clamp(0.0, 100.0) as u8
}

impl Monitor {
    pub fn load(&mut self) -> Load {
        if due(self.load.0, LOAD_EVERY) {
            let first = self.load.0.is_none();
            let mut load = Load {
                temperature: self.sensor.temperature(),
                gpu: self.graphics.usage(),
                ..Load::default()
            };
            if let Some(system) = &mut self.system {
                system.refresh_cpu_usage();
                system.refresh_memory();
                // Use is measured between two readings, so the first one means nothing.
                load.cpu = (!first).then(|| percent(system.global_cpu_usage()));
                load.memory_total_mb = system.total_memory() / 1_000_000;
                load.memory_used_mb =
                    load.memory_total_mb.saturating_sub(system.available_memory() / 1_000_000);
            }
            self.load = (Some(Instant::now()), load);
        }
        self.load.1
    }

    /// Only looked up together with a new load, so a window has to draw once for both.
    pub fn ai(&mut self) -> Vec<Ai> {
        self.load();
        if self.ai.0 < self.load.0
            && (!self.ai_measured || due(self.ai.0, AI_EVERY))
            && let Some(system) = &mut self.system
        {
            // On Linux even `nothing()` reads every thread, which costs five times more.
            let what = ProcessRefreshKind::nothing()
                .without_tasks()
                .with_cpu()
                .with_memory()
                .with_exe(UpdateKind::OnlyIfNotSet)
                .with_cmd(UpdateKind::OnlyIfNotSet);
            system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);
            let cores = std::thread::available_parallelism().map_or(1.0, |n| n.get() as f32);
            let programs: Vec<Program> = system
                .processes()
                .values()
                .filter(|p| p.thread_kind().is_none())
                .map(|p| Program {
                    id: p.pid().as_u32(),
                    parent: p.parent().map(|id| id.as_u32()),
                    name: p.name().to_string_lossy().into_owned(),
                    path: p.exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default(),
                    args: p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect(),
                    cpu: p.cpu_usage() / cores,
                    memory: p.memory(),
                })
                .collect();
            let mut found = ai::find(&programs);
            for tool in found.iter_mut().filter(|t| t.kind == ai::Kind::Local) {
                tool.models.extend(ai::server::loaded(&tool.name));
                tool.models.sort();
                tool.models.dedup();
            }
            self.ai_measured = self.ai.0.is_some_and(|t| t.elapsed() < 2 * AI_EVERY);
            self.ai = (Some(Instant::now()), found);
        }
        self.ai.1.clone()
    }
}

#[cfg(not(target_os = "linux"))]
mod graphics {
    use sysinfo::Gpus;

    pub struct Graphics(Option<Gpus>);

    impl Graphics {
        pub fn new() -> Self {
            Self(Gpus::new_with_refreshed_list().ok())
        }

        pub fn usage(&mut self) -> Option<u8> {
            let gpus = self.0.as_mut()?;
            gpus.refresh(true);
            gpus.iter().filter_map(|g| g.usage()).map(super::percent).max()
        }
    }
}

#[cfg(target_os = "linux")]
mod graphics {
    //! A second graphics chip sleeps when unused, and asking it anything wakes it
    //! up. So we only ask chips that are awake, and NVIDIA ones rarely, because
    //! each question keeps them awake for a few seconds.
    use std::{
        fs,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    };

    const NVIDIA_EVERY: Duration = Duration::from_secs(20);

    pub struct Graphics {
        amd: Vec<PathBuf>,
        nvidia: Vec<PathBuf>,
        nvidia_last: (Option<Instant>, Option<u8>),
    }

    fn read(path: PathBuf) -> Option<String> {
        fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
    }

    fn sleeping(device: &Path) -> bool {
        read(device.join("power/runtime_status")).as_deref() == Some("suspended")
    }

    impl Graphics {
        pub fn new() -> Self {
            let devices = |vendor: &str| {
                fs::read_dir("/sys/bus/pci/devices")
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.path())
                    .filter(|d| read(d.join("class")).is_some_and(|c| c.starts_with("0x03")))
                    .filter(|d| read(d.join("vendor")).as_deref() == Some(vendor))
                    .collect()
            };
            Self { amd: devices("0x1002"), nvidia: devices("0x10de"), nvidia_last: (None, None) }
        }

        pub fn usage(&mut self) -> Option<u8> {
            let amd = self
                .amd
                .iter()
                .filter(|d| !sleeping(d))
                .filter_map(|d| read(d.join("gpu_busy_percent"))?.parse::<u8>().ok())
                .max();
            if self.nvidia.iter().all(|d| sleeping(d)) {
                self.nvidia_last = (None, None);
            } else if super::due(self.nvidia_last.0, NVIDIA_EVERY) {
                let used = sysinfo::Gpus::new_with_refreshed_list().ok().and_then(|gpus| {
                    gpus.iter()
                        .filter(|g| g.vendor().is_some_and(|v| v.to_lowercase().contains("nvidia")))
                        .filter_map(|g| g.usage())
                        .map(super::percent)
                        .max()
                });
                self.nvidia_last = (Some(Instant::now()), used);
            }
            amd.max(self.nvidia_last.1)
        }
    }
}

#[cfg(target_os = "linux")]
mod sensor {
    use std::{fs, path::PathBuf};

    /// The files that hold the processor and graphics temperature.
    pub struct Sensor(Vec<PathBuf>);

    impl Sensor {
        pub fn new() -> Self {
            const CHIPS: [&str; 6] = ["k10temp", "zenpower", "coretemp", "cpu_thermal", "amdgpu", "nouveau"];
            let chips = fs::read_dir("/sys/class/hwmon").into_iter().flatten().flatten().map(|e| e.path());
            Self(
                chips
                    .filter(|dir| {
                        fs::read_to_string(dir.join("name")).is_ok_and(|n| CHIPS.contains(&n.trim()))
                    })
                    .map(|dir| dir.join("temp1_input"))
                    .collect(),
            )
        }

        pub fn temperature(&mut self) -> Option<i32> {
            // Lets a debug build be tested without heating up a real laptop.
            #[cfg(debug_assertions)]
            if let Some(fake) = std::env::var_os("SHUTPROOF_FAKE_TEMPERATURE") {
                return fs::read_to_string(fake).ok()?.trim().parse().ok();
            }
            let read = |p: &PathBuf| fs::read_to_string(p).ok()?.trim().parse::<i32>().ok();
            self.0.iter().filter_map(read).map(|milli| milli / 1000).filter(|t| (1..=125).contains(t)).max()
        }
    }
}

#[cfg(target_os = "macos")]
mod sensor {
    use sysinfo::Components;

    pub struct Sensor(Option<Components>);

    impl Sensor {
        pub fn new() -> Self {
            Self(Components::new_with_refreshed_list().ok())
        }

        pub fn temperature(&mut self) -> Option<i32> {
            let list = self.0.as_mut()?;
            list.refresh(true);
            // Apple silicon calls its chip sensors "tdie"; Intel Macs say CPU or GPU.
            let chip = |label: &str| ["tdie", "CPU", "GPU", "ACC MTR"].iter().any(|n| label.contains(n));
            list.iter()
                .filter(|c| chip(c.label()))
                .filter_map(|c| c.temperature())
                .filter(|t| (1.0..=125.0).contains(t))
                .map(|t| t.round() as i32)
                .max()
        }
    }
}

#[cfg(windows)]
mod sensor {
    //! Windows only tells administrators the exact chip temperature. Everyone may
    //! read the thermal zones, which many laptops keep up to date.
    use std::{mem, ptr};
    use windows_sys::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW,
        PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    };

    pub struct Sensor {
        query: Option<(PDH_HQUERY, PDH_HCOUNTER)>,
        first: Option<i32>,
        /// Some laptops report one fixed number for ever. Only believe one that moves.
        moves: bool,
    }

    // SAFETY: the handles are used by one thread at a time, through `&mut self`.
    unsafe impl Send for Sensor {}

    impl Sensor {
        pub fn new() -> Self {
            let path: Vec<u16> = "\\Thermal Zone Information(*)\\Temperature\0".encode_utf16().collect();
            // SAFETY: zero is a valid start value for both handles, which Windows fills in.
            let query = unsafe {
                let (mut query, mut counter) = mem::zeroed();
                if PdhOpenQueryW(ptr::null(), 0, &mut query) != 0 {
                    None
                } else if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) != 0 {
                    PdhCloseQuery(query);
                    None
                } else {
                    Some((query, counter))
                }
            };
            Self { query, first: None, moves: false }
        }

        fn hottest(&self) -> Option<i32> {
            let (query, counter) = self.query?;
            // SAFETY: the buffer is as large as Windows asked for and aligned for the items.
            unsafe {
                if PdhCollectQueryData(query) != 0 {
                    return None;
                }
                let (mut bytes, mut count) = (0, 0);
                PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_DOUBLE,
                    &mut bytes,
                    &mut count,
                    ptr::null_mut(),
                );
                let size = mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
                let mut items = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (bytes as usize).div_ceil(size)];
                if items.is_empty()
                    || PdhGetFormattedCounterArrayW(
                        counter,
                        PDH_FMT_DOUBLE,
                        &mut bytes,
                        &mut count,
                        items.as_mut_ptr(),
                    ) != 0
                {
                    return None;
                }
                items
                    .iter()
                    .take(count as usize)
                    .filter(|i| i.FmtValue.CStatus == 0)
                    .map(|i| (i.FmtValue.Anonymous.doubleValue - 273.15).round() as i32)
                    .filter(|t| (1..=125).contains(t))
                    .max()
            }
        }

        pub fn temperature(&mut self) -> Option<i32> {
            let now = self.hottest()?;
            self.moves |= *self.first.get_or_insert(now) != now;
            self.moves.then_some(now)
        }
    }

    impl Drop for Sensor {
        fn drop(&mut self) {
            if let Some((query, _)) = self.query {
                // SAFETY: closed once; this also frees the counter.
                unsafe { PdhCloseQuery(query) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_this_computer() {
        let mut m = Monitor::default();
        assert_eq!(m.load().cpu, None);
        m.load.0 = None;
        std::thread::sleep(Duration::from_millis(300));
        let first = m.load();
        assert!(first.memory_total_mb > 500, "{first:?}");
        assert!((1..=100).contains(&first.memory_percent()), "{first:?}");
        println!("load: {first:?}");
        println!("ai: {:?}", m.ai());
        let programs = m.system.as_ref().unwrap().processes();
        assert!(programs.contains_key(&sysinfo::Pid::from_u32(std::process::id())));
        let thread = |p: &sysinfo::Process| p.thread_kind() == Some(sysinfo::ThreadKind::Userland);
        assert!(!programs.values().any(thread), "threads are slow to read");
    }
}
