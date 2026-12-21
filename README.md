# Excel Cleaner (Rust)

Native Rust rewrite of the Excel Cleaner tool for repairing corrupted `<definedNames>` entries and pruning orphaned external link bloat (`xl/externalLinks/*`) in OOXML workbooks (`.xlsx`, `.xlsm`, `.xltx`, `.xltm`).

## Architecture

- `src/contracts.rs` — Shared domain types (`CleaningMode`, `CleaningOptions`, `CleaningResult`, `CleanerError`, `WorkerEvent`, and `ExcelCleanerConfig` schema).
- `src/config.rs` — Multi-tiered JSON config loader (with UTF-8 BOM tolerance, `deep_merge`, bounds/regex validation) and atomic saver.
- `src/cleaner/` — Pure, UI- and I/O-agnostic OOXML cleaners:
  - `mod.rs` & `rules.rs` — `<definedNames>` filter with namespace-preserving rebuild and self-closing `<definedName .../>` support.
  - `external_links.rs` — Orphaned `xl/externalLinks/*` pruner and formula-aware `[N]` index remapper (preserves string literals, structured table references, and `,`/`;` regional separators; cleans `xl/_rels/workbook.xml.rels` and `[Content_Types].xml`).
- `src/excel_io.rs` — Pure-Rust ZIP streaming (`raw_copy_file` for untouched parts), explicit Windows locked-file detection, collision-numbered atomic `.part` writes, and cross-platform Excel launcher.
- `src/ui/mod.rs` — Native desktop GUI (`eframe`/`egui` + `rfd`) with drag-and-drop (single or batch), themed drop zone, mode/option controls, and background worker thread.
- `src/main.rs` — CLI + GUI entrypoint (`clap`, `windows_subsystem = "windows"` with parent console attachment for release CLI).

## Building

```powershell
cargo build --release
```

The portable executable is placed at `target/release/excel-cleaner.exe`.

## Running

### Desktop GUI
Double-click `excel-cleaner.exe` or run:
```powershell
cargo run --release
```

### Headless CLI
```powershell
# Aggressive mode (keep only print areas, print titles, autofilter + prune orphaned external links)
excel-cleaner.exe -f path\to\workbook.xlsx -m aggressive --no-open

# Safe mode (remove broken entries & stale external links)
excel-cleaner.exe -f path\to\workbook.xlsx -m safe --no-open

# Disable external-link pruning if desired
excel-cleaner.exe -f path\to\workbook.xlsx --prune-external-links false --no-open

# Batch mode (multiple -f arguments)
excel-cleaner.exe -f one.xlsx -f two.xlsx -m aggressive --no-open

# Custom config and explicit output path
excel-cleaner.exe -c config.json -f input.xlsx -o cleaned.xlsx --no-open

# Version
excel-cleaner.exe --version
```

## Configuration Resolution

1. Explicit `-c` / `--config` path.
2. Local `config.json` next to `excel-cleaner.exe` (or in the current working directory), or platform AppData (`%APPDATA%\ExcelCleaner\config.json` on Windows).
3. On-disk `config.default.json` or embedded default template.
4. Built-in Rust struct defaults.

## Testing

```powershell
cargo test
cargo clippy --all-targets
```
