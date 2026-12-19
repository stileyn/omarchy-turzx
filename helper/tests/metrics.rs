// SPDX-License-Identifier: GPL-3.0-only

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use omarchy_turzx::Metrics;
use omarchy_turzx::layout::Metric;
use omarchy_turzx::metrics::{
    CpuCounters, DiskReading, FastReadings, HostSampler, LinuxSources, MemoryReading,
    ReadingSource, SlowReadings,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct FakeSource {
    fast: VecDeque<FastReadings>,
    slow: VecDeque<SlowReadings>,
    calls: Arc<(AtomicUsize, AtomicUsize)>,
}

impl ReadingSource for FakeSource {
    fn sample_fast(&mut self) -> FastReadings {
        self.calls.0.fetch_add(1, Ordering::Relaxed);
        self.fast.pop_front().unwrap_or_default()
    }

    fn sample_slow(&mut self) -> SlowReadings {
        self.calls.1.fetch_add(1, Ordering::Relaxed);
        self.slow.pop_front().unwrap_or_default()
    }
}

fn counters(user: u64, idle: u64) -> CpuCounters {
    CpuCounters {
        user,
        idle,
        ..CpuCounters::default()
    }
}

#[test]
fn zero_and_independently_missing_values_remain_distinct() {
    let mut metrics = Metrics::default();
    assert!(!Metric::CpuPercent.read(&metrics).available);
    metrics.cpu_percent = Some(0.0);
    metrics.gpu_percent = Some(0.0);
    assert!(Metric::CpuPercent.read(&metrics).available);
    assert!(Metric::GpuPercent.read(&metrics).available);
    assert_eq!(Metric::GpuPercent.read(&metrics).text, "0");
    assert!(!Metric::GpuTemperature.read(&metrics).available);
    metrics.gpu_temperature_c = Some(42.0);
    metrics.gpu_percent = None;
    assert!(Metric::GpuTemperature.read(&metrics).available);
    assert!(!Metric::GpuPercent.read(&metrics).available);
}

#[test]
fn cpu_deltas_reject_first_reset_empty_and_overflowed_intervals() {
    let older = counters(100, 100);
    assert_eq!(counters(150, 150).utilization_since(&older), Some(50.0));
    assert_eq!(counters(100, 200).utilization_since(&older), Some(0.0));
    assert_eq!(counters(200, 100).utilization_since(&older), Some(100.0));
    assert_eq!(older.utilization_since(&older), None);
    assert_eq!(counters(50, 250).utilization_since(&older), None);
    let overflow = CpuCounters {
        user: u64::MAX,
        system: 1,
        ..CpuCounters::default()
    };
    assert_eq!(overflow.utilization_since(&CpuCounters::default()), None);
}

#[test]
fn sampling_has_independent_deadlines_and_resets_after_resume() -> TestResult {
    let calls = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
    let source = FakeSource {
        fast: [
            FastReadings {
                cpu: Some(counters(100, 100)),
                ..FastReadings::default()
            },
            FastReadings {
                cpu: Some(counters(150, 150)),
                ..FastReadings::default()
            },
            FastReadings {
                cpu: Some(counters(200, 200)),
                ..FastReadings::default()
            },
        ]
        .into(),
        slow: [SlowReadings {
            cpu_temperature_c: Some(67.0),
            ..SlowReadings::default()
        }]
        .into(),
        calls: Arc::clone(&calls),
    };
    let mut sampler = HostSampler::new(source);
    let first = sampler
        .sample(Duration::ZERO, UNIX_EPOCH)
        .ok_or("missing initial sample")?;
    assert_eq!(first.cpu_percent, None);
    assert_eq!(first.cpu_temperature_c, Some(67.0));
    assert!(
        sampler
            .sample(Duration::from_millis(999), UNIX_EPOCH)
            .is_none()
    );
    let second = sampler
        .sample(Duration::from_secs(1), UNIX_EPOCH)
        .ok_or("missing second sample")?;
    assert_eq!(second.cpu_percent, Some(50.0));
    assert_eq!(second.cpu_temperature_c, Some(67.0));
    assert_eq!(calls.0.load(Ordering::Relaxed), 2);
    assert_eq!(calls.1.load(Ordering::Relaxed), 1);
    sampler.reset();
    let resumed = sampler
        .sample(Duration::from_secs(2), UNIX_EPOCH)
        .ok_or("missing resume sample")?;
    assert_eq!(resumed.cpu_percent, None);
    assert_eq!(resumed.cpu_temperature_c, None);
    assert_eq!(calls.1.load(Ordering::Relaxed), 2);
    let _ = sampler.sample(Duration::from_millis(6999), UNIX_EPOCH);
    assert_eq!(calls.1.load(Ordering::Relaxed), 2);
    let _ = sampler.sample(Duration::from_secs(7), UNIX_EPOCH);
    assert_eq!(calls.1.load(Ordering::Relaxed), 3);
    Ok(())
}

#[test]
fn memory_and_filesystem_keep_their_units_and_reserved_space() -> TestResult {
    let source = FakeSource {
        fast: [FastReadings {
            memory: Some(MemoryReading {
                total_bytes: 4096,
                available_bytes: Some(1024),
            }),
            ..FastReadings::default()
        }]
        .into(),
        slow: [SlowReadings {
            disk: DiskReading::from_blocks(100, 25, 20, 4096),
            ..SlowReadings::default()
        }]
        .into(),
        calls: Arc::new((AtomicUsize::new(0), AtomicUsize::new(0))),
    };
    let sample = HostSampler::new(source)
        .sample(Duration::ZERO, UNIX_EPOCH)
        .ok_or("missing sample")?;
    assert_eq!(sample.memory_percent, Some(75.0));
    assert_eq!(sample.memory_used_bytes, Some(3072));
    assert_eq!(sample.memory_free_bytes, Some(1024));
    assert_eq!(sample.disk_percent, Some(75.0));
    assert_eq!(sample.disk_used_bytes, Some(75 * 4096));
    assert_eq!(sample.disk_free_bytes, Some(20 * 4096));
    assert_eq!(sample.disk_total_bytes, Some(100 * 4096));
    assert!(DiskReading::from_blocks(0, 0, 0, 4096).is_none());
    assert!(DiskReading::from_blocks(100, 101, 20, 4096).is_none());
    assert!(DiskReading::from_blocks(100, 25, 26, 4096).is_none());
    assert!(DiskReading::from_blocks(u64::MAX, 1, 0, 4096).is_none());
    Ok(())
}

#[test]
fn missing_memory_availability_is_not_estimated_and_cpu_history_cannot_go_stale() -> TestResult {
    let source = FakeSource {
        fast: [
            FastReadings {
                cpu: Some(counters(100, 100)),
                memory: Some(MemoryReading {
                    total_bytes: 4096,
                    available_bytes: None,
                }),
                ..FastReadings::default()
            },
            FastReadings::default(),
            FastReadings {
                cpu: Some(counters(200, 200)),
                ..FastReadings::default()
            },
            FastReadings {
                cpu: Some(counters(220, 280)),
                ..FastReadings::default()
            },
        ]
        .into(),
        slow: VecDeque::new(),
        calls: Arc::new((AtomicUsize::new(0), AtomicUsize::new(0))),
    };
    let mut sampler = HostSampler::new(source);
    let first = sampler
        .sample(Duration::ZERO, UNIX_EPOCH)
        .ok_or("missing initial sample")?;
    assert_eq!(first.memory_total_bytes, Some(4096));
    assert_eq!(first.memory_percent, None);
    assert_eq!(first.memory_used_bytes, None);
    for second in [1, 2] {
        let value = sampler
            .sample(Duration::from_secs(second), UNIX_EPOCH)
            .ok_or("missing recovery sample")?;
        assert_eq!(value.cpu_percent, None);
        assert_eq!(value.memory_total_bytes, None);
    }
    let restored = sampler
        .sample(Duration::from_secs(3), UNIX_EPOCH)
        .ok_or("missing valid delta")?;
    assert_eq!(restored.cpu_percent, Some(20.0));
    Ok(())
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> std::io::Result<Self> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let root =
            std::env::temp_dir().join(format!("turzx-metrics-{}-{nonce}", std::process::id()));
        for directory in [
            "proc",
            "sys/class/hwmon/hwmon0",
            "sys/class/hwmon/hwmon1",
            "sys/devices/system/cpu/cpufreq/policy0",
            "home",
        ] {
            fs::create_dir_all(root.join(directory))?;
        }
        Ok(Self(root))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn linux_sources_use_typed_counters_memavailable_and_labelled_temperatures() -> TestResult {
    let fixture = Fixture::new()?;
    let root = &fixture.0;
    let memory = [
        "MemTotal: 1024 kB",
        "MemFree: 1 kB",
        "MemAvailable: 256 kB",
        "Buffers: 0 kB",
        "Cached: 0 kB",
        "SwapCached: 0 kB",
        "Active: 0 kB",
        "Inactive: 0 kB",
        "SwapTotal: 0 kB",
        "SwapFree: 0 kB",
        "Dirty: 0 kB",
        "Writeback: 0 kB",
        "Mapped: 0 kB",
        "Slab: 0 kB",
        "Committed_AS: 0 kB",
        "VmallocTotal: 0 kB",
        "VmallocUsed: 0 kB",
        "VmallocChunk: 0 kB",
    ]
    .join("\n")
        + "\n";
    fs::write(root.join("proc/meminfo"), memory)?;
    fs::write(
        root.join("proc/stat"),
        "cpu 100 0 0 100 0 0 0 0 100 0\nctxt 0\nbtime 0\nprocesses 0\n",
    )?;
    fs::write(
        root.join("sys/devices/system/cpu/cpufreq/policy0/scaling_cur_freq"),
        "1234000\n",
    )?;
    for (number, name, label, value) in [
        (0, "acpitz", "CPU", "99000"),
        (1, "k10temp", "Tctl", "67000"),
    ] {
        let directory = root.join(format!("sys/class/hwmon/hwmon{number}"));
        fs::write(directory.join("name"), name)?;
        fs::write(directory.join("temp1_label"), label)?;
        fs::write(directory.join("temp1_input"), value)?;
    }
    let source = LinuxSources::with_roots(root.join("proc"), root.join("sys"), root.join("home"));
    let mut sampler = HostSampler::new(source);
    let first = sampler
        .sample(Duration::ZERO, UNIX_EPOCH)
        .ok_or("missing first sample")?;
    assert_eq!(first.cpu_percent, None);
    assert_eq!(first.cpu_frequency_mhz, Some(1234.0));
    assert_eq!(first.memory_total_bytes, Some(1024 * 1024));
    assert_eq!(first.memory_percent, Some(75.0));
    assert_eq!(first.cpu_temperature_c, Some(67.0));
    fs::write(
        root.join("proc/stat"),
        "cpu 150 0 0 150 0 0 0 0 150 0\nctxt 0\nbtime 0\nprocesses 0\n",
    )?;
    let second = sampler
        .sample(Duration::from_secs(1), UNIX_EPOCH)
        .ok_or("missing second sample")?;
    assert_eq!(second.cpu_percent, Some(50.0));
    fs::remove_file(root.join("proc/meminfo"))?;
    fs::write(root.join("sys/class/hwmon/hwmon1/temp1_fault"), "1\n")?;
    let missing = sampler
        .sample(Duration::from_secs(5), UNIX_EPOCH)
        .ok_or("missing slow sample")?;
    assert_eq!(missing.memory_percent, None);
    assert_eq!(missing.cpu_temperature_c, None);
    assert_eq!(missing.slow_sampled_at, Some(Duration::from_secs(5)));
    fs::remove_file(root.join("sys/class/hwmon/hwmon1/temp1_fault"))?;
    fs::write(root.join("sys/class/hwmon/hwmon1/temp1_input"), "55000\n")?;
    let restored = sampler
        .sample(Duration::from_secs(10), UNIX_EPOCH)
        .ok_or("missing restored sample")?;
    assert_eq!(restored.cpu_temperature_c, Some(55.0));
    fs::remove_file(root.join("sys/class/hwmon/hwmon1/temp1_input"))?;
    let gone = sampler
        .sample(Duration::from_secs(15), UNIX_EPOCH)
        .ok_or("missing removal sample")?;
    assert_eq!(gone.cpu_temperature_c, None);
    Ok(())
}
