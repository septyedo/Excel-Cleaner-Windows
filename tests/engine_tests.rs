use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use excel_cleaner::excel_io::{
    clean_workbook_file, format_signed_delta, format_with_commas, unique_path,
};
use excel_cleaner::{CleaningMode, CleaningOptions, ExcelCleanerConfig};
use tempfile::tempdir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const CONTENT_TYPES_XML: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="xml" ContentType="application/xml"/>
</Types>"#;

const STYLES_XML: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <fonts count="1"><font><sz val="11"/></font></fonts>
</styleSheet>"#;

const SHEET1_XML: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData><row r="1"><c r="A1"><v>42</v></c></row></sheetData>
</worksheet>"#;

fn build_workbook_zip(path: &Path, workbook_xml: &str) {
    let file = File::create(path).expect("create zip");
    let mut zw = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    zw.start_file("[Content_Types].xml", opts).unwrap();
    zw.write_all(CONTENT_TYPES_XML).unwrap();

    zw.start_file("xl/styles.xml", opts).unwrap();
    zw.write_all(STYLES_XML).unwrap();

    zw.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
    zw.write_all(SHEET1_XML).unwrap();

    zw.start_file("xl/workbook.xml", opts).unwrap();
    zw.write_all(workbook_xml.as_bytes()).unwrap();

    zw.finish().unwrap();
}

fn read_zip_entry_bytes(zip_path: &Path, entry_name: &str) -> Vec<u8> {
    let file = File::open(zip_path).expect("open zip");
    let mut archive = ZipArchive::new(file).expect("read zip");
    let mut entry = archive.by_name(entry_name).expect("entry exists");
    let mut buf = Vec::new();
    entry.read_to_end(&mut buf).unwrap();
    buf
}

fn read_workbook_xml(zip_path: &Path) -> String {
    String::from_utf8(read_zip_entry_bytes(zip_path, "xl/workbook.xml")).expect("utf8 workbook.xml")
}

#[test]
fn formatting_helpers_match_expected() {
    assert_eq!(format_with_commas(0), "0");
    assert_eq!(format_with_commas(999), "999");
    assert_eq!(format_with_commas(1000), "1,000");
    assert_eq!(format_with_commas(1_234_567), "1,234,567");

    assert_eq!(format_signed_delta(0), "+0");
    assert_eq!(format_signed_delta(1234), "+1,234");
    assert_eq!(format_signed_delta(-56), "-56");
    assert_eq!(format_signed_delta(-1_000_000), "-1,000,000");
}

#[test]
fn aggressive_mode_keeps_only_valid_builtins() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("book.xlsx");
    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <definedNames>
    <definedName name="_xlnm.Print_Area" localSheetId="0">Sheet1!$A$1:$D$10</definedName>
    <definedName name="_xlnm.Print_Titles" localSheetId="0">Sheet1!$1:$1</definedName>
    <definedName name="_xlnm._FilterDatabase" localSheetId="0">Sheet1!$A$1:$D$10</definedName>
    <definedName name="CustomName">Sheet1!$B$2</definedName>
    <definedName name="_xlnm.Print_Area" localSheetId="1">#REF!</definedName>
  </definedNames>
</workbook>"#;
    build_workbook_zip(&src, workbook_xml);

    let cfg = ExcelCleanerConfig::default();
    let mut streamed_logs = Vec::new();
    let res = clean_workbook_file(
        &cfg,
        &src,
        CleaningOptions {
            mode: CleaningMode::Aggressive,
            ..Default::default()
        },
        Some(|line: &str| streamed_logs.push(line.to_string())),
    );

    assert!(res.success, "expected success, got {:?}", res.error_message);
    assert!(res.found_block);
    assert_eq!(res.total_defined_names, 5);
    assert_eq!(res.kept_count, 3);
    assert_eq!(res.removed_count, 2);
    assert_eq!(res.logs, streamed_logs);

    let dst = res.destination_path.as_ref().unwrap();
    let cleaned_xml = read_workbook_xml(dst);
    assert!(cleaned_xml.contains("_xlnm.Print_Area"));
    assert!(cleaned_xml.contains("_xlnm.Print_Titles"));
    assert!(cleaned_xml.contains("_xlnm._FilterDatabase"));
    assert!(!cleaned_xml.contains("CustomName"));
    assert!(!cleaned_xml.contains("#REF!"));
}

