// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use omarchy_turzx::gpu::{GpuMonitor, GpuReading, NvidiaProbe, NvidiaSession};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Calls = Arc<Mutex<Vec<(String, bool)>>>;

struct Probe {
    calls: Calls,
    reading: Option<GpuReading>,
    suspend_on_initialize: Option<PathBuf>,
}

struct Session {
    calls: Calls,
    reading: GpuReading,
}

impl NvidiaProbe for Probe {
    type Session = Session;

    fn initialize(&mut self) -> Option<Session> {
        self.calls
            .lock()
            .ok()?
            .push(("initialize".to_owned(), false));
        if let Some(path) = self.suspend_on_initialize.take() {
            fs::write(path, "suspended").ok()?;
        }
        Some(Session {
            calls: Arc::clone(&self.calls),
            reading: self.reading.clone()?,
        })
    }
}

impl NvidiaSession for Session {
    fn read(&self, pci: &str, temperature: bool) -> Option<GpuReading> {
        self.calls.lock().ok()?.push((pci.to_owned(), temperature));
        Some(self.reading.clone())
    }
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> std::io::Result<Self> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let root = std::env::temp_dir().join(format!("turzx-gpu-{}-{nonce}", std::process::id()));
        fs::create_dir_all(root.join("class/drm"))?;
        Ok(Self(root))
    }

    fn card(&self, number: u8, pci: &str, vendor: &str, status: &str) -> std::io::Result<PathBuf> {
        let device = self.0.join("devices").join(pci);
        fs::create_dir_all(device.join("power"))?;
        fs::create_dir_all(device.join("hwmon/hwmon0"))?;
        fs::write(device.join("vendor"), vendor)?;
        fs::write(device.join("power/runtime_status"), status)?;
        fs::write(device.join("gpu_busy_percent"), "0")?;
        fs::write(device.join("mem_info_vram_used"), "1024")?;
        fs::write(device.join("mem_info_vram_total"), "4096")?;
        fs::write(device.join("hwmon/hwmon0/temp1_input"), "42000")?;
        let card = self.0.join(format!("class/drm/card{number}"));
        fs::create_dir_all(&card)?;
        symlink(&device, card.join("device"))?;
        Ok(device)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn probe(reading: Option<GpuReading>) -> (Probe, Calls) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    (
        Probe {
            calls: Arc::clone(&calls),
            reading,
            suspend_on_initialize: None,
        },
        calls,
    )
}

#[test]
fn suspended_nvidia_never_initializes_nvml_and_amd_zero_is_available() -> TestResult {
    let fixture = Fixture::new()?;
    fixture.card(0, "0000:01:00.0", "0x10de", "suspended")?;
    fixture.card(1, "0000:02:00.0", "0x1002", "active")?;
    let (backend, calls) = probe(Some(GpuReading::default()));
    let mut monitor = GpuMonitor::new(&fixture.0, backend);
    let snapshot = monitor.sample(Duration::ZERO);
    assert_eq!(snapshot.source.as_deref(), Some("AMD"));
    assert_eq!(snapshot.reading.percent, Some(0.0));
    assert_eq!(snapshot.reading.memory_used_bytes, Some(1024));
    assert_eq!(snapshot.reading.memory_percent, Some(25.0));
    assert_eq!(snapshot.reading.temperature_c, Some(42.0));
    assert!(calls.lock().map_err(|_| "poisoned calls")?.is_empty());
    Ok(())
}

#[test]
fn active_nvidia_is_preferred_and_temperature_has_an_independent_interval() -> TestResult {
    let fixture = Fixture::new()?;
    fixture.card(1, "0000:01:00.0", "0x10de", "active")?;
    fixture.card(0, "0000:02:00.0", "0x1002", "active")?;
    let (backend, calls) = probe(Some(GpuReading {
        percent: Some(12.0),
        temperature_c: None,
        ..GpuReading::default()
    }));
    let mut monitor = GpuMonitor::new(&fixture.0, backend);
    for seconds in [0, 1, 5] {
        let snapshot = monitor.sample(Duration::from_secs(seconds));
        assert_eq!(snapshot.source.as_deref(), Some("NVIDIA"));
        assert_eq!(snapshot.reading.percent, Some(12.0));
        assert_eq!(snapshot.reading.temperature_c, None);
        assert_eq!(snapshot.reading.memory_used_bytes, None);
    }
    let calls = calls.lock().map_err(|_| "poisoned calls")?;
    assert_eq!(
        calls
            .iter()
            .filter(|(name, _)| name != "initialize")
            .cloned()
            .collect::<Vec<_>>(),
        [
            ("0000:01:00.0".to_owned(), true),
            ("0000:01:00.0".to_owned(), false),
            ("0000:01:00.0".to_owned(), true)
        ]
    );
    Ok(())
}

