//! Pure, UI- and I/O-agnostic OOXML external link analyzer, pruner, and formula index remapper.

use std::collections::{HashMap, HashSet};

use regex::{Regex, RegexBuilder};

/// Single `<externalReference r:id="..."/>` entry in `xl/workbook.xml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalReferenceEntry {
    pub one_based_index: usize,
    pub r_id: String,
    pub raw_tag: String,
}

/// Parsed `<externalReferences>...</externalReferences>` block from `xl/workbook.xml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalReferencesBlock {
    pub start: usize,
    pub end: usize,
    pub open_tag: String,
    pub close_tag: String,
    pub entries: Vec<ExternalReferenceEntry>,
}

/// Computed plan for pruning orphaned external link parts and remapping active `[N]` indices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalLinkPrunePlan {
    pub total_links: usize,
    pub kept_indices: HashSet<usize>,
    pub index_remap: HashMap<usize, usize>,
    pub pruned_r_ids: HashSet<String>,
    pub pruned_zip_paths: HashSet<String>,
    pub pruned_content_type_parts: HashSet<String>,
    pub pinned_by_unsupported_part: bool,
}

fn build_block_regex() -> Regex {
    RegexBuilder::new(r"<(?:\w+:)?externalReferences\b[^>]*>.*?</(?:\w+:)?externalReferences>")
        .dot_matches_new_line(true)
        .build()
        .expect("externalReferences regex must compile")
}

fn build_entry_regex() -> Regex {
    RegexBuilder::new(
        r"<(?:\w+:)?externalReference\b[^>]*?(?:/>|>.*?</(?:\w+:)?externalReference>)",
    )
    .dot_matches_new_line(true)
    .build()
    .expect("externalReference regex must compile")
}

fn build_rid_regex() -> Regex {
    Regex::new(r#"\b(?:\w+:)?id="([^"]+)""#).expect("r:id regex must compile")
}

fn build_rel_tag_regex() -> Regex {
    RegexBuilder::new(r"<(?:\w+:)?Relationship\b[^>]*?(?:/>|>.*?</(?:\w+:)?Relationship>)")
        .dot_matches_new_line(true)
        .build()
        .expect("Relationship regex must compile")
}

fn build_override_tag_regex() -> Regex {
    RegexBuilder::new(r"<(?:\w+:)?Override\b[^>]*?(?:/>|>.*?</(?:\w+:)?Override>)")
        .dot_matches_new_line(true)
        .build()
        .expect("Override regex must compile")
}

fn build_formula_tag_regex() -> Regex {
    RegexBuilder::new(
        r"<(?:\w+:)?f\b[^>]*?(?:/>|>.*?</(?:\w+:)?f>)|<(?:\w+:)?formula1\b[^>]*?(?:/>|>.*?</(?:\w+:)?formula1>)|<(?:\w+:)?formula2\b[^>]*?(?:/>|>.*?</(?:\w+:)?formula2>)|<(?:\w+:)?formula\b[^>]*?(?:/>|>.*?</(?:\w+:)?formula>)|<(?:\w+:)?definedName\b[^>]*?(?:/>|>.*?</(?:\w+:)?definedName>)",
    )
    .dot_matches_new_line(true)
    .build()
    .expect("formula tag regex must compile")
}

fn extract_attr<'a>(tag: &'a str, attr_name: &str) -> Option<&'a str> {
    let pattern = format!(r#"\b{attr_name}="([^"]+)""#);
    let re = Regex::new(&pattern).ok()?;
    re.captures(tag)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
}

/// Parse the `<externalReferences>` block from `xl/workbook.xml`.
pub fn parse_external_references(workbook_xml: &str) -> Option<ExternalReferencesBlock> {
    let block_match = build_block_regex().find(workbook_xml)?;
    let block = block_match.as_str();
    let first_gt = block.find('>')?;
    let last_lt = block.rfind('<')?;
    if last_lt <= first_gt {
        return None;
    }

    let open_tag = block[..=first_gt].to_string();
    let close_tag = block[last_lt..].to_string();
    let inner = &block[first_gt + 1..last_lt];

    let entry_re = build_entry_regex();
    let rid_re = build_rid_regex();
    let mut entries = Vec::new();
    for (idx, m) in entry_re.find_iter(inner).enumerate() {
        let raw_tag = m.as_str().to_string();
        let r_id = rid_re
            .captures(&raw_tag)
            .and_then(|c| c.get(1))
            .map(|g| g.as_str().to_string())?;
        entries.push(ExternalReferenceEntry {
            one_based_index: idx + 1,
            r_id,
            raw_tag,
        });
    }

    Some(ExternalReferencesBlock {
        start: block_match.start(),
        end: block_match.end(),
        open_tag,
        close_tag,
        entries,
    })
}

