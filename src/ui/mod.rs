//! Desktop UI and background worker bridge built with `eframe` / `egui` and `rfd`.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui;

use crate::config::save_config;
use crate::contracts::{
    CleaningMode, CleaningOptions, ExcelCleanerConfig, WorkerEvent,
};
use crate::excel_io::clean_workbook_file;

/// Desktop application state and worker bridge for Excel Cleaner.
pub struct CleanerApp {
    pub config: ExcelCleanerConfig,
    pub mode: CleaningMode,
    pub open_excel: bool,
    pub drop_external: bool,
    pub drop_hidden: bool,
    pub prune_external_links: bool,
    pub logs: Vec<String>,
    pub is_running: bool,
    rx: Option<mpsc::Receiver<WorkerEvent>>,
    config_save_path: Option<PathBuf>,
}

impl CleanerApp {
    /// Create a new `CleanerApp` initialized from the provided configuration.
    pub fn new(config: ExcelCleanerConfig, config_save_path: Option<PathBuf>) -> Self {
        let mode = config.processing.default_mode;
        let open_excel = config.ui.default_open_excel;
        let drop_external = config.cleaning_rules.safe.default_drop_external;
        let drop_hidden = config.cleaning_rules.safe.default_drop_hidden;
        let prune_external_links = config.cleaning_rules.external_links.prune_orphaned;

        Self {
            config,
            mode,
            open_excel,
            drop_external,
            drop_hidden,
            prune_external_links,
            logs: Vec::new(),
            is_running: false,
            rx: None,
            config_save_path,
        }
    }

    /// Return `true` if `path` has an extension listed in `config.processing.supported_extensions`
    /// (case-insensitive).
    pub fn is_supported_extension(&self, path: &Path) -> bool {
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return false;
        };
        if ext.is_empty() {
            return false;
        }
        self.config
            .processing
            .supported_extensions
            .iter()
            .any(|supported| {
                let normalized = supported.trim().trim_start_matches('.');
                !normalized.is_empty() && normalized.eq_ignore_ascii_case(ext)
            })
    }

    /// Persist the current UI selections back into `self.config`.
    pub fn apply_choices_to_config(&mut self) {
        self.config.ui.default_open_excel = self.open_excel;
        self.config.cleaning_rules.safe.default_drop_external = self.drop_external;
        self.config.cleaning_rules.safe.default_drop_hidden = self.drop_hidden;
        self.config.cleaning_rules.external_links.prune_orphaned = self.prune_external_links;
        self.config.processing.default_mode = self.mode;
    }

    /// Start processing `paths` sequentially on a background worker thread.
    pub fn start_batch(&mut self, paths: Vec<PathBuf>, ctx: Option<egui::Context>) {
        if self.is_running || paths.is_empty() {
            return;
        }

        self.logs.clear();
        self.is_running = true;

        let (tx, rx) = mpsc::channel::<WorkerEvent>();
        self.rx = Some(rx);

        let config = self.config.clone();
        let options = CleaningOptions {
            mode: self.mode,
            drop_external: Some(self.drop_external),
            drop_hidden: Some(self.drop_hidden),
            prune_external_links: Some(self.prune_external_links),
            output_path: None,
            open_excel: self.open_excel,
        };

        std::thread::spawn(move || {
            let total = paths.len();
            let mut succeeded = 0usize;
            let mut failed = 0usize;

            for (idx, path) in paths.into_iter().enumerate() {
                let index = idx + 1;
                let _ = tx.send(WorkerEvent::FileStarted {
                    index,
                    total,
                    path: path.clone(),
                });
                if let Some(ref c) = ctx {
                    c.request_repaint();
                }

                let result = clean_workbook_file(
                    &config,
                    &path,
                    options.clone(),
                    Some(|line: &str| {
                        let _ = tx.send(WorkerEvent::Log(line.to_string()));
                        if let Some(ref c) = ctx {
                            c.request_repaint();
                        }
                    }),
                );

                if result.success {
                    succeeded += 1;
                } else {
                    failed += 1;
                }

                let _ = tx.send(WorkerEvent::FileFinished {
                    index,
                    total,
                    success: result.success,
                });
                if let Some(ref c) = ctx {
                    c.request_repaint();
                }
            }

            let _ = tx.send(WorkerEvent::BatchFinished { succeeded, failed });
            if let Some(ref c) = ctx {
                c.request_repaint();
            }
        });
    }

    /// Drain pending worker events from the background channel and update `logs` / `is_running`.
    pub fn poll_worker(&mut self) {
        let mut finished = false;
        if let Some(ref rx) = self.rx {
            loop {
                match rx.try_recv() {
                    Ok(WorkerEvent::FileStarted { index, total, path }) => {
                        if total > 1 {
                            let filename = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .map(str::to_string)
                                .unwrap_or_else(|| path.display().to_string());
                            self.logs
                                .push(format!("=== [{index}/{total}] {filename} ==="));
                        }
                    }
                    Ok(WorkerEvent::Log(line)) => {
                        self.logs.push(line);
                    }
                    Ok(WorkerEvent::FileFinished { .. }) => {}
                    Ok(WorkerEvent::BatchFinished { .. }) => {
                        self.is_running = false;
                        finished = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.is_running = false;
                        finished = true;
                        break;
                    }
                }
            }
        }
        if finished {
            self.rx = None;
        }
    }
}

