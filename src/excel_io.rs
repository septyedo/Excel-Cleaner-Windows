//! OOXML ZIP I/O, locked-file detection, atomic write-back, and Excel launcher.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Seek, Write};
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::fs::{self, File};
#[cfg(not(target_arch = "wasm32"))]
use std::io::ErrorKind;
#[cfg(not(target_arch = "wasm32"))]
use std::process::Command;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::cleaner::external_links::{
    build_prune_plan, is_xml_structurally_sane, parse_external_references,
    parse_workbook_rels_external_links, prune_content_types_xml, prune_workbook_rels_xml,
    remap_formula_tags_in_xml, rewrite_external_references_block, scan_conservative_indices_in_xml,
    scan_formula_tags_in_xml,
};
use crate::cleaner::CompiledRuleSet;
#[cfg(not(target_arch = "wasm32"))]
use crate::contracts::SystemConfig;
use crate::contracts::{
    CleanerError, CleaningMode, CleaningOptions, CleaningResult, ExcelCleanerConfig,
    XmlCleanOutcome,
};

/// Format an unsigned integer with comma thousands separators (e.g., `1234567` -> `"1,234,567"`).
pub fn format_with_commas(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(bytes.len() + bytes.len() / 3);
    for (idx, &b) in bytes.iter().enumerate() {
        if idx > 0 && (bytes.len() - idx) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Format a signed byte delta with an explicit `+` or `-` sign and comma separators.
pub fn format_signed_delta(delta: i64) -> String {
    let sign = if delta < 0 { '-' } else { '+' };
    format!("{sign}{}", format_with_commas(delta.unsigned_abs()))
}

/// Return `path` if it does not exist, otherwise `"{stem} {i}.{ext}"` starting at `start_index.max(1)`.
#[cfg(not(target_arch = "wasm32"))]
pub fn unique_path(path: &Path, start_index: usize) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }

    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path.file_stem().unwrap_or_default();
    let ext = path.extension();
    let mut index = start_index.max(1);

    loop {
        let mut name = stem.to_os_string();
        name.push(format!(" {index}"));
        if let Some(ext) = ext {
            name.push(".");
            name.push(ext);
        }
        let candidate = parent.join(name);
        if !candidate.exists() {
            return candidate;
        }
        index += 1;
    }
}

/// Attempt to launch the cleaned workbook in Excel or the OS default handler.
#[cfg(not(target_arch = "wasm32"))]
pub fn open_in_excel(path: &Path, system_cfg: &SystemConfig) -> String {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let spawn_os_start = || {
            Command::new("cmd")
                .args(["/C", "start", ""])
                .arg(path)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
        };

        if system_cfg.excel_command_windows.is_empty() {
            if system_cfg.fallback_to_os_start {
                return match spawn_os_start() {
                    Ok(_) => "Cleaned file opened.".to_string(),
                    Err(err) => format!("Could not launch Excel automatically: {err}"),
                };
            }
            return "Could not launch Excel automatically: No Excel command configured"
                .to_string();
        }

        let prog = &system_cfg.excel_command_windows[0];
        let args = &system_cfg.excel_command_windows[1..];
        match Command::new(prog).args(args).arg(path).spawn() {
            Ok(_) => "Cleaned file opened.".to_string(),
            Err(err)
                if err.kind() == ErrorKind::NotFound && system_cfg.fallback_to_os_start =>
            {
                match spawn_os_start() {
                    Ok(_) => "Cleaned file opened.".to_string(),
                    Err(fallback_err) => {
                        format!("Could not launch Excel automatically: {fallback_err}")
                    }
                }
            }
            Err(err) => format!("Could not launch Excel automatically: {err}"),
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        #[cfg(target_os = "macos")]
        let cmd_parts = &system_cfg.excel_command_macos;
        #[cfg(not(target_os = "macos"))]
        let cmd_parts = &system_cfg.excel_command_linux;

        if cmd_parts.is_empty() {
            return "Could not launch Excel automatically: No Excel command configured"
                .to_string();
        }

        match Command::new(&cmd_parts[0])
            .args(&cmd_parts[1..])
            .arg(path)
            .spawn()
        {
            Ok(_) => "Cleaned file opened.".to_string(),
            Err(err) => format!("Could not launch Excel automatically: {err}"),
        }
    }
}

