//! Excel Cleaner library — shared contracts, config manager, XML cleaner, ZIP I/O, and UI.

pub mod cleaner;
pub mod config;
pub mod contracts;
pub mod excel_io;
pub mod ui;

pub use cleaner::CompiledRuleSet;
pub use config::validate_config;
pub use contracts::{
    CleanerError, CleaningMode, CleaningOptions, CleaningResult, ExcelCleanerConfig,
    RemovalDetail, WorkerEvent, XmlCleanOutcome,
};
pub use excel_io::clean_workbook_bytes;

#[cfg(not(target_arch = "wasm32"))]
pub use config::{load_config, reset_to_defaults, save_config};
#[cfg(not(target_arch = "wasm32"))]
pub use excel_io::{clean_workbook_file, open_in_excel, unique_path};

/// Convenience helper to clean a workbook file using default or provided configuration.
#[cfg(not(target_arch = "wasm32"))]
pub fn clean_excel(
    src: &std::path::Path,
    mode: CleaningMode,
    drop_external: Option<bool>,
    drop_hidden: Option<bool>,
    output_path: Option<std::path::PathBuf>,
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