/// Parse `xl/_rels/workbook.xml.rels` and return `rId -> resolved ZIP path` for external links.
pub fn parse_workbook_rels_external_links(
    rels_xml: &str,
    workbook_xml_path: &str,
) -> HashMap<String, String> {
    let base_dir = match workbook_xml_path.rfind('/') {
        Some(pos) => &workbook_xml_path[..=pos],
        None => "",
    };

    let mut map = HashMap::new();
    for m in build_rel_tag_regex().find_iter(rels_xml) {
        let tag = m.as_str();
        let Some(id) = extract_attr(tag, "Id") else {
            continue;
        };
        let Some(rel_type) = extract_attr(tag, "Type") else {
            continue;
        };
        let Some(target) = extract_attr(tag, "Target") else {
            continue;
        };

        let is_ext_link = rel_type.ends_with("/externalLink") || target.contains("externalLinks/");
        if !is_ext_link {
            continue;
        }

        let normalized = target.replace('\\', "/");
        let resolved = if let Some(stripped) = normalized.strip_prefix('/') {
            stripped.to_string()
        } else {
            format!("{base_dir}{normalized}")
        };
        map.insert(id.to_string(), resolved);
    }
    map
}

/// Derive the companion `.rels` ZIP path for an OOXML part (e.g. `xl/externalLinks/externalLink1.xml`
/// -> `xl/externalLinks/_rels/externalLink1.xml.rels`).
pub fn companion_rels_path(part_path: &str) -> String {
    match part_path.rfind('/') {
        Some(pos) => {
            let dir = &part_path[..pos];
            let file = &part_path[pos + 1..];
            format!("{dir}/_rels/{file}.rels")
        }
        None => format!("_rels/{part_path}.rels"),
    }
}

fn is_external_bracket_prefix(prev_char: Option<char>) -> bool {
    match prev_char {
        None => true,
        Some(ch) => !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '.'),
    }
}

/// Scan or remap `[N]` external workbook indices in a formula string, ignoring string literals
/// (`"..."`, `""`, `&quot;`) and identifier-preceded brackets (`Table1[2024]`).
fn process_formula_external_indices(
    formula: &str,
    remap: Option<&HashMap<usize, usize>>,
) -> (String, HashSet<usize>, usize) {
    let bytes = formula.as_bytes();
    let mut out = if remap.is_some() {
        String::with_capacity(formula.len())
    } else {
        String::new()
    };
    let mut found_indices = HashSet::new();
    let mut remapped_count = 0usize;

    let mut i = 0usize;
    let mut in_quotes = false;
    let mut prev_char: Option<char> = None;

    while i < bytes.len() {
        if bytes[i] == b'"' {
            if in_quotes && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                if remap.is_some() {
                    out.push_str("\"\"");
                }
                i += 2;
                prev_char = Some('"');
                continue;
            }
            in_quotes = !in_quotes;
            if remap.is_some() {
                out.push('"');
            }
            i += 1;
            prev_char = Some('"');
            continue;
        }

        if formula[i..].starts_with("&quot;") {
            in_quotes = !in_quotes;
            if remap.is_some() {
                out.push_str("&quot;");
            }
            i += 6;
            prev_char = Some('"');
            continue;
        }

        if !in_quotes && bytes[i] == b'[' && is_external_bracket_prefix(prev_char) {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < bytes.len() && bytes[j] == b']' {
                if let Ok(idx) = formula[i + 1..j].parse::<usize>() {
                    if idx >= 1 {
                        found_indices.insert(idx);
                        if let Some(map) = remap {
                            if let Some(&new_idx) = map.get(&idx) {
                                out.push('[');
                                out.push_str(&new_idx.to_string());
                                out.push(']');
                                if new_idx != idx {
                                    remapped_count += 1;
                                }
                            } else {
                                out.push_str(&formula[i..=j]);
                            }
                        }
                        i = j + 1;
                        prev_char = Some(']');
                        continue;
                    }
                }
            }
        }

        let ch = formula[i..].chars().next().expect("valid utf-8 boundary");
        if remap.is_some() {
            out.push(ch);
        }
        i += ch.len_utf8();
        prev_char = Some(ch);
    }

    (out, found_indices, remapped_count)
}