#[cfg(all(not(target_arch = "wasm32"), target_os = "windows"))]
fn is_windows_sharing_violation(err: &std::io::Error) -> bool {
    matches!(err.raw_os_error(), Some(32) | Some(33))
}

#[cfg(all(not(target_arch = "wasm32"), not(target_os = "windows")))]
fn is_windows_sharing_violation(_err: &std::io::Error) -> bool {
    false
}

#[cfg(not(target_arch = "wasm32"))]
fn absolutize_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn build_default_output_path(src: &Path, config: &ExcelCleanerConfig) -> PathBuf {
    let parent = src.parent().unwrap_or_else(|| Path::new(""));
    let stem = src.file_stem().unwrap_or_default();
    let mut file_name = stem.to_os_string();
    file_name.push(&config.processing.output_suffix);
    if let Some(ext) = src.extension() {
        file_name.push(".");
        file_name.push(ext);
    }
    let candidate = parent.join(file_name);
    unique_path(&candidate, config.processing.collision_numbering_start)
}

#[cfg(not(target_arch = "wasm32"))]
fn build_temp_path(dst: &Path, temp_extension: &str) -> PathBuf {
    let mut tmp = dst.as_os_str().to_os_string();
    tmp.push(temp_extension);
    PathBuf::from(tmp)
}

fn build_output_filename(input_name: &str, suffix: &str) -> String {
    let p = Path::new(input_name);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "workbook".to_string());
    match p.extension().map(|e| e.to_string_lossy()) {
        Some(ext) if !ext.is_empty() => format!("{stem}{suffix}.{ext}"),
        _ => format!("{stem}{suffix}"),
    }
}

fn fail_result(
    source_path: PathBuf,
    destination_path: Option<PathBuf>,
    initial_size: u64,
    logs: Vec<String>,
    message: String,
) -> CleaningResult {
    CleaningResult {
        success: false,
        source_path,
        destination_path,
        initial_size,
        final_size: 0,
        total_defined_names: 0,
        kept_count: 0,
        removed_count: 0,
        removed_details: Vec::new(),
        total_external_links: 0,
        kept_external_links: 0,
        pruned_external_links: 0,
        remapped_formula_refs: 0,
        rewritten_worksheets: 0,
        logs,
        error_message: Some(message),
        found_block: false,
    }
}

#[derive(Debug, Default, Clone)]
struct ExternalLinkSummary {
    total_external_links: usize,
    kept_external_links: usize,
    pruned_external_links: usize,
    remapped_formula_refs: usize,
    rewritten_worksheets: usize,
    pinned_by_unsupported_part: bool,
}

fn read_zip_entry_utf8<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
) -> Result<Option<String>, CleanerError> {
    let mut entry = match archive.by_name(name) {
        Ok(e) => e,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(CleanerError::Zip(e)),
    };
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry.read_to_end(&mut bytes)?;
    Ok(Some(String::from_utf8(bytes)?))
}

fn is_worksheet_xml_part(name: &str, worksheets_prefix: &str) -> bool {
    name.starts_with(worksheets_prefix)
        && !name.contains("/_rels/")
        && name.ends_with(".xml")
}

fn is_exotic_xl_xml_part(name: &str, config: &ExcelCleanerConfig) -> bool {
    let proc = &config.processing;
    if !name.starts_with("xl/") || !name.ends_with(".xml") || name.contains("/_rels/") {
        return false;
    }
    if name == proc.workbook_xml_path
        || is_worksheet_xml_part(name, &proc.worksheets_prefix)
        || name.starts_with(&proc.external_links_prefix)
    {
        return false;
    }
    !matches!(
        name,
        "xl/sharedStrings.xml" | "xl/styles.xml" | "xl/calcChain.xml"
    ) && !name.starts_with("xl/theme/")
}