#[test]
fn safe_mode_default_drops_broken_and_external_keeps_hidden() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("safe_default.xlsx");
    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <definedNames>
    <definedName name="BrokenRef">Sheet1!#REF!</definedName>
    <definedName name="ExternalRef">[1]Sheet1!$A$1</definedName>
    <definedName name="HiddenUser" hidden="1">Sheet1!$C$3</definedName>
    <definedName name="NormalRange">Sheet1!$B$2</definedName>
  </definedNames>
</workbook>"#;
    build_workbook_zip(&src, workbook_xml);

    let cfg = ExcelCleanerConfig::default();
    let res = clean_workbook_file(
        &cfg,
        &src,
        CleaningOptions {
            mode: CleaningMode::Safe,
            drop_external: None,
            drop_hidden: None,
            ..Default::default()
        },
        None::<fn(&str)>,
    );

    assert!(res.success);
    assert_eq!(res.total_defined_names, 4);
    assert_eq!(res.kept_count, 2);
    assert_eq!(res.removed_count, 2);

    let cleaned_xml = read_workbook_xml(res.destination_path.as_ref().unwrap());
    assert!(!cleaned_xml.contains("BrokenRef"));
    assert!(!cleaned_xml.contains("ExternalRef"));
    assert!(cleaned_xml.contains("HiddenUser"));
    assert!(cleaned_xml.contains("NormalRange"));
}

#[test]
fn safe_mode_drop_hidden_removes_hidden_user_names_but_keeps_exempt_builtins() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("safe_hidden.xlsx");
    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <definedNames>
    <definedName name="HiddenUser" hidden="1">Sheet1!$C$3</definedName>
    <definedName name="_xlnm.Print_Area" hidden="1">Sheet1!$A$1:$D$10</definedName>
    <definedName name="NormalRange">Sheet1!$B$2</definedName>
  </definedNames>
</workbook>"#;
    build_workbook_zip(&src, workbook_xml);

    let cfg = ExcelCleanerConfig::default();
    let res = clean_workbook_file(
        &cfg,
        &src,
        CleaningOptions {
            mode: CleaningMode::Safe,
            drop_external: None,
            drop_hidden: Some(true),
            ..Default::default()
        },
        None::<fn(&str)>,
    );

    assert!(res.success);
    assert_eq!(res.total_defined_names, 3);
    assert_eq!(res.kept_count, 2);
    assert_eq!(res.removed_count, 1);

    let cleaned_xml = read_workbook_xml(res.destination_path.as_ref().unwrap());
    assert!(!cleaned_xml.contains("HiddenUser"));
    assert!(cleaned_xml.contains("_xlnm.Print_Area"));
    assert!(cleaned_xml.contains("NormalRange"));
}

#[test]
fn namespace_prefixed_defined_names_are_cleaned() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("prefixed.xlsx");
    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<x:workbook xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <x:definedNames>
    <x:definedName name="_xlnm.Print_Area">Sheet1!$A$1:$B$2</x:definedName>
    <x:definedName name="BrokenName">#NAME?</x:definedName>
  </x:definedNames>
</x:workbook>"#;
    build_workbook_zip(&src, workbook_xml);

    let cfg = ExcelCleanerConfig::default();
    let res = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);

    assert!(res.success);
    assert!(res.found_block);
    assert_eq!(res.kept_count, 1);
    assert_eq!(res.removed_count, 1);

    let cleaned_xml = read_workbook_xml(res.destination_path.as_ref().unwrap());
    assert!(cleaned_xml.contains("<x:definedNames>"));
    assert!(cleaned_xml.contains("_xlnm.Print_Area"));
    assert!(!cleaned_xml.contains("BrokenName"));
}

#[test]
fn self_closing_defined_name_is_handled() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("self_closing.xlsx");
    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <definedNames>
    <definedName name="EmptySelfClosing"/>
    <definedName name="_xlnm.Print_Area">Sheet1!$A$1:$B$2</definedName>
  </definedNames>
