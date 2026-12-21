//! Pure OOXML `<definedNames>` rule evaluation.

use regex::{Regex, RegexBuilder};

use crate::contracts::{CleanerError, CleaningMode, CleaningRulesConfig, SharedRulesConfig};

/// Self-closing-safe replacement for the default `defined_name_entry_regex`.
const SELF_CLOSING_SAFE_ENTRY_REGEX: &str =
    r"<(?:\w+:)?definedName\b[^>]*?(?:/>|>.*?</(?:\w+:)?definedName>)";

/// Compiled regular expressions and rule configuration for cleaning `xl/workbook.xml`.
#[derive(Debug, Clone)]
pub struct CompiledRuleSet {
    pub(crate) rules: CleaningRulesConfig,
    pub(crate) re_block: Regex,
    pub(crate) re_name: Regex,
    pub(crate) re_attr_name: Regex,
    pub(crate) re_broken: Regex,
    pub(crate) re_external: Regex,
}

fn compile_regex(field: &str, pattern: &str, dot_matches_new_line: bool) -> Result<Regex, CleanerError> {
    let mut builder = RegexBuilder::new(pattern);
    builder.dot_matches_new_line(dot_matches_new_line);
    builder
        .build()
        .map_err(|source| CleanerError::InvalidRegex {
            field: field.to_string(),
            source,
        })
}

impl CompiledRuleSet {
    /// Compile all regex patterns from `rules`, returning `CleanerError::InvalidRegex` on failure.
    pub fn new(rules: &CleaningRulesConfig) -> Result<Self, CleanerError> {
        let re_block = compile_regex(
            "shared.defined_names_block_regex",
            &rules.shared.defined_names_block_regex,
            true,
        )?;

        let entry_pattern =
            if rules.shared.defined_name_entry_regex == SharedRulesConfig::default().defined_name_entry_regex {
                SELF_CLOSING_SAFE_ENTRY_REGEX
            } else {
                rules.shared.defined_name_entry_regex.as_str()
            };
        let re_name = compile_regex("shared.defined_name_entry_regex", entry_pattern, true)?;

        let re_attr_name = compile_regex(
            "shared.name_attribute_regex",
            &rules.shared.name_attribute_regex,
            false,
        )?;
        let re_broken = compile_regex(
            "shared.broken_patterns_regex",
            &rules.shared.broken_patterns_regex,
            false,
        )?;
        let re_external = compile_regex(
            "safe.external_link_regex",
            &rules.safe.external_link_regex,
            false,
        )?;

        Ok(Self {
            rules: rules.clone(),
            re_block,
            re_name,
            re_attr_name,
            re_broken,
            re_external,
        })
    }

    /// Extract the `name` attribute from a `<definedName>` entry, or `"??"` if missing.
    pub fn extract_name<'a>(&self, entry: &'a str) -> &'a str {
        self.re_attr_name
            .captures(entry)
            .and_then(|caps| caps.get(1))
            .map(|m| m.as_str())
            .unwrap_or("??")
    }

    /// Evaluate a single `<definedName>` entry against the configured rules and mode.
    ///
    /// Returns `(true, "")` if the entry should be kept, or `(false, reason)` if it should be removed.
    pub fn evaluate_entry(
        &self,
        entry: &str,
        mode: CleaningMode,
        drop_external: bool,
        drop_hidden: bool,
    ) -> (bool, &'static str) {
        let Some(name_match) = self
            .re_attr_name
            .captures(entry)
            .and_then(|caps| caps.get(1))
        else {
            return (false, "no name attribute");
        };
        let name = name_match.as_str();

        let body = if entry.trim_end().ends_with("/>") {
            ""
        } else if let (Some(gt), Some(lt)) = (entry.find('>'), entry.rfind('<')) {
            if lt > gt {
                entry[gt + 1..lt].trim()
            } else {
                ""
            }
        } else {
            ""
        };

        if self.rules.shared.reject_empty_body && body.is_empty() {
            return (false, "empty reference");
        }
        if self.re_broken.is_match(body) {
            return (false, "broken reference");
        }

        match mode {
            CleaningMode::Aggressive => {
                let is_builtin = self
                    .rules
                    .aggressive
                    .keep_builtin_prefixes
                    .iter()
                    .any(|prefix| name.starts_with(prefix));
                if !is_builtin {
                    return (false, "not a print/filter built-in");
                }
                if self.rules.aggressive.reject_external_links_in_builtins
                    && !self.rules.aggressive.external_link_indicator.is_empty()
                    && body.contains(&self.rules.aggressive.external_link_indicator)
                {
                    return (false, "built-in with external link");
                }
                (true, "")
            }
            CleaningMode::Safe => {
                if drop_external && self.re_external.is_match(body) {
                    return (false, "stale external link");
                }
                if drop_hidden
                    && entry.contains(&self.rules.safe.hidden_attribute_indicator)
                    && !self
                        .rules
                        .safe
                        .exempt_hidden_prefixes
                        .iter()
                        .any(|prefix| name.starts_with(prefix))
                {
                    return (false, "hidden legacy name");
                }
                (true, "")
            }
        }
    }
}
