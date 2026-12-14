// SPDX-License-Identifier: GPL-3.0-only

//! Supported theme YAML subset and its structural validation.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::Error;
use crate::fonts::FontIndex;
use crate::image::{Rgb, RgbImage};
use crate::layout::{
    GraphStyle, Metric as ReadingMetric, RenderImage, RenderItem, RenderText, RenderTheme,
    TextStyle,
};
use crate::limits::{
    DEFAULT_FONT, MAX_AUTHOR_BYTES, MAX_COLOR_CHANNEL, MAX_FONT_BYTES, MAX_FONT_SIZE,
    MAX_IMAGE_BYTES, MAX_INTERVAL, MAX_ITEMS, MAX_MIN_SIZE, MAX_RESOURCE_BYTES, MAX_TEXT_BYTES,
    MAX_THEME_BYTES, SCREEN_HEIGHT, SCREEN_WIDTH,
};
use crate::resources::{has_extension, read_yaml, resolve_file, safe_relative};

/// Metadata for a theme that passed validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeSummary {
    /// Author as written in the theme, when present.
    pub author: Option<String>,
    /// Normalized display size.
    pub display_size: String,
    /// `portrait` or `reverse-portrait`.
    pub orientation: String,
    /// Number of static images.
    pub images: usize,
    /// Number of static texts.
    pub texts: usize,
    /// Number of metric text and graph views.
    pub views: usize,
}

#[derive(Debug, Default)]
struct ThemeState {
    images: usize,
    texts: usize,
    views: usize,
    visible: usize,
    resource_bytes: u64,
    seen_images: BTreeSet<PathBuf>,
    seen_fonts: BTreeSet<String>,
}

impl ThemeState {
    fn add_image(&mut self, path: &Path, size: u64) -> Result<(), Error> {
        if self.seen_images.insert(path.to_path_buf()) {
            self.resource_bytes = self
                .resource_bytes
                .checked_add(size)
                .ok_or_else(|| Error::new("theme resource size overflow"))?;
            if self.resource_bytes > MAX_RESOURCE_BYTES {
                return Err(Error::new("theme resources exceed the size limit"));
            }
        }
        Ok(())
    }