fn prepare_external_link_rewrites<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    config: &ExcelCleanerConfig,
    cleaned_workbook_xml: &str,
    rewrites: &mut HashMap<String, String>,
) -> Result<(HashSet<String>, ExternalLinkSummary), CleanerError> {
    let mut summary = ExternalLinkSummary::default();
    let Some(ext_block) = parse_external_references(cleaned_workbook_xml) else {
        return Ok((HashSet::new(), summary));
    };
    summary.total_external_links = ext_block.entries.len();
    summary.kept_external_links = ext_block.entries.len();

    if ext_block.entries.is_empty() {
        return Ok((HashSet::new(), summary));
    }

    let Some(rels_xml) = read_zip_entry_utf8(archive, &config.processing.workbook_rels_path)? else {
        return Ok((HashSet::new(), summary));
    };
    if !is_xml_structurally_sane(&rels_xml) {
        return Ok((HashSet::new(), summary));
    }

    let rels_map =
        parse_workbook_rels_external_links(&rels_xml, &config.processing.workbook_xml_path);
    if rels_map.is_empty() {
        return Ok((HashSet::new(), summary));
    }

    let mut active_indices = scan_formula_tags_in_xml(cleaned_workbook_xml);
    let mut candidate_worksheets: Vec<(String, String)> = Vec::new();
    let mut unsupported_indices = HashSet::new();

    let all_names: Vec<String> = (0..archive.len())
        .filter_map(|i| archive.by_index(i).ok().map(|e| e.name().to_string()))
        .collect();

    for name in &all_names {
        if is_worksheet_xml_part(name, &config.processing.worksheets_prefix) {
            if let Some(sheet_xml) = read_zip_entry_utf8(archive, name)? {
                let refs = scan_formula_tags_in_xml(&sheet_xml);
                if !refs.is_empty() {
                    active_indices.extend(refs);
                    candidate_worksheets.push((name.clone(), sheet_xml));
                }
            }
        } else if is_exotic_xl_xml_part(name, config) {
            if let Some(exotic_xml) = read_zip_entry_utf8(archive, name)? {
                unsupported_indices.extend(scan_conservative_indices_in_xml(
                    &exotic_xml,
                    ext_block.entries.len(),
                ));
            }
        }
    }

    let plan = build_prune_plan(
        &ext_block,
        &rels_map,
        &active_indices,
        &unsupported_indices,
        config.cleaning_rules.external_links.remap_active_indices,
    );
    summary.pinned_by_unsupported_part = plan.pinned_by_unsupported_part;

    if plan.pruned_r_ids.is_empty() {
        return Ok((HashSet::new(), summary));
    }

    let mut new_workbook_xml =
        rewrite_external_references_block(cleaned_workbook_xml, &ext_block, &plan.kept_indices);
    if !plan.index_remap.is_empty() {
        let (remapped_wb, wb_count) = remap_formula_tags_in_xml(&new_workbook_xml, &plan.index_remap);
        new_workbook_xml = remapped_wb;
        summary.remapped_formula_refs += wb_count;
    }
    if !is_xml_structurally_sane(&new_workbook_xml) {
        return Ok((HashSet::new(), ExternalLinkSummary {
            total_external_links: summary.total_external_links,
            kept_external_links: summary.total_external_links,
            ..Default::default()
        }));
    }

    let new_rels_xml = prune_workbook_rels_xml(&rels_xml, &plan.pruned_r_ids);
    if !is_xml_structurally_sane(&new_rels_xml) {
        return Ok((HashSet::new(), ExternalLinkSummary {
            total_external_links: summary.total_external_links,
            kept_external_links: summary.total_external_links,
            ..Default::default()
        }));
    }

    let mut staged_rewrites: HashMap<String, String> = HashMap::new();
    staged_rewrites.insert(config.processing.workbook_xml_path.clone(), new_workbook_xml);
    staged_rewrites.insert(config.processing.workbook_rels_path.clone(), new_rels_xml);

    if let Some(ct_xml) = read_zip_entry_utf8(archive, &config.processing.content_types_path)? {
        if is_xml_structurally_sane(&ct_xml) {
            let new_ct_xml = prune_content_types_xml(&ct_xml, &plan.pruned_content_type_parts);
            if is_xml_structurally_sane(&new_ct_xml) {
                staged_rewrites.insert(config.processing.content_types_path.clone(), new_ct_xml);
            }
        }
    }

    if !plan.index_remap.is_empty() {
        for (sheet_name, sheet_xml) in candidate_worksheets {
            let (new_sheet_xml, count) = remap_formula_tags_in_xml(&sheet_xml, &plan.index_remap);
            if count > 0 {
                if !is_xml_structurally_sane(&new_sheet_xml) {
                    return Ok((HashSet::new(), ExternalLinkSummary {
                        total_external_links: summary.total_external_links,
                        kept_external_links: summary.total_external_links,
                        ..Default::default()
                    }));
                }
                summary.remapped_formula_refs += count;
                summary.rewritten_worksheets += 1;
                staged_rewrites.insert(sheet_name, new_sheet_xml);
            }
        }
    }

    rewrites.extend(staged_rewrites);
    summary.kept_external_links = plan.kept_indices.len();
    summary.pruned_external_links = plan.pruned_r_ids.len();

    Ok((plan.pruned_zip_paths, summary))
}