</workbook>"#;
    build_workbook_zip(&src, workbook_xml);

    let cfg = ExcelCleanerConfig::default();
    let res = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);

    assert!(res.success);
    assert!(res.found_block);
    assert_eq!(res.kept_count, 1);
    assert_eq!(res.removed_count, 1);

    let cleaned_xml = read_workbook_xml(res.destination_path.as_ref().unwrap());
    assert!(!cleaned_xml.contains("EmptySelfClosing"));
    assert!(cleaned_xml.contains("_xlnm.Print_Area"));
}

#[test]
fn all_removed_strips_entire_defined_names_block() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("all_removed.xlsx");
    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets>
  <definedNames>
    <definedName name="Bad1">#REF!</definedName>
    <definedName name="Bad2">#DIV/0!</definedName>
  </definedNames>
</workbook>"#;
    build_workbook_zip(&src, workbook_xml);

    let cfg = ExcelCleanerConfig::default();
    let res = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);

    assert!(res.success);
    assert!(res.found_block);
    assert_eq!(res.kept_count, 0);
    assert_eq!(res.removed_count, 2);

    let cleaned_xml = read_workbook_xml(res.destination_path.as_ref().unwrap());
    assert!(!cleaned_xml.contains("definedNames"));
    assert!(cleaned_xml.contains("<sheets>"));
}

#[test]
fn no_defined_names_block_passthrough() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("noblock.xlsx");
    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    build_workbook_zip(&src, workbook_xml);

    let cfg = ExcelCleanerConfig::default();
    let res = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);

    assert!(res.success);
    assert!(!res.found_block);
    assert_eq!(res.total_defined_names, 0);
    assert_eq!(res.kept_count, 0);
    assert_eq!(res.removed_count, 0);
    assert!(res
        .logs
        .iter()
        .any(|l| l == "No <definedNames> block found."));
    assert!(res
        .logs
        .iter()
        .any(|l| l == "Nothing to clean; file rewritten as-is."));

    let cleaned_xml = read_workbook_xml(res.destination_path.as_ref().unwrap());
    assert_eq!(cleaned_xml, workbook_xml);
}

#[test]
fn collision_numbering_three_runs_and_no_part_files_left() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("workbook.xlsx");
    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <definedNames><definedName name="Bad">#REF!</definedName></definedNames>
</workbook>"#;
    build_workbook_zip(&src, workbook_xml);

    let cfg = ExcelCleanerConfig::default();
    let r1 = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);
    let r2 = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);
    let r3 = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);

    assert!(r1.success && r2.success && r3.success);
    assert_eq!(
        r1.destination_path.as_ref().unwrap().file_name().unwrap(),
        "workbook (cleaned).xlsx"
    );
    assert_eq!(
        r2.destination_path.as_ref().unwrap().file_name().unwrap(),
        "workbook (cleaned) 2.xlsx"
    );
    assert_eq!(
        r3.destination_path.as_ref().unwrap().file_name().unwrap(),
        "workbook (cleaned) 3.xlsx"
    );

    // Also verify unique_path respects start_index.max(1)
    let u = unique_path(&dir.path().join("workbook (cleaned).xlsx"), 0);
    assert_eq!(u.file_name().unwrap(), "workbook (cleaned) 1.xlsx");

    for entry in fs::read_dir(dir.path()).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(
            !name.ends_with(".part"),
            "unexpected leftover temp file: {name}"
        );
    }
}

#[test]
fn invalid_zip_returns_expected_error() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("corrupt.xlsx");
    fs::write(&src, b"not a zip archive").unwrap();

    let cfg = ExcelCleanerConfig::default();
    let res = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);

    assert!(!res.success);
    assert_eq!(
        res.error_message.as_deref(),
        Some("Not a valid OOXML package (zip). Aborted.")
    );
}

#[test]
fn missing_file_returns_source_not_found() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("does_not_exist.xlsx");

    let cfg = ExcelCleanerConfig::default();
    let res = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);

    assert!(!res.success);
    let err = res.error_message.as_deref().unwrap_or("");
    assert!(
        err.contains("Source file does not exist:"),
        "unexpected error: {err}"
    );
}

