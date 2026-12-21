//! Desktop UI and background worker bridge built with `eframe` / `egui` and `rfd`.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui;

#[cfg(not(target_arch = "wasm32"))]
use crate::config::save_config;
#[cfg(target_arch = "wasm32")]
use crate::config::save_config_wasm;
use crate::contracts::{
    CleaningMode, CleaningOptions, ExcelCleanerConfig, WorkerEvent,
};
#[cfg(target_arch = "wasm32")]
use crate::excel_io::clean_workbook_bytes;
#[cfg(not(target_arch = "wasm32"))]
use crate::excel_io::clean_workbook_file;

/// Unofficial tool and trademark disclaimer shown in the application UI.
pub const DISCLAIMER_TEXT: &str = "Disclaimer: This project is an independent, unofficial tool and is not affiliated with, endorsed by, or sponsored by Microsoft Corporation. Microsoft and Excel are trademarks of Microsoft Corporation.";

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
    #[cfg(not(target_arch = "wasm32"))]
    config_save_path: Option<PathBuf>,
    #[cfg(target_arch = "wasm32")]
    last_download: Option<(String, Vec<u8>)>,
    #[cfg(target_arch = "wasm32")]
    wasm_rx: Option<mpsc::Receiver<(String, Vec<u8>)>>,
}