fn rewrite_ooxml_zip_stream<R: Read + Seek, W: Write + Seek>(
    archive: &mut ZipArchive<R>,
    out_writer: W,
    config: &ExcelCleanerConfig,
    ruleset: &CompiledRuleSet,
    options: &CleaningOptions,
) -> Result<(W, Option<XmlCleanOutcome>, ExternalLinkSummary), CleanerError> {
    let mut rewrites: HashMap<String, String> = HashMap::new();
    let mut outcome_opt: Option<XmlCleanOutcome> = None;
    let mut ext_summary = ExternalLinkSummary::default();
    let mut pruned_zip_paths: HashSet<String> = HashSet::new();

    if let Some(workbook_xml) = read_zip_entry_utf8(archive, &config.processing.workbook_xml_path)? {
        let drop_external = options
            .drop_external
            .unwrap_or(config.cleaning_rules.safe.default_drop_external);
        let drop_hidden = options
            .drop_hidden
            .unwrap_or(config.cleaning_rules.safe.default_drop_hidden);
        let outcome = ruleset.clean_workbook_xml(
            &workbook_xml,
            options.mode,
            drop_external,
            drop_hidden,
        );
        rewrites.insert(
            config.processing.workbook_xml_path.clone(),
            outcome.cleaned_xml.clone(),
        );

        let prune_ext = options
            .prune_external_links
            .unwrap_or(config.cleaning_rules.external_links.prune_orphaned);
        if prune_ext {
            let (pruned, summary) = prepare_external_link_rewrites(
                archive,
                config,
                &outcome.cleaned_xml,
                &mut rewrites,
            )?;
            pruned_zip_paths = pruned;
            ext_summary = summary;
        }

        outcome_opt = Some(outcome);
    }

    let mut zout = ZipWriter::new(out_writer);

    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let entry_name = entry.name().to_string();

        if pruned_zip_paths.contains(&entry_name) {
            continue;
        }

        if let Some(new_xml) = rewrites.get(&entry_name) {
            let mut file_opts = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .compression_level(Some(config.processing.zip_compression_level as i64));
            if let Some(dt) = entry.last_modified() {
                file_opts = file_opts.last_modified_time(dt);
            }
            if let Some(mode) = entry.unix_mode() {
                file_opts = file_opts.unix_permissions(mode);
            }
            drop(entry);
            zout.start_file(&entry_name, file_opts)?;
            zout.write_all(new_xml.as_bytes())?;
        } else {
            zout.raw_copy_file(entry)?;
        }
    }

    let finished_writer = zout.finish()?;
    Ok((finished_writer, outcome_opt, ext_summary))
}