#[cfg(windows)]
#[test]
fn windows_locked_file_is_detected() {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    let dir = tempdir().unwrap();
    let src = dir.path().join("locked.xlsx");
    build_workbook_zip(
        &src,
        r#"<?xml version="1.0" encoding="UTF-8"?><workbook/>"#,
    );

    // Hold an exclusive lock (share_mode = 0) simulating Excel having the file open.
    let _lock_guard = OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&src)
        .expect("acquire exclusive lock");

    let cfg = ExcelCleanerConfig::default();
    let res = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);

    assert!(!res.success);
    let err = res.error_message.as_deref().unwrap_or("");
    assert!(
        err.contains("File is locked or inaccessible"),
        "unexpected error: {err}"
    );
}

#[test]
fn untouched_entries_are_preserved_byte_for_byte() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("preserve.xlsx");
    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <definedNames><definedName name="Bad">#REF!</definedName></definedNames>
</workbook>"#;
    build_workbook_zip(&src, workbook_xml);

    let cfg = ExcelCleanerConfig::default();
    let res = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);
    assert!(res.success);

    let dst = res.destination_path.as_ref().unwrap();
    assert_eq!(
        read_zip_entry_bytes(dst, "[Content_Types].xml"),
        CONTENT_TYPES_XML
    );
    assert_eq!(read_zip_entry_bytes(dst, "xl/styles.xml"), STYLES_XML);
    assert_eq!(
        read_zip_entry_bytes(dst, "xl/worksheets/sheet1.xml"),
        SHEET1_XML
    );
}

#[test]
fn prunes_orphaned_external_links_and_remaps_active_worksheet_formulas() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("ext_links.xlsx");

    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="Sheet1" sheetId="1" r:id="rId1"/>
    <sheet name="Sheet2" sheetId="2" r:id="rId2"/>
  </sheets>
  <externalReferences>
    <externalReference r:id="rId9"/>
    <externalReference r:id="rId10"/>
    <externalReference r:id="rId11"/>
  </externalReferences>
  <definedNames>
    <definedName name="_xlnm.Print_Area" localSheetId="0">Sheet1!$A$1:$B$5</definedName>
    <definedName name="OrphanedExt">[1]OldBook!A1</definedName>
  </definedNames>
</workbook>"#;

    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
  <Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink1.xml"/>
  <Relationship Id="rId10" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink2.xml"/>
  <Relationship Id="rId11" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink3.xml"/>
</Relationships>"#;

    let ct_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
  <Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
  <Override PartName="/xl/externalLinks/externalLink1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml"/>
  <Override PartName="/xl/externalLinks/externalLink2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml"/>
  <Override PartName="/xl/externalLinks/externalLink3.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml"/>
</Types>"#;

    let sheet2_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1">
      <c r="A1"><f t="shared" si="0"/></c>
      <c r="B1" s="5"><f>+'[3]ActiveBook'!C4</f><v>42</v></c>
      <c r="C1"><f>"Literal [3] stays"</f><v>Literal [3] stays</v></c>
    </row>
  </sheetData>
