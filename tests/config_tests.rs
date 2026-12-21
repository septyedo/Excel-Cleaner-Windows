use std::path::Path;

use serde_json::json;
use tempfile::TempDir;

use excel_cleaner::config::{
    deep_merge, load_config, load_raw_json, reset_to_defaults, save_config, validate_config,
};
use excel_cleaner::contracts::{CleanerError, CleaningMode, ExcelCleanerConfig};

#[test]
fn test_default_config_is_valid() {
    let cfg = ExcelCleanerConfig::default();
    assert!(validate_config(&cfg).is_ok());
    assert_eq!(cfg.processing.default_mode, CleaningMode::Aggressive);
    assert_eq!(cfg.processing.collision_numbering_start, 2);
    assert_eq!(cfg.processing.zip_compression_level, 6);
    assert_eq!(cfg.processing.max_log_removed_entries, 200);
    assert_eq!(cfg.ui.initial_width, 700);
    assert_eq!(cfg.ui.initial_height, 580);
    assert_eq!(cfg.ui.button_min_height, 40);
}

#[test]
fn test_load_workspace_config_json() {
    let workspace_config = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("config.json");
    assert!(
        workspace_config.is_file(),
        "Expected workspace config at {}",
        workspace_config.display()
    );

    let cfg = load_config(Some(&workspace_config));
    assert!(validate_config(&cfg).is_ok());
    assert_eq!(cfg.app.name, "Excel Cleaner");
    assert_eq!(cfg.processing.default_mode, CleaningMode::Aggressive);
    assert_eq!(cfg.processing.workbook_xml_path, "xl/workbook.xml");
}

#[test]
fn test_deep_merge_recursive_and_override() {
    let base = json!({
        "a": {
            "x": 1,
            "y": 2,
            "nested": {
                "keep": true,
                "replace": "old"
            }
        },
        "b": [1, 2, 3],
        "c": "unchanged"
    });
    let override_val = json!({
        "a": {
            "y": 99,
            "nested": {
                "replace": "new",
                "added": 42
            }
        },
        "b": [4],
        "d": "extra"
    });

    let merged = deep_merge(base, override_val);
    assert_eq!(
        merged,
        json!({
            "a": {
                "x": 1,
                "y": 99,
                "nested": {
                    "keep": true,
                    "replace": "new",
                    "added": 42
                }
            },
            "b": [4],
            "c": "unchanged",
            "d": "extra"
        })
    );
}

#[test]
fn test_load_raw_json_strips_utf8_bom() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("bom_config.json");
    let content = "\u{feff}{\"processing\": {\"zip_compression_level\": 9}}";
    std::fs::write(&path, content.as_bytes()).unwrap();

    let raw = load_raw_json(&path).expect("BOM-prefixed JSON should parse");
    assert_eq!(raw["processing"]["zip_compression_level"], 9);

    let cfg = load_config(Some(&path));
    assert_eq!(cfg.processing.zip_compression_level, 9);
}

#[test]
fn test_load_raw_json_rejects_non_object_and_corrupt_json() {
    let dir = TempDir::new().unwrap();

    let array_path = dir.path().join("array.json");
    std::fs::write(&array_path, "[1, 2, 3]").unwrap();
    assert!(load_raw_json(&array_path).is_none());

    let corrupt_path = dir.path().join("corrupt.json");
    std::fs::write(&corrupt_path, "{ not valid json").unwrap();
    assert!(load_raw_json(&corrupt_path).is_none());
}

#[test]
fn test_missing_and_corrupt_config_fallback_to_defaults() {
    let dir = TempDir::new().unwrap();
    let expected = ExcelCleanerConfig::default();

    let missing_path = dir.path().join("does_not_exist.json");
    let from_missing = load_config(Some(&missing_path));
    assert_eq!(from_missing, expected);

    let corrupt_path = dir.path().join("corrupt.json");
    std::fs::write(&corrupt_path, "{ invalid json !!!").unwrap();
    let from_corrupt = load_config(Some(&corrupt_path));
    assert_eq!(from_corrupt, expected);
}

#[test]
fn test_invalid_bounds_validation_and_fallback() {
    let mut cfg = ExcelCleanerConfig::default();
    cfg.processing.collision_numbering_start = 0;
    assert!(matches!(
        validate_config(&cfg),
        Err(CleanerError::ConfigValidation(_))
    ));

    let mut cfg = ExcelCleanerConfig::default();
    cfg.processing.zip_compression_level = 10;
    assert!(matches!(
        validate_config(&cfg),
        Err(CleanerError::ConfigValidation(_))
    ));

    let mut cfg = ExcelCleanerConfig::default();
    cfg.processing.max_log_removed_entries = 0;
    assert!(matches!(
        validate_config(&cfg),
        Err(CleanerError::ConfigValidation(_))
    ));

    let mut cfg = ExcelCleanerConfig::default();
    cfg.ui.initial_width = 299;
    assert!(matches!(
        validate_config(&cfg),
        Err(CleanerError::ConfigValidation(_))
    ));

    let mut cfg = ExcelCleanerConfig::default();
    cfg.ui.initial_height = 199;
    assert!(matches!(
        validate_config(&cfg),
        Err(CleanerError::ConfigValidation(_))
    ));

    let mut cfg = ExcelCleanerConfig::default();
    cfg.ui.button_min_height = 19;
    assert!(matches!(
        validate_config(&cfg),
        Err(CleanerError::ConfigValidation(_))
    ));

    // Loading a file with out-of-bounds values falls back to defaults.
    let dir = TempDir::new().unwrap();
    let bad_bounds_path = dir.path().join("bad_bounds.json");
    std::fs::write(
        &bad_bounds_path,
        r#"{"processing": {"zip_compression_level": 99}}"#,
    )
    .unwrap();
    let loaded = load_config(Some(&bad_bounds_path));
    assert_eq!(loaded, ExcelCleanerConfig::default());
}

