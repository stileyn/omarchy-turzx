// SPDX-License-Identifier: GPL-3.0-only

//! Renderable subset of a validated theme.

use std::path::PathBuf;
use std::time::Duration;

use crate::image::{Rgb, RgbImage};

/// One static image drawn before text and metric views.
#[derive(Clone, Debug)]
pub struct RenderImage {
    pub path: PathBuf,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Text style shared by static labels and metric values.
#[derive(Clone, Debug)]
pub struct TextStyle {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub font: PathBuf,
    pub font_size: u32,
    pub color: Rgb,
    pub background_color: Rgb,
    pub background_image: Option<PathBuf>,
    pub anchor: String,
}

/// One static label drawn over the background.
#[derive(Clone, Debug)]
pub struct RenderText {
    pub text: String,
    pub style: TextStyle,
}

/// One filled progress bar.
#[derive(Clone, Debug)]
pub struct GraphStyle {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub min_value: f64,
    pub max_value: f64,
    pub bar_color: Rgb,
    pub outline: bool,
    pub background_color: Rgb,
    pub background_image: Option<PathBuf>,
}

/// A metric source used by a dynamic text or graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    CpuPercent,
    CpuFrequency,
    CpuTemperature,
    GpuPercent,
    GpuMemoryPercent,
    GpuMemoryBytes,
    GpuTemperature,
    MemoryPercent,
    MemoryUsed,
    MemoryFree,
    MemoryTotal,
    DiskPercent,
    DiskUsedBytes,
    DiskFreeBytes,
    DiskTotalBytes,
    DateDay,
    DateHour,
}

/// A dynamic text or graph in theme order.
#[derive(Clone, Debug)]
pub enum RenderItem {
    Text {
        metric: Metric,
        style: TextStyle,
        show_unit: bool,
        min_size: usize,
    },
    Graph {
        metric: Metric,
        style: GraphStyle,
    },
}

/// A validated theme with all resources resolved.
#[derive(Clone, Debug)]
pub struct RenderTheme {
    pub images: Vec<RenderImage>,
    pub texts: Vec<RenderText>,
    pub items: Vec<RenderItem>,
}

/// A reading ready for text formatting or graph filling.
#[derive(Clone, Debug)]
pub struct MetricReading {
    pub available: bool,
    pub value: f64,
    pub text: String,
    pub unit: String,
}

/// Fixed input snapshot for deterministic previews.
#[derive(Clone, Debug, Default)]
pub struct Metrics {
    pub sampled_at: Duration,
    pub slow_sampled_at: Option<Duration>,
    pub gpu_source: Option<String>,
    pub gpu_sampled_at: Option<Duration>,
    pub gpu_temperature_sampled_at: Option<Duration>,
    pub cpu_percent: Option<f64>,
    pub cpu_frequency_mhz: Option<f64>,
    pub cpu_temperature_c: Option<f64>,
    pub gpu_percent: Option<f64>,
    pub gpu_memory_percent: Option<f64>,
    pub gpu_memory_used_bytes: Option<u64>,
    pub gpu_temperature_c: Option<f64>,
    pub memory_percent: Option<f64>,
    pub memory_used_bytes: Option<u64>,
    pub memory_free_bytes: Option<u64>,
    pub memory_total_bytes: Option<u64>,
    pub disk_percent: Option<f64>,
    pub disk_used_bytes: Option<u64>,
    pub disk_free_bytes: Option<u64>,
    pub disk_total_bytes: Option<u64>,
    pub date_day: Option<String>,
    pub date_hour: Option<String>,
}

impl Metrics {
    /// The fixed values used by the preserved reference previews.
    #[must_use]
    pub fn demo() -> Self {
        Self {
            gpu_source: Some("NVIDIA".to_owned()),
            cpu_percent: Some(50.0),
            cpu_frequency_mhz: Some(2400.0),
            cpu_temperature_c: Some(67.3),
            gpu_percent: Some(50.0),
            gpu_memory_percent: Some(50.0),
            gpu_memory_used_bytes: Some(16_384 * 1024 * 1024),
            gpu_temperature_c: Some(67.3),
            memory_percent: Some(50.0),
            memory_used_bytes: Some(32_000_000_000),
            memory_free_bytes: Some(32_000_000_000),
            memory_total_bytes: Some(64_000_000_000),
            disk_percent: Some(50.0),
            disk_used_bytes: Some(500_000_000_000),
            disk_free_bytes: Some(500_000_000_000),
            disk_total_bytes: Some(1_000_000_000_000),
            date_day: Some("Sep 06, 2023".to_owned()),
            date_hour: Some("15:36:49".to_owned()),
            ..Self::default()
        }
    }

