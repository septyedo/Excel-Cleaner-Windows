//! Shared public contracts, error types, configuration schemas, and worker events.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Supported workbook cleaning strategies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CleaningMode {
    Aggressive,
    Safe,
}

impl Default for CleaningMode {
    fn default() -> Self {
        Self::Aggressive
    }
}

impl CleaningMode {
    /// Return the lowercase string representation matching `config.json` and CLI values.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Aggressive => "aggressive",
            Self::Safe => "safe",
        }
    }
}

/// Typed domain errors across config, cleaning, and OOXML I/O layers.
#[derive(Debug, Error)]
pub enum CleanerError {
    #[error("Source file does not exist: {0}")]
    SourceNotFound(PathBuf),

    #[error("File is locked or inaccessible (close it in Excel and retry): {path} ({source})")]
    FileLocked {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("Not a valid OOXML package (zip). Aborted.")]
    InvalidZip(PathBuf),

    #[error("Invalid regular expression in '{field}': {source}")]
    InvalidRegex {
        field: String,
        #[source]
        source: regex::Error,
    },

    #[error("Configuration validation error: {0}")]
    ConfigValidation(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("UTF-8 decoding error: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),
}

/// Record of a single `<definedName>` entry removed during cleaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovalDetail {
    pub name: String,
    pub reason: String,
}

/// Pure XML cleaning outcome returned by `CompiledRuleSet::clean_workbook_xml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlCleanOutcome {
    pub cleaned_xml: String,
    pub found_block: bool,
    pub total_defined_names: usize,
    pub kept_count: usize,
    pub removed_details: Vec<RemovalDetail>,
}

/// Options controlling a single workbook cleaning run.
#[derive(Debug, Clone)]
pub struct CleaningOptions {
    pub mode: CleaningMode,
    pub drop_external: Option<bool>,
    pub drop_hidden: Option<bool>,
    pub prune_external_links: Option<bool>,
    pub output_path: Option<PathBuf>,
    pub open_excel: bool,
}

impl Default for CleaningOptions {
    fn default() -> Self {
        Self {
            mode: CleaningMode::Aggressive,
            drop_external: None,
            drop_hidden: None,
            prune_external_links: None,
            output_path: None,
            open_excel: false,
        }
    }
}

/// Summary and diagnostics produced by `clean_workbook_file`.
#[derive(Debug, Clone)]
pub struct CleaningResult {
    pub success: bool,
    pub source_path: PathBuf,
    pub destination_path: Option<PathBuf>,
    pub initial_size: u64,
    pub final_size: u64,
    pub total_defined_names: usize,
    pub kept_count: usize,
    pub removed_count: usize,
    pub removed_details: Vec<RemovalDetail>,
    pub total_external_links: usize,
    pub kept_external_links: usize,
    pub pruned_external_links: usize,
    pub remapped_formula_refs: usize,
    pub rewritten_worksheets: usize,
    pub logs: Vec<String>,
    pub error_message: Option<String>,
    pub found_block: bool,
}

impl CleaningResult {
    /// Bytes saved (`initial_size - final_size`), or `0` if cleaning failed.
    pub fn size_reduction(&self) -> i64 {
        if self.success {
            self.initial_size as i64 - self.final_size as i64
        } else {
            0
        }
    }
}

/// Events streamed from the background worker thread to the desktop UI.
#[derive(Debug, Clone)]
pub enum WorkerEvent {
    Log(String),
    FileStarted {
        index: usize,
        total: usize,
        path: PathBuf,
    },
    FileFinished {
        index: usize,
        total: usize,
        success: bool,
    },
    BatchFinished {
        succeeded: usize,
        failed: usize,
    },
}

/// General application metadata and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppMetadataConfig {
    pub name: String,
    pub version: String,
    pub debug_traceback: bool,
    pub credit_text: Option<String>,
}

impl Default for AppMetadataConfig {
    fn default() -> Self {
        Self {
            name: "Excel Cleaner".to_string(),
            version: "2.0.0".to_string(),
            debug_traceback: true,
            credit_text: Some("Brought to you by Mr. Ed".to_string()),
        }
    }
}

/// Workbook file handling, I/O paths, and compression parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProcessingConfig {
    pub default_mode: CleaningMode,
    pub supported_extensions: Vec<String>,
    pub output_suffix: String,
    pub temp_extension: String,
    pub collision_numbering_start: usize,
    pub workbook_xml_path: String,
    pub workbook_rels_path: String,
    pub content_types_path: String,
    pub external_links_prefix: String,
    pub worksheets_prefix: String,
    pub zip_compression_level: u8,
    pub max_log_removed_entries: usize,
}

impl Default for ProcessingConfig {
    fn default() -> Self {
        Self {
            default_mode: CleaningMode::Aggressive,
            supported_extensions: vec![
                ".xlsx".to_string(),
                ".xlsm".to_string(),
                ".xltx".to_string(),
                ".xltm".to_string(),
            ],
            output_suffix: " (cleaned)".to_string(),
            temp_extension: ".part".to_string(),
            collision_numbering_start: 2,
            workbook_xml_path: "xl/workbook.xml".to_string(),
            workbook_rels_path: "xl/_rels/workbook.xml.rels".to_string(),
            content_types_path: "[Content_Types].xml".to_string(),
            external_links_prefix: "xl/externalLinks/".to_string(),
            worksheets_prefix: "xl/worksheets/".to_string(),
            zip_compression_level: 6,
            max_log_removed_entries: 200,
        }
    }
}

