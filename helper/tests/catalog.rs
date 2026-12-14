// SPDX-License-Identifier: GPL-3.0-only

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use omarchy_turzx::{Catalog, CatalogEntry, Error};
use sha2::{Digest, Sha256};

const DEMO: &str = "demo";
const DEMO_DIRECTORY: &str = "demo-320x480";

struct TestDirectory {
    path: PathBuf,
}

impl TestDirectory {
    fn new(name: &str) -> io::Result<Self> {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| io::Error::other("system clock is before the epoch"))?
            .as_nanos();
        let suffix = format!("{name}-{}-{unique}", std::process::id());
        let path = std::env::temp_dir().join(format!("omarchy-turzx-{suffix}"));
        if path.exists() {
            fs::remove_dir_all(&path)?;
        }
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let destination = to.join(entry.file_name());
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            copy_tree(&entry.path(), &destination)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
}

fn copy_resources() -> io::Result<TestDirectory> {
    let directory = TestDirectory::new("resources")?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
    copy_tree(&source, &directory.path().join("resources"))?;
    Ok(directory)
}

fn resources(directory: &TestDirectory) -> PathBuf {
    directory.path().join("resources")
}

fn theme_file(directory: &TestDirectory) -> PathBuf {
    resources(directory)
        .join("themes")
        .join(DEMO_DIRECTORY)
        .join("theme.yaml")
}

fn replace_in_theme(
    directory: &TestDirectory,
    theme: &str,
    from: &str,
    to: &str,
) -> io::Result<()> {
    let path = resources(directory)
        .join("themes")
        .join(theme)
        .join("theme.yaml");
    let text = fs::read_to_string(&path)?;
    if !text.contains(from) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("fixture does not contain {from}"),
        ));
    }
    fs::write(path, text.replace(from, to))
}

fn replace_theme(directory: &TestDirectory, from: &str, to: &str) -> io::Result<()> {
    replace_in_theme(directory, DEMO_DIRECTORY, from, to)
}

fn append_theme(directory: &TestDirectory, suffix: &str) -> io::Result<()> {
    let path = theme_file(directory);
    let mut text = fs::read_to_string(&path)?;
    text.push_str(suffix);
    fs::write(path, text)
}

fn assert_invalid(catalog: &Catalog, fragment: &str) {
    let entry = catalog.entries().iter().find(|entry| entry.id() == DEMO);
    assert!(entry.is_some(), "demo entry is missing");
    let Some(entry) = entry else {
        return;
    };
    match entry.summary() {
        Ok(_) => panic!("demo unexpectedly passed validation"),
        Err(error) => assert!(
            error.reason().contains(fragment),
            "expected {fragment} in {}",
            error.reason()
        ),
    }
}

fn entry_is_valid(catalog: &Catalog, theme_id: &str) -> bool {
    catalog
        .entries()
        .iter()
        .find(|entry| entry.id() == theme_id)
        .is_some_and(CatalogEntry::is_valid)
}

fn entry_error<'a>(catalog: &'a Catalog, theme_id: &str) -> &'a str {
    let entry = catalog
        .entries()
        .iter()
        .find(|entry| entry.id() == theme_id);
    let Some(entry) = entry else {
        panic!("{theme_id} is missing from the catalogue");
    };
    match entry.summary() {
        Ok(_) => panic!("{theme_id} unexpectedly passed validation"),
        Err(error) => error.reason(),
    }
}

fn bundled_catalog() -> Result<Catalog, Box<dyn std::error::Error>> {
    let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
    Ok(Catalog::load(&resources)?)
}

fn catalog_error(directory: &TestDirectory) -> Error {
    match Catalog::load(&resources(directory)) {
        Ok(_) => panic!("catalogue unexpectedly loaded"),
        Err(error) => error,
    }
}

#[test]
fn accepts_the_built_in_and_three_bundled_themes() -> Result<(), Box<dyn std::error::Error>> {
    let catalog = bundled_catalog()?;
    assert_eq!(catalog.entries().len(), 4);
    assert!(catalog.all_valid());
    let ids: Vec<&str> = catalog.entries().iter().map(CatalogEntry::id).collect();
    assert_eq!(ids, vec!["omarchy", "demo", "classic-blue", "simple-blue"]);
    for entry in catalog.entries() {
        let summary = entry
            .summary()
            .cloned()
            .map_err(std::string::ToString::to_string)?;
        assert_eq!(summary.display_size, "3.5");
        assert!(summary.views > 0);
        assert!(summary.texts > 0);
        if entry.is_built_in() {
            assert_eq!(summary.images, 0);
        } else {
            assert_eq!(summary.orientation, "portrait");
            assert!(summary.images > 0);
        }
    }
    Ok(())
}