/// Extract all 1-based external workbook indices `[N]` referenced in a formula string.
pub fn extract_external_indices_from_formula(formula: &str) -> HashSet<usize> {
    process_formula_external_indices(formula, None).1
}

/// Remap `[old]` -> `[new]` external workbook indices in a formula string.
pub fn remap_external_indices_in_formula(
    formula: &str,
    remap: &HashMap<usize, usize>,
) -> (String, usize) {
    let (out, _, count) = process_formula_external_indices(formula, Some(remap));
    (out, count)
}

/// Scan `<f>`, `<formula>`, `<formula1>`, `<formula2>`, and `<definedName>` bodies in `xml`
/// for active `[N]` external workbook indices.
pub fn scan_formula_tags_in_xml(xml: &str) -> HashSet<usize> {
    let mut indices = HashSet::new();
    for m in build_formula_tag_regex().find_iter(xml) {
        let tag = m.as_str();
        if tag.trim_end().ends_with("/>") {
            continue;
        }
        if let (Some(gt), Some(lt)) = (tag.find('>'), tag.rfind('<')) {
            if lt > gt + 1 {
                let body = &tag[gt + 1..lt];
                indices.extend(extract_external_indices_from_formula(body));
            }
        }
    }
    indices
}

/// Remap `[old]` -> `[new]` inside formula tags (`<f>`, `<formula>`, `<formula1>`, `<formula2>`,
/// `<definedName>`) in `xml`. Returns `(updated_xml, remapped_reference_count)`.
pub fn remap_formula_tags_in_xml(xml: &str, remap: &HashMap<usize, usize>) -> (String, usize) {
    if remap.is_empty() {
        return (xml.to_string(), 0);
    }

    let tag_re = build_formula_tag_regex();
    let mut out = String::with_capacity(xml.len());
    let mut last_end = 0usize;
    let mut total_remapped = 0usize;

    for m in tag_re.find_iter(xml) {
        let tag = m.as_str();
        if tag.trim_end().ends_with("/>") {
            continue;
        }
        let (Some(gt), Some(lt)) = (tag.find('>'), tag.rfind('<')) else {
            continue;
        };
        if lt <= gt + 1 {
            continue;
        }

        let body = &tag[gt + 1..lt];
        let (new_body, count) = remap_external_indices_in_formula(body, remap);
        if count > 0 {
            out.push_str(&xml[last_end..m.start()]);
            out.push_str(&tag[..=gt]);
            out.push_str(&new_body);
            out.push_str(&tag[lt..]);
            last_end = m.end();
            total_remapped += count;
        }
    }

    if total_remapped == 0 {
        return (xml.to_string(), 0);
    }

    out.push_str(&xml[last_end..]);
    (out, total_remapped)
}

/// Conservative scan of non-worksheet OOXML parts (e.g. charts, pivots, tables) for `[N]`.
pub fn scan_conservative_indices_in_xml(xml: &str, max_valid_index: usize) -> HashSet<usize> {
    let re = Regex::new(r"\[(\d+)\]").expect("bracket index regex must compile");
    let mut indices = HashSet::new();
    for cap in re.captures_iter(xml) {
        if let Some(m) = cap.get(1) {
            if let Ok(idx) = m.as_str().parse::<usize>() {
                if idx >= 1 && idx <= max_valid_index {
                    indices.insert(idx);
                }
            }
        }
    }
    indices
}