    pub fn clear_gpu(&mut self) {
        self.gpu_source = None;
        self.gpu_sampled_at = None;
        self.gpu_temperature_sampled_at = None;
        self.gpu_percent = None;
        self.gpu_memory_percent = None;
        self.gpu_memory_used_bytes = None;
        self.gpu_temperature_c = None;
    }
}

impl Metric {
    #[must_use]
    pub fn read(self, metrics: &Metrics) -> MetricReading {
        match self {
            Self::CpuPercent => percent(metrics.cpu_percent),
            Self::CpuFrequency => metrics
                .cpu_frequency_mhz
                .filter(|value| value.is_finite())
                .map_or_else(unavailable, |value| MetricReading {
                    available: true,
                    value: value / 1000.0,
                    text: format!("{:.2}", value / 1000.0),
                    unit: " GHz".to_owned(),
                }),
            Self::CpuTemperature => temperature(metrics.cpu_temperature_c),
            Self::GpuPercent => percent(metrics.gpu_percent),
            Self::GpuMemoryPercent => percent(metrics.gpu_memory_percent),
            Self::GpuMemoryBytes => memory(metrics.gpu_memory_used_bytes),
            Self::GpuTemperature => temperature(metrics.gpu_temperature_c),
            Self::MemoryPercent => percent(metrics.memory_percent),
            Self::MemoryUsed => memory(metrics.memory_used_bytes),
            Self::MemoryFree => memory(metrics.memory_free_bytes),
            Self::MemoryTotal => memory(metrics.memory_total_bytes),
            Self::DiskPercent => percent(metrics.disk_percent),
            Self::DiskUsedBytes => disk(metrics.disk_used_bytes),
            Self::DiskFreeBytes => disk(metrics.disk_free_bytes),
            Self::DiskTotalBytes => disk(metrics.disk_total_bytes),
            Self::DateDay => {
                metrics
                    .date_day
                    .as_ref()
                    .map_or_else(unavailable, |value| MetricReading {
                        available: true,
                        value: 0.0,
                        text: value.clone(),
                        unit: String::new(),
                    })
            }
            Self::DateHour => metrics
                .date_hour
                .as_ref()
                .map_or_else(unavailable, |value| MetricReading {
                    available: true,
                    value: 0.0,
                    text: value.clone(),
                    unit: String::new(),
                }),
        }
    }
}

fn percent(value: Option<f64>) -> MetricReading {
    value
        .filter(|value| value.is_finite() && (0.0..=100.0).contains(value))
        .map_or_else(unavailable, |value| MetricReading {
            available: true,
            value,
            text: format!("{:.0}", value.round()),
            unit: "%".to_owned(),
        })
}

fn temperature(value: Option<f64>) -> MetricReading {
    value
        .filter(|value| value.is_finite())
        .map_or_else(unavailable, |value| MetricReading {
            available: true,
            value,
            text: format!("{:.0}", value.round()),
            unit: "°C".to_owned(),
        })
}

fn memory(bytes: Option<u64>) -> MetricReading {
    let Some(bytes) = bytes else {
        return unavailable();
    };
    let value = bytes / (1024 * 1024);
    MetricReading {
        available: true,
        value: exact_f64(value),
        text: value.to_string(),
        unit: " M".to_owned(),
    }
}

fn exact_f64(value: u64) -> f64 {
    u32::try_from(value).map_or(f64::MAX, f64::from)
}

fn disk(bytes: Option<u64>) -> MetricReading {
    let Some(bytes) = bytes else {
        return unavailable();
    };
    let value = bytes / 1_000_000_000;
    MetricReading {
        available: true,
        value: exact_f64(value),
        text: value.to_string(),
        unit: " G".to_owned(),
    }
}

fn unavailable() -> MetricReading {
    MetricReading {
        available: false,
        value: 0.0,
        text: "--".to_owned(),
        unit: String::new(),
    }
}

/// A decoded preview frame and its theme identifier.
#[derive(Clone, Debug)]
pub struct Preview {
    pub theme: String,
    pub image: RgbImage,
    pub text_boxes: Vec<crate::image::Rect>,
}