#[test]
fn rejects_a_built_in_theme_with_a_different_valid_font() -> Result<(), Box<dyn std::error::Error>>
{
    let directory = copy_resources()?;
    fs::copy(
        resources(&directory).join("fonts/jetbrains-mono/JetBrainsMono-Bold.ttf"),
        resources(&directory).join("fonts/RobotoMono-Regular.ttf"),
    )?;
    let catalog = Catalog::load(&resources(&directory))?;
    let entry = catalog
        .entries()
        .iter()
        .find(|entry| entry.id() == "omarchy")
        .ok_or("built-in entry is missing")?;
    assert!(entry.is_built_in());
    match entry.summary() {
        Ok(_) => panic!("built-in theme accepted a substituted font"),
        Err(error) => assert!(error.reason().contains("checksum mismatch")),
    }
    Ok(())
}

#[test]
fn rejects_a_wrong_value_type() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(&directory, "X: 104", "X: not-a-number")?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert!(!catalog.all_valid());
    assert_invalid(&catalog, "invalid YAML");
    Ok(())
}

#[test]
fn rejects_path_traversal() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(&directory, "PATH: background.png", "PATH: ../outside.png")?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "path traversal");
    Ok(())
}

#[test]
fn rejects_an_absolute_path() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(&directory, "PATH: background.png", "PATH: /etc/passwd")?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "absolute path");
    Ok(())
}

#[test]
fn rejects_a_missing_image() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    fs::remove_file(
        resources(&directory)
            .join("themes")
            .join(DEMO_DIRECTORY)
            .join("background.png"),
    )?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "cannot inspect");
    Ok(())
}

#[test]
fn rejects_a_wrong_image_size() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    let tiny = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny.png");
    fs::copy(
        tiny,
        resources(&directory)
            .join("themes")
            .join(DEMO_DIRECTORY)
            .join("background.png"),
    )?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "expected 320x480");
    Ok(())
}

#[test]
fn rejects_a_corrupted_png_with_a_valid_header() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    let path = resources(&directory)
        .join("themes")
        .join(DEMO_DIRECTORY)
        .join("background.png");
    let bytes = fs::read(&path)?;
    let truncated = bytes.get(..100).ok_or("fixture is too small")?;
    fs::write(&path, truncated)?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "cannot decode image");
    Ok(())
}

#[test]
fn rejects_a_non_png_image_for_preview() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    let theme = resources(&directory).join("themes").join(DEMO_DIRECTORY);
    fs::rename(theme.join("background.png"), theme.join("background.jpg"))?;
    replace_theme(&directory, "PATH: background.png", "PATH: background.jpg")?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "only PNG images");
    Ok(())
}

#[test]
fn rejects_a_nested_memory_interval_above_the_limit() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(
        &directory,
        "    VIRTUAL:\n",
        "    VIRTUAL:\n      INTERVAL: 4000\n",
    )?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "expected 0 to 3600");
    Ok(())
}

#[test]
fn rejects_a_nested_disk_interval_above_the_limit() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(
        &directory,
        "    USED:\n",
        "    USED:\n      INTERVAL: 4000\n",
    )?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "expected 0 to 3600");
    Ok(())
}

#[test]
fn rejects_an_unknown_field() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    append_theme(&directory, "EVIL: true\n")?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "unknown field");
    Ok(())
}

#[test]
fn rejects_an_external_command_section() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    append_theme(&directory, "  CUSTOM:\n    SAMPLE: {}\n")?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "unknown field");
    Ok(())
}

#[test]
fn rejects_a_negative_coordinate() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(&directory, "X: 104", "X: -1")?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "must not be negative");
    Ok(())
}

#[test]
fn rejects_an_unknown_font() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(
        &directory,
        "TEXT: \"CPU\"\n    X: 104\n    Y: 18\n    FONT_SIZE: 16",
        "TEXT: \"CPU\"\n    X: 104\n    Y: 18\n    FONT: missing/Missing.ttf\n    FONT_SIZE: 16",
    )?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "font is not listed");
    Ok(())
}