fn emit_outcome_logs<F: FnMut(&str)>(
    config: &ExcelCleanerConfig,
    outcome_opt: Option<XmlCleanOutcome>,
    ext_summary: &ExternalLinkSummary,
    emit: &mut F,
) -> (bool, usize, usize, Vec<crate::contracts::RemovalDetail>) {
    let (found_block, total_defined_names, kept_count, removed_details) = match outcome_opt {
        Some(outcome) if outcome.found_block => {
            emit(&format!(
                "Defined names: kept {}, removed {} of {}.",
                outcome.kept_count,
                outcome.removed_details.len(),
                outcome.total_defined_names
            ));
            if !outcome.removed_details.is_empty() {
                emit("Removed entries:");
                let max_entries = config.processing.max_log_removed_entries;
                for detail in outcome.removed_details.iter().take(max_entries) {
                    emit(&format!("  - {} ({})", detail.name, detail.reason));
                }
                if outcome.removed_details.len() > max_entries {
                    let remaining = outcome.removed_details.len() - max_entries;
                    emit(&format!("  ... and {remaining} more"));
                }
            }
            (
                true,
                outcome.total_defined_names,
                outcome.kept_count,
                outcome.removed_details,
            )
        }
        Some(outcome) => {
            emit("No <definedNames> block found.");
            if ext_summary.pruned_external_links == 0 {
                emit("Nothing to clean; file rewritten as-is.");
            }
            (
                false,
                outcome.total_defined_names,
                outcome.kept_count,
                outcome.removed_details,
            )
        }
        None => {
            emit("No <definedNames> block found.");
            if ext_summary.pruned_external_links == 0 {
                emit("Nothing to clean; file rewritten as-is.");
            }
            (false, 0, 0, Vec::new())
        }
    };

    if ext_summary.pruned_external_links > 0 {
        if ext_summary.remapped_formula_refs > 0 {
            emit(&format!(
                "External links: kept {}, pruned {} of {} (remapped {} formula reference(s) in {} worksheet(s)).",
                ext_summary.kept_external_links,
                ext_summary.pruned_external_links,
                ext_summary.total_external_links,
                ext_summary.remapped_formula_refs,
                ext_summary.rewritten_worksheets
            ));
        } else {
            emit(&format!(
                "External links: kept {}, pruned {} of {}.",
                ext_summary.kept_external_links,
                ext_summary.pruned_external_links,
                ext_summary.total_external_links
            ));
        }
    }

    (found_block, total_defined_names, kept_count, removed_details)
}