    fn add_font(&mut self, path: &str, size: u64) -> Result<(), Error> {
        if self.seen_fonts.insert(path.to_owned()) {
            self.resource_bytes = self
                .resource_bytes
                .checked_add(size)
                .ok_or_else(|| Error::new("theme resource size overflow"))?;
            if self.resource_bytes > MAX_RESOURCE_BYTES {
                return Err(Error::new("theme resources exceed the size limit"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTheme {
    author: Option<String>,
    display: Option<DisplaySection>,
    #[serde(default)]
    static_images: BTreeMap<String, RawImage>,
    #[serde(default)]
    static_text: BTreeMap<String, RawText>,
    #[serde(rename = "STATS")]
    stats: Stats,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct DisplaySection {
    #[serde(rename = "DISPLAY_SIZE")]
    size: Option<String>,
    #[serde(rename = "DISPLAY_ORIENTATION")]
    orientation: Option<String>,
    #[serde(rename = "DISPLAY_RGB_LED")]
    rgb_led: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct RawImage {
    path: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct RawText {
    text: Option<String>,
    x: i32,
    y: i32,
    width: Option<u32>,
    height: Option<u32>,
    font: Option<String>,
    font_size: Option<u32>,
    font_color: Option<String>,
    background_color: Option<String>,
    background_image: Option<String>,
    align: Option<String>,
    anchor: Option<String>,
    show: Option<bool>,
    show_unit: Option<bool>,
    min_size: Option<u32>,
    format: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct RawGraph {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    show: Option<bool>,
    min_value: Option<i32>,
    max_value: Option<i32>,
    bar_color: Option<String>,
    bar_outline: Option<bool>,
    background_color: Option<String>,
    background_image: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct Metric {
    interval: Option<u32>,
    text: Option<RawText>,
    graph: Option<RawGraph>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct Cpu {
    interval: Option<u32>,
    percentage: Option<Metric>,
    frequency: Option<Metric>,
    temperature: Option<Metric>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct Gpu {
    interval: Option<u32>,
    percentage: Option<Metric>,
    memory: Option<Metric>,
    temperature: Option<Metric>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct Memory {
    interval: Option<u32>,
    #[serde(rename = "VIRTUAL")]
    virtual_memory: Option<VirtualMemory>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct VirtualMemory {
    interval: Option<u32>,
    percent_text: Option<RawText>,
    graph: Option<RawGraph>,
    used: Option<RawText>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct Disk {
    interval: Option<u32>,
    used: Option<DiskUsed>,
    free: Option<DiskText>,
    total: Option<DiskText>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct DiskUsed {
    interval: Option<u32>,
    graph: Option<RawGraph>,
    text: Option<RawText>,
    percent_text: Option<RawText>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct DiskText {
    text: RawText,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct Date {
    interval: Option<u32>,
    day: Option<DatePart>,
    hour: Option<DatePart>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct DatePart {
    text: RawText,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
struct Stats {
    cpu: Option<Cpu>,
    gpu: Option<Gpu>,
    memory: Option<Memory>,
    disk: Option<Disk>,
    date: Option<Date>,
}

pub fn validate_theme(theme_dir: &Path, fonts: &FontIndex) -> Result<ThemeSummary, Error> {
    let theme_path = resolve_file(theme_dir, Path::new("theme.yaml"), MAX_THEME_BYTES)?;
    let raw: RawTheme = read_yaml(&theme_path.0, "theme.yaml", MAX_THEME_BYTES)?;
    let mut state = ThemeState::default();
    let author = raw.author.as_deref().map(validate_author).transpose()?;
    let display = raw.display.unwrap_or_default();
    let (display_size, orientation) = validate_display(&display)?;

    if !raw.static_images.contains_key("BACKGROUND") {
        return Err(Error::new(
            "static_images.BACKGROUND: required background is missing",
        ));
    }
    if raw.static_text.is_empty() {
        return Err(Error::new("static_text: at least one entry is required"));
    }

    for (name, image) in &raw.static_images {
        validate_image_spec(name, image, theme_dir, &mut state)?;
    }
    for (name, text) in &raw.static_text {
        state.texts = state
            .texts
            .checked_add(1)
            .ok_or_else(|| Error::new("static_text: too many entries"))?;
        if state.texts > MAX_ITEMS {
            return Err(Error::new("static_text: too many entries"));
        }
        validate_text(
            &format!("static_text.{name}"),
            text,
            theme_dir,
            fonts,
            &mut state,
            true,
        )?;
    }

    validate_stats(&raw.stats, theme_dir, fonts, &mut state)?;
    if state.visible == 0 {
        return Err(Error::new("STATS: no visible metric view"));
    }

    Ok(ThemeSummary {
        author,
        display_size,
        orientation,
        images: state.images,
        texts: state.texts,
        views: state.views,
    })
}

fn validate_display(display: &DisplaySection) -> Result<(String, String), Error> {
    let display_size = match display.size.as_deref() {
        Some(value) if value.trim_matches('"') == "3.5" => "3.5".to_owned(),
        Some(_) => return Err(Error::new("display.DISPLAY_SIZE: only 3.5 is supported")),
        None => "3.5".to_owned(),
    };
    let orientation = display
        .orientation
        .as_deref()
        .unwrap_or("portrait")
        .to_owned();
    if orientation != "portrait" && orientation != "reverse-portrait" {
        return Err(Error::new(
            "display.DISPLAY_ORIENTATION: only portrait layouts are supported",
        ));
    }
    if let Some(color) = &display.rgb_led {
        parse_color("display.DISPLAY_RGB_LED", color)?;
    }
    Ok((display_size, orientation))
}

fn validate_image_spec(
    name: &str,
    image: &RawImage,
    theme_dir: &Path,
    state: &mut ThemeState,
) -> Result<(), Error> {
    let context = format!("static_images.{name}");
    state.images = state
        .images
        .checked_add(1)
        .ok_or_else(|| Error::new("static_images: too many entries"))?;
    if state.images > MAX_ITEMS {
        return Err(Error::new("static_images: too many entries"));
    }
    validate_rect(&context, image.x, image.y, image.width, image.height)?;
    if image.width == 0 || image.height == 0 {
        return Err(Error::new(format!(
            "{context}: width and height are required"
        )));
    }
    validate_image(
        &context,
        &image.path,
        image.width,
        image.height,
        theme_dir,
        state,
    )?;
    if name == "BACKGROUND"
        && (image.x != 0
            || image.y != 0
            || image.width != SCREEN_WIDTH
            || image.height != SCREEN_HEIGHT)
    {
        return Err(Error::new(format!(
            "{context}: BACKGROUND must cover the 320x480 screen"
        )));
    }
    Ok(())
}

fn validate_image(
    context: &str,
    relative: &str,
    width: u32,
    height: u32,
    theme_dir: &Path,
    state: &mut ThemeState,
) -> Result<(), Error> {
    let relative = safe_relative(relative)?;
    if !has_extension(&relative, &["png"]) {
        return Err(Error::new(format!(
            "{context}: only PNG images are supported by the preview"
        )));
    }
    let (path, size) = resolve_file(theme_dir, &relative, MAX_IMAGE_BYTES)?;
    state.add_image(&path, size)?;
    let image_size = imagesize::size(&path)
        .map_err(|error| Error::new(format!("{context}: cannot read image dimensions: {error}")))?;
    let expected_width = usize::try_from(width)
        .map_err(|_| Error::new(format!("{context}: image width is too large")))?;
    let expected_height = usize::try_from(height)
        .map_err(|_| Error::new(format!("{context}: image height is too large")))?;
    if image_size.width != expected_width || image_size.height != expected_height {
        return Err(Error::new(format!(
            "{context}: image is {}x{}, expected {}x{}",
            image_size.width, image_size.height, width, height
        )));
    }
    let decoded = RgbImage::load_png(&path)
        .map_err(|error| Error::new(format!("{context}: cannot decode image: {error}")))?;
    if decoded.width() != width || decoded.height() != height {
        return Err(Error::new(format!(
            "{context}: decoded image does not match its declared size"
        )));
    }
    Ok(())
}

fn validate_background(
    context: &str,
    relative: &str,
    theme_dir: &Path,
    state: &mut ThemeState,
) -> Result<(), Error> {
    validate_image(
        context,
        relative,
        SCREEN_WIDTH,
        SCREEN_HEIGHT,
        theme_dir,
        state,
    )
}

fn validate_text(
    context: &str,
    text: &RawText,
    theme_dir: &Path,
    fonts: &FontIndex,
    state: &mut ThemeState,
    required: bool,
) -> Result<(), Error> {
    if let Some(value) = text.text.as_deref() {
        if value.is_empty() || value.len() > MAX_TEXT_BYTES {
            return Err(Error::new(format!(
                "{context}.TEXT: text must be from 1 to {MAX_TEXT_BYTES} bytes"
            )));
        }
    } else if required {
        return Err(Error::new(format!("{context}.TEXT: text is required")));
    }
    if text.width == Some(0) || text.height == Some(0) {
        return Err(Error::new(format!(
            "{context}: width and height must be positive when present"
        )));
    }
    validate_rect(
        context,
        text.x,
        text.y,
        text.width.unwrap_or(0),
        text.height.unwrap_or(0),
    )?;
    validate_text_style(context, text, theme_dir, fonts, state)
}

fn validate_text_style(
    context: &str,
    text: &RawText,
    theme_dir: &Path,
    fonts: &FontIndex,
    state: &mut ThemeState,
) -> Result<(), Error> {
    if let Some(size) = text.font_size
        && (size == 0 || size > MAX_FONT_SIZE)
    {
        return Err(Error::new(format!(
            "{context}.FONT_SIZE: expected 1 to {MAX_FONT_SIZE}"
        )));
    }
    if let Some(size) = text.min_size
        && size > MAX_MIN_SIZE
    {
        return Err(Error::new(format!(
            "{context}.MIN_SIZE: expected 0 to {MAX_MIN_SIZE}"
        )));
    }
    if let Some(color) = &text.font_color {
        parse_color(&format!("{context}.FONT_COLOR"), color)?;
    }
    if let Some(color) = &text.background_color {
        parse_color(&format!("{context}.BACKGROUND_COLOR"), color)?;
    }
    if let Some(align) = &text.align
        && !matches!(align.as_str(), "left" | "center" | "right")
    {
        return Err(Error::new(format!(
            "{context}.ALIGN: expected left, center or right"
        )));
    }
    if let Some(anchor) = &text.anchor {
        validate_anchor(context, anchor)?;
    }
    if let Some(format) = &text.format
        && !matches!(format.as_str(), "short" | "medium" | "long" | "full")
    {
        return Err(Error::new(format!(
            "{context}.FORMAT: expected short, medium, long or full"
        )));
    }
    let font = text.font.as_deref().unwrap_or(DEFAULT_FONT);
    let font_path =
        safe_relative(font).map_err(|error| Error::new(format!("{context}.FONT: {error}")))?;
    let font_key = font_path
        .to_str()
        .ok_or_else(|| Error::new(format!("{context}.FONT: font path is not UTF-8")))?;
    let font_file = fonts
        .get(font_key)
        .map_err(|error| Error::new(format!("{context}.FONT: {error}")))?;
    state.add_font(font_key, font_file.size)?;
    if let Some(background) = &text.background_image {
        validate_background(
            &format!("{context}.BACKGROUND_IMAGE"),
            background,
            theme_dir,
            state,
        )?;
    }
    Ok(())
}

fn validate_graph(
    context: &str,
    graph: &RawGraph,
    theme_dir: &Path,
    state: &mut ThemeState,
) -> Result<(), Error> {
    if graph.width == 0 || graph.height == 0 {
        return Err(Error::new(format!(
            "{context}: GRAPH width and height must be positive"
        )));
    }
    validate_rect(context, graph.x, graph.y, graph.width, graph.height)?;
    if let (Some(min), Some(max)) = (graph.min_value, graph.max_value)
        && min >= max
    {
        return Err(Error::new(format!(
            "{context}: MIN_VALUE must be less than MAX_VALUE"
        )));
    }
    if let Some(color) = &graph.bar_color {
        parse_color(&format!("{context}.BAR_COLOR"), color)?;
    }
    if let Some(color) = &graph.background_color {
        parse_color(&format!("{context}.BACKGROUND_COLOR"), color)?;
    }
    if let Some(background) = &graph.background_image {
        validate_background(
            &format!("{context}.BACKGROUND_IMAGE"),
            background,
            theme_dir,
            state,
        )?;
    }
    Ok(())
}

fn validate_stats(
    sections: &Stats,
    theme_dir: &Path,
    fonts: &FontIndex,
    state: &mut ThemeState,
) -> Result<(), Error> {
    if let Some(cpu) = &sections.cpu {
        validate_cpu(cpu, theme_dir, fonts, state)?;
    }
    if let Some(gpu) = &sections.gpu {
        validate_gpu(gpu, theme_dir, fonts, state)?;
    }
    if let Some(memory) = &sections.memory {
        validate_memory(memory, theme_dir, fonts, state)?;
    }
    if let Some(disk) = &sections.disk {
        validate_disk(disk, theme_dir, fonts, state)?;
    }
    if let Some(date) = &sections.date {
        validate_date(date, theme_dir, fonts, state)?;
    }
    Ok(())
}

fn validate_cpu(
    cpu: &Cpu,
    theme_dir: &Path,
    fonts: &FontIndex,
    state: &mut ThemeState,
) -> Result<(), Error> {
    validate_interval("STATS.CPU", cpu.interval)?;
    validate_metric(
        "STATS.CPU.PERCENTAGE",
        cpu.percentage.as_ref(),
        theme_dir,
        fonts,
        state,
    )?;
    validate_metric(
        "STATS.CPU.FREQUENCY",
        cpu.frequency.as_ref(),
        theme_dir,
        fonts,
        state,
    )?;
    validate_metric(
        "STATS.CPU.TEMPERATURE",
        cpu.temperature.as_ref(),
        theme_dir,
        fonts,
        state,
    )
}

fn validate_gpu(
    gpu: &Gpu,
    theme_dir: &Path,
    fonts: &FontIndex,
    state: &mut ThemeState,
) -> Result<(), Error> {
    validate_interval("STATS.GPU", gpu.interval)?;
    validate_metric(
        "STATS.GPU.PERCENTAGE",
        gpu.percentage.as_ref(),
        theme_dir,
        fonts,
        state,
    )?;
    validate_metric(
        "STATS.GPU.MEMORY",
        gpu.memory.as_ref(),
        theme_dir,
        fonts,
        state,
    )?;
    validate_metric(
        "STATS.GPU.TEMPERATURE",
        gpu.temperature.as_ref(),
        theme_dir,
        fonts,
        state,
    )
}

fn validate_memory(
    memory: &Memory,
    theme_dir: &Path,
    fonts: &FontIndex,
    state: &mut ThemeState,
) -> Result<(), Error> {
    validate_interval("STATS.MEMORY", memory.interval)?;
    let Some(virtual_memory) = &memory.virtual_memory else {
        return Ok(());
    };
    validate_interval("STATS.MEMORY.VIRTUAL", virtual_memory.interval)?;
    if let Some(text) = &virtual_memory.percent_text {
        add_view(state, "STATS.MEMORY.VIRTUAL.PERCENT_TEXT", text.show)?;
        validate_text(
            "STATS.MEMORY.VIRTUAL.PERCENT_TEXT",
            text,
            theme_dir,
            fonts,
            state,
            false,
        )?;
    }
    if let Some(graph) = &virtual_memory.graph {
        add_view(state, "STATS.MEMORY.VIRTUAL.GRAPH", graph.show)?;
        validate_graph("STATS.MEMORY.VIRTUAL.GRAPH", graph, theme_dir, state)?;
    }
    if let Some(text) = &virtual_memory.used {
        add_view(state, "STATS.MEMORY.VIRTUAL.USED", text.show)?;
        validate_text(
            "STATS.MEMORY.VIRTUAL.USED",
            text,
            theme_dir,
            fonts,
            state,
            false,
        )?;
    }
    Ok(())
}

fn validate_disk(
    disk: &Disk,
    theme_dir: &Path,
    fonts: &FontIndex,
    state: &mut ThemeState,
) -> Result<(), Error> {
    validate_interval("STATS.DISK", disk.interval)?;
    if let Some(used) = &disk.used {
        validate_interval("STATS.DISK.USED", used.interval)?;
        if let Some(text) = &used.text {
            add_view(state, "STATS.DISK.USED.TEXT", text.show)?;
            validate_text("STATS.DISK.USED.TEXT", text, theme_dir, fonts, state, false)?;
        }
        if let Some(text) = &used.percent_text {
            add_view(state, "STATS.DISK.USED.PERCENT_TEXT", text.show)?;
            validate_text(
                "STATS.DISK.USED.PERCENT_TEXT",
                text,
                theme_dir,
                fonts,
                state,
                false,
            )?;
        }
        if let Some(graph) = &used.graph {
            add_view(state, "STATS.DISK.USED.GRAPH", graph.show)?;
            validate_graph("STATS.DISK.USED.GRAPH", graph, theme_dir, state)?;
        }
    }
    if let Some(free) = &disk.free {
        add_view(state, "STATS.DISK.FREE.TEXT", free.text.show)?;
        validate_text(
            "STATS.DISK.FREE.TEXT",
            &free.text,
            theme_dir,
            fonts,
            state,
            false,
        )?;
    }
    if let Some(total) = &disk.total {
        add_view(state, "STATS.DISK.TOTAL.TEXT", total.text.show)?;
        validate_text(
            "STATS.DISK.TOTAL.TEXT",
            &total.text,
            theme_dir,
            fonts,
            state,
            false,
        )?;
    }
    Ok(())
}

fn validate_date(
    date: &Date,
    theme_dir: &Path,
    fonts: &FontIndex,
    state: &mut ThemeState,
) -> Result<(), Error> {
    validate_interval("STATS.DATE", date.interval)?;
    if let Some(day) = &date.day {
        add_view(state, "STATS.DATE.DAY.TEXT", day.text.show)?;
        validate_text(
            "STATS.DATE.DAY.TEXT",
            &day.text,
            theme_dir,
            fonts,
            state,
            false,
        )?;
    }
    if let Some(hour) = &date.hour {
        add_view(state, "STATS.DATE.HOUR.TEXT", hour.text.show)?;
        validate_text(
            "STATS.DATE.HOUR.TEXT",
            &hour.text,
            theme_dir,
            fonts,
            state,
            false,
        )?;
    }
    Ok(())
}

fn validate_metric(
    context: &str,
    metric: Option<&Metric>,
    theme_dir: &Path,
    fonts: &FontIndex,
    state: &mut ThemeState,
) -> Result<(), Error> {
    let Some(metric) = metric else {
        return Ok(());
    };
    validate_interval(context, metric.interval)?;
    if let Some(text) = &metric.text {
        add_view(state, &format!("{context}.TEXT"), text.show)?;
        validate_text(
            &format!("{context}.TEXT"),
            text,
            theme_dir,
            fonts,
            state,
            false,
        )?;
    }
    if let Some(graph) = &metric.graph {
        add_view(state, &format!("{context}.GRAPH"), graph.show)?;
        validate_graph(&format!("{context}.GRAPH"), graph, theme_dir, state)?;
    }
    Ok(())
}

fn add_view(state: &mut ThemeState, context: &str, show: Option<bool>) -> Result<(), Error> {
    state.views = state
        .views
        .checked_add(1)
        .ok_or_else(|| Error::new(format!("{context}: too many views")))?;
    if state.views > MAX_ITEMS {
        return Err(Error::new(format!("{context}: too many views")));
    }
    if show == Some(true) {
        state.visible = state
            .visible
            .checked_add(1)
            .ok_or_else(|| Error::new(format!("{context}: too many visible views")))?;
    }
    Ok(())
}

fn validate_interval(context: &str, interval: Option<u32>) -> Result<(), Error> {
    if let Some(value) = interval
        && value > MAX_INTERVAL
    {
        return Err(Error::new(format!(
            "{context}.INTERVAL: expected 0 to {MAX_INTERVAL}"
        )));
    }
    Ok(())
}

fn validate_rect(context: &str, x: i32, y: i32, width: u32, height: u32) -> Result<(), Error> {
    if x < 0 || y < 0 {
        return Err(Error::new(format!(
            "{context}: coordinates must not be negative"
        )));
    }
    if i64::from(x) >= i64::from(SCREEN_WIDTH) || i64::from(y) >= i64::from(SCREEN_HEIGHT) {
        return Err(Error::new(format!(
            "{context}: origin is outside the 320x480 screen"
        )));
    }
    let right = i64::from(x) + i64::from(width);
    let bottom = i64::from(y) + i64::from(height);
    if right > i64::from(SCREEN_WIDTH) || bottom > i64::from(SCREEN_HEIGHT) {
        return Err(Error::new(format!(
            "{context}: rectangle is outside the 320x480 screen"
        )));
    }
    Ok(())
}

fn validate_anchor(context: &str, anchor: &str) -> Result<(), Error> {
    let mut characters = anchor.chars();
    let horizontal = characters.next();
    let vertical = characters.next();
    if characters.next().is_some()
        || !matches!(horizontal, Some('l' | 'm' | 'r'))
        || !matches!(vertical, Some('t' | 'a' | 'm' | 's' | 'b' | 'd'))
    {
        return Err(Error::new(format!(
            "{context}.ANCHOR: expected two characters such as lt, lm or mm"
        )));
    }
    Ok(())
}

fn parse_color(context: &str, value: &str) -> Result<(u8, u8, u8), Error> {
    let mut channels = value.split(',').map(str::trim);
    let red = channels
        .next()
        .ok_or_else(|| Error::new(format!("{context}: expected an RGB value")))?;
    let green = channels
        .next()
        .ok_or_else(|| Error::new(format!("{context}: expected an RGB value")))?;
    let blue = channels
        .next()
        .ok_or_else(|| Error::new(format!("{context}: expected an RGB value")))?;
    if channels.next().is_some() {
        return Err(Error::new(format!("{context}: expected an RGB value")));
    }
    let parse = |part: &str| -> Result<u8, Error> {
        let value: u32 = part
            .parse()
            .map_err(|_| Error::new(format!("{context}: expected numeric RGB channels")))?;
        if value > MAX_COLOR_CHANNEL {
            return Err(Error::new(format!(
                "{context}: RGB channels must be 0 to {MAX_COLOR_CHANNEL}"
            )));
        }
        u8::try_from(value)
            .map_err(|_| Error::new(format!("{context}: RGB channel is out of range")))
    };
    Ok((parse(red)?, parse(green)?, parse(blue)?))
}

fn validate_author(author: &str) -> Result<String, Error> {
    if author.len() > MAX_AUTHOR_BYTES || author.chars().any(char::is_control) {
        return Err(Error::new("theme.author: invalid author"));
    }
    Ok(author.to_owned())
}

#[expect(
    clippy::redundant_pub_crate,
    reason = "crate helper used by the preview module"
)]
pub(crate) fn load_render_theme(theme_dir: &Path, fonts_root: &Path) -> Result<RenderTheme, Error> {
    let theme_path = resolve_file(theme_dir, Path::new("theme.yaml"), MAX_THEME_BYTES)?;
    let raw: RawTheme = read_yaml(&theme_path.0, "theme.yaml", MAX_THEME_BYTES)?;
    let mut images = Vec::new();
    for image in raw.static_images.values() {
        images.push(RenderImage {
            path: resolve_image(theme_dir, &image.path)?,
            x: image.x,
            y: image.y,
            width: image.width,
            height: image.height,
        });
    }
    let mut texts = Vec::new();
    for text in raw.static_text.values() {
        let Some(value) = text.text.as_deref() else {
            continue;
        };
        texts.push(RenderText {
            text: value.to_owned(),
            style: render_text_style(text, theme_dir, fonts_root)?,
        });
    }
    let mut items = Vec::new();
    build_render_items(&raw.stats, theme_dir, fonts_root, &mut items)?;
    Ok(RenderTheme {
        images,
        texts,
        items,
    })
}

#[expect(
    clippy::too_many_lines,
    reason = "one ordered pass over the supported theme sections"
)]
fn build_render_items(
    stats: &Stats,
    theme_dir: &Path,
    fonts_root: &Path,
    items: &mut Vec<RenderItem>,
) -> Result<(), Error> {
    if let Some(cpu) = &stats.cpu {
        let section = cpu.interval.unwrap_or(1);
        if let Some(view) = &cpu.percentage {
            add_metric(
                view,
                ReadingMetric::CpuPercent,
                view.interval.unwrap_or(section),
                0,
                false,
                theme_dir,
                fonts_root,
                items,
            )?;
        }
        if let Some(view) = &cpu.frequency {
            add_metric(
                view,
                ReadingMetric::CpuFrequency,
                view.interval.unwrap_or(section),
                0,
                false,
                theme_dir,
                fonts_root,
                items,
            )?;
        }
        if let Some(view) = &cpu.temperature {
            add_metric(
                view,
                ReadingMetric::CpuTemperature,
                view.interval.unwrap_or(section),
                0,
                false,
                theme_dir,
                fonts_root,
                items,
            )?;
        }
    }
    if let Some(gpu) = &stats.gpu {
        let section = gpu.interval.unwrap_or(1);
        if let Some(view) = &gpu.percentage {
            add_metric(
                view,
                ReadingMetric::GpuPercent,
                view.interval.unwrap_or(section),
                0,
                false,
                theme_dir,
                fonts_root,
                items,
            )?;
        }
        if let Some(view) = &gpu.memory {
            let interval = view.interval.unwrap_or(section);
            add_metric(
                view,
                ReadingMetric::GpuMemoryPercent,
                interval,
                0,
                true,
                theme_dir,
                fonts_root,
                items,
            )?;
            add_text_raw(
                view.text.as_ref(),
                ReadingMetric::GpuMemoryBytes,
                interval,
                5,
                theme_dir,
                fonts_root,
                items,
            )?;
        }
        if let Some(view) = &gpu.temperature {
            add_metric(
                view,
                ReadingMetric::GpuTemperature,
                view.interval.unwrap_or(section),
                0,
                false,
                theme_dir,
                fonts_root,
                items,
            )?;
        }
    }
    if let Some(memory) = &stats.memory {
        let section = memory.interval.unwrap_or(1);
        if let Some(view) = &memory.virtual_memory {
            let interval = view.interval.unwrap_or(section);
            add_graph_item(
                view.graph.as_ref(),
                ReadingMetric::MemoryPercent,
                interval,
                theme_dir,
                items,
            )?;
            add_text_raw(
                view.used.as_ref(),
                ReadingMetric::MemoryUsed,
                interval,
                5,
                theme_dir,
                fonts_root,
                items,
            )?;
            add_text_raw(
                view.percent_text.as_ref(),
                ReadingMetric::MemoryPercent,
                interval,
                3,
                theme_dir,
                fonts_root,
                items,
            )?;
        }
    }
    if let Some(disk) = &stats.disk {
        let section = disk.interval.unwrap_or(1);
        if let Some(used) = &disk.used {
            let interval = used.interval.unwrap_or(section);
            add_graph_item(
                used.graph.as_ref(),
                ReadingMetric::DiskPercent,
                interval,
                theme_dir,
                items,
            )?;
            add_text_raw(
                used.text.as_ref(),
                ReadingMetric::DiskUsedBytes,
                interval,
                5,
                theme_dir,
                fonts_root,
                items,
            )?;
            add_text_raw(
                used.percent_text.as_ref(),
                ReadingMetric::DiskPercent,
                interval,
                3,
                theme_dir,
                fonts_root,
                items,
            )?;
        }
        if let Some(free) = &disk.free {
            add_text_raw(
                Some(&free.text),
                ReadingMetric::DiskFreeBytes,
                section,
                5,
                theme_dir,
                fonts_root,
                items,
            )?;
        }
        if let Some(total) = &disk.total {
            add_text_raw(
                Some(&total.text),
                ReadingMetric::DiskTotalBytes,
                section,
                5,
                theme_dir,
                fonts_root,
                items,
            )?;
        }
    }
    if let Some(date) = &stats.date {
        let section = date.interval.unwrap_or(1);
        if let Some(day) = &date.day {
            add_text_raw(
                Some(&day.text),
                ReadingMetric::DateDay,
                section,
                0,
                theme_dir,
                fonts_root,
                items,
            )?;
        }
        if let Some(hour) = &date.hour {
            add_text_raw(
                Some(&hour.text),
                ReadingMetric::DateHour,
                section,
                0,
                theme_dir,
                fonts_root,
                items,
            )?;
        }
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "the ordered item builder keeps theme paths and output explicit"
)]
fn add_metric(
    view: &Metric,
    metric: ReadingMetric,
    interval: u32,
    default_min_size: usize,
    skip_text: bool,
    theme_dir: &Path,
    fonts_root: &Path,
    items: &mut Vec<RenderItem>,
) -> Result<(), Error> {
    if !skip_text {
        add_text_raw(
            view.text.as_ref(),
            metric,
            interval,
            default_min_size,
            theme_dir,
            fonts_root,
            items,
        )?;
    }
    add_graph_item(view.graph.as_ref(), metric, interval, theme_dir, items)
}

fn add_text_raw(
    text: Option<&RawText>,
    metric: ReadingMetric,
    interval: u32,
    default_min_size: usize,
    theme_dir: &Path,
    fonts_root: &Path,
    items: &mut Vec<RenderItem>,
) -> Result<(), Error> {
    let Some(text) = text else {
        return Ok(());
    };
    if !text.show.unwrap_or(false) || interval == 0 {
        return Ok(());
    }
    let default_min = u32::try_from(default_min_size).unwrap_or(0);
    items.push(RenderItem::Text {
        metric,
        style: render_text_style(text, theme_dir, fonts_root)?,
        show_unit: text.show_unit.unwrap_or(true),
        min_size: usize::try_from(text.min_size.unwrap_or(default_min)).unwrap_or(default_min_size),
    });
    Ok(())
}

fn add_graph_item(
    graph: Option<&RawGraph>,
    metric: ReadingMetric,
    interval: u32,
    theme_dir: &Path,
    items: &mut Vec<RenderItem>,
) -> Result<(), Error> {
    let Some(graph) = graph else {
        return Ok(());
    };
    if !graph.show.unwrap_or(false) || interval == 0 {
        return Ok(());
    }
    items.push(RenderItem::Graph {
        metric,
        style: GraphStyle {
            x: graph.x,
            y: graph.y,
            width: i32::try_from(graph.width)
                .map_err(|_| Error::new("graph width is out of range"))?,
            height: i32::try_from(graph.height)
                .map_err(|_| Error::new("graph height is out of range"))?,
            min_value: f64::from(graph.min_value.unwrap_or(0)),
            max_value: f64::from(graph.max_value.unwrap_or(100)),
            bar_color: parse_rgb(graph.bar_color.as_deref(), Rgb::BLACK)?,
            outline: graph.bar_outline.unwrap_or(false),
            background_color: parse_rgb(graph.background_color.as_deref(), Rgb::WHITE)?,
            background_image: graph
                .background_image
                .as_deref()
                .map(|value| resolve_image(theme_dir, value))
                .transpose()?,
        },
    });
    Ok(())
}

fn render_text_style(
    text: &RawText,
    theme_dir: &Path,
    fonts_root: &Path,
) -> Result<TextStyle, Error> {
    Ok(TextStyle {
        x: text.x,
        y: text.y,
        width: i32::try_from(text.width.unwrap_or(0))
            .map_err(|_| Error::new("text width is out of range"))?,
        height: i32::try_from(text.height.unwrap_or(0))
            .map_err(|_| Error::new("text height is out of range"))?,
        font: resolve_font(fonts_root, text.font.as_deref().unwrap_or(DEFAULT_FONT))?,
        font_size: text.font_size.unwrap_or(10),
        color: parse_rgb(text.font_color.as_deref(), Rgb::BLACK)?,
        background_color: parse_rgb(text.background_color.as_deref(), Rgb::WHITE)?,
        background_image: text
            .background_image
            .as_deref()
            .map(|value| resolve_image(theme_dir, value))
            .transpose()?,
        anchor: text.anchor.clone().unwrap_or_else(|| "lt".to_owned()),
    })
}

fn resolve_image(theme_dir: &Path, value: &str) -> Result<PathBuf, Error> {
    let relative = safe_relative(value)?;
    let (path, _) = resolve_file(theme_dir, &relative, MAX_IMAGE_BYTES)?;
    Ok(path)
}

fn resolve_font(fonts_root: &Path, value: &str) -> Result<PathBuf, Error> {
    let relative = safe_relative(value)?;
    let (path, _) = resolve_file(fonts_root, &relative, MAX_FONT_BYTES)?;
    Ok(path)
}

fn parse_rgb(value: Option<&str>, fallback: Rgb) -> Result<Rgb, Error> {
    match value {
        Some(value) => {
            let (r, g, b) = parse_color("colour", value)?;
            Ok(Rgb::new(r, g, b))
        }
        None => Ok(fallback),
    }
}

#[cfg(test)]
mod render_tests {
    use super::*;

    #[test]
    fn includes_virtual_memory_used_text() -> Result<(), Error> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let theme = load_render_theme(
            &root.join("resources/themes/3.5inchTheme2"),
            &root.join("resources/fonts"),
        )?;
        assert!(theme.items.iter().any(|item| matches!(
            item,
            RenderItem::Text {
                metric: ReadingMetric::MemoryUsed,
                ..
            }
        )));
        Ok(())
    }
}