impl CleanerApp {
    /// Create a new `CleanerApp` initialized from the provided configuration.
    pub fn new(config: ExcelCleanerConfig, config_save_path: Option<PathBuf>) -> Self {
        #[cfg(target_arch = "wasm32")]
        let _ = config_save_path;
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
            #[cfg(not(target_arch = "wasm32"))]
            config_save_path,
            #[cfg(target_arch = "wasm32")]
            last_download: None,
            #[cfg(target_arch = "wasm32")]
            wasm_rx: None,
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
    #[cfg(not(target_arch = "wasm32"))]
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

    #[cfg(target_arch = "wasm32")]
    fn poll_wasm_picker(&mut self) {
        let mut picked = Vec::new();
        if let Some(rx) = &self.wasm_rx {
            while let Ok(item) = rx.try_recv() {
                picked.push(item);
            }
        }
        if !picked.is_empty() {
            self.process_wasm_files(picked);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn process_wasm_files(&mut self, files: Vec<(String, Vec<u8>)>) {
        if files.is_empty() {
            return;
        }
        self.logs.clear();
        self.last_download = None;

        let total = files.len();
        let options = CleaningOptions {
            mode: self.mode,
            drop_external: Some(self.drop_external),
            drop_hidden: Some(self.drop_hidden),
            prune_external_links: Some(self.prune_external_links),
            output_path: None,
            open_excel: false,
        };

        for (idx, (name, bytes)) in files.into_iter().enumerate() {
            if total > 1 {
                self.logs
                    .push(format!("=== [{}/{}] {} ===", idx + 1, total, name));
            }
            let (result, out_bytes_opt) = clean_workbook_bytes(
                &self.config,
                &name,
                &bytes,
                options.clone(),
                None::<fn(&str)>,
            );
            self.logs.extend(result.logs);

            if result.success {
                if let (Some(dest), Some(out_bytes)) = (result.destination_path, out_bytes_opt) {
                    let out_name = dest.to_string_lossy().into_owned();
                    if self.open_excel {
                        if let Err(err) = trigger_browser_download(&out_name, &out_bytes) {
                            self.logs
                                .push(format!("Browser download error: {err}"));
                        } else {
                            self.logs
                                .push(format!("Browser download started: {out_name}"));
                        }
                    }
                    self.last_download = Some((out_name, out_bytes));
                }
            }
        }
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

#[cfg(target_arch = "wasm32")]
fn trigger_browser_download(filename: &str, bytes: &[u8]) -> Result<(), String> {
    use wasm_bindgen::JsCast;

    let window = web_sys::window().ok_or("No browser window")?;
    let document = window.document().ok_or("No browser document")?;
    let uint8 = js_sys::Uint8Array::from(bytes);
    let parts = js_sys::Array::new();
    parts.push(&uint8.buffer());

    let props = web_sys::BlobPropertyBag::new();
    props.set_type("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &props)
        .map_err(|e| format!("{e:?}"))?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(|e| format!("{e:?}"))?;

    let elem = document.create_element("a").map_err(|e| format!("{e:?}"))?;
    let anchor: web_sys::HtmlAnchorElement = elem
        .dyn_into()
        .map_err(|_| "Failed to cast <a> element".to_string())?;
    anchor.set_href(&url);
    anchor.set_download(filename);
    if let Some(body) = document.body() {
        let _ = body.append_child(&anchor);
        anchor.click();
        let _ = body.remove_child(&anchor);
    } else {
        anchor.click();
    }
    let _ = web_sys::Url::revoke_object_url(&url);
    Ok(())
}

impl CleanerApp {
    /// Render the full application UI inside the given `egui::Context`.
    pub fn render_ui(&mut self, ctx: &egui::Context) {
        self.poll_worker();
        #[cfg(target_arch = "wasm32")]
        self.poll_wasm_picker();

        #[cfg(not(target_arch = "wasm32"))]
        let is_hovering_supported = {
            let (hovering, dropped_paths) = ctx.input(|i| {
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
            hovering
        };

        #[cfg(target_arch = "wasm32")]
        let is_hovering_supported = {
            let (hovering, dropped_files) = ctx.input(|i| {
                let hovering = i.raw.hovered_files.iter().any(|f| {
                    f.path
                        .as_deref()
                        .map(|p| self.is_supported_extension(p))
                        .unwrap_or_else(|| {
                            f.mime.contains("spreadsheetml") || f.mime.is_empty()
                        })
                });
                let dropped: Vec<(String, Vec<u8>)> = i
                    .raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| {
                        let name = if !f.name.is_empty() {
                            f.name.clone()
                        } else {
                            f.path
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .map(|n| n.to_string_lossy().into_owned())?
                        };
                        if !self.is_supported_extension(Path::new(&name)) {
                            return None;
                        }
                        let bytes = f.bytes.as_ref()?.to_vec();
                        Some((name, bytes))
                    })
                    .collect();
                (hovering, dropped)
            });
            if !dropped_files.is_empty() {
                self.process_wasm_files(dropped_files);
            }
            hovering
        };

        #[cfg(not(target_arch = "wasm32"))]
        egui::TopBottomPanel::bottom("disclaimer_footer")
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(0xf8, 0xf9, 0xfa))
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        egui::Color32::from_rgb(0xde, 0xe2, 0xe6),
                    ))
                    .inner_margin(egui::Margin::symmetric(12.0, 6.0)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(DISCLAIMER_TEXT)
                                .size(11.0)
                                .color(egui::Color32::from_rgb(0x6c, 0x75, 0x7d)),
                        )
                        .wrap(),
                    );
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;

            #[cfg(target_arch = "wasm32")]
            ui.label(
                egui::RichText::new(
                    "100% Offline in Browser (WebAssembly) — Your Excel files never leave your device.",
                )
                .small()
                .color(egui::Color32::from_rgb(0x0d, 0x6e, 0xfd)),
            );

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

                #[cfg(not(target_arch = "wasm32"))]
                {
                    let mut dialog = rfd::FileDialog::new();
                    if !ext_slices.is_empty() {
                        dialog = dialog.add_filter("Excel Files", &ext_slices);
                    }
                    if let Some(path) = dialog.pick_file() {
                        self.start_batch(vec![path], Some(ctx.clone()));
                    }
                }

                #[cfg(target_arch = "wasm32")]
                {
                    let (tx, rx) = mpsc::channel::<(String, Vec<u8>)>();
                    self.wasm_rx = Some(rx);
                    let owned_exts: Vec<String> =
                        ext_slices.iter().map(|s| (*s).to_string()).collect();
                    let ctx_clone = ctx.clone();
                    wasm_bindgen_futures::spawn_local(async move {
                        let mut dialog = rfd::AsyncFileDialog::new();
                        if !owned_exts.is_empty() {
                            let refs: Vec<&str> = owned_exts.iter().map(String::as_str).collect();
                            dialog = dialog.add_filter("Excel Files", &refs);
                        }
                        if let Some(handle) = dialog.pick_file().await {
                            let name = handle.file_name();
                            let bytes = handle.read().await;
                            let _ = tx.send((name, bytes));
                            ctx_clone.request_repaint();
                        }
                    });
                }
            }

            // 4. Options checkboxes
            #[cfg(not(target_arch = "wasm32"))]
            let open_label = "Open cleaned file automatically";
            #[cfg(target_arch = "wasm32")]
            let open_label = "Download cleaned file automatically";
            #[cfg(target_arch = "wasm32")]
            let prev_choices = (
                self.mode,
                self.open_excel,
                self.drop_external,
                self.drop_hidden,
                self.prune_external_links,
            );

            ui.checkbox(&mut self.open_excel, open_label);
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

            #[cfg(target_arch = "wasm32")]
            if self.config.ui.remember_user_choices
                && prev_choices
                    != (
                        self.mode,
                        self.open_excel,
                        self.drop_external,
                        self.drop_hidden,
                        self.prune_external_links,
                    )
            {
                self.apply_choices_to_config();
                save_config_wasm(&self.config);
            }

            // 5. Output Log header + Copy Log (+ Download button on WASM)
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Output Log").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Copy Log").clicked() {
                        ctx.copy_text(self.logs.join("\n"));
                    }
                    #[cfg(target_arch = "wasm32")]
                    if let Some((ref out_name, ref out_bytes)) = self.last_download {
                        if ui.button("Download Cleaned File").clicked() {
                            let _ = trigger_browser_download(out_name, out_bytes);
                        }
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
}

impl eframe::App for CleanerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render_ui(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.config.ui.remember_user_choices {
            self.apply_choices_to_config();
            let _ = save_config(&self.config, self.config_save_path.as_deref());
        }
    }
}

/// Launch the desktop GUI window.
#[cfg(not(target_arch = "wasm32"))]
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

    #[cfg(not(target_arch = "wasm32"))]
    fn collect_rendered_text(shape: &egui::Shape, out: &mut String) {
        match shape {
            egui::Shape::Text(text_shape) => {
                out.push_str(text_shape.galley.text());
                out.push('\n');
            }
            egui::Shape::Vec(shapes) => {
                for child in shapes {
                    collect_rendered_text(child, out);
                }
            }
            _ => {}
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn test_native_ui_renders_exact_disclaimer() {
        let mut app = CleanerApp::new(ExcelCleanerConfig::default(), None);
        let ctx = egui::Context::default();
        let full_output = ctx.run(egui::RawInput::default(), |ctx| {
            app.render_ui(ctx);
        });

        let mut rendered = String::new();
        for clipped in &full_output.shapes {
            collect_rendered_text(&clipped.shape, &mut rendered);
        }

        // Wrapped lines inside egui may insert newlines between words; normalize whitespace for comparison.
        let normalized: String = rendered.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            normalized.contains(DISCLAIMER_TEXT),
            "expected native UI to render exact disclaimer, got: {normalized}"
        );
    }
}
