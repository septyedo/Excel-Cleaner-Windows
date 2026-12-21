//! Pure, UI- and I/O-agnostic workbook XML cleaner.

pub mod external_links;
pub mod rules;

pub use rules::CompiledRuleSet;

use crate::contracts::{CleaningMode, RemovalDetail, XmlCleanOutcome};

impl CompiledRuleSet {
    /// Clean the `<definedNames>` block in `xml` according to the compiled rules and mode.
    pub fn clean_workbook_xml(
        &self,
        xml: &str,
        mode: CleaningMode,
        drop_external: bool,
        drop_hidden: bool,
    ) -> XmlCleanOutcome {
        let Some(block_match) = self.re_block.find(xml) else {
            return XmlCleanOutcome {
                cleaned_xml: xml.to_string(),
                found_block: false,
                total_defined_names: 0,
                kept_count: 0,
                removed_details: Vec::new(),
            };
        };

        let block = block_match.as_str();
        let (Some(first_gt), Some(last_lt)) = (block.find('>'), block.rfind('<')) else {
            return XmlCleanOutcome {
                cleaned_xml: xml.to_string(),
                found_block: false,
                total_defined_names: 0,
                kept_count: 0,
                removed_details: Vec::new(),
            };
        };
        if last_lt <= first_gt {
            return XmlCleanOutcome {
                cleaned_xml: xml.to_string(),
                found_block: false,
                total_defined_names: 0,
                kept_count: 0,
                removed_details: Vec::new(),
            };
        }

        let open_tag = &block[..=first_gt];
        let close_tag = &block[last_lt..];
        let inner = &block[first_gt + 1..last_lt];

        let mut total_defined_names = 0usize;
        let mut kept_entries: Vec<&str> = Vec::new();
        let mut removed_details: Vec<RemovalDetail> = Vec::new();

        for entry_match in self.re_name.find_iter(inner) {
            let entry = entry_match.as_str();
            total_defined_names += 1;
            let (keep, reason) = self.evaluate_entry(entry, mode, drop_external, drop_hidden);
            if keep {
                kept_entries.push(entry);
            } else {
                removed_details.push(RemovalDetail {
                    name: self.extract_name(entry).to_string(),
                    reason: reason.to_string(),
                });
            }
        }

        let kept_count = kept_entries.len();
        let new_block = if kept_entries.is_empty() {
            String::new()
        } else {
            format!("{open_tag}{}{close_tag}", kept_entries.concat())
        };

        let mut cleaned_xml = String::with_capacity(xml.len() - block.len() + new_block.len());
        cleaned_xml.push_str(&xml[..block_match.start()]);
        cleaned_xml.push_str(&new_block);
        cleaned_xml.push_str(&xml[block_match.end()..]);

        XmlCleanOutcome {
            cleaned_xml,
            found_block: true,
            total_defined_names,
            kept_count,
            removed_details,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{CleanerError, CleaningRulesConfig};

    fn default_ruleset() -> CompiledRuleSet {
        CompiledRuleSet::new(&CleaningRulesConfig::default())
            .expect("default rules should compile")
    }

    fn standard_nine_entries_xml() -> &'static str {
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<workbook><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets>"#,
            r#"<definedNames>"#,
            r#"<definedName name="_xlnm.Print_Area" localSheetId="0">Sheet1!$A$1:$D$20</definedName>"#,
            r#"<definedName name="_xlnm.Print_Titles" localSheetId="0">Sheet1!$1:$1</definedName>"#,
            r#"<definedName name="_xlnm._FilterDatabase" localSheetId="0" hidden="1">Sheet1!$A$1:$D$20</definedName>"#,
            r#"<definedName name="_xlnm.Print_Area" localSheetId="1">[2]Sheet1!$A$1:$B$10</definedName>"#,
            r#"<definedName name="MyRange">Sheet1!$B$2:$B$10</definedName>"#,
            r#"<definedName name="BrokenRange">Sheet1!#REF!</definedName>"#,
            r#"<definedName name="EmptyRange"></definedName>"#,
            r#"<definedName name="ExtRange">[1]Sheet1!$A$1</definedName>"#,
            r#"<definedName name="LegacyHidden" hidden="1">Sheet1!$C$1</definedName>"#,
            r#"</definedNames>"#,
            r#"<calcPr calcId="191029"/></workbook>"#,
        )
    }