/// Build an external-link prune & index-remap plan.
pub fn build_prune_plan(
    ext_block: &ExternalReferencesBlock,
    rels_map: &HashMap<String, String>,
    active_indices: &HashSet<usize>,
    unsupported_part_indices: &HashSet<usize>,
    remap_active_indices: bool,
) -> ExternalLinkPrunePlan {
    let total_links = ext_block.entries.len();
    let mut kept_indices = HashSet::new();
    let mut index_remap = HashMap::new();
    let pinned_by_unsupported_part = !unsupported_part_indices.is_empty();

    if !remap_active_indices {
        let max_keep = active_indices
            .iter()
            .chain(unsupported_part_indices.iter())
            .copied()
            .max()
            .unwrap_or(0);
        for idx in 1..=max_keep.min(total_links) {
            kept_indices.insert(idx);
        }
    } else if pinned_by_unsupported_part {
        let watermark = unsupported_part_indices
            .iter()
            .copied()
            .max()
            .unwrap_or(0)
            .min(total_links);
        for idx in 1..=watermark {
            kept_indices.insert(idx);
        }
        let mut next_idx = watermark + 1;
        for idx in (watermark + 1)..=total_links {
            if active_indices.contains(&idx) {
                kept_indices.insert(idx);
                if next_idx != idx {
                    index_remap.insert(idx, next_idx);
                }
                next_idx += 1;
            }
        }
    } else {
        let mut next_idx = 1usize;
        for idx in 1..=total_links {
            if active_indices.contains(&idx) {
                kept_indices.insert(idx);
                if next_idx != idx {
                    index_remap.insert(idx, next_idx);
                }
                next_idx += 1;
            }
        }
    }

    let mut pruned_r_ids = HashSet::new();
    let mut pruned_zip_paths = HashSet::new();
    let mut pruned_content_type_parts = HashSet::new();

    for entry in &ext_block.entries {
        if !kept_indices.contains(&entry.one_based_index) {
            pruned_r_ids.insert(entry.r_id.clone());
            if let Some(target_path) = rels_map.get(&entry.r_id) {
                pruned_zip_paths.insert(target_path.clone());
                pruned_zip_paths.insert(companion_rels_path(target_path));
                pruned_content_type_parts.insert(format!("/{target_path}"));
            }
        }
    }

    ExternalLinkPrunePlan {
        total_links,
        kept_indices,
        index_remap,
        pruned_r_ids,
        pruned_zip_paths,
        pruned_content_type_parts,
        pinned_by_unsupported_part,
    }
}

/// Rewrite `<externalReferences>...</externalReferences>` in `workbook_xml`, keeping only `kept_indices`.
/// Removes the entire `<externalReferences>` block if `kept_indices` is empty.
pub fn rewrite_external_references_block(
    workbook_xml: &str,
    block: &ExternalReferencesBlock,
    kept_indices: &HashSet<usize>,
) -> String {
    let mut kept_tags = String::new();
    for entry in &block.entries {
        if kept_indices.contains(&entry.one_based_index) {
            kept_tags.push_str(&entry.raw_tag);
        }
    }

    let replacement = if kept_tags.is_empty() {
        String::new()
    } else {
        format!("{}{}{}", block.open_tag, kept_tags, block.close_tag)
    };

    format!(
        "{}{}{}",
        &workbook_xml[..block.start],
        replacement,
        &workbook_xml[block.end..]
    )
}

/// Remove `<Relationship .../>` elements from `xl/_rels/workbook.xml.rels` whose `Id` is in `pruned_r_ids`.
pub fn prune_workbook_rels_xml(rels_xml: &str, pruned_r_ids: &HashSet<String>) -> String {
    if pruned_r_ids.is_empty() {
        return rels_xml.to_string();
    }

    let rel_re = build_rel_tag_regex();
    let mut out = String::with_capacity(rels_xml.len());
    let mut last_end = 0usize;

    for m in rel_re.find_iter(rels_xml) {
        let tag = m.as_str();
        if let Some(id) = extract_attr(tag, "Id") {
            if pruned_r_ids.contains(id) {
                out.push_str(&rels_xml[last_end..m.start()]);
                last_end = m.end();
            }
        }
    }

    out.push_str(&rels_xml[last_end..]);
    out
}

/// Remove `<Override .../>` elements from `[Content_Types].xml` whose `PartName` is in `pruned_parts`.
pub fn prune_content_types_xml(ct_xml: &str, pruned_parts: &HashSet<String>) -> String {
    if pruned_parts.is_empty() {
        return ct_xml.to_string();
    }

    let normalized_pruned: HashSet<String> = pruned_parts
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .collect();

    let ov_re = build_override_tag_regex();
    let mut out = String::with_capacity(ct_xml.len());
    let mut last_end = 0usize;

    for m in ov_re.find_iter(ct_xml) {
        let tag = m.as_str();
        if let Some(part_name) = extract_attr(tag, "PartName") {
            if normalized_pruned.contains(&part_name.to_ascii_lowercase()) {
                out.push_str(&ct_xml[last_end..m.start()]);
                last_end = m.end();
            }
        }
    }

    out.push_str(&ct_xml[last_end..]);
    out
}

