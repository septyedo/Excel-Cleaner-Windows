//! Configuration loader, validator, and atomic saver.

#[cfg(not(target_arch = "wasm32"))]
use std::io::{self, Write};
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

use regex::{Regex, RegexBuilder};
use serde_json::Value;

use crate::contracts::{CleanerError, ExcelCleanerConfig};

pub const CONFIG_FILENAME: &str = "config.json";
pub const DEFAULT_CONFIG_FILENAME: &str = "config.default.json";
pub const APP_DIR_NAME: &str = "ExcelCleaner";
pub const EMBEDDED_DEFAULT_CONFIG: &str = include_str!("../config.default.json");

/// Recursively merge two JSON values; objects are merged key-by-key, while
/// non-object values in `override_val` replace `base`.
pub fn deep_merge(base: Value, override_val: Value) -> Value {
    match (base, override_val) {
        (Value::Object(mut base_map), Value::Object(override_map)) => {
            for (key, val) in override_map {
                let merged = if let Some(existing) = base_map.remove(&key) {
                    deep_merge(existing, val)
                } else {
                    val
                };
                base_map.insert(key, merged);
            }
            Value::Object(base_map)
        }
        (_, override_val) => override_val,
    }
}

/// Return the directory containing the current executable, falling back to CWD.
#[cfg(not(target_arch = "wasm32"))]
pub fn get_executable_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Return the per-user AppData (Windows) or `$HOME/.excelcleaner` (Unix) config path.
#[cfg(not(target_arch = "wasm32"))]
pub fn get_appdata_config_path() -> PathBuf {
    #[cfg(windows)]
    {
        let base = std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .or_else(|| std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()))
            .map(PathBuf::from)
            .unwrap_or_else(get_executable_dir);
        base.join(APP_DIR_NAME).join(CONFIG_FILENAME)
    }

    #[cfg(not(windows))]
    {
        let base = std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(get_executable_dir);
        base.join(".excelcleaner").join(CONFIG_FILENAME)
    }
}

/// Determine the writable user configuration path: prefers `exe_dir/config.json`
/// if it exists or `exe_dir` is writable, otherwise falls back to AppData.
#[cfg(not(target_arch = "wasm32"))]
pub fn get_user_config_path() -> PathBuf {
    let exe_dir = get_executable_dir();
    let exe_config = exe_dir.join(CONFIG_FILENAME);
    if exe_config.is_file() {
        return exe_config;
    }

    let writable = tempfile::Builder::new()
        .prefix(".write_probe_")
        .tempfile_in(&exe_dir)
        .is_ok();
    if writable {
        exe_config
    } else {
        get_appdata_config_path()
    }
}

/// Locate a bundled `config.default.json` next to the executable or in CWD.
#[cfg(not(target_arch = "wasm32"))]
pub fn get_bundled_default_config_path() -> Option<PathBuf> {
    let exe_default = get_executable_dir().join(DEFAULT_CONFIG_FILENAME);
    if exe_default.is_file() {
        return Some(exe_default);
    }

    if let Ok(cwd) = std::env::current_dir() {
        let cwd_default = cwd.join(DEFAULT_CONFIG_FILENAME);
        if cwd_default.is_file() {
            return Some(cwd_default);
        }
    }

    None
}

/// Read a JSON file, stripping an optional leading UTF-8 BOM, and return the
/// parsed top-level JSON object or `None` (logging a warning to stderr on error).
#[cfg(not(target_arch = "wasm32"))]
pub fn load_raw_json(path: &Path) -> Option<Value> {
    let content = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!(
                "Warning: Failed to read config file {}: {err}",
                path.display()
            );
            return None;
        }
    };

    let stripped = content.strip_prefix('\u{feff}').unwrap_or(&content);
    match serde_json::from_str::<Value>(stripped) {
        Ok(val @ Value::Object(_)) => Some(val),
        Ok(_) => {
            eprintln!(
                "Warning: Config file {} must contain a top-level JSON object.",
                path.display()
            );
            None
        }
        Err(err) => {
            eprintln!(
                "Warning: Failed to parse JSON in config file {}: {err}",
                path.display()
            );
            None
        }
    }
}

