# Changelog

All notable changes to this project will be documented in this file.

## [Unreleased]

### Added
- Client-side WebAssembly (`wasm32-unknown-unknown`) target built with Trunk.
- In-memory `clean_workbook_bytes` API sharing the core OOXML cleaning pipeline.
- Browser `localStorage` configuration persistence and GitHub Pages deployment.

## [0.1.0] - 2026-12-21

### Added
- Pure-Rust OOXML cleaner for `.xlsx`, `.xlsm`, `.xltx`, and `.xltm` workbooks.
- `aggressive` and `safe` `<definedNames>` sanitization modes with namespace prefix preservation.
- Orphaned `xl/externalLinks/*` pruning with `workbook.xml.rels` and `[Content_Types].xml` cleanup plus `[N]` formula index remapping.
- Streaming `raw_copy_file` passthrough for untouched archive entries and atomic `.part` output writes with collision numbering.
- Windows desktop GUI (`eframe`/`egui`) and headless batch CLI (`clap`).
- External v2 JSON configuration (`config.default.json`).