    #[test]
    fn standard_nine_entries_aggressive() {
        let rules = default_ruleset();
        let outcome = rules.clean_workbook_xml(
            standard_nine_entries_xml(),
            CleaningMode::Aggressive,
            true,
            false,
        );

        assert!(outcome.found_block);
        assert_eq!(outcome.total_defined_names, 9);
        assert_eq!(outcome.kept_count, 3);
        assert_eq!(outcome.removed_details.len(), 6);
        assert_eq!(
            outcome.removed_details,
            vec![
                RemovalDetail {
                    name: "_xlnm.Print_Area".to_string(),
                    reason: "built-in with external link".to_string(),
                },
                RemovalDetail {
                    name: "MyRange".to_string(),
                    reason: "not a print/filter built-in".to_string(),
                },
                RemovalDetail {
                    name: "BrokenRange".to_string(),
                    reason: "broken reference".to_string(),
                },
                RemovalDetail {
                    name: "EmptyRange".to_string(),
                    reason: "empty reference".to_string(),
                },
                RemovalDetail {
                    name: "ExtRange".to_string(),
                    reason: "not a print/filter built-in".to_string(),
                },
                RemovalDetail {
                    name: "LegacyHidden".to_string(),
                    reason: "not a print/filter built-in".to_string(),
                },
            ]
        );
        assert!(outcome.cleaned_xml.contains(r#"name="_xlnm.Print_Area" localSheetId="0""#));
        assert!(outcome.cleaned_xml.contains(r#"name="_xlnm.Print_Titles""#));
        assert!(outcome.cleaned_xml.contains(r#"name="_xlnm._FilterDatabase""#));
        assert!(!outcome.cleaned_xml.contains("MyRange"));
        assert!(!outcome.cleaned_xml.contains("BrokenRange"));
    }

    #[test]
    fn standard_nine_entries_safe_default() {
        let rules = default_ruleset();
        let outcome = rules.clean_workbook_xml(
            standard_nine_entries_xml(),
            CleaningMode::Safe,
            true,
            false,
        );

        assert!(outcome.found_block);
        assert_eq!(outcome.total_defined_names, 9);
        assert_eq!(outcome.kept_count, 5);
        assert_eq!(
            outcome.removed_details,
            vec![
                RemovalDetail {
                    name: "_xlnm.Print_Area".to_string(),
                    reason: "stale external link".to_string(),
                },
                RemovalDetail {
                    name: "BrokenRange".to_string(),
                    reason: "broken reference".to_string(),
                },
                RemovalDetail {
                    name: "EmptyRange".to_string(),
                    reason: "empty reference".to_string(),
                },
                RemovalDetail {
                    name: "ExtRange".to_string(),
                    reason: "stale external link".to_string(),
                },
            ]
        );
        assert!(outcome.cleaned_xml.contains("MyRange"));
        assert!(outcome.cleaned_xml.contains("LegacyHidden"));
    }

    #[test]
    fn standard_nine_entries_safe_drop_hidden() {
        let rules = default_ruleset();
        let outcome = rules.clean_workbook_xml(
            standard_nine_entries_xml(),
            CleaningMode::Safe,
            true,
            true,
        );

        assert!(outcome.found_block);
        assert_eq!(outcome.total_defined_names, 9);
        assert_eq!(outcome.kept_count, 4);
        assert_eq!(
            outcome.removed_details,
            vec![
                RemovalDetail {
                    name: "_xlnm.Print_Area".to_string(),
                    reason: "stale external link".to_string(),
                },
                RemovalDetail {
                    name: "BrokenRange".to_string(),
                    reason: "broken reference".to_string(),
                },
                RemovalDetail {
                    name: "EmptyRange".to_string(),
                    reason: "empty reference".to_string(),
                },
                RemovalDetail {
                    name: "ExtRange".to_string(),
                    reason: "stale external link".to_string(),
                },
                RemovalDetail {
                    name: "LegacyHidden".to_string(),
                    reason: "hidden legacy name".to_string(),
                },
            ]
        );
        // `_xlnm._FilterDatabase` has `hidden="1"` but is exempt via `_xlnm.` prefix.
        assert!(outcome.cleaned_xml.contains("_xlnm._FilterDatabase"));
        assert!(!outcome.cleaned_xml.contains("LegacyHidden"));
    }

    #[test]
    fn namespace_prefixed_defined_names_preserves_tags() {
        let rules = default_ruleset();
        let xml = concat!(
            r#"<x:workbook><x:definedNames count="2">"#,
            r#"<x:definedName name="_xlnm.Print_Area">Sheet1!$A$1:$B$2</x:definedName>"#,
            r#"<x:definedName name="BadRef">Sheet1!#N/A</x:definedName>"#,
            r#"</x:definedNames></x:workbook>"#,
        );

        let outcome = rules.clean_workbook_xml(xml, CleaningMode::Safe, true, false);
        assert!(outcome.found_block);
        assert_eq!(outcome.total_defined_names, 2);
        assert_eq!(outcome.kept_count, 1);
        assert_eq!(
            outcome.cleaned_xml,
            concat!(
                r#"<x:workbook><x:definedNames count="2">"#,
                r#"<x:definedName name="_xlnm.Print_Area">Sheet1!$A$1:$B$2</x:definedName>"#,
                r#"</x:definedNames></x:workbook>"#,
            )
        );
    }

    #[test]
    fn self_closing_entry_does_not_swallow_following_entry() {
        let rules = default_ruleset();
        let xml = concat!(
            r#"<workbook><definedNames>"#,
            r#"<definedName name="Empty"/>"#,
            r#"<definedName name="_xlnm.Print_Area">Sheet1!$A$1:$C$5</definedName>"#,
            r#"</definedNames></workbook>"#,
        );

        let outcome = rules.clean_workbook_xml(xml, CleaningMode::Aggressive, true, false);
        assert!(outcome.found_block);
        assert_eq!(outcome.total_defined_names, 2);
        assert_eq!(outcome.kept_count, 1);
        assert_eq!(
            outcome.removed_details,
            vec![RemovalDetail {
                name: "Empty".to_string(),
                reason: "empty reference".to_string(),
            }]
        );
        assert_eq!(
            outcome.cleaned_xml,
            concat!(
                r#"<workbook><definedNames>"#,
                r#"<definedName name="_xlnm.Print_Area">Sheet1!$A$1:$C$5</definedName>"#,
                r#"</definedNames></workbook>"#,
            )
        );
    }

    #[test]
    fn all_removed_deletes_entire_defined_names_block() {
        let rules = default_ruleset();
        let xml = concat!(
            r#"<workbook><sheets/>"#,
            r#"<definedNames>"#,
            r#"<definedName name="User1">Sheet1!$A$1</definedName>"#,
            r#"<definedName name="Broken">Sheet1!#DIV/0!</definedName>"#,
            r#"</definedNames>"#,
            r#"<calcPr/></workbook>"#,
        );

        let outcome = rules.clean_workbook_xml(xml, CleaningMode::Aggressive, true, false);
        assert!(outcome.found_block);
        assert_eq!(outcome.total_defined_names, 2);
        assert_eq!(outcome.kept_count, 0);
        assert_eq!(outcome.removed_details.len(), 2);
        assert_eq!(outcome.cleaned_xml, "<workbook><sheets/><calcPr/></workbook>");
    }

    #[test]
    fn no_block_passthrough() {
        let rules = default_ruleset();
        let xml = r#"<workbook><sheets><sheet name="Sheet1"/></sheets></workbook>"#;

        let outcome = rules.clean_workbook_xml(xml, CleaningMode::Aggressive, true, false);
        assert!(!outcome.found_block);
        assert_eq!(outcome.total_defined_names, 0);
        assert_eq!(outcome.kept_count, 0);
        assert!(outcome.removed_details.is_empty());
        assert_eq!(outcome.cleaned_xml, xml);
    }

    #[test]
    fn multiline_entry_is_parsed_and_preserved() {
        let rules = default_ruleset();
        let xml = concat!(
            "<workbook>\n<definedNames>\n",
            "<definedName name=\"_xlnm.Print_Area\">\n  Sheet1!$A$1:$B$2\n</definedName>\n",
            "<definedName name=\"BadMulti\">\n  Sheet1!#VALUE!\n</definedName>\n",
            "</definedNames>\n</workbook>",
        );

        let outcome = rules.clean_workbook_xml(xml, CleaningMode::Safe, true, false);
        assert!(outcome.found_block);
        assert_eq!(outcome.total_defined_names, 2);
        assert_eq!(outcome.kept_count, 1);
        assert!(outcome
            .cleaned_xml
            .contains("<definedName name=\"_xlnm.Print_Area\">\n  Sheet1!$A$1:$B$2\n</definedName>"));
        assert!(!outcome.cleaned_xml.contains("BadMulti"));
    }

    #[test]
    fn custom_config_rules_and_invalid_regex() {
        let mut cfg = CleaningRulesConfig::default();
        cfg.aggressive.keep_builtin_prefixes = vec!["CustomKeep_".to_string()];
        cfg.shared.reject_empty_body = false;
        cfg.shared.defined_name_entry_regex = r"<definedName\b.*?</definedName>".to_string();

        let rules = CompiledRuleSet::new(&cfg).expect("custom rules should compile");
        let xml = concat!(
            r#"<workbook><definedNames>"#,
            r#"<definedName name="CustomKeep_1"></definedName>"#,
            r#"<definedName name="_xlnm.Print_Area">Sheet1!$A$1</definedName>"#,
            r#"</definedNames></workbook>"#,
        );

        let outcome = rules.clean_workbook_xml(xml, CleaningMode::Aggressive, true, false);
        assert_eq!(outcome.total_defined_names, 2);
        assert_eq!(outcome.kept_count, 1);
        assert!(outcome.cleaned_xml.contains("CustomKeep_1"));
        assert!(!outcome.cleaned_xml.contains("_xlnm.Print_Area"));

        let mut bad_cfg = CleaningRulesConfig::default();
        bad_cfg.shared.broken_patterns_regex = "[unclosed".to_string();
        let err = CompiledRuleSet::new(&bad_cfg).unwrap_err();
        assert!(matches!(
            err,
            CleanerError::InvalidRegex { field, .. } if field == "shared.broken_patterns_regex"
        ));
    }

    #[test]
    fn evaluate_entry_missing_name_attribute() {
        let rules = default_ruleset();
        let (keep, reason) = rules.evaluate_entry(
            "<definedName>Sheet1!$A$1</definedName>",
            CleaningMode::Safe,
            true,
            false,
        );
        assert!(!keep);
        assert_eq!(reason, "no name attribute");
        assert_eq!(rules.extract_name("<definedName>Sheet1!$A$1</definedName>"), "??");
    }
}