/// Rules specific to Aggressive cleaning mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AggressiveRulesConfig {
    pub keep_builtin_prefixes: Vec<String>,
    pub reject_external_links_in_builtins: bool,
    pub external_link_indicator: String,
}

impl Default for AggressiveRulesConfig {
    fn default() -> Self {
        Self {
            keep_builtin_prefixes: vec![
                "_xlnm.Print_Area".to_string(),
                "_xlnm.Print_Titles".to_string(),
                "_xlnm._FilterDatabase".to_string(),
            ],
            reject_external_links_in_builtins: true,
            external_link_indicator: "[".to_string(),
        }
    }
}

/// Rules specific to Safe cleaning mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SafeRulesConfig {
    pub default_drop_external: bool,
    pub default_drop_hidden: bool,
    pub external_link_regex: String,
    pub hidden_attribute_indicator: String,
    pub exempt_hidden_prefixes: Vec<String>,
}

impl Default for SafeRulesConfig {
    fn default() -> Self {
        Self {
            default_drop_external: true,
            default_drop_hidden: false,
            external_link_regex: r"\[\d+\]".to_string(),
            hidden_attribute_indicator: r#"hidden="1""#.to_string(),
            exempt_hidden_prefixes: vec!["_xlnm.".to_string()],
        }
    }
}

/// Shared XML parsing patterns and hard rejection criteria applied across all modes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SharedRulesConfig {
    pub broken_patterns_regex: String,
    pub reject_empty_body: bool,
    pub defined_names_block_regex: String,
    pub defined_name_entry_regex: String,
    pub name_attribute_regex: String,
}

impl Default for SharedRulesConfig {
    fn default() -> Self {
        Self {
            broken_patterns_regex: r"#REF!|#N/A|#NAME\?|#VALUE!|#DIV/0!".to_string(),
            reject_empty_body: true,
            defined_names_block_regex: r"<(\w+:)?definedNames\b[^>]*>.*?</(\w+:)?definedNames>"
                .to_string(),
            defined_name_entry_regex: r"<(\w+:)?definedName\b.*?</(\w+:)?definedName>".to_string(),
            name_attribute_regex: r#"\bname="([^"]+)""#.to_string(),
        }
    }
}

/// Rules for pruning orphaned OOXML external link parts (`xl/externalLinks/*`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExternalLinksRulesConfig {
    pub prune_orphaned: bool,
    pub remap_active_indices: bool,
}

impl Default for ExternalLinksRulesConfig {
    fn default() -> Self {
        Self {
            prune_orphaned: true,
            remap_active_indices: true,
        }
    }
}

/// Composite configuration for workbook cleaning heuristics and XML regex patterns.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CleaningRulesConfig {
    pub aggressive: AggressiveRulesConfig,
    pub safe: SafeRulesConfig,
    pub shared: SharedRulesConfig,
    pub external_links: ExternalLinksRulesConfig,
}

/// Visual styles for the GUI interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UIThemeConfig {
    pub drop_idle_style: String,
    pub drop_hover_style: String,
    pub label_style: String,
}

impl Default for UIThemeConfig {
    fn default() -> Self {
        Self {
            drop_idle_style:
                "QFrame { background-color: #f8f9fa; border: 2px dashed #adb5bd; border-radius: 8px; }"
                    .to_string(),
            drop_hover_style:
                "QFrame { background-color: #e3f2fd; border: 2px dashed #0d6efd; border-radius: 8px; }"
                    .to_string(),
            label_style:
                "QLabel { color: #495057; font-size: 14px; border: none; background: transparent; }"
                    .to_string(),
        }
    }
}

/// Presentation settings and geometry for the desktop user interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UIConfig {
    pub window_title: String,
    pub initial_width: u32,
    pub initial_height: u32,
    pub button_min_height: u32,
    pub default_open_excel: bool,
    pub remember_user_choices: bool,
    pub theme: UIThemeConfig,
}

impl Default for UIConfig {
    fn default() -> Self {
        Self {
            window_title: "Excel Cleaner - Remove Broken Defined Names".to_string(),
            initial_width: 700,
            initial_height: 580,
            button_min_height: 40,
            default_open_excel: true,
            remember_user_choices: true,
            theme: UIThemeConfig::default(),
        }
    }
}

/// External OS commands and subprocess configurations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemConfig {
    pub excel_command_windows: Vec<String>,
    pub fallback_to_os_start: bool,
    pub excel_command_macos: Vec<String>,
    pub excel_command_linux: Vec<String>,
}

impl Default for SystemConfig {
    fn default() -> Self {
        Self {
            excel_command_windows: vec!["excel.exe".to_string(), "/x".to_string()],
            fallback_to_os_start: true,
            excel_command_macos: vec!["open".to_string()],
            excel_command_linux: vec!["xdg-open".to_string()],
        }
    }
}

/// Root configuration model aggregating all subsystem settings.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ExcelCleanerConfig {
    pub app: AppMetadataConfig,
    pub processing: ProcessingConfig,
    pub cleaning_rules: CleaningRulesConfig,
    pub ui: UIConfig,
    pub system: SystemConfig,
}