/// Validate numeric bounds and compile all configured regular expressions.
pub fn validate_config(config: &ExcelCleanerConfig) -> Result<(), CleanerError> {
    if config.processing.collision_numbering_start < 1 {
        return Err(CleanerError::ConfigValidation(
            "processing.collision_numbering_start must be >= 1".to_string(),
        ));
    }
    if config.processing.zip_compression_level > 9 {
        return Err(CleanerError::ConfigValidation(
            "processing.zip_compression_level must be <= 9".to_string(),
        ));
    }
    if config.processing.max_log_removed_entries < 1 {
        return Err(CleanerError::ConfigValidation(
            "processing.max_log_removed_entries must be >= 1".to_string(),
        ));
    }
    if config.ui.initial_width < 300 {
        return Err(CleanerError::ConfigValidation(
            "ui.initial_width must be >= 300".to_string(),
        ));
    }
    if config.ui.initial_height < 200 {
        return Err(CleanerError::ConfigValidation(
            "ui.initial_height must be >= 200".to_string(),
        ));
    }
    if config.ui.button_min_height < 20 {
        return Err(CleanerError::ConfigValidation(
            "ui.button_min_height must be >= 20".to_string(),
        ));
    }

    RegexBuilder::new(&config.cleaning_rules.shared.defined_names_block_regex)
        .dot_matches_new_line(true)
        .build()
        .map_err(|source| CleanerError::InvalidRegex {
            field: "cleaning_rules.shared.defined_names_block_regex".to_string(),
            source,
        })?;

    RegexBuilder::new(&config.cleaning_rules.shared.defined_name_entry_regex)
        .dot_matches_new_line(true)
        .build()
        .map_err(|source| CleanerError::InvalidRegex {
            field: "cleaning_rules.shared.defined_name_entry_regex".to_string(),
            source,
        })?;

    Regex::new(&config.cleaning_rules.shared.name_attribute_regex).map_err(|source| {
        CleanerError::InvalidRegex {
            field: "cleaning_rules.shared.name_attribute_regex".to_string(),
            source,
        }
    })?;

    Regex::new(&config.cleaning_rules.shared.broken_patterns_regex).map_err(|source| {
        CleanerError::InvalidRegex {
            field: "cleaning_rules.shared.broken_patterns_regex".to_string(),
            source,
        }
    })?;

    Regex::new(&config.cleaning_rules.safe.external_link_regex).map_err(|source| {
        CleanerError::InvalidRegex {
            field: "cleaning_rules.safe.external_link_regex".to_string(),
            source,
        }
    })?;

    Ok(())
}

/// Build the base JSON value from Tier 4 (struct defaults), Tier 3a (embedded
/// `config.default.json`), and Tier 3b (bundled `config.default.json` on disk).
fn build_base_config_value() -> Value {
    let mut base = serde_json::to_value(ExcelCleanerConfig::default())
        .unwrap_or_else(|_| Value::Object(serde_json::Map::new()));

    let embedded_str = EMBEDDED_DEFAULT_CONFIG
        .strip_prefix('\u{feff}')
        .unwrap_or(EMBEDDED_DEFAULT_CONFIG);
    match serde_json::from_str::<Value>(embedded_str) {
        Ok(val @ Value::Object(_)) => {
            base = deep_merge(base, val);
        }
        Ok(_) => {
            eprintln!("Warning: Embedded default config is not a JSON object.");
        }
        Err(err) => {
            eprintln!("Warning: Failed to parse embedded default config: {err}");
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    if let Some(bundled_path) = get_bundled_default_config_path() {
        if let Some(bundled_val) = load_raw_json(&bundled_path) {
            base = deep_merge(base, bundled_val);
        }
    }

    base
}

/// Load and validate the embedded default configuration (usable on all targets including WASM).
pub fn load_embedded_default_config() -> ExcelCleanerConfig {
    let base_value = build_base_config_value();
    deserialize_and_validate(base_value, "embedded defaults").unwrap_or_default()
}

/// Deserialize and validate a JSON value, returning `None` (with warning) on failure.
fn deserialize_and_validate(value: Value, source_label: &str) -> Option<ExcelCleanerConfig> {
    let cfg: ExcelCleanerConfig = match serde_json::from_value(value) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("Warning: Failed to deserialize config from {source_label}: {err}");
            return None;
        }
    };

    if let Err(err) = validate_config(&cfg) {
        eprintln!("Warning: Invalid config from {source_label}: {err}");
        return None;
    }

    Some(cfg)
}