/// Parse a `#RRGGBB` color for `property` from a CSS-like style string, returning `fallback`
/// if the property or valid hex color is not found.
pub fn parse_css_hex_color(
    style: &str,
    property: &str,
    fallback: egui::Color32,
) -> egui::Color32 {
    let target_prop = property.trim();
    if target_prop.is_empty() {
        return fallback;
    }

    for segment in style.split([';', '{', '}']) {
        let Some((prop_part, val_part)) = segment.split_once(':') else {
            continue;
        };
        if !prop_part.trim().eq_ignore_ascii_case(target_prop) {
            continue;
        }

        if let Some(hash_idx) = val_part.find('#') {
            let hex = &val_part[hash_idx + 1..];
            if hex.len() >= 6 {
                let candidate = &hex[..6];
                if let (Ok(r), Ok(g), Ok(b)) = (
                    u8::from_str_radix(&candidate[0..2], 16),
                    u8::from_str_radix(&candidate[2..4], 16),
                    u8::from_str_radix(&candidate[4..6], 16),
                ) {
                    return egui::Color32::from_rgb(r, g, b);
                }
            }
        }
    }

    fallback
}

impl eframe::App for CleanerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_worker();

        let (is_hovering_supported, dropped_paths) = ctx.input(|i| {
            let hovering = i.raw.hovered_files.iter().any(|f| {
                f.path
                    .as_deref()
                    .is_some_and(|p| self.is_supported_extension(p))
            });
            let dropped: Vec<PathBuf> = i
                .raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .filter(|p| self.is_supported_extension(p))
                .collect();
            (hovering, dropped)
        });

        if !self.is_running && !dropped_paths.is_empty() {
            self.start_batch(dropped_paths, Some(ctx.clone()));
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;

            // 1. Drop Zone frame
            let active_style = if is_hovering_supported {
                &self.config.ui.theme.drop_hover_style
            } else {
                &self.config.ui.theme.drop_idle_style
            };
            let bg_color = parse_css_hex_color(
                active_style,
                "background-color",
                egui::Color32::from_rgb(0xf8, 0xf9, 0xfa),
            );
            let border_color = parse_css_hex_color(
                active_style,
                "border",
                egui::Color32::from_rgb(0xad, 0xb5, 0xbd),
            );
            let label_color = parse_css_hex_color(
                &self.config.ui.theme.label_style,
                "color",
                egui::Color32::from_rgb(0x49, 0x50, 0x57),
            );

            egui::Frame::none()
                .fill(bg_color)
                .stroke(egui::Stroke::new(2.0_f32, border_color))
                .rounding(egui::Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(16.0, 24.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(
                                "Drag and drop an Excel file here\nor click the button below",
                            )
                            .color(label_color)
                            .size(14.0),
                        );
                    });
                });

            // 2. Cleaning mode group
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("Cleaning mode").strong());
                ui.radio_value(
                    &mut self.mode,
                    CleaningMode::Aggressive,
                    "Aggressive - keep only print areas, print titles, autofilter",
                );
                ui.radio_value(
                    &mut self.mode,
                    CleaningMode::Safe,
                    "Safe - remove broken entries only, keep valid names",
                );
            });

            // 3. Select Excel File button
            let btn_height = self.config.ui.button_min_height as f32;
            let select_btn = egui::Button::new("Select Excel File")
                .min_size(egui::vec2(ui.available_width(), btn_height));
            if ui.add_enabled(!self.is_running, select_btn).clicked() {
                let ext_slices: Vec<&str> = self
                    .config
                    .processing
                    .supported_extensions
                    .iter()
                    .map(|s| s.trim().trim_start_matches('.'))
                    .filter(|s| !s.is_empty())
                    .collect();

                let mut dialog = rfd::FileDialog::new();
                if !ext_slices.is_empty() {
                    dialog = dialog.add_filter("Excel Files", &ext_slices);
                }
                if let Some(path) = dialog.pick_file() {
                    self.start_batch(vec![path], Some(ctx.clone()));
                }
            }

            // 4. Options checkboxes
            ui.checkbox(&mut self.open_excel, "Open cleaned file automatically");
            ui.checkbox(
                &mut self.prune_external_links,
                "Prune orphaned external links (reduces workbook bloat)",
            );
            let safe_mode = self.mode == CleaningMode::Safe;
            ui.add_enabled(
                safe_mode,
                egui::Checkbox::new(
                    &mut self.drop_external,
                    "Safe mode: also remove stale external links ([1]Sheet!...)",
                ),
            );
            ui.add_enabled(
                safe_mode,
                egui::Checkbox::new(
                    &mut self.drop_hidden,
                    "Safe mode: also remove hidden legacy names",
                ),
            );

            // 5. Output Log header + Copy Log button
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Output Log").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Copy Log").clicked() {
                        ctx.copy_text(self.logs.join("\n"));
                    }
                });
            });

            // 6. Scrollable read-only monospace log area
            let mut read_only_str = self.logs.join("\n");
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.add_sized(
                        ui.available_size(),
                        egui::TextEdit::multiline(&mut read_only_str)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY),
                    );
                });
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.config.ui.remember_user_choices {
            self.apply_choices_to_config();
            let _ = save_config(&self.config, self.config_save_path.as_deref());
        }
    }
}

