//! Application entrypoint for Excel Cleaner (CLI + Desktop GUI).

#![cfg_attr(
    all(not(debug_assertions), not(target_arch = "wasm32")),
    windows_subsystem = "windows"
)]

#[cfg(not(target_arch = "wasm32"))]
mod native_app {
    use std::path::PathBuf;
    use std::process::ExitCode;

    use clap::{Parser, ValueEnum};

    use excel_cleaner::config::load_config;
    use excel_cleaner::contracts::{CleaningMode, CleaningOptions};
    use excel_cleaner::excel_io::clean_workbook_file;
    use excel_cleaner::ui;

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliMode {
    Aggressive,
    Safe,
}

impl From<CliMode> for CleaningMode {
    fn from(value: CliMode) -> Self {
        match value {
            CliMode::Aggressive => CleaningMode::Aggressive,
            CliMode::Safe => CleaningMode::Safe,
        }
    }
}

#[derive(Parser, Debug)]
#[command(
    name = "excel-cleaner",
    about = "Excel Cleaner - Repair corrupted Excel defined names and formulas.",
    disable_version_flag = true
)]
struct Cli {
    /// Path to custom config.json file.
    #[arg(short = 'c', long = "config", value_name = "PATH")]
    config: Option<PathBuf>,

    /// Run headless cleaning on the specified Excel workbook(s) without GUI.
    #[arg(short = 'f', long = "file", value_name = "PATH")]
    files: Vec<PathBuf>,

    /// Cleaning mode: 'aggressive' or 'safe'.
    #[arg(short = 'm', long = "mode", value_enum)]
    mode: Option<CliMode>,

    /// Explicit output file path (valid when a single -f/--file is provided).
    #[arg(short = 'o', long = "output", value_name = "PATH")]
    output: Option<PathBuf>,

    /// Override safe-mode external link removal (true/false).
    #[arg(long = "drop-external")]
    drop_external: Option<bool>,

    /// Override safe-mode hidden legacy name removal (true/false).
    #[arg(long = "drop-hidden")]
    drop_hidden: Option<bool>,

    /// Override pruning of orphaned external link parts (true/false).
    #[arg(long = "prune-external-links")]
    prune_external_links: Option<bool>,

    /// Disable automatic opening in Excel after cleaning.
    #[arg(long = "no-open")]
    no_open: bool,

    /// Display version information and exit.
    #[arg(short = 'v', long = "version")]
    version: bool,
}

#[cfg(all(windows, not(debug_assertions)))]
fn attach_parent_console_if_needed() {
    if std::env::args_os().len() <= 1 {
        return;
    }
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_UNKNOWN};
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
    };

    unsafe {
        let stdout = GetStdHandle(STD_OUTPUT_HANDLE);
        let has_handle = !stdout.is_null()
            && stdout != INVALID_HANDLE_VALUE
            && GetFileType(stdout) != FILE_TYPE_UNKNOWN;
        if !has_handle {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(not(all(windows, not(debug_assertions))))]
fn attach_parent_console_if_needed() {}

pub(crate) fn main() -> ExitCode {
    attach_parent_console_if_needed();

    let cli = Cli::parse();
    let config = load_config(cli.config.as_deref());

    if cli.version {
        println!("{} version {}", config.app.name, config.app.version);
        return ExitCode::SUCCESS;
    }

    if !cli.files.is_empty() {
        if cli.output.is_some() && cli.files.len() > 1 {
            eprintln!("Error: -o/--output can only be used with a single -f/--file argument.");
            return ExitCode::FAILURE;
        }

        let mode: CleaningMode = cli
            .mode
            .map(Into::into)
            .unwrap_or(config.processing.default_mode);
        let open_excel = !cli.no_open && config.ui.default_open_excel;
        let total = cli.files.len();
        let mut all_ok = true;

        for (idx, input_file) in cli.files.iter().enumerate() {
            if total > 1 {
                println!(
                    "=== [{}/{}] {} ===",
                    idx + 1,
                    total,
                    input_file.display()
                );
            }
            println!("Excel Cleaner CLI - Version {}", config.app.version);
            println!("Target: {}", input_file.display());
            println!("Mode: {}", mode.as_str());

            let options = CleaningOptions {
                mode,
                drop_external: cli.drop_external,
                drop_hidden: cli.drop_hidden,
                prune_external_links: cli.prune_external_links,
                output_path: cli.output.clone(),
                open_excel,
            };

            let result = clean_workbook_file(
                &config,
                input_file,
                options,
                Some(|msg: &str| {
                    println!("{msg}");
                }),
            );

            if !result.success {
                all_ok = false;
            }
        }

        return if all_ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    match ui::run_gui(config, cli.config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("GUI error: {err}");
            ExitCode::FAILURE
        }
    }
}
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    native_app::main()
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast;

    console_error_panic_hook::set_once();

    let web_options = eframe::WebOptions::default();
    wasm_bindgen_futures::spawn_local(async {
        let document = web_sys::window()
            .expect("no window")
            .document()
            .expect("no document");

        if let Some(loading) = document.get_element_by_id("loading_text") {
            loading.remove();
        }

        let canvas = document
            .get_element_by_id("excel_cleaner_canvas")
            .expect("failed to find canvas #excel_cleaner_canvas")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("element #excel_cleaner_canvas is not an HtmlCanvasElement");

        let config = excel_cleaner::config::load_config_wasm();
        let start_result = eframe::WebRunner::new()
            .start(
                canvas,
                web_options,
                Box::new(move |cc| {
                    cc.egui_ctx.set_visuals(eframe::egui::Visuals::light());
                    Ok(Box::new(excel_cleaner::ui::CleanerApp::new(config, None)))
                }),
            )
            .await;

        if let Err(err) = start_result {
            web_sys::console::error_1(&format!("Failed to start eframe: {err:?}").into());
        }
    });
}
