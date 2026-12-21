use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::process::Command;

use serde_json::json;
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_excel-cleaner")
}

fn create_sample_xlsx(target: &Path) {
    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
    <definedNames>
        <definedName name="_xlnm.Print_Area" localSheetId="0">Sheet1!$A$1:$B$10</definedName>
        <definedName name="_xlnm.Print_Titles" localSheetId="0">Sheet1!$1:$1</definedName>
        <definedName name="BrokenRef">Sheet1!#REF!</definedName>
        <definedName name="BrokenNA">#N/A</definedName>
        <definedName name="ExternalLink">[1]Sheet1!$A$1</definedName>
        <definedName name="HiddenLegacy" hidden="1">Sheet1!$C$1</definedName>
        <definedName name="ValidCustom">Sheet1!$D$1</definedName>
        <definedName name="EmptyRef">   </definedName>
        <definedName name="_xlnm.Print_Area" localSheetId="1">[2]Sheet1!$A$1</definedName>
    </definedNames>
</workbook>"#;

    let file = File::create(target).unwrap();
    let mut zw = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zw.start_file("xl/workbook.xml", opts).unwrap();
    zw.write_all(workbook_xml.as_bytes()).unwrap();
    zw.finish().unwrap();
}

#[test]
fn test_cli_version_flag() {
    let out = Command::new(bin_path()).arg("--version").output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Excel Cleaner version 0.1.0"));
}

#[test]
fn test_cli_aggressive_headless_clean() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("book.xlsx");
    create_sample_xlsx(&src);

    let out = Command::new(bin_path())
        .args(["-f"])
        .arg(&src)
        .args(["-m", "aggressive", "--no-open"])
        .output()
        .unwrap();

    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Defined names: kept 2, removed 7 of 9."));
    assert!(dir.path().join("book (cleaned).xlsx").is_file());
}

#[test]
fn test_cli_safe_with_custom_config_and_explicit_output() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("book.xlsx");
    create_sample_xlsx(&src);

    let custom_cfg = dir.path().join("custom.json");
    fs::write(
        &custom_cfg,
        json!({"processing": {"output_suffix": "_repaired"}}).to_string(),
    )
    .unwrap();

    let out = Command::new(bin_path())
        .args(["-f"])
        .arg(&src)
        .args(["-m", "safe", "--no-open", "-c"])
        .arg(&custom_cfg)
        .output()
        .unwrap();

    assert!(out.status.success());
    assert!(dir.path().join("book_repaired.xlsx").is_file());

    let explicit_out = dir.path().join("explicit.xlsx");
    let out2 = Command::new(bin_path())
        .args(["-f"])
        .arg(&src)
        .args(["-o"])
        .arg(&explicit_out)
        .arg("--no-open")
        .output()
        .unwrap();

    assert!(out2.status.success());
    assert!(explicit_out.is_file());
}

#[test]
fn test_cli_batch_multiple_files() {
    let dir = TempDir::new().unwrap();
    let src1 = dir.path().join("one.xlsx");
    let src2 = dir.path().join("two.xlsx");
    create_sample_xlsx(&src1);
    create_sample_xlsx(&src2);

    let out = Command::new(bin_path())
        .args(["-f"])
        .arg(&src1)
        .args(["-f"])
        .arg(&src2)
        .args(["-m", "aggressive", "--no-open"])
        .output()
        .unwrap();

    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("[1/2]"));
    assert!(stdout.contains("[2/2]"));
    assert!(dir.path().join("one (cleaned).xlsx").is_file());
    assert!(dir.path().join("two (cleaned).xlsx").is_file());
}

#[test]
fn test_cli_nonexistent_and_corrupt_file_exit_nonzero() {
    let dir = TempDir::new().unwrap();
    let missing = dir.path().join("nonexistent.xlsx");

    let out = Command::new(bin_path())
        .args(["-f"])
        .arg(&missing)
        .arg("--no-open")
        .output()
        .unwrap();

    assert!(!out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Source file does not exist"));

    let corrupt = dir.path().join("corrupt.xlsx");
    fs::write(&corrupt, "not a zip").unwrap();

    let out2 = Command::new(bin_path())
        .args(["-f"])
        .arg(&corrupt)
        .arg("--no-open")
        .output()
        .unwrap();

    assert!(!out2.status.success());
    let stdout2 = String::from_utf8_lossy(&out2.stdout);
    assert!(stdout2.contains("Not a valid OOXML package"));
}

#[test]
fn test_cli_prune_external_links_flag_false_disables_pruning() {
    let dir = TempDir::new().unwrap();
    let src = dir.path().join("ext.xlsx");

    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
    <externalReferences><externalReference r:id="rId9"/></externalReferences>
    <definedNames><definedName name="_xlnm.Print_Area">Sheet1!$A$1</definedName></definedNames>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
    <Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink1.xml"/>
</Relationships>"#;

    {
        let file = File::create(&src).unwrap();
        let mut zw = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zw.start_file("xl/workbook.xml", opts).unwrap();
        zw.write_all(workbook_xml.as_bytes()).unwrap();
        zw.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
        zw.write_all(wb_rels.as_bytes()).unwrap();
        zw.start_file("xl/externalLinks/externalLink1.xml", opts)
            .unwrap();
        zw.write_all(b"<externalLink/>").unwrap();
        zw.finish().unwrap();
    }

    let out = Command::new(bin_path())
        .args(["-f"])
        .arg(&src)
        .args(["--prune-external-links", "false", "--no-open"])
        .output()
        .unwrap();

    assert!(out.status.success());
    let cleaned = dir.path().join("ext (cleaned).xlsx");
    let za = zip::ZipArchive::new(File::open(&cleaned).unwrap()).unwrap();
    let names: Vec<String> = (0..za.len())
        .map(|i| za.name_for_index(i).unwrap().to_string())
        .collect();
    assert!(names.contains(&"xl/externalLinks/externalLink1.xml".to_string()));
}
