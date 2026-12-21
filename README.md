# excel-cleaner

[![Release](https://img.shields.io/github/v/release/septyedo/Excel-Cleaner-Windows)](https://github.com/septyedo/Excel-Cleaner-Windows/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Web App](https://img.shields.io/badge/web-wasm-brightgreen)](https://septyedo.github.io/Excel-Cleaner-Windows/)

Unofficial offline OOXML cleaner written in Rust for `.xlsx`, `.xlsm`, `.xltx`, and `.xltm` workbooks (not affiliated with Microsoft). Removes corrupted `<definedNames>` entries and orphaned `xl/externalLinks/*` caches without modifying active formulas, styles, merged cells, or cached values.

## Features

- **`<definedNames>` sanitization:** Supports `aggressive` (retains valid built-in names only) and `safe` (removes error/broken references) modes while preserving XML namespace prefixes.
- **Orphaned external link pruning:** Deletes unreferenced `xl/externalLinks/*` parts, cleans `xl/_rels/workbook.xml.rels` and `[Content_Types].xml`, and remaps active `[N]` formula indices while ignoring string literals and structured table references.
- **Byte-for-byte passthrough:** Untouched OOXML archive entries stream directly via `raw_copy_file` without re-serialization.
- **Non-destructive writes:** Outputs `<name> (cleaned).<ext>` atomically using `.part` temporary files with collision numbering and Windows locked-file detection.
- **Multiple targets:** Single Windows x64 executable (GUI and batch CLI) plus a client-side WebAssembly build.

## Download & Usage

- **Windows x64 binary:** [Latest Release](https://github.com/septyedo/Excel-Cleaner-Windows/releases/latest)
- **Browser (client-side WASM):** https://septyedo.github.io/Excel-Cleaner-Windows/

### GUI

Run `excel-cleaner.exe`, then drop one or more workbooks onto the window or select a file via the file dialog. Cleaned files are written next to the input as `<name> (cleaned).<ext>`.

### CLI

```powershell
# Aggressive mode (default)
excel-cleaner.exe -f path\to\workbook.xlsx -m aggressive --no-open

# Safe mode (preserve valid custom named ranges)
excel-cleaner.exe -f path\to\workbook.xlsx -m safe --no-open

# Batch mode
excel-cleaner.exe -f first.xlsx -f second.xlsx --no-open

# Disable orphaned external link pruning
excel-cleaner.exe -f path\to\workbook.xlsx --prune-external-links false --no-open

# Custom config and explicit output path
excel-cleaner.exe -c config.json -f input.xlsx -o cleaned.xlsx --no-open

# Print version
excel-cleaner.exe --version
```

## Cleaning Modes

| Option / Mode | Behavior |
|---|---|
| `aggressive` | Retains only valid built-in names (`_xlnm.Print_Area`, `_xlnm.Print_Titles`, `_xlnm._FilterDatabase`). |
| `safe` | Removes entries containing error references (`#REF!`, `#N/A`, `#NAME?`, `#VALUE!`, `#DIV/0!`) or empty definitions; optionally strips stale external links and hidden legacy names. |
| `--prune-external-links` | Removes unreferenced `xl/externalLinks/*` files and remaps active `[N]` external workbook indices in formulas. Enabled by default. |

## Configuration

Configuration is loaded in the following precedence order (see [`config.default.json`](config.default.json)):

1. Explicit `-c` / `--config` path.
2. `config.json` next to `excel-cleaner.exe` or in the current working directory (falls back to `%APPDATA%\ExcelCleaner\config.json` if the application directory is read-only).
3. On-disk `config.default.json` or the embedded default configuration.
4. Built-in Rust struct defaults.

## Build from Source

```powershell
# Native (Windows)
cargo test
cargo clippy --all-targets
cargo build --release

# WebAssembly (Trunk)
rustup target add wasm32-unknown-unknown
trunk build --release
```

## Disclaimer

This is an independent, unofficial open-source project and is not affiliated with, endorsed by, or sponsored by Microsoft Corporation. Microsoft, Excel, and Windows are registered trademarks of Microsoft Corporation.

## License

MIT. See [LICENSE](LICENSE).