#[test]
fn rejects_an_oversized_theme_file() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    let path = theme_file(&directory);
    let mut text = fs::read_to_string(&path)?;
    text.push_str(&"#".repeat(70 * 1024));
    fs::write(path, text)?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "file size");
    Ok(())
}

#[test]
fn rejects_a_duplicate_catalogue_id() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    let catalog_path = resources(&directory).join("catalog.yaml");
    fs::write(
        catalog_path,
        "version: 1
themes:
  - id: demo
    directory: demo-320x480
    title: Demo
  - id: demo
    directory: SimpleBlue
    title: Duplicate
",
    )?;
    let error = catalog_error(&directory);
    assert!(
        error.reason().contains("duplicate theme id"),
        "{}",
        error.reason()
    );
    Ok(())
}

#[test]
fn rejects_a_duplicate_catalogue_directory() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    let catalog_path = resources(&directory).join("catalog.yaml");
    fs::write(
        catalog_path,
        "version: 1
themes:
  - id: demo
    directory: demo-320x480
    title: Demo
  - id: other
    directory: demo-320x480
    title: Other
",
    )?;
    let error = catalog_error(&directory);
    assert!(
        error.reason().contains("duplicate theme directory"),
        "{}",
        error.reason()
    );
    Ok(())
}

#[test]
fn rejects_a_font_checksum_mismatch() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    let path = resources(&directory).join("fonts.yaml");
    let text = fs::read_to_string(&path)?;
    let changed = text.replacen(
        "c3c88e6a2a6b5989b984134fcc51ce69d767fd18025872e8cf416c04c4daaf20",
        "0000000000000000000000000000000000000000000000000000000000000000",
        1,
    );
    fs::write(path, changed)?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert!(!catalog.all_valid());
    assert_invalid(&catalog, "checksum mismatch");
    Ok(())
}

#[cfg(unix)]
#[test]
fn rejects_a_symlinked_theme_file() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    let path = theme_file(&directory);
    fs::remove_file(&path)?;
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resources/themes")
        .join(DEMO_DIRECTORY)
        .join("theme.yaml");
    std::os::unix::fs::symlink(target, &path)?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "symbolic links");
    Ok(())
}

#[test]
fn preserves_reference_hashes() -> Result<(), Box<dyn std::error::Error>> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reference");
    let expected = [
        (
            "demo.png",
            "671f5e69bd4138c62df5455eca4783b5d5b6f7d2ef312689798e71ba26661d0b",
        ),
        (
            "classic-blue.png",
            "3143acd5dd412e0f6f156a3be51cf472f52ebd14a3c438ed13002cc0293b4ec4",
        ),
        (
            "simple-blue.png",
            "10bf6ab549774450b9139d10efda16ca5e5af30afab99040af4042d8f23ced6e",
        ),
    ];
    for (name, hash) in expected {
        let bytes = fs::read(directory.join(name))?;
        let digest = Sha256::digest(bytes);
        let mut actual = String::with_capacity(64);
        for byte in digest {
            use std::fmt::Write as _;
            write!(&mut actual, "{byte:02x}")?;
        }
        assert_eq!(actual, hash);
    }
    Ok(())
}

#[test]
fn rejects_an_origin_at_the_screen_edge() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(&directory, "X: 104", "X: 320")?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "origin is outside");
    Ok(())
}

#[test]
fn rejects_a_zero_width_graph() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(&directory, "WIDTH: 196", "WIDTH: 0")?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "width and height must be positive");
    Ok(())
}

#[test]
fn rejects_a_missing_background_named_image() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(&directory, "BACKGROUND:\n", "OTHER_IMAGE:\n")?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "required background is missing");
    Ok(())
}

#[test]
fn rejects_a_wrong_size_background_reference() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    let tiny = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny.png");
    fs::copy(
        tiny,
        resources(&directory)
            .join("themes")
            .join(DEMO_DIRECTORY)
            .join("tiny.png"),
    )?;
    replace_theme(
        &directory,
        "BACKGROUND_IMAGE: background.png",
        "BACKGROUND_IMAGE: tiny.png",
    )?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "expected 320x480");
    Ok(())
}

#[test]
fn rejects_a_background_path_escape() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(
        &directory,
        "BACKGROUND_IMAGE: background.png",
        "BACKGROUND_IMAGE: ../outside.png",
    )?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "path traversal");
    Ok(())
}

#[test]
fn rejects_a_duplicate_yaml_key() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    append_theme(&directory, "STATS: {}\n")?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "duplicate mapping key");
    Ok(())
}