/// Load and validate configuration using the 4-tier merge hierarchy:
/// 1. Explicit `config_path` (if provided) or first existing user config (`exe_dir`, `cwd`, AppData)
/// 2. Bundled `config.default.json` on disk
/// 3. Embedded `config.default.json`
/// 4. `ExcelCleanerConfig::default()`
#[cfg(not(target_arch = "wasm32"))]
pub fn load_config(config_path: Option<&Path>) -> ExcelCleanerConfig {
    let base_value = build_base_config_value();
    let validated_base =
        deserialize_and_validate(base_value.clone(), "base defaults").unwrap_or_default();

    let user_override = if let Some(explicit) = config_path {
        if !explicit.is_file() {
            eprintln!(
                "Warning: Config file not found at {}; using defaults.",
                explicit.display()
            );
            return validated_base;
        }
        match load_raw_json(explicit) {
            Some(val) => Some((val, explicit.display().to_string())),
            None => return validated_base,
        }
    } else {
        let mut candidates = vec![get_user_config_path()];
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join(CONFIG_FILENAME));
        }
        candidates.push(get_appdata_config_path());

        let found = candidates.into_iter().find(|p| p.is_file());
        match found {
            Some(path) => match load_raw_json(&path) {
                Some(val) => Some((val, path.display().to_string())),
                None => return validated_base,
            },
            None => None,
        }
    };

    match user_override {
        Some((override_val, label)) => {
            let merged = deep_merge(base_value, override_val);
            deserialize_and_validate(merged, &label).unwrap_or(validated_base)
        }
        None => validated_base,
    }
}

/// Atomically save `config` as pretty-printed JSON with a trailing newline.
#[cfg(not(target_arch = "wasm32"))]
pub fn save_config(
    config: &ExcelCleanerConfig,
    target_path: Option<&Path>,
) -> io::Result<PathBuf> {
    let dest = target_path
        .map(Path::to_path_buf)
        .unwrap_or_else(get_user_config_path);

    let parent_dir = match dest.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            std::fs::create_dir_all(parent)?;
            parent
        }
        _ => Path::new("."),
    };

    let mut tmp = tempfile::Builder::new()
        .prefix(".config_tmp_")
        .suffix(".json")
        .tempfile_in(parent_dir)?;

    let mut json = serde_json::to_string_pretty(config)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    json.push('\n');

    tmp.write_all(json.as_bytes())?;
    tmp.flush()?;
    tmp.persist(&dest).map_err(|err| err.error)?;

    Ok(dest)
}

/// Reset configuration to defaults and persist it to `target_path` (or the default user config path).
#[cfg(not(target_arch = "wasm32"))]
pub fn reset_to_defaults(target_path: Option<&Path>) -> io::Result<ExcelCleanerConfig> {
    let cfg = ExcelCleanerConfig::default();
    save_config(&cfg, target_path)?;
    Ok(cfg)
}

#[cfg(target_arch = "wasm32")]
const WASM_STORAGE_KEY: &str = "excel_cleaner_config_v2";

/// Load configuration from browser `localStorage`, merged onto embedded defaults.
#[cfg(target_arch = "wasm32")]
pub fn load_config_wasm() -> ExcelCleanerConfig {
    let base_value = build_base_config_value();
    let validated_base =
        deserialize_and_validate(base_value.clone(), "base defaults").unwrap_or_default();

    let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
        return validated_base;
    };

    let Ok(Some(raw)) = storage.get_item(WASM_STORAGE_KEY) else {
        return validated_base;
    };

    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    match serde_json::from_str::<Value>(stripped) {
        Ok(val @ Value::Object(_)) => {
            let merged = deep_merge(base_value, val);
            deserialize_and_validate(merged, "localStorage").unwrap_or(validated_base)
        }
        _ => validated_base,
    }
}

/// Persist user configuration to browser `localStorage`.
#[cfg(target_arch = "wasm32")]
pub fn save_config_wasm(config: &ExcelCleanerConfig) {
    let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
        return;
    };
    if let Ok(json) = serde_json::to_string(config) {
        let _ = storage.set_item(WASM_STORAGE_KEY, &json);
    }
}