#[test]
fn absent_nvml_falls_back_without_mixing_cards_and_sensor_loss_clears_only_temperature()
-> TestResult {
    let fixture = Fixture::new()?;
    fixture.card(0, "0000:01:00.0", "0x10de", "active")?;
    let amd = fixture.card(1, "0000:02:00.0", "0x1002", "active")?;
    let (backend, _) = probe(None);
    let mut monitor = GpuMonitor::new(&fixture.0, backend);
    assert_eq!(
        monitor.sample(Duration::ZERO).reading.temperature_c,
        Some(42.0)
    );
    fs::remove_file(amd.join("hwmon/hwmon0/temp1_input"))?;
    let snapshot = monitor.sample(Duration::from_secs(5));
    assert_eq!(snapshot.source.as_deref(), Some("AMD"));
    assert_eq!(snapshot.reading.percent, Some(0.0));
    assert_eq!(snapshot.reading.temperature_c, None);
    assert_eq!(snapshot.reading.memory_percent, Some(25.0));
    Ok(())
}

#[test]
fn switching_source_drops_cached_temperature_and_reset_starts_a_fresh_epoch() -> TestResult {
    let fixture = Fixture::new()?;
    let nvidia = fixture.card(0, "0000:01:00.0", "0x10de", "active")?;
    let amd = fixture.card(1, "0000:02:00.0", "0x1002", "active")?;
    let (backend, calls) = probe(Some(GpuReading {
        percent: Some(70.0),
        temperature_c: Some(85.0),
        ..GpuReading::default()
    }));
    let mut monitor = GpuMonitor::new(&fixture.0, backend);
    assert_eq!(
        monitor.sample(Duration::ZERO).reading.temperature_c,
        Some(85.0)
    );
    fs::write(nvidia.join("power/runtime_status"), "suspended")?;
    fs::remove_file(amd.join("hwmon/hwmon0/temp1_input"))?;
    let changed = monitor.sample(Duration::from_secs(1));
    assert_eq!(changed.source.as_deref(), Some("AMD"));
    assert_eq!(changed.reading.temperature_c, None);
    assert_eq!(changed.reading.percent, Some(0.0));
    assert_eq!(calls.lock().map_err(|_| "poisoned calls")?.len(), 2);
    fs::write(nvidia.join("power/runtime_status"), "unknown")?;
    fs::write(amd.join("gpu_busy_percent"), "101")?;
    fs::write(amd.join("mem_info_vram_used"), "8192")?;
    let unavailable = monitor.sample(Duration::from_secs(2));
    assert_eq!(unavailable.reading.percent, None);
    assert_eq!(unavailable.reading.memory_percent, None);
    assert_eq!(unavailable.reading.memory_used_bytes, None);
    monitor.reset();
    fs::write(amd.join("hwmon/hwmon0/temp1_input"), "43000")?;
    assert_eq!(
        monitor.sample(Duration::from_secs(3)).reading.temperature_c,
        Some(43.0)
    );
    Ok(())
}

#[test]
fn jitter_does_not_skip_fast_ticks_or_drift_temperature_deadlines() -> TestResult {
    let fixture = Fixture::new()?;
    fixture.card(0, "0000:01:00.0", "0x10de", "active")?;
    let (backend, calls) = probe(Some(GpuReading::default()));
    let mut monitor = GpuMonitor::new(&fixture.0, backend);
    for millis in [0, 1005, 2001, 5005, 10001] {
        let _ = monitor.sample(Duration::from_millis(millis));
    }
    let calls = calls.lock().map_err(|_| "poisoned calls")?;
    assert_eq!(
        calls
            .iter()
            .filter(|(name, _)| name != "initialize")
            .map(|(_, temperature)| *temperature)
            .collect::<Vec<_>>(),
        [true, false, false, true, true]
    );
    Ok(())
}

#[test]
fn a_gpu_that_suspends_during_nvml_initialization_is_not_queried() -> TestResult {
    let fixture = Fixture::new()?;
    let nvidia = fixture.card(0, "0000:01:00.0", "0x10de", "active")?;
    fixture.card(1, "0000:02:00.0", "0x1002", "active")?;
    let (mut backend, calls) = probe(Some(GpuReading {
        percent: Some(99.0),
        ..GpuReading::default()
    }));
    backend.suspend_on_initialize = Some(nvidia.join("power/runtime_status"));
    let mut monitor = GpuMonitor::new(&fixture.0, backend);
    let sample = monitor.sample(Duration::ZERO);
    assert_eq!(sample.source.as_deref(), Some("AMD"));
    assert_eq!(sample.reading.percent, Some(0.0));
    assert_eq!(
        *calls.lock().map_err(|_| "poisoned calls")?,
        [("initialize".to_owned(), false)]
    );
    Ok(())
}
