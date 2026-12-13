// SPDX-License-Identifier: GPL-3.0-only

//! Closed catalogue and resource validation.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

use crate::error::Error;

const SCREEN_WIDTH: u32 = 320;
const SCREEN_HEIGHT: u32 = 480;
const MAX_CATALOG_BYTES: u64 = 16 * 1024;
const MAX_THEME_BYTES: u64 = 64 * 1024;
const MAX_IMAGE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_FONT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_LICENSE_BYTES: u64 = 1024 * 1024;
const MAX_RESOURCE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_THEMES: usize = 64;
const MAX_ITEMS: usize = 256;
const MAX_ID_BYTES: usize = 64;
const MAX_TITLE_BYTES: usize = 128;
const MAX_AUTHOR_BYTES: usize = 128;
const MAX_TEXT_BYTES: usize = 512;
const MAX_PATH_BYTES: usize = 255;
const MAX_FONT_SIZE: u32 = 200;
const MAX_MIN_SIZE: u32 = 32;
const MAX_INTERVAL: u32 = 3600;
const MAX_COLOR_CHANNEL: u32 = 255;
const DEFAULT_FONT: &str = "RobotoMono-Regular.ttf";

/// A loaded catalogue with one result per listed theme.
#[derive(Debug)]
pub struct Catalog {
    entries: Vec<CatalogEntry>,
}

impl Catalog {
    /// Loads the catalogue and validates every listed theme.
    ///
    /// # Errors
    ///
    /// Returns an error when the resource roots, catalogue manifest or font
    /// manifest are malformed, or when a catalogue entry is duplicated.
    pub fn load(resources: &Path) -> Result<Self, Error> {
        let resources = canonical_dir(resources)?;
        let themes_root = canonical_dir(&resources.join("themes"))?;
        let fonts_root = canonical_dir(&resources.join("fonts"))?;
        let fonts_path = resolve_file(&resources, Path::new("fonts.yaml"), MAX_CATALOG_BYTES)?;
        let fonts = FontIndex::load(&fonts_path.0, &fonts_root)?;
        let catalog_path = resolve_file(&resources, Path::new("catalog.yaml"), MAX_CATALOG_BYTES)?;
        let manifest: CatalogFile = read_yaml(&catalog_path.0, MAX_CATALOG_BYTES)?;

        if manifest.version != 1 {
            return Err(Error::new("catalog.yaml: only version 1 is supported"));
        }
        if manifest.themes.is_empty() || manifest.themes.len() > MAX_THEMES {
            return Err(Error::new(format!(
                "catalog.yaml: themes must contain 1 to {MAX_THEMES} entries"
            )));
        }

        let mut ids = BTreeSet::new();
        let mut directories = BTreeSet::new();
        let mut entries = Vec::with_capacity(manifest.themes.len());

        for item in manifest.themes {
            validate_id(&item.id)?;
            validate_title(&item.title)?;
            let directory = safe_relative(&item.directory)?;
            if directory.components().count() != 1 {
                return Err(Error::new(format!(
                    "catalog.yaml: theme {} directory must be one path component",
                    item.id
                )));
            }
            if !ids.insert(item.id.clone()) {
                return Err(Error::new(format!(
                    "catalog.yaml: duplicate theme id {}",
                    item.id
                )));
            }
            if !directories.insert(item.directory.clone()) {
                return Err(Error::new(format!(
                    "catalog.yaml: duplicate theme directory {}",
                    item.directory
                )));
            }
            let theme_dir = resolve_dir(&themes_root, &directory);
            let summary = theme_dir.and_then(|dir| validate_theme(&dir, &fonts));
            entries.push(CatalogEntry {
                id: item.id,
                title: item.title,
                directory: item.directory,
                summary,
            });
        }

        Ok(Self { entries })
    }

    /// Returns the catalogue entries in manifest order.
    #[must_use]
    pub fn entries(&self) -> &[CatalogEntry] {
        &self.entries
    }

    /// Returns true when every listed theme passed validation.
    #[must_use]
    pub fn all_valid(&self) -> bool {
        self.entries.iter().all(CatalogEntry::is_valid)
    }
}

/// One catalogue entry and its validation result.
#[derive(Debug)]
pub struct CatalogEntry {
    id: String,
    title: String,
    directory: String,
    summary: Result<ThemeSummary, Error>,
}

impl CatalogEntry {
    /// Returns the stable catalogue identifier.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the user-visible title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Returns the relative theme directory.
    #[must_use]
    pub fn directory(&self) -> &str {
        &self.directory
    }

