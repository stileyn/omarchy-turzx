// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use jiff::{Timestamp, tz::TimeZone};
use nix::sys::statvfs::statvfs;
use procfs::{FromRead, FromReadSI, KernelStats, Meminfo};

use crate::layout::Metrics;

const FAST_INTERVAL: Duration = Duration::from_secs(1);
const SLOW_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default)]
pub struct CpuCounters {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

impl CpuCounters {
    #[must_use]
    pub fn utilization_since(&self, previous: &Self) -> Option<f64> {
        let current = self.values();
        let previous = previous.values();
        let mut active = 0_u64;
        let mut total = 0_u64;
        for (index, (current, previous)) in current.into_iter().zip(previous).enumerate() {
            let difference = current.checked_sub(previous)?;
            total = total.checked_add(difference)?;
            if index != 3 && index != 4 {
                active = active.checked_add(difference)?;
            }
        }
        fraction(active, total)
    }

    const fn values(&self) -> [u64; 8] {
        [
            self.user,
            self.nice,
            self.system,
            self.idle,
            self.iowait,
            self.irq,
            self.softirq,
            self.steal,
        ]
    }
}

impl From<&procfs::CpuTime> for CpuCounters {
    fn from(value: &procfs::CpuTime) -> Self {
        Self {
            user: value.user,
            nice: value.nice,
            system: value.system,
            idle: value.idle,
            iowait: value.iowait.unwrap_or(0),
            irq: value.irq.unwrap_or(0),
            softirq: value.softirq.unwrap_or(0),
            steal: value.steal.unwrap_or(0),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MemoryReading {
    pub total_bytes: u64,
    pub available_bytes: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub struct DiskReading {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub percent: f64,
}

impl DiskReading {
    #[must_use]
    pub fn from_blocks(total: u64, free: u64, available: u64, unit: u64) -> Option<Self> {
        if unit == 0 || available > free {
            return None;
        }
        let used = total.checked_sub(free)?;
        Some(Self {
            total_bytes: total.checked_mul(unit)?,
            used_bytes: used.checked_mul(unit)?,
            available_bytes: available.checked_mul(unit)?,
            percent: fraction(used, total)?,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct FastReadings {
    pub cpu: Option<CpuCounters>,
    pub cpu_frequency_mhz: Option<f64>,
    pub memory: Option<MemoryReading>,
}

#[derive(Clone, Debug, Default)]
pub struct SlowReadings {
    pub cpu_temperature_c: Option<f64>,
    pub disk: Option<DiskReading>,
}

pub trait ReadingSource: Send {
    fn sample_fast(&mut self) -> FastReadings;
    fn sample_slow(&mut self) -> SlowReadings;
    fn reset(&mut self) {}
}

pub struct HostSampler<S: ReadingSource> {
    source: S,
    snapshot: Metrics,
    previous_cpu: Option<CpuCounters>,
    next_fast: Option<Duration>,
    next_slow: Option<Duration>,
}

impl<S: ReadingSource> HostSampler<S> {
    pub fn new(source: S) -> Self {
        Self {
            source,
            snapshot: Metrics::default(),
            previous_cpu: None,
            next_fast: None,
            next_slow: None,
        }
    }

    pub fn reset(&mut self) {
        self.source.reset();
        self.snapshot = Metrics::default();
        self.previous_cpu = None;
        self.next_fast = None;
        self.next_slow = None;
    }

    pub fn sample(&mut self, now: Duration, wall: SystemTime) -> Option<Metrics> {
        let fast_due = self.next_fast.is_none_or(|deadline| now >= deadline);
        let slow_due = self.next_slow.is_none_or(|deadline| now >= deadline);
        if !fast_due && !slow_due {
            return None;
        }
        self.snapshot.sampled_at = now;
        if fast_due {
            let fast = self.source.sample_fast();
            self.snapshot.cpu_percent = fast.cpu.and_then(|current| {
                self.previous_cpu
                    .and_then(|previous| current.utilization_since(&previous))
            });
            self.previous_cpu = fast.cpu;
            self.snapshot.cpu_frequency_mhz = fast.cpu_frequency_mhz;
            self.apply_memory(fast.memory);
            let date = Timestamp::try_from(wall)
                .ok()
                .zip(TimeZone::try_system().ok())
                .map(|(timestamp, zone)| timestamp.to_zoned_datetime(zone));
            self.snapshot.date_day = date
                .as_ref()
                .map(|date| date.strftime("%b %d, %Y").to_string());
            self.snapshot.date_hour = date
                .as_ref()
                .map(|date| date.strftime("%H:%M:%S").to_string());
            self.next_fast = Some(next_deadline(self.next_fast, now, FAST_INTERVAL));
        }
        if slow_due {
            let slow = self.source.sample_slow();
            self.snapshot.cpu_temperature_c = slow.cpu_temperature_c;
            self.snapshot.disk_percent = slow.disk.map(|disk| disk.percent);
            self.snapshot.disk_total_bytes = slow.disk.map(|disk| disk.total_bytes);
            self.snapshot.disk_used_bytes = slow.disk.map(|disk| disk.used_bytes);
            self.snapshot.disk_free_bytes = slow.disk.map(|disk| disk.available_bytes);
            self.snapshot.slow_sampled_at = Some(now);
            self.next_slow = Some(next_deadline(self.next_slow, now, SLOW_INTERVAL));
        }
        Some(self.snapshot.clone())
    }

    #[must_use]
    pub fn time_until_sample(&self, now: Duration) -> Duration {
        self.next_fast
            .zip(self.next_slow)
            .map_or(Duration::ZERO, |(fast, slow)| {
                fast.min(slow).saturating_sub(now)
            })
    }

    fn apply_memory(&mut self, memory: Option<MemoryReading>) {
        let memory = memory.filter(|memory| memory.total_bytes > 0);
        let used =
            memory.and_then(|memory| memory.total_bytes.checked_sub(memory.available_bytes?));
        self.snapshot.memory_total_bytes = memory.map(|memory| memory.total_bytes);
        self.snapshot.memory_used_bytes = used;
        self.snapshot.memory_free_bytes = memory.and_then(|memory| {
            memory
                .available_bytes
                .filter(|available| *available <= memory.total_bytes)
        });
        self.snapshot.memory_percent =
            memory.and_then(|memory| fraction(used?, memory.total_bytes));
    }
}

pub(crate) fn next_deadline(
    previous: Option<Duration>,
    now: Duration,
    interval: Duration,
) -> Duration {
    let Some(previous) = previous else {
        return now.saturating_add(interval);
    };
    let periods = now.saturating_sub(previous).as_nanos() / interval.as_nanos() + 1;
    u32::try_from(periods).map_or_else(
        |_| now.saturating_add(interval),
        |periods| previous.saturating_add(interval.saturating_mul(periods)),
    )
}

#[expect(
    clippy::cast_precision_loss,
    reason = "percentages divide native 64-bit counters into bounded floating point ratios"
)]
pub(crate) fn fraction(part: u64, total: u64) -> Option<f64> {
    if total == 0 || part > total {
        return None;
    }
    Some((part as f64 / total as f64) * 100.0)
}

pub struct LinuxSources {
    proc_root: PathBuf,
    sys_root: PathBuf,
    home: PathBuf,
}

impl LinuxSources {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self::with_roots("/proc", "/sys", home)
    }

    pub fn with_roots(
        proc_root: impl Into<PathBuf>,
        sys_root: impl Into<PathBuf>,
        home: impl Into<PathBuf>,
    ) -> Self {
        Self {
            proc_root: proc_root.into(),
            sys_root: sys_root.into(),
            home: home.into(),
        }
    }

    fn frequency_mhz(&self) -> Option<f64> {
        let directory = self.sys_root.join("devices/system/cpu/cpufreq");
        let frequencies: Vec<_> = fs::read_dir(directory)
            .ok()?
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let value = fs::read_to_string(entry.path().join("scaling_cur_freq")).ok()?;
                value.trim().parse::<u32>().ok()
            })
            .collect();
        let count = u32::try_from(frequencies.len()).ok()?;
        if count == 0 {
            return None;
        }
        Some(frequencies.into_iter().map(f64::from).sum::<f64>() / f64::from(count) / 1000.0)
    }

    fn cpu_temperature(&self) -> Option<f64> {
        let mut candidates = Vec::new();
        for entry in fs::read_dir(self.sys_root.join("class/hwmon"))
            .ok()?
            .filter_map(Result::ok)
        {
            let root = entry.path();
            let Ok(name) = fs::read_to_string(root.join("name")) else {
                continue;
            };
            if !matches!(name.trim(), "k10temp" | "coretemp" | "zenpower") {
                continue;
            }
            let Ok(files) = fs::read_dir(&root) else {
                continue;
            };
            for entry in files.filter_map(Result::ok) {
                let filename = entry.file_name();
                let Some(stem) = filename
                    .to_str()
                    .and_then(|name| name.strip_suffix("_label"))
                    .filter(|name| name.starts_with("temp"))
                else {
                    continue;
                };
                let Ok(label) = fs::read_to_string(entry.path()) else {
                    continue;
                };
                let priority = match (name.trim(), label.trim()) {
                    ("k10temp" | "zenpower", "Tctl") => 0,
                    ("k10temp" | "zenpower", "Tdie") => 1,
                    ("coretemp", label) if label.starts_with("Package id") => 2,
                    ("coretemp", _) => 3,
                    _ => continue,
                };
                candidates.push((priority, root.join(format!("{stem}_input"))));
            }
        }
        candidates.sort();
        candidates
            .into_iter()
            .find_map(|(_, path)| read_temperature(&path))
    }
}

impl ReadingSource for LinuxSources {
    fn sample_fast(&mut self) -> FastReadings {
        FastReadings {
            cpu: KernelStats::from_file(self.proc_root.join("stat"), procfs::current_system_info())
                .ok()
                .map(|stats| CpuCounters::from(&stats.total)),
            cpu_frequency_mhz: self.frequency_mhz(),
            memory: Meminfo::from_file(self.proc_root.join("meminfo"))
                .ok()
                .map(|memory| MemoryReading {
                    total_bytes: memory.mem_total,
                    available_bytes: memory.mem_available,
                }),
        }
    }

    fn sample_slow(&mut self) -> SlowReadings {
        SlowReadings {
            cpu_temperature_c: self.cpu_temperature(),
            disk: statvfs(&self.home).ok().and_then(|disk| {
                DiskReading::from_blocks(
                    disk.blocks(),
                    disk.blocks_free(),
                    disk.blocks_available(),
                    disk.fragment_size(),
                )
            }),
        }
    }
}

pub(crate) fn read_temperature(path: &Path) -> Option<f64> {
    let sensor = path.file_name()?.to_str()?.strip_suffix("_input")?;
    for (suffix, healthy) in [("_fault", "0"), ("_enable", "1")] {
        match fs::read_to_string(path.with_file_name(format!("{sensor}{suffix}"))) {
            Ok(value) if value.trim() == healthy => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return None,
        }
    }
    let value = fs::read_to_string(path).ok()?.trim().parse::<i32>().ok()?;
    if !(-273_150..=1_000_000).contains(&value) {
        return None;
    }
    Some(f64::from(value) / 1000.0)
}
