//! Excel Cleaner library — shared contracts, config manager, XML cleaner, ZIP I/O, and desktop UI.

pub mod cleaner;
pub mod config;
pub mod contracts;
pub mod excel_io;
pub mod ui;

use std::path::{Path, PathBuf};

pub use cleaner::CompiledRuleSet;
pub use config::{load_config, reset_to_defaults, save_config, validate_config};
pub use contracts::{
    CleanerError, CleaningMode, CleaningOptions, CleaningResult, ExcelCleanerConfig,
    RemovalDetail, WorkerEvent, XmlCleanOutcome,
};
pub use excel_io::{clean_workbook_file, open_in_excel, unique_path};

/// Convenience helper to clean a workbook using default or provided configuration.
pub fn clean_excel(
    src: &Path,
    mode: CleaningMode,
    drop_external: Option<bool>,
    drop_hidden: Option<bool>,
    output_path: Option<PathBuf>,
    config: Option<ExcelCleanerConfig>,
) -> CleaningResult {
    let cfg = config.unwrap_or_default();
    clean_workbook_file(
        &cfg,
        src,
        CleaningOptions {
            mode,
            drop_external,
            drop_hidden,
            prune_external_links: None,
            output_path,
            open_excel: false,
        },
        None::<fn(&str)>,
    )
}