/// Clean an in-memory OOXML workbook byte buffer (used by WASM/browser and in-memory callers).
pub fn clean_workbook_bytes<F>(
    config: &ExcelCleanerConfig,
    file_name: &str,
    input_bytes: &[u8],
    options: CleaningOptions,
    mut log_callback: Option<F>,
) -> (CleaningResult, Option<Vec<u8>>)
where
    F: FnMut(&str),
{
    let mut logs = Vec::new();
    let mut emit = |msg: &str| {
        if let Some(cb) = log_callback.as_mut() {
            cb(msg);
        }
        logs.push(msg.to_string());
    };

    let src_path = PathBuf::from(file_name);
    let initial_size = input_bytes.len() as u64;

    let mut archive = match ZipArchive::new(Cursor::new(input_bytes)) {
        Ok(a) => a,
        Err(_) => {
            let msg = CleanerError::InvalidZip(src_path.clone()).to_string();
            emit(&msg);
            return (fail_result(src_path, None, initial_size, logs, msg), None);
        }
    };

    let ruleset = match CompiledRuleSet::new(&config.cleaning_rules) {
        Ok(r) => r,
        Err(e) => {
            let msg = e.to_string();
            emit(&msg);
            return (fail_result(src_path, None, initial_size, logs, msg), None);
        }
    };

    match options.mode {
        CleaningMode::Aggressive => {
            emit("Mode: AGGRESSIVE - keep only print areas, print titles, autofilter");
        }
        CleaningMode::Safe => {
            emit("Mode: SAFE - remove broken entries only");
        }
    }
    emit(&format!("Processing: {file_name}"));
    emit(&format!(
        "Initial size: {} bytes",
        format_with_commas(initial_size)
    ));

    let out_cursor = Cursor::new(Vec::new());
    let (finished_cursor, outcome_opt, ext_summary) =
        match rewrite_ooxml_zip_stream(&mut archive, out_cursor, config, &ruleset, &options) {
            Ok(res) => res,
            Err(e) => {
                let msg = e.to_string();
                emit(&msg);
                return (fail_result(src_path, None, initial_size, logs, msg), None);
            }
        };

    let output_bytes = finished_cursor.into_inner();
    let (found_block, total_defined_names, kept_count, removed_details) =
        emit_outcome_logs(config, outcome_opt, &ext_summary, &mut emit);

    let out_name = build_output_filename(file_name, &config.processing.output_suffix);
    let final_size = output_bytes.len() as u64;
    let delta = final_size as i64 - initial_size as i64;
    emit(&format!(
        "Final size: {} bytes (delta {})",
        format_with_commas(final_size),
        format_signed_delta(delta)
    ));
    emit(&format!("\nPrepared cleaned file: {out_name}"));
    emit("\nNext: check Name Manager, then Ctrl+Alt+F9 for a full recalculation.");
    if options.mode == CleaningMode::Aggressive {
        emit("Aggressive mode was used - scan for #NAME? errors before sharing or publishing the workbook.");
    }
    if let Some(credit) = &config.app.credit_text {
        if !credit.trim().is_empty() {
            emit(&format!("\n{credit}"));
        }
    }

    let result = CleaningResult {
        success: true,
        source_path: src_path,
        destination_path: Some(PathBuf::from(out_name)),
        initial_size,
        final_size,
        total_defined_names,
        kept_count,
        removed_count: removed_details.len(),
        removed_details,
        total_external_links: ext_summary.total_external_links,
        kept_external_links: ext_summary.kept_external_links,
        pruned_external_links: ext_summary.pruned_external_links,
        remapped_formula_refs: ext_summary.remapped_formula_refs,
        rewritten_worksheets: ext_summary.rewritten_worksheets,
        logs,
        error_message: None,
        found_block,
    };

    (result, Some(output_bytes))
}