#[test]
fn test_invalid_regex_validation_and_fallback() {
    let mut cfg = ExcelCleanerConfig::default();
    cfg.cleaning_rules.shared.broken_patterns_regex = "[unclosed".to_string();
    assert!(matches!(
        validate_config(&cfg),
        Err(CleanerError::InvalidRegex { .. })
    ));

    let mut cfg = ExcelCleanerConfig::default();
    cfg.cleaning_rules.shared.defined_names_block_regex = "(".to_string();
    assert!(matches!(
        validate_config(&cfg),
        Err(CleanerError::InvalidRegex { .. })
    ));

    let mut cfg = ExcelCleanerConfig::default();
    cfg.cleaning_rules.shared.defined_name_entry_regex = "*invalid".to_string();
    assert!(matches!(
        validate_config(&cfg),
        Err(CleanerError::InvalidRegex { .. })
    ));

    let mut cfg = ExcelCleanerConfig::default();
    cfg.cleaning_rules.shared.name_attribute_regex = "(?P<bad".to_string();
    assert!(matches!(
        validate_config(&cfg),
        Err(CleanerError::InvalidRegex { .. })
    ));

    let mut cfg = ExcelCleanerConfig::default();
    cfg.cleaning_rules.safe.external_link_regex = "[".to_string();
    assert!(matches!(
        validate_config(&cfg),
        Err(CleanerError::InvalidRegex { .. })
    ));

    // Loading a file with invalid regex falls back to defaults.
    let dir = TempDir::new().unwrap();
    let bad_regex_path = dir.path().join("bad_regex.json");
    std::fs::write(
        &bad_regex_path,
        r#"{"cleaning_rules": {"safe": {"external_link_regex": "[broken"}}}"#,
    )
    .unwrap();
    let loaded = load_config(Some(&bad_regex_path));
    assert_eq!(loaded, ExcelCleanerConfig::default());
}

#[test]
fn test_partial_override_merge_preserves_other_fields() {
    let dir = TempDir::new().unwrap();
    let partial_path = dir.path().join("partial.json");
    std::fs::write(
        &partial_path,
        r#"{
            "processing": {
                "default_mode": "safe",
                "zip_compression_level": 3
            },
            "ui": {
                "initial_width": 900
            }
        }"#,
    )
    .unwrap();

    let cfg = load_config(Some(&partial_path));
    let defaults = ExcelCleanerConfig::default();

    assert_eq!(cfg.processing.default_mode, CleaningMode::Safe);
    assert_eq!(cfg.processing.zip_compression_level, 3);
    assert_eq!(cfg.ui.initial_width, 900);

    // Unspecified fields remain at their defaults.
    assert_eq!(cfg.processing.output_suffix, defaults.processing.output_suffix);
    assert_eq!(
        cfg.processing.workbook_xml_path,
        defaults.processing.workbook_xml_path
    );
    assert_eq!(cfg.ui.initial_height, defaults.ui.initial_height);
    assert_eq!(cfg.cleaning_rules, defaults.cleaning_rules);
    assert_eq!(cfg.system, defaults.system);
}

#[test]
fn test_atomic_save_reload_and_reset() {
    let dir = TempDir::new().unwrap();
    let target = dir.path().join("nested").join("config.json");

    let mut cfg = ExcelCleanerConfig::default();
    cfg.processing.default_mode = CleaningMode::Safe;
    cfg.processing.zip_compression_level = 9;
    cfg.ui.initial_width = 1024;
    cfg.ui.default_open_excel = false;

    let saved_path = save_config(&cfg, Some(&target)).unwrap();
    assert_eq!(saved_path, target);
    assert!(target.is_file());

    let raw_text = std::fs::read_to_string(&target).unwrap();
    assert!(raw_text.ends_with('\n'));

    // Ensure no leftover temp files remain in the target directory.
    let leftover_temps: Vec<_> = std::fs::read_dir(target.parent().unwrap())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with(".config_tmp_"))
        .collect();
    assert!(leftover_temps.is_empty());

    let reloaded = load_config(Some(&target));
    assert_eq!(reloaded, cfg);

    let reset_cfg = reset_to_defaults(Some(&target)).unwrap();
    assert_eq!(reset_cfg, ExcelCleanerConfig::default());

    let reloaded_after_reset = load_config(Some(&target));
    assert_eq!(reloaded_after_reset, ExcelCleanerConfig::default());
}