/// Fast structural sanity check to guard against malformed or truncated XML before committing rewrites.
pub fn is_xml_structurally_sane(xml: &str) -> bool {
    let trimmed = xml.trim();
    if trimmed.is_empty() || !trimmed.starts_with('<') || !trimmed.ends_with('>') {
        return false;
    }

    let mut in_quotes = false;
    let mut quote_char = b'"';
    let mut open_angles = 0usize;
    let mut close_angles = 0usize;
    let mut in_tag = false;

    for &b in trimmed.as_bytes() {
        if in_tag {
            if in_quotes {
                if b == quote_char {
                    in_quotes = false;
                }
            } else if b == b'"' || b == b'\'' {
                in_quotes = true;
                quote_char = b;
            } else if b == b'>' {
                close_angles += 1;
                in_tag = false;
            } else if b == b'<' {
                return false;
            }
        } else if b == b'<' {
            open_angles += 1;
            in_tag = true;
        }
    }

    !in_tag && !in_quotes && open_angles > 0 && open_angles == close_angles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formula_scanner_ignores_string_literals_and_table_refs() {
        let f1 = r#"+"Item [1] " & '[392]CCE '!M1 + Table1[2024] + F27=[393]CMPM!C30"#;
        let idxs = extract_external_indices_from_formula(f1);
        assert_eq!(idxs, HashSet::from([392, 393]));

        let mut remap = HashMap::new();
        remap.insert(392, 1);
        remap.insert(393, 2);

        let (remapped, count) = remap_external_indices_in_formula(f1, &remap);
        assert_eq!(count, 2);
        assert_eq!(
            remapped,
            r#"+"Item [1] " & '[1]CCE '!M1 + Table1[2024] + F27=[2]CMPM!C30"#
        );
    }

    #[test]
    fn formula_remapper_preserves_regional_semicolon_and_comma_separators() {
        let semi = "=SUM('[392]Sheet1'!A1;'[393]Sheet2'!B2)";
        let comma = "=SUM('[392]Sheet1'!A1,'[393]Sheet2'!B2)";
        let remap = HashMap::from([(392, 1), (393, 2)]);

        let (r_semi, c1) = remap_external_indices_in_formula(semi, &remap);
        let (r_comma, c2) = remap_external_indices_in_formula(comma, &remap);
        assert_eq!(c1, 2);
        assert_eq!(c2, 2);
        assert_eq!(r_semi, "=SUM('[1]Sheet1'!A1;'[2]Sheet2'!B2)");
        assert_eq!(r_comma, "=SUM('[1]Sheet1'!A1,'[2]Sheet2'!B2)");
    }

    #[test]
    fn worksheet_xml_remapper_handles_self_closing_shared_formulas() {
        let sheet_xml = concat!(
            r#"<worksheet><sheetData>"#,
            r#"<row r="1"><c r="A1"><f t="shared" si="0"/></c>"#,
            r#"<c r="B1" s="201"><f>+F8/'[393]PCE 01'!G60</f><v>0.06</v></c></row>"#,
            r#"</sheetData></worksheet>"#,
        );
        let remap = HashMap::from([(393, 1)]);
        let (updated, count) = remap_formula_tags_in_xml(sheet_xml, &remap);
        assert_eq!(count, 1);
        assert!(updated.contains(r#"<f t="shared" si="0"/>"#));
        assert!(updated.contains(r#"<c r="B1" s="201"><f>+F8/'[1]PCE 01'!G60</f><v>0.06</v></c>"#));
    }

    #[test]
    fn mixed_orphaned_and_active_links_produce_compact_plan() {
        let wb = r#"<workbook><externalReferences><externalReference r:id="rId9"/><externalReference r:id="rId10"/><externalReference r:id="rId11"/></externalReferences></workbook>"#;
        let rels = concat!(
            r#"<Relationships>"#,
            r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>"#,
            r#"<Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink1.xml"/>"#,
            r#"<Relationship Id="rId10" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink2.xml"/>"#,
            r#"<Relationship Id="rId11" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/externalLink3.xml"/>"#,
            r#"</Relationships>"#,
        );
        let ct = concat!(
            r#"<Types>"#,
            r#"<Override PartName="/xl/workbook.xml" ContentType="a"/>"#,
            r#"<Override PartName="/xl/externalLinks/externalLink1.xml" ContentType="b"/>"#,
            r#"<Override PartName="/xl/externalLinks/externalLink2.xml" ContentType="b"/>"#,
            r#"<Override PartName="/xl/externalLinks/externalLink3.xml" ContentType="b"/>"#,
            r#"</Types>"#,
        );

        let block = parse_external_references(wb).unwrap();
        let rels_map = parse_workbook_rels_external_links(rels, "xl/workbook.xml");
        let active = HashSet::from([3usize]);
        let plan = build_prune_plan(&block, &rels_map, &active, &HashSet::new(), true);

        assert_eq!(plan.total_links, 3);
        assert_eq!(plan.kept_indices, HashSet::from([3]));
        assert_eq!(plan.index_remap, HashMap::from([(3, 1)]));
        assert_eq!(
            plan.pruned_r_ids,
            HashSet::from(["rId9".to_string(), "rId10".to_string()])
        );
        assert!(plan
            .pruned_zip_paths
            .contains("xl/externalLinks/externalLink1.xml"));
        assert!(plan
            .pruned_zip_paths
            .contains("xl/externalLinks/_rels/externalLink1.xml.rels"));

        let new_wb = rewrite_external_references_block(wb, &block, &plan.kept_indices);
        assert_eq!(
            new_wb,
            r#"<workbook><externalReferences><externalReference r:id="rId11"/></externalReferences></workbook>"#
        );

        let new_rels = prune_workbook_rels_xml(rels, &plan.pruned_r_ids);
        assert!(!new_rels.contains("rId9"));
        assert!(!new_rels.contains("rId10"));
        assert!(new_rels.contains("rId11"));
        assert!(new_rels.contains("rId1"));

        let new_ct = prune_content_types_xml(ct, &plan.pruned_content_type_parts);
        assert!(!new_ct.contains("externalLink1.xml"));
        assert!(!new_ct.contains("externalLink2.xml"));
        assert!(new_ct.contains("externalLink3.xml"));
        assert!(new_ct.contains("workbook.xml"));
    }

    #[test]
    fn conservative_guard_pins_indices_when_unsupported_part_references_link() {
        let wb = r#"<workbook><externalReferences><externalReference r:id="rId1"/><externalReference r:id="rId2"/><externalReference r:id="rId3"/></externalReferences></workbook>"#;
        let block = parse_external_references(wb).unwrap();
        let rels_map = HashMap::from([
            ("rId1".into(), "xl/externalLinks/externalLink1.xml".into()),
            ("rId2".into(), "xl/externalLinks/externalLink2.xml".into()),
            ("rId3".into(), "xl/externalLinks/externalLink3.xml".into()),
        ]);
        let active = HashSet::new();
        let unsupported = HashSet::from([2usize]);
        let plan = build_prune_plan(&block, &rels_map, &active, &unsupported, true);

        assert!(plan.pinned_by_unsupported_part);
        assert_eq!(plan.kept_indices, HashSet::from([1, 2]));
        assert!(plan.index_remap.is_empty());
        assert_eq!(plan.pruned_r_ids, HashSet::from(["rId3".to_string()]));
    }

    #[test]
    fn remap_disabled_prunes_only_trailing_orphans() {
        let wb = r#"<workbook><externalReferences><externalReference r:id="rId1"/><externalReference r:id="rId2"/><externalReference r:id="rId3"/></externalReferences></workbook>"#;
        let block = parse_external_references(wb).unwrap();
        let rels_map = HashMap::from([
            ("rId1".into(), "xl/externalLinks/externalLink1.xml".into()),
            ("rId2".into(), "xl/externalLinks/externalLink2.xml".into()),
            ("rId3".into(), "xl/externalLinks/externalLink3.xml".into()),
        ]);
        let active = HashSet::from([2usize]);
        let plan = build_prune_plan(&block, &rels_map, &active, &HashSet::new(), false);

        assert_eq!(plan.kept_indices, HashSet::from([1, 2]));
        assert!(plan.index_remap.is_empty());
        assert_eq!(plan.pruned_r_ids, HashSet::from(["rId3".to_string()]));
    }

    #[test]
    fn all_orphaned_strips_external_references_block() {
        let wb = r#"<workbook><x:externalReferences xmlns:x="u"><x:externalReference r:id="rId1"/></x:externalReferences></workbook>"#;
        let block = parse_external_references(wb).unwrap();
        let new_wb = rewrite_external_references_block(wb, &block, &HashSet::new());
        assert_eq!(new_wb, "<workbook></workbook>");
    }

    #[test]
    fn xml_sanity_check_catches_malformed_or_truncated_xml() {
        assert!(is_xml_structurally_sane("<workbook><sheets/></workbook>"));
        assert!(!is_xml_structurally_sane("<workbook><sheets/"));
        assert!(!is_xml_structurally_sane("<workbook attr=\"unclosed></workbook>"));
        assert!(!is_xml_structurally_sane("   "));
    }
}