    /// Returns the summary or the reason why the theme is unavailable.
    ///
    /// # Errors
    ///
    /// Returns the validation failure stored for this entry.
    pub const fn summary(&self) -> Result<&ThemeSummary, &Error> {
        self.summary.as_ref()
    }

    /// Returns true when this theme passed validation.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.summary.is_ok()
    }
}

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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile {
    version: u8,
    themes: Vec<CatalogTheme>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogTheme {
    id: String,
    directory: String,
    title: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FontManifest {
    version: u8,
    fonts: Vec<FontDefinition>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FontDefinition {
    path: String,
    sha256: String,
    license: String,
}

#[derive(Debug)]
struct FontFile {
    size: u64,
}

#[derive(Debug)]
struct FontIndex {
    entries: BTreeMap<String, FontFile>,
}

impl FontIndex {
    fn load(manifest_path: &Path, fonts_root: &Path) -> Result<Self, Error> {
        let manifest: FontManifest = read_yaml(manifest_path, MAX_CATALOG_BYTES)?;
        if manifest.version != 1 {
            return Err(Error::new("fonts.yaml: only version 1 is supported"));
        }
        if manifest.fonts.is_empty() {
            return Err(Error::new("fonts.yaml: at least one font is required"));
        }

        let mut entries = BTreeMap::new();
        for definition in manifest.fonts {
            let relative = safe_relative(&definition.path)?;
            if !has_extension(&relative, &["ttf", "otf"]) {
                return Err(Error::new(format!(
                    "fonts.yaml: unsupported font extension {}",
                    definition.path
                )));
            }
            if definition.sha256.len() != 64
                || !definition
                    .sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit())
            {
                return Err(Error::new(format!(
                    "fonts.yaml: invalid sha256 for {}",
                    definition.path
                )));
            }
            let license = safe_relative(&definition.license)?;
            resolve_file(fonts_root, &license, MAX_LICENSE_BYTES)?;
            let (path, size) = resolve_file(fonts_root, &relative, MAX_FONT_BYTES)?;
            let bytes = fs::read(&path).map_err(|error| {
                Error::new(format!(
                    "fonts.yaml: cannot read {}: {error}",
                    definition.path
                ))
            })?;
            let digest = Sha256::digest(bytes);
            let mut actual = String::with_capacity(64);
            for byte in digest {
                use std::fmt::Write as _;
                write!(&mut actual, "{byte:02x}").map_err(|_| {
                    Error::new(format!(
                        "fonts.yaml: cannot format checksum for {}",
                        definition.path
                    ))
                })?;
            }
            if actual != definition.sha256.to_ascii_lowercase() {
                return Err(Error::new(format!(
                    "fonts.yaml: checksum mismatch for {}",
                    definition.path
                )));
            }
            if entries.insert(definition.path, FontFile { size }).is_some() {
                return Err(Error::new("fonts.yaml: duplicate font path"));
            }
        }

        if !entries.contains_key(DEFAULT_FONT) {
            return Err(Error::new(format!(
                "fonts.yaml: default font {DEFAULT_FONT} is missing"
            )));
        }
        Ok(Self { entries })
    }

    fn get(&self, path: &str) -> Option<&FontFile> {
        self.entries.get(path)
    }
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
    #[expect(
        dead_code,
        reason = "accepted by the theme schema; the renderer uses it"
    )]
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
    #[expect(
        dead_code,
        reason = "accepted by the theme schema; the renderer uses it"
    )]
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