/// Launch the desktop GUI window.
pub fn run_gui(
    config: ExcelCleanerConfig,
    config_save_path: Option<PathBuf>,
) -> eframe::Result<()> {
    let title = config.ui.window_title.clone();
    let width = config.ui.initial_width as f32;
    let height = config.ui.initial_height as f32;

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([width, height])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        &title,
        native_options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            Ok(Box::new(CleanerApp::new(config, config_save_path)))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cleaner_app_new_defaults() {
        let config = ExcelCleanerConfig::default();
        let app = CleanerApp::new(config.clone(), None);

        assert_eq!(app.mode, config.processing.default_mode);
        assert_eq!(app.open_excel, config.ui.default_open_excel);
        assert_eq!(
            app.drop_external,
            config.cleaning_rules.safe.default_drop_external
        );
        assert_eq!(
            app.drop_hidden,
            config.cleaning_rules.safe.default_drop_hidden
        );
        assert_eq!(
            app.prune_external_links,
            config.cleaning_rules.external_links.prune_orphaned
        );
        assert!(app.logs.is_empty());
        assert!(!app.is_running);
    }

    #[test]
    fn test_is_supported_extension() {
        let config = ExcelCleanerConfig::default();
        let app = CleanerApp::new(config, None);

        assert!(app.is_supported_extension(Path::new("report.xlsx")));
        assert!(app.is_supported_extension(Path::new("REPORT.XLSX")));
        assert!(app.is_supported_extension(Path::new("macro.XlSm")));
        assert!(app.is_supported_extension(Path::new("template.xltx")));
        assert!(app.is_supported_extension(Path::new("template.xltm")));

        assert!(!app.is_supported_extension(Path::new("notes.txt")));
        assert!(!app.is_supported_extension(Path::new("legacy.xls")));
        assert!(!app.is_supported_extension(Path::new("no_extension")));
    }

    #[test]
    fn test_apply_choices_to_config() {
        let config = ExcelCleanerConfig::default();
        let mut app = CleanerApp::new(config, None);

        app.mode = CleaningMode::Safe;
        app.open_excel = false;
        app.drop_external = false;
        app.drop_hidden = true;
        app.prune_external_links = false;

        app.apply_choices_to_config();

        assert_eq!(app.config.processing.default_mode, CleaningMode::Safe);
        assert!(!app.config.ui.default_open_excel);
        assert!(!app.config.cleaning_rules.safe.default_drop_external);
        assert!(app.config.cleaning_rules.safe.default_drop_hidden);
        assert!(!app.config.cleaning_rules.external_links.prune_orphaned);
    }

    #[test]
    fn test_parse_css_hex_color() {
        let fallback = egui::Color32::from_rgb(1, 2, 3);
        let style = "QFrame { background-color: #f8f9fa; border: 2px dashed #adb5bd; border-radius: 8px; }";

        assert_eq!(
            parse_css_hex_color(style, "background-color", fallback),
            egui::Color32::from_rgb(0xf8, 0xf9, 0xfa)
        );
        assert_eq!(
            parse_css_hex_color(style, "border", fallback),
            egui::Color32::from_rgb(0xad, 0xb5, 0xbd)
        );
        // Must not match `background-color` when asking for `color`
        assert_eq!(parse_css_hex_color(style, "color", fallback), fallback);

        let label_style = "QLabel { color: #495057; font-size: 14px; }";
        assert_eq!(
            parse_css_hex_color(label_style, "color", fallback),
            egui::Color32::from_rgb(0x49, 0x50, 0x57)
        );

        assert_eq!(
            parse_css_hex_color("QLabel { color: #zzzzzz; }", "color", fallback),
            fallback
        );
    }
}