</worksheet>"#;

    {
        let file = File::create(&src).unwrap();
        let mut zw = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zw.start_file("[Content_Types].xml", opts).unwrap();
        zw.write_all(ct_xml.as_bytes()).unwrap();
        zw.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
        zw.write_all(wb_rels.as_bytes()).unwrap();
        zw.start_file("xl/workbook.xml", opts).unwrap();
        zw.write_all(workbook_xml.as_bytes()).unwrap();
        zw.start_file("xl/styles.xml", opts).unwrap();
        zw.write_all(STYLES_XML).unwrap();
        zw.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
        zw.write_all(SHEET1_XML).unwrap();
        zw.start_file("xl/worksheets/sheet2.xml", opts).unwrap();
        zw.write_all(sheet2_xml.as_bytes()).unwrap();
        for idx in 1..=3 {
            zw.start_file(format!("xl/externalLinks/externalLink{idx}.xml"), opts)
                .unwrap();
            zw.write_all(b"<externalLink/>").unwrap();
            zw.start_file(
                format!("xl/externalLinks/_rels/externalLink{idx}.xml.rels"),
                opts,
            )
            .unwrap();
            zw.write_all(b"<Relationships/>").unwrap();
        }
        zw.finish().unwrap();
    }

    let cfg = ExcelCleanerConfig::default();
    let res = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);
    assert!(res.success);
    assert_eq!(res.total_external_links, 3);
    assert_eq!(res.kept_external_links, 1);
    assert_eq!(res.pruned_external_links, 2);
    assert_eq!(res.remapped_formula_refs, 1);
    assert_eq!(res.rewritten_worksheets, 1);

    let dst = res.destination_path.as_ref().unwrap();
    let out_file = File::open(dst).unwrap();
    let za = ZipArchive::new(out_file).unwrap();
    let names: Vec<String> = (0..za.len())
        .map(|i| za.name_for_index(i).unwrap().to_string())
        .collect();
    assert!(!names.contains(&"xl/externalLinks/externalLink1.xml".to_string()));
    assert!(!names.contains(&"xl/externalLinks/_rels/externalLink1.xml.rels".to_string()));
    assert!(!names.contains(&"xl/externalLinks/externalLink2.xml".to_string()));
    assert!(names.contains(&"xl/externalLinks/externalLink3.xml".to_string()));
    assert!(names.contains(&"xl/externalLinks/_rels/externalLink3.xml.rels".to_string()));

    // Sheet1 and styles.xml remain byte-for-byte untouched
    assert_eq!(read_zip_entry_bytes(dst, "xl/styles.xml"), STYLES_XML);
    assert_eq!(
        read_zip_entry_bytes(dst, "xl/worksheets/sheet1.xml"),
        SHEET1_XML
    );

    let out_sheet2 = String::from_utf8(read_zip_entry_bytes(dst, "xl/worksheets/sheet2.xml")).unwrap();
    assert!(out_sheet2.contains(r#"<f>+'[1]ActiveBook'!C4</f>"#));
    assert!(out_sheet2.contains(r#"<f>"Literal [3] stays"</f>"#));
    assert!(out_sheet2.contains(r#"<f t="shared" si="0"/>"#));

    let out_wb = String::from_utf8(read_zip_entry_bytes(dst, "xl/workbook.xml")).unwrap();
    assert!(!out_wb.contains("rId9"));
    assert!(!out_wb.contains("rId10"));
    assert!(out_wb.contains("rId11"));

    let out_rels = String::from_utf8(read_zip_entry_bytes(dst, "xl/_rels/workbook.xml.rels")).unwrap();
    assert!(!out_rels.contains("externalLink1.xml"));
    assert!(!out_rels.contains("externalLink2.xml"));
    assert!(out_rels.contains("externalLink3.xml"));

    let out_ct = String::from_utf8(read_zip_entry_bytes(dst, "[Content_Types].xml")).unwrap();
    assert!(!out_ct.contains("externalLink1.xml"));
    assert!(!out_ct.contains("externalLink2.xml"));
    assert!(out_ct.contains("externalLink3.xml"));
}

#[test]
fn malformed_workbook_rels_safely_skips_external_link_pruning() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("malformed_rels.xlsx");
    let workbook_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <externalReferences><externalReference r:id="rId9"/></externalReferences>
  <definedNames><definedName name="_xlnm.Print_Area">Sheet1!$A$1</definedName></definedNames>
</workbook>"#;

    {
        let file = File::create(&src).unwrap();
        let mut zw = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zw.start_file("xl/workbook.xml", opts).unwrap();
        zw.write_all(workbook_xml.as_bytes()).unwrap();
        zw.start_file("xl/_rels/workbook.xml.rels", opts).unwrap();
        zw.write_all(b"<Relationships><Relationship Id=\"rId9\" Target=\"broken").unwrap();
        zw.start_file("xl/externalLinks/externalLink1.xml", opts).unwrap();
        zw.write_all(b"<externalLink/>").unwrap();
        zw.finish().unwrap();
    }

    let cfg = ExcelCleanerConfig::default();
    let res = clean_workbook_file(&cfg, &src, CleaningOptions::default(), None::<fn(&str)>);
    assert!(res.success);
    assert_eq!(res.pruned_external_links, 0);

    let dst = res.destination_path.as_ref().unwrap();
    let out_wb = String::from_utf8(read_zip_entry_bytes(dst, "xl/workbook.xml")).unwrap();
    assert!(out_wb.contains("rId9"));
}