/// Clean an OOXML workbook file, streaming untouched ZIP entries and atomically writing the result.
#[cfg(not(target_arch = "wasm32"))]
pub fn clean_workbook_file<F>(
    config: &ExcelCleanerConfig,
    src: &Path,
    options: CleaningOptions,
    mut log_callback: Option<F>,
) -> CleaningResult
where
    F: FnMut(&str),
{
    let mut logs = Vec::new();
    let mut emit = |msg: &str| {
        if let Some(cb) = log_callback.as_mut() {
            cb(msg);
        }
        logs.push(msg.to_string());
    };

    let src_path = absolutize_path(src);

    if !src_path.exists() {
        let msg = CleanerError::SourceNotFound(src_path.clone()).to_string();
        emit(&msg);
        return fail_result(src_path, None, 0, logs, msg);
    }

    let file = match File::open(&src_path) {
        Ok(f) => f,
        Err(e) => {
            let is_locked =
                e.kind() == ErrorKind::PermissionDenied || is_windows_sharing_violation(&e);
            let msg = if is_locked {
                CleanerError::FileLocked {
                    path: src_path.clone(),
                    source: e,
                }
                .to_string()
            } else {
                CleanerError::Io(e).to_string()
            };
            emit(&msg);
            return fail_result(src_path, None, 0, logs, msg);
        }
    };

    let initial_size = file.metadata().map(|m| m.len()).unwrap_or(0);

    let mut archive = match ZipArchive::new(file) {
        Ok(a) => a,
        Err(_) => {
            let msg = CleanerError::InvalidZip(src_path.clone()).to_string();
            emit(&msg);
            return fail_result(src_path, None, initial_size, logs, msg);
        }
    };

    let ruleset = match CompiledRuleSet::new(&config.cleaning_rules) {
        Ok(r) => r,
        Err(e) => {
            let msg = e.to_string();
            emit(&msg);
            return fail_result(src_path, None, initial_size, logs, msg);
        }
    };

    match options.mode {
        CleaningMode::Aggressive => {
            emit("Mode: AGGRESSIVE - keep only print areas, print titles, autofilter");
        }
        CleaningMode::Safe => {
            emit("Mode: SAFE - remove broken entries only");
        }
    }

    let filename = src_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| src_path.display().to_string());
    emit(&format!("Processing: {filename}"));
    emit(&format!(
        "Initial size: {} bytes",
        format_with_commas(initial_size)
    ));

    let dst = match &options.output_path {
        Some(custom) => absolutize_path(custom),
        None => build_default_output_path(&src_path, config),
    };
    let tmp = build_temp_path(&dst, &config.processing.temp_extension);

    if let Some(parent) = dst.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(e) = fs::create_dir_all(parent) {
                let msg = CleanerError::Io(e).to_string();
                emit(&msg);
                return fail_result(src_path, Some(dst), initial_size, logs, msg);
            }
        }
    }

    let tmp_file = match File::create(&tmp) {
        Ok(f) => f,
        Err(e) => {
            let msg = CleanerError::Io(e).to_string();
            emit(&msg);
            return fail_result(src_path, Some(dst), initial_size, logs, msg);
        }
    };

    let (tmp_file_done, outcome_opt, ext_summary) =
        match rewrite_ooxml_zip_stream(&mut archive, tmp_file, config, &ruleset, &options) {
            Ok(res) => res,
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                let msg = e.to_string();
                emit(&msg);
                return fail_result(src_path, Some(dst), initial_size, logs, msg);
            }
        };

    // Release both file handles before replacing destination on Windows.
    drop(tmp_file_done);
    drop(archive);

    let (found_block, total_defined_names, kept_count, removed_details) =
        emit_outcome_logs(config, outcome_opt, &ext_summary, &mut emit);

    if dst.exists() {
        if let Err(e) = fs::remove_file(&dst) {
            let _ = fs::remove_file(&tmp);
            let msg = CleanerError::Io(e).to_string();
            emit(&msg);
            return fail_result(src_path, Some(dst), initial_size, logs, msg);
        }
    }

    if let Err(e) = fs::rename(&tmp, &dst) {
        let _ = fs::remove_file(&tmp);
        let msg = CleanerError::Io(e).to_string();
        emit(&msg);
        return fail_result(src_path, Some(dst), initial_size, logs, msg);
    }

    let final_size = fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
    let delta = final_size as i64 - initial_size as i64;
    emit(&format!(
        "Final size: {} bytes (delta {})",
        format_with_commas(final_size),
        format_signed_delta(delta)
    ));
    emit(&format!("\nSaved to:\n{}", dst.display()));

    if options.open_excel {
        let launch_msg = open_in_excel(&dst, &config.system);
        emit(&launch_msg);
    } else {
        emit("Automatic opening disabled.");
    }

    emit("\nNext: check Name Manager, then Ctrl+Alt+F9 for a full recalculation.");
    if options.mode == CleaningMode::Aggressive {
        emit("Aggressive mode was used - scan for #NAME? errors before sharing or publishing the workbook.");
    }
    if let Some(credit) = &config.app.credit_text {
        if !credit.trim().is_empty() {
            emit(&format!("\n{credit}"));
        }
    }

    CleaningResult {
        success: true,
        source_path: src_path,
        destination_path: Some(dst),
        initial_size,
        final_size,
        total_defined_names,
        kept_count,
        removed_count: removed_details.len(),
        removed_details,
        total_external_links: ext_summary.total_external_links,
        kept_external_links: ext_summary.kept_external_links,
        pruned_external_links: ext_summary.pruned_external_links,
        remapped_formula_refs: ext_summary.remapped_formula_refs,
        rewritten_worksheets: ext_summary.rewritten_worksheets,
        logs,
        error_message: None,
        found_block,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_workbook_bytes_cleans_defined_names_and_external_links_in_memory() {
        let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <externalReferences><externalReference r:id="rId9"/><externalReference r:id="rId10"/></externalReferences>
  <definedNames>
    <definedName name="_xlnm.Print_Area">Sheet1!$A$1:$B$5</definedName>
    <definedName name="Broken">#REF!</definedName>
  </definedNames>
</workbook>"#;
        let rels_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink1.xml"/>
  <Relationship Id="rId10" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink2.xml"/>
</Relationships>"#;
        let sheet1_xml = br#"<worksheet><sheetData><row r="1"><c r="A1"><f>'[2]Ref'!B2</f></c></row></sheetData></worksheet>"#;

        let mut buf = Cursor::new(Vec::new());
        {
            let mut zw = ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            zw.start_file("xl/workbook.xml", opts).unwrap();
            zw.write_all(workbook_xml.as_bytes()).unwrap();
            zw.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
            zw.write_all(rels_xml.as_bytes()).unwrap();
            zw.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
            zw.write_all(sheet1_xml).unwrap();
            zw.start_file("xl/externalLinks/externalLink1.xml", opts).unwrap();
            zw.write_all(b"<externalLink/>").unwrap();
            zw.start_file("xl/externalLinks/externalLink2.xml", opts).unwrap();
            zw.write_all(b"<externalLink/>").unwrap();
            zw.finish().unwrap();
        }

        let cfg = ExcelCleanerConfig::default();
        let (res, out_opt) = clean_workbook_bytes(
            &cfg,
            "in_memory.xlsx",
            &buf.into_inner(),
            CleaningOptions::default(),
            None::<fn(&str)>,
        );
        assert!(res.success);
        assert_eq!(res.kept_count, 1);
        assert_eq!(res.removed_count, 1);
        assert_eq!(res.pruned_external_links, 1);
        assert_eq!(res.remapped_formula_refs, 1);
        assert_eq!(
            res.destination_path.as_ref().unwrap().to_string_lossy(),
            "in_memory (cleaned).xlsx"
        );

        let out_bytes = out_opt.unwrap();
        let mut za = ZipArchive::new(Cursor::new(out_bytes)).unwrap();
        assert!(za.by_name("xl/externalLinks/externalLink1.xml").is_err());
        assert!(za.by_name("xl/externalLinks/externalLink2.xml").is_ok());

        let mut s1 = String::new();
        za.by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut s1)
            .unwrap();
        assert!(s1.contains("'[1]Ref'!B2"));
    }

    #[test]
    fn clean_workbook_bytes_rejects_invalid_zip() {
        let cfg = ExcelCleanerConfig::default();
        let (res, out_opt) = clean_workbook_bytes(
            &cfg,
            "bad.xlsx",
            b"not a zip",
            CleaningOptions::default(),
            None::<fn(&str)>,
        );
        assert!(!res.success);
        assert!(out_opt.is_none());
        assert_eq!(
            res.error_message.as_deref(),
            Some("Not a valid OOXML package (zip). Aborted.")
        );
    }
}
