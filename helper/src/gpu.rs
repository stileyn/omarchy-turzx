// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::TemperatureSensor;

use crate::layout::Metrics;
use crate::metrics::{next_deadline, read_temperature};

#[derive(Clone, Debug, Default)]
pub struct GpuReading {
    pub percent: Option<f64>,
    pub memory_used_bytes: Option<u64>,
    pub memory_percent: Option<f64>,
    pub temperature_c: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct GpuSnapshot {
    pub source: Option<String>,
    pub sampled_at: Option<Duration>,
    pub temperature_sampled_at: Option<Duration>,
    pub reading: GpuReading,
}

impl GpuSnapshot {
    pub fn apply_to(&self, metrics: &mut Metrics) {
        metrics.gpu_source.clone_from(&self.source);
        metrics.gpu_sampled_at = self.sampled_at;
        metrics.gpu_temperature_sampled_at = self.temperature_sampled_at;
        metrics.gpu_percent = self.reading.percent;
        metrics.gpu_memory_used_bytes = self.reading.memory_used_bytes;
        metrics.gpu_memory_percent = self.reading.memory_percent;
        metrics.gpu_temperature_c = self.reading.temperature_c;
    }
}

pub trait NvidiaProbe: Send {
    type Session: NvidiaSession;

    fn initialize(&mut self) -> Option<Self::Session>;
}

pub trait NvidiaSession {
    fn read(&self, pci: &str, temperature: bool) -> Option<GpuReading>;
}

pub struct NvmlProbe;

impl NvidiaProbe for NvmlProbe {
    type Session = Nvml;

    fn initialize(&mut self) -> Option<Nvml> {
        Nvml::init().ok()
    }
}

impl NvidiaSession for Nvml {
    fn read(&self, pci: &str, temperature: bool) -> Option<GpuReading> {
        let device = self.device_by_pci_bus_id(pci).ok()?;
        let memory = device
            .memory_info()
            .ok()
            .filter(|memory| memory.used <= memory.total);
        Some(GpuReading {
            percent: device
                .utilization_rates()
                .ok()
                .and_then(|value| bounded_percent(value.gpu)),
            memory_used_bytes: memory.as_ref().map(|memory| memory.used),
            memory_percent: memory
                .and_then(|memory| crate::metrics::fraction(memory.used, memory.total)),
            temperature_c: temperature
                .then(|| {
                    device
                        .temperature(TemperatureSensor::Gpu)
                        .ok()
                        .map(f64::from)
                })
                .flatten(),
        })
    }
}

pub struct GpuMonitor<P: NvidiaProbe> {
    sys_root: PathBuf,
    probe: P,
    selected: Option<PathBuf>,
    snapshot: GpuSnapshot,
    next_fast: Option<Duration>,
    next_temperature: Option<Duration>,
}

impl<P: NvidiaProbe> GpuMonitor<P> {
    pub fn new(sys_root: impl Into<PathBuf>, probe: P) -> Self {
        Self {
            sys_root: sys_root.into(),
            probe,
            selected: None,
            snapshot: GpuSnapshot::default(),
            next_fast: None,
            next_temperature: None,
        }
    }

    pub fn reset(&mut self) {
        self.selected = None;
        self.snapshot = GpuSnapshot::default();
        self.next_fast = None;
        self.next_temperature = None;
    }

    pub fn sample(&mut self, now: Duration) -> GpuSnapshot {
        if self.next_fast.is_some_and(|deadline| now < deadline) {
            return self.snapshot.clone();
        }
        self.next_fast = Some(next_deadline(self.next_fast, now, Duration::from_secs(1)));
        let devices = self.devices();
        for vendor in ["0x10de", "0x1002"] {
            for path in &devices {
                if read_trimmed(path.join("vendor")).as_deref() != Some(vendor)
                    || read_trimmed(path.join("power/runtime_status")).as_deref() != Some("active")
                {
                    continue;
                }
                let changed = self.selected.as_ref() != Some(path);
                let temperature_due =
                    changed || self.next_temperature.is_none_or(|deadline| now >= deadline);
                let reading = if vendor == "0x10de" {
                    self.probe.initialize().and_then(|session| {
                        if read_trimmed(path.join("power/runtime_status")).as_deref()
                            != Some("active")
                        {
                            return None;
                        }
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .and_then(|pci| session.read(pci, temperature_due))
                    })
                } else {
                    Some(read_amd(path, temperature_due))
                };
                let Some(mut reading) = reading else { continue };
                if temperature_due {
                    self.next_temperature = Some(next_deadline(
                        if changed { None } else { self.next_temperature },
                        now,
                        Duration::from_secs(5),
                    ));
                    self.snapshot.temperature_sampled_at = Some(now);
                } else {
                    reading.temperature_c = self.snapshot.reading.temperature_c;
                }
                self.selected = Some(path.clone());
                self.snapshot.source =
                    Some(if vendor == "0x10de" { "NVIDIA" } else { "AMD" }.to_owned());
                self.snapshot.sampled_at = Some(now);
                self.snapshot.reading = reading;
                return self.snapshot.clone();
            }
        }
        self.selected = None;
        self.next_temperature = None;
        self.snapshot = GpuSnapshot::default();
        self.snapshot.clone()
    }

    fn devices(&self) -> Vec<PathBuf> {
        let mut devices: Vec<_> = fs::read_dir(self.sys_root.join("class/drm"))
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.strip_prefix("card"))
                    .is_some_and(|suffix| {
                        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
                    })
            })
            .filter_map(|entry| fs::canonicalize(entry.path().join("device")).ok())
            .collect();
        devices.sort();
        devices.dedup();
        devices
    }
}

fn read_amd(path: &Path, temperature: bool) -> GpuReading {
    let total =
        read_trimmed(path.join("mem_info_vram_total")).and_then(|value| value.parse::<u64>().ok());
    let used = read_trimmed(path.join("mem_info_vram_used"))
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|used| total.is_none_or(|total| *used <= total));
    GpuReading {
        percent: read_trimmed(path.join("gpu_busy_percent"))
            .and_then(|value| value.parse::<u32>().ok())
            .and_then(bounded_percent),
        memory_used_bytes: used,
        memory_percent: used
            .zip(total)
            .and_then(|(used, total)| crate::metrics::fraction(used, total)),
        temperature_c: temperature
            .then(|| {
                let mut sensors: Vec<_> = fs::read_dir(path.join("hwmon"))
                    .ok()?
                    .filter_map(Result::ok)
                    .map(|entry| entry.path().join("temp1_input"))
                    .collect();
                sensors.sort();
                sensors
                    .into_iter()
                    .find_map(|sensor| read_temperature(&sensor))
            })
            .flatten(),
    }
}

fn read_trimmed(path: PathBuf) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().to_owned())
}

fn bounded_percent(value: u32) -> Option<f64> {
    (value <= 100).then(|| f64::from(value))
}
