# Excel Cleaner (Windows)

**Fix bloated, sluggish Excel workbooks in seconds — 100% offline, single portable `.exe`, zero installation.**

Tired of `.xlsx` / `.xlsm` files that take forever to open, throw phantom `#REF!` / `#NAME?` / stale external-link warnings, or balloon to megabytes from decades of copy-pasted hidden names? **Excel Cleaner** strips out corrupted `<definedNames>` and orphaned external link caches at the raw OOXML level — without touching your active formulas, styles, merged cells, or cached values.

> **[Try Online in Browser (100% Offline WebAssembly)](https://septyedo.github.io/Excel-Cleaner-Windows/)** — No download required; files stay 100% in your browser memory.
>
> **[Download Latest Portable `.exe` (Windows x64)](https://github.com/septyedo/Excel-Cleaner-Windows/releases/latest)** — Just download and double-click. No Python, no Excel COM automation, no runtime dependencies.

---

## Why Excel Cleaner?

- **100% Offline & Private** — Everything runs locally on your machine. Zero cloud uploads, zero telemetry, safe for confidential BOQ, tender, and financial workbooks.
- **Single Portable Executable** — Pure Rust native binary (`excel-cleaner.exe`). No Python, no Qt, no .NET, and no Microsoft Excel installation required to clean files.
- **Massive Bloat Reduction** — Tested on a real 3.09 MB bloated workbook (44,490 broken defined names + 391 orphaned external links): **shrank to 71 KB (97.7% smaller)** while keeping all active sheets, styles, and live external formulas intact.
- **Safe & Non-Destructive** — Never overwrites your original workbook. Writes atomically via `.part` temp files to `<filename> (cleaned).xlsx` with automatic collision numbering (` 2`, ` 3`, ...).
- **Precision OOXML Preservation** — Untouched worksheets, styles, shared strings, themes, and printer settings stream byte-for-byte untouched. Preserves `,` and `;` regional formula separators, string literals, and structured table references (`Table1[2024]`).
- **Drag & Drop GUI + Batch CLI** — Drop one or multiple workbooks onto the window, or automate cleaning in scripts with headless CLI flags.

---

## Cleaning Modes

| Mode | What It Does | Best For |
|---|---|---|
| **Aggressive** *(Default)* | Keeps only valid built-in print areas, print titles, and autofilters (`_xlnm.Print_Area`, `_xlnm.Print_Titles`, `_xlnm._FilterDatabase`). | Heavily corrupted BOQ / legacy workbooks with thousands of junk names. |
| **Safe** | Removes only provably broken names (`#REF!`, `#N/A`, `#NAME?`, `#VALUE!`, `#DIV/0!`, empty refs) and optionally stale external links / hidden legacy names. | Workbooks where you rely on valid custom named ranges. |
| **Orphaned External Links Pruning** *(On by default)* | Deletes unused `xl/externalLinks/*` cache files, cleans `workbook.xml.rels` & `[Content_Types].xml`, and safely remaps active `[N]` formula indices. | Eliminating multi-megabyte hidden external-link bloat. |

---

## Quick Start

### Desktop GUI (Recommended)
1. Download [`excel-cleaner.exe`](https://github.com/septyedo/Excel-Cleaner-Windows/releases/latest).
2. Double-click `excel-cleaner.exe` (opens cleanly with no console window).
3. **Drag and drop** one or more Excel files (`.xlsx`, `.xlsm`, `.xltx`, `.xltm`) onto the window, or click **Select Excel File**.
4. Find your cleaned copy right next to the original as `<name> (cleaned).xlsx`.

### Headless CLI (PowerShell / CMD)
```powershell
# Aggressive mode (clean defined names + prune orphaned external links)
excel-cleaner.exe -f path\to\workbook.xlsx -m aggressive --no-open

# Safe mode (keep valid custom names)
excel-cleaner.exe -f path\to\workbook.xlsx -m safe --no-open

# Batch clean multiple files in one command
excel-cleaner.exe -f one.xlsx -f two.xlsx -m aggressive --no-open

# Disable external-link pruning if needed
excel-cleaner.exe -f path\to\workbook.xlsx --prune-external-links false --no-open

# Custom config and explicit output path
excel-cleaner.exe -c config.json -f input.xlsx -o cleaned.xlsx --no-open

# Version
excel-cleaner.exe --version
```

---

## Configuration

Works out of the box with built-in defaults. To customize rules, suffixes, or UI preferences, place a `config.json` next to `excel-cleaner.exe` (see [`config.default.json`](config.default.json)):

1. Explicit `-c` / `--config` path.
2. Portable `config.json` next to `excel-cleaner.exe` (or in the current working directory), or `%APPDATA%\ExcelCleaner\config.json` if the app folder is read-only.
3. On-disk `config.default.json` or embedded default template.
4. Built-in Rust struct defaults.

---

## Building & Testing from Source

```powershell
cargo test
cargo clippy --all-targets
cargo build --release
```

The standalone executable is output to `target/release/excel-cleaner.exe`.

---

## Browser / WebAssembly Build (Trunk)

Live app: **https://septyedo.github.io/Excel-Cleaner-Windows/**

Run 100% client-side in any modern browser (no server upload, settings saved to `localStorage`):

```powershell
rustup target add wasm32-unknown-unknown
trunk serve          # local dev server at http://127.0.0.1:8080
trunk build --release # outputs static bundle into dist/
```