#[test]
fn rejects_a_duplicate_font_path() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    let path = resources(&directory).join("fonts.yaml");
    let text = fs::read_to_string(&path)?;
    let duplicate = "  - license: \"roboto-mono/LICENSE.txt\"\n    path: \"RobotoMono-Regular.ttf\"\n    sha256: \"c3c88e6a2a6b5989b984134fcc51ce69d767fd18025872e8cf416c04c4daaf20\"\n";
    fs::write(
        path,
        text.replace("version: 1", &format!("{duplicate}version: 1")),
    )?;
    let error = catalog_error(&directory);
    assert!(
        error.reason().contains("duplicate font path"),
        "{}",
        error.reason()
    );
    Ok(())
}

#[test]
fn isolates_a_broken_font_to_the_themes_that_use_it() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    let path = resources(&directory).join("fonts.yaml");
    let text = fs::read_to_string(&path)?;
    let changed = text.replacen(
        "3cc3cc375448f2570930c5adb6d07f9defa9ceb7d47cb710b859d06a22d4eee6",
        "0000000000000000000000000000000000000000000000000000000000000000",
        1,
    );
    fs::write(path, changed)?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert!(entry_is_valid(&catalog, "demo"));
    assert!(entry_is_valid(&catalog, "simple-blue"));
    assert!(!entry_is_valid(&catalog, "classic-blue"));
    let reason = entry_error(&catalog, "classic-blue");
    assert!(reason.contains("checksum mismatch"), "{reason}");
    Ok(())
}

#[test]
fn diagnostics_do_not_include_temporary_resource_paths() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(&directory, "X: 104", "X: not-a-number")?;
    let catalog = Catalog::load(&resources(&directory))?;
    let reason = entry_error(&catalog, DEMO);
    let temporary = directory.path().to_string_lossy();
    assert!(!reason.contains(temporary.as_ref()), "{reason}");
    Ok(())
}

#[test]
fn diagnostics_are_single_line() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    append_theme(&directory, "broken: [\n")?;
    let catalog = Catalog::load(&resources(&directory))?;
    let reason = entry_error(&catalog, DEMO);
    assert!(!reason.contains('\n') && !reason.contains('\r'), "{reason}");
    Ok(())
}

#[test]
fn rejects_an_unnormalized_resource_path() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(&directory, "PATH: background.png", "PATH: background//png")?;
    let catalog = Catalog::load(&resources(&directory))?;
    assert_invalid(&catalog, "not normalized");
    Ok(())
}

#[test]
fn rejects_an_unnormalized_font_manifest_path() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    let path = resources(&directory).join("fonts.yaml");
    let text = fs::read_to_string(&path)?;
    fs::write(
        path,
        text.replace(
            "path: \"RobotoMono-Regular.ttf\"",
            "path: \"RobotoMono-Regular.ttf//\"",
        ),
    )?;
    let error = catalog_error(&directory);
    assert!(
        error.reason().contains("path is not normalized"),
        "{}",
        error.reason()
    );
    Ok(())
}

#[test]
fn rejects_an_unnormalized_font_reference() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_in_theme(
        &directory,
        "3.5inchTheme2",
        "FONT: jetbrains-mono/JetBrainsMono-Bold.ttf",
        "FONT: jetbrains-mono//JetBrainsMono-Bold.ttf",
    )?;
    let catalog = Catalog::load(&resources(&directory))?;
    let reason = entry_error(&catalog, "classic-blue");
    assert!(reason.contains("not normalized"), "{reason}");
    Ok(())
}
#[test]
fn cli_catalog_works_without_a_tty() -> Result<(), Box<dyn std::error::Error>> {
    let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_omarchy-turzx"))
        .args(["catalog", "--resources"])
        .arg(resources)
        .output()?;
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(stdout.contains("demo"));
    assert!(stdout.contains("classic-blue"));
    assert!(stdout.contains("simple-blue"));
    Ok(())
}

#[test]
fn cli_check_fails_for_a_broken_theme() -> Result<(), Box<dyn std::error::Error>> {
    let directory = copy_resources()?;
    replace_theme(&directory, "X: 104", "X: not-a-number")?;
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_omarchy-turzx"))
        .args(["catalog", "--check", "--resources"])
        .arg(resources(&directory))
        .output()?;
    assert!(!output.status.success());
    Ok(())
}