fn validate_theme(theme_dir: &Path, fonts: &FontIndex) -> Result<ThemeSummary, Error> {
    let theme_path = resolve_file(theme_dir, Path::new("theme.yaml"), MAX_THEME_BYTES)?;
    let raw: RawTheme = read_yaml(&theme_path.0, MAX_THEME_BYTES)?;
    let mut state = ThemeState::default();
    let author = raw.author.as_deref().map(validate_author).transpose()?;
    let display = raw.display.unwrap_or_default();
    let (display_size, orientation) = validate_display(&display)?;

    if raw.static_images.is_empty() {
        return Err(Error::new("static_images: at least BACKGROUND is required"));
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
    if !has_extension(&relative, &["png", "jpg", "jpeg"]) {
        return Err(Error::new(format!(
            "{context}: unsupported image extension"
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
    let font_file = fonts
        .get(font)
        .ok_or_else(|| Error::new(format!("{context}.FONT: unknown font {font}")))?;
    state.add_font(font, font_file.size)?;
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

fn validate_id(id: &str) -> Result<(), Error> {
    if id.is_empty()
        || id.len() > MAX_ID_BYTES
        || id.starts_with('-')
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(Error::new(format!(
            "catalog.yaml: invalid theme id {id}; use lowercase letters, digits and '-'"
        )));
    }
    Ok(())
}

fn validate_title(title: &str) -> Result<(), Error> {
    if title.is_empty() || title.len() > MAX_TITLE_BYTES || title.chars().any(char::is_control) {
        return Err(Error::new("catalog.yaml: invalid theme title"));
    }
    Ok(())
}

fn validate_author(author: &str) -> Result<String, Error> {
    if author.len() > MAX_AUTHOR_BYTES || author.chars().any(char::is_control) {
        return Err(Error::new("theme.author: invalid author"));
    }
    Ok(author.to_owned())
}

fn safe_relative(value: &str) -> Result<PathBuf, Error> {
    if value.is_empty()
        || value.len() > MAX_PATH_BYTES
        || value.contains('\\')
        || value.contains(':')
        || value.contains('\0')
        || value.contains("://")
    {
        return Err(Error::new(format!("invalid relative path: {value}")));
    }
    let path = Path::new(value);
    if path.is_absolute() {
        return Err(Error::new(format!("absolute path is not allowed: {value}")));
    }
    for component in path.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(Error::new(format!(
                "path traversal is not allowed: {value}"
            )));
        }
    }
    Ok(path.to_path_buf())
}

fn has_extension(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            allowed
                .iter()
                .any(|allowed| extension.eq_ignore_ascii_case(allowed))
        })
}

fn canonical_dir(path: &Path) -> Result<PathBuf, Error> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| Error::new(format!("cannot inspect {}: {error}", path.display())))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(Error::new(format!(
            "{} is not a real directory",
            path.display()
        )));
    }
    path.canonicalize()
        .map_err(|error| Error::new(format!("cannot resolve {}: {error}", path.display())))
}

fn resolve_file(root: &Path, relative: &Path, maximum_bytes: u64) -> Result<(PathBuf, u64), Error> {
    let path = resolve_path(root, relative)?;
    let metadata = fs::symlink_metadata(&path)
        .map_err(|error| Error::new(format!("cannot inspect {}: {error}", path.display())))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(Error::new(format!(
            "{} is not a regular file",
            relative.display()
        )));
    }
    let size = metadata.len();
    if size == 0 || size > maximum_bytes {
        return Err(Error::new(format!(
            "{}: file size must be from 1 to {maximum_bytes} bytes",
            relative.display()
        )));
    }
    let canonical = path
        .canonicalize()
        .map_err(|error| Error::new(format!("cannot resolve {}: {error}", relative.display())))?;
    if !canonical.starts_with(root) {
        return Err(Error::new(format!(
            "{} escapes its resource root",
            relative.display()
        )));
    }
    Ok((canonical, size))
}

fn resolve_dir(root: &Path, relative: &Path) -> Result<PathBuf, Error> {
    let path = resolve_path(root, relative)?;
    let metadata = fs::symlink_metadata(&path)
        .map_err(|error| Error::new(format!("cannot inspect {}: {error}", relative.display())))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(Error::new(format!(
            "{} is not a real directory",
            relative.display()
        )));
    }
    let canonical = path
        .canonicalize()
        .map_err(|error| Error::new(format!("cannot resolve {}: {error}", relative.display())))?;
    if !canonical.starts_with(root) {
        return Err(Error::new(format!(
            "{} escapes its resource root",
            relative.display()
        )));
    }
    Ok(canonical)
}

fn resolve_path(root: &Path, relative: &Path) -> Result<PathBuf, Error> {
    let mut current = root.to_path_buf();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            return Err(Error::new("path traversal is not allowed"));
        };
        current.push(part);
        let metadata = fs::symlink_metadata(&current).map_err(|error| {
            Error::new(format!("cannot inspect {}: {error}", relative.display()))
        })?;
        if metadata.file_type().is_symlink() {
            return Err(Error::new(format!(
                "{}: symbolic links are not allowed",
                relative.display()
            )));
        }
    }
    Ok(current)
}

fn read_yaml<T: DeserializeOwned>(path: &Path, maximum_bytes: u64) -> Result<T, Error> {
    let bytes = fs::read(path)
        .map_err(|error| Error::new(format!("{}: cannot read file: {error}", path.display())))?;
    if bytes.is_empty() || bytes.len() as u64 > maximum_bytes {
        return Err(Error::new(format!(
            "{}: file size must be from 1 to {maximum_bytes} bytes",
            path.display()
        )));
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| Error::new(format!("{}: file is not UTF-8", path.display())))?;
    serde_saphyr::from_str(text)
        .map_err(|error| Error::new(format!("{}: invalid YAML: {error}", path.display())))
}
