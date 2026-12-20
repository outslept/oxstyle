//! Built-in `stylelint-stylistic` rules.
//!
//! All rules live under the `@stylistic/` namespace. The same rule is also
//! registered under `@stylistic/scss/` and `@stylistic/less/` when a stylesheet
//! uses one of those syntaxes; the configured name is used in diagnostics.

pub(crate) mod aspect_ratio_notation;
pub(crate) mod at_rule_name_case;
pub(crate) mod at_rule_name_newline_after;
pub(crate) mod at_rule_name_space_after;
pub(crate) mod at_rule_semicolon_newline_after;
pub(crate) mod at_rule_semicolon_space_before;
pub(crate) mod block_closing_brace_empty_line_before;
pub(crate) mod block_closing_brace_newline_after;
pub(crate) mod block_closing_brace_newline_before;
pub(crate) mod block_closing_brace_space_after;
pub(crate) mod block_closing_brace_space_before;
pub(crate) mod block_opening_brace_newline_after;
pub(crate) mod block_opening_brace_newline_before;
pub(crate) mod block_opening_brace_space_after;
pub(crate) mod block_opening_brace_space_before;
pub(crate) mod color_hex_case;
pub(crate) mod common;
pub(crate) mod declaration_bang_space_after;
pub(crate) mod declaration_bang_space_before;
pub(crate) mod declaration_block_semicolon_newline_after;
pub(crate) mod declaration_block_semicolon_newline_before;
pub(crate) mod declaration_block_semicolon_space_after;
pub(crate) mod declaration_block_semicolon_space_before;
pub(crate) mod declaration_block_single_line_max_declarations;
pub(crate) mod declaration_block_trailing_semicolon;
pub(crate) mod declaration_colon_newline_after;
pub(crate) mod declaration_colon_space_after;
pub(crate) mod declaration_colon_space_before;
pub(crate) mod function_comma_newline_after;
pub(crate) mod function_comma_newline_before;
pub(crate) mod function_comma_space_after;
pub(crate) mod function_comma_space_before;
pub(crate) mod function_max_empty_lines;
pub(crate) mod function_parentheses_newline_inside;
pub(crate) mod function_parentheses_space_inside;
pub(crate) mod function_whitespace_after;
pub(crate) mod indentation;
pub(crate) mod linebreaks;
pub(crate) mod max_empty_lines;
pub(crate) mod max_line_length;
pub(crate) mod media_feature_colon_space_after;
pub(crate) mod media_feature_colon_space_before;
pub(crate) mod media_feature_name_case;
pub(crate) mod media_feature_parentheses_space_inside;
pub(crate) mod media_feature_range_operator_space_after;
pub(crate) mod media_feature_range_operator_space_before;
pub(crate) mod media_feature_slash_space_after;
pub(crate) mod media_feature_slash_space_before;
pub(crate) mod media_query_list_comma_newline_after;
pub(crate) mod media_query_list_comma_newline_before;
pub(crate) mod media_query_list_comma_space_after;
pub(crate) mod media_query_list_comma_space_before;
pub(crate) mod named_grid_areas_alignment;
pub(crate) mod no_empty_first_line;
pub(crate) mod no_eol_whitespace;
pub(crate) mod no_extra_semicolons;
pub(crate) mod no_missing_end_of_source_newline;
pub(crate) mod no_multiple_whitespaces;
pub(crate) mod number_leading_zero;
pub(crate) mod number_no_trailing_zeros;
pub(crate) mod property_case;
pub(crate) mod selector_attribute_brackets_space_inside;
pub(crate) mod selector_attribute_operator_space_after;
pub(crate) mod selector_attribute_operator_space_before;
pub(crate) mod selector_combinator_space_after;
pub(crate) mod selector_combinator_space_before;
pub(crate) mod selector_descendant_combinator_no_non_space;
pub(crate) mod selector_list_comma_newline_after;
pub(crate) mod selector_list_comma_newline_before;
pub(crate) mod selector_list_comma_space_after;
pub(crate) mod selector_list_comma_space_before;
pub(crate) mod selector_max_empty_lines;
pub(crate) mod selector_pseudo_class_case;
pub(crate) mod selector_pseudo_class_parentheses_space_inside;
pub(crate) mod selector_pseudo_element_case;
pub(crate) mod string_quotes;
pub(crate) mod unicode_bom;
pub(crate) mod unit_case;
pub(crate) mod value_list_comma_newline_after;
pub(crate) mod value_list_comma_newline_before;
pub(crate) mod value_list_comma_space_after;
pub(crate) mod value_list_comma_space_before;
pub(crate) mod value_list_max_empty_lines;
pub(crate) mod value_slash_newline_after;
pub(crate) mod value_slash_newline_before;
pub(crate) mod value_slash_space_after;
pub(crate) mod value_slash_space_before;

/// Canonical rule name and the configured static name for every supported alias.
///
/// Returns `Some((canonical_name, configured_name))` for `@stylistic/<rule>` and its
/// `@stylistic/scss/<rule>` and `@stylistic/less/<rule>` aliases.
#[must_use]
pub(crate) fn resolve_rule_name(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "@stylistic/aspect-ratio-notation" => Some((
            "@stylistic/aspect-ratio-notation",
            "@stylistic/aspect-ratio-notation",
        )),
        "@stylistic/scss/aspect-ratio-notation" => Some((
            "@stylistic/aspect-ratio-notation",
            "@stylistic/scss/aspect-ratio-notation",
        )),
        "@stylistic/less/aspect-ratio-notation" => Some((
            "@stylistic/aspect-ratio-notation",
            "@stylistic/less/aspect-ratio-notation",
        )),
        "@stylistic/at-rule-name-case" => Some((
            "@stylistic/at-rule-name-case",
            "@stylistic/at-rule-name-case",
        )),
        "@stylistic/scss/at-rule-name-case" => Some((
            "@stylistic/at-rule-name-case",
            "@stylistic/scss/at-rule-name-case",
        )),
        "@stylistic/less/at-rule-name-case" => Some((
            "@stylistic/at-rule-name-case",
            "@stylistic/less/at-rule-name-case",
        )),
        "@stylistic/at-rule-name-newline-after" => Some((
            "@stylistic/at-rule-name-newline-after",
            "@stylistic/at-rule-name-newline-after",
        )),
        "@stylistic/scss/at-rule-name-newline-after" => Some((
            "@stylistic/at-rule-name-newline-after",
            "@stylistic/scss/at-rule-name-newline-after",
        )),
        "@stylistic/less/at-rule-name-newline-after" => Some((
            "@stylistic/at-rule-name-newline-after",
            "@stylistic/less/at-rule-name-newline-after",
        )),
        "@stylistic/at-rule-name-space-after" => Some((
            "@stylistic/at-rule-name-space-after",
            "@stylistic/at-rule-name-space-after",
        )),
        "@stylistic/scss/at-rule-name-space-after" => Some((
            "@stylistic/at-rule-name-space-after",
            "@stylistic/scss/at-rule-name-space-after",
        )),
        "@stylistic/less/at-rule-name-space-after" => Some((
            "@stylistic/at-rule-name-space-after",
            "@stylistic/less/at-rule-name-space-after",
        )),
        "@stylistic/at-rule-semicolon-newline-after" => Some((
            "@stylistic/at-rule-semicolon-newline-after",
            "@stylistic/at-rule-semicolon-newline-after",
        )),
        "@stylistic/scss/at-rule-semicolon-newline-after" => Some((
            "@stylistic/at-rule-semicolon-newline-after",
            "@stylistic/scss/at-rule-semicolon-newline-after",
        )),
        "@stylistic/less/at-rule-semicolon-newline-after" => Some((
            "@stylistic/at-rule-semicolon-newline-after",
            "@stylistic/less/at-rule-semicolon-newline-after",
        )),
        "@stylistic/at-rule-semicolon-space-before" => Some((
            "@stylistic/at-rule-semicolon-space-before",
            "@stylistic/at-rule-semicolon-space-before",
        )),
        "@stylistic/scss/at-rule-semicolon-space-before" => Some((
            "@stylistic/at-rule-semicolon-space-before",
            "@stylistic/scss/at-rule-semicolon-space-before",
        )),
        "@stylistic/less/at-rule-semicolon-space-before" => Some((
            "@stylistic/at-rule-semicolon-space-before",
            "@stylistic/less/at-rule-semicolon-space-before",
        )),
        "@stylistic/block-closing-brace-empty-line-before" => Some((
            "@stylistic/block-closing-brace-empty-line-before",
            "@stylistic/block-closing-brace-empty-line-before",
        )),
        "@stylistic/scss/block-closing-brace-empty-line-before" => Some((
            "@stylistic/block-closing-brace-empty-line-before",
            "@stylistic/scss/block-closing-brace-empty-line-before",
        )),
        "@stylistic/less/block-closing-brace-empty-line-before" => Some((
            "@stylistic/block-closing-brace-empty-line-before",
            "@stylistic/less/block-closing-brace-empty-line-before",
        )),
        "@stylistic/block-closing-brace-newline-after" => Some((
            "@stylistic/block-closing-brace-newline-after",
            "@stylistic/block-closing-brace-newline-after",
        )),
        "@stylistic/scss/block-closing-brace-newline-after" => Some((
            "@stylistic/block-closing-brace-newline-after",
            "@stylistic/scss/block-closing-brace-newline-after",
        )),
        "@stylistic/less/block-closing-brace-newline-after" => Some((
            "@stylistic/block-closing-brace-newline-after",
            "@stylistic/less/block-closing-brace-newline-after",
        )),
        "@stylistic/block-closing-brace-newline-before" => Some((
            "@stylistic/block-closing-brace-newline-before",
            "@stylistic/block-closing-brace-newline-before",
        )),
        "@stylistic/scss/block-closing-brace-newline-before" => Some((
            "@stylistic/block-closing-brace-newline-before",
            "@stylistic/scss/block-closing-brace-newline-before",
        )),
        "@stylistic/less/block-closing-brace-newline-before" => Some((
            "@stylistic/block-closing-brace-newline-before",
            "@stylistic/less/block-closing-brace-newline-before",
        )),
        "@stylistic/block-closing-brace-space-after" => Some((
            "@stylistic/block-closing-brace-space-after",
            "@stylistic/block-closing-brace-space-after",
        )),
        "@stylistic/scss/block-closing-brace-space-after" => Some((
            "@stylistic/block-closing-brace-space-after",
            "@stylistic/scss/block-closing-brace-space-after",
        )),
        "@stylistic/less/block-closing-brace-space-after" => Some((
            "@stylistic/block-closing-brace-space-after",
            "@stylistic/less/block-closing-brace-space-after",
        )),
        "@stylistic/block-closing-brace-space-before" => Some((
            "@stylistic/block-closing-brace-space-before",
            "@stylistic/block-closing-brace-space-before",
        )),
        "@stylistic/scss/block-closing-brace-space-before" => Some((
            "@stylistic/block-closing-brace-space-before",
            "@stylistic/scss/block-closing-brace-space-before",
        )),
        "@stylistic/less/block-closing-brace-space-before" => Some((
            "@stylistic/block-closing-brace-space-before",
            "@stylistic/less/block-closing-brace-space-before",
        )),
        "@stylistic/block-opening-brace-newline-after" => Some((
            "@stylistic/block-opening-brace-newline-after",
            "@stylistic/block-opening-brace-newline-after",
        )),
        "@stylistic/scss/block-opening-brace-newline-after" => Some((
            "@stylistic/block-opening-brace-newline-after",
            "@stylistic/scss/block-opening-brace-newline-after",
        )),
        "@stylistic/less/block-opening-brace-newline-after" => Some((
            "@stylistic/block-opening-brace-newline-after",
            "@stylistic/less/block-opening-brace-newline-after",
        )),
        "@stylistic/block-opening-brace-newline-before" => Some((
            "@stylistic/block-opening-brace-newline-before",
            "@stylistic/block-opening-brace-newline-before",
        )),
        "@stylistic/scss/block-opening-brace-newline-before" => Some((
            "@stylistic/block-opening-brace-newline-before",
            "@stylistic/scss/block-opening-brace-newline-before",
        )),
        "@stylistic/less/block-opening-brace-newline-before" => Some((
            "@stylistic/block-opening-brace-newline-before",
            "@stylistic/less/block-opening-brace-newline-before",
        )),
        "@stylistic/block-opening-brace-space-after" => Some((
            "@stylistic/block-opening-brace-space-after",
            "@stylistic/block-opening-brace-space-after",
        )),
        "@stylistic/scss/block-opening-brace-space-after" => Some((
            "@stylistic/block-opening-brace-space-after",
            "@stylistic/scss/block-opening-brace-space-after",
        )),
        "@stylistic/less/block-opening-brace-space-after" => Some((
            "@stylistic/block-opening-brace-space-after",
            "@stylistic/less/block-opening-brace-space-after",
        )),
        "@stylistic/block-opening-brace-space-before" => Some((
            "@stylistic/block-opening-brace-space-before",
            "@stylistic/block-opening-brace-space-before",
        )),
        "@stylistic/scss/block-opening-brace-space-before" => Some((
            "@stylistic/block-opening-brace-space-before",
            "@stylistic/scss/block-opening-brace-space-before",
        )),
        "@stylistic/less/block-opening-brace-space-before" => Some((
            "@stylistic/block-opening-brace-space-before",
            "@stylistic/less/block-opening-brace-space-before",
        )),
        "@stylistic/color-hex-case" => {
            Some(("@stylistic/color-hex-case", "@stylistic/color-hex-case"))
        }
        "@stylistic/scss/color-hex-case" => Some((
            "@stylistic/color-hex-case",
            "@stylistic/scss/color-hex-case",
        )),
        "@stylistic/less/color-hex-case" => Some((
            "@stylistic/color-hex-case",
            "@stylistic/less/color-hex-case",
        )),
        "@stylistic/declaration-bang-space-after" => Some((
            "@stylistic/declaration-bang-space-after",
            "@stylistic/declaration-bang-space-after",
        )),
        "@stylistic/scss/declaration-bang-space-after" => Some((
            "@stylistic/declaration-bang-space-after",
            "@stylistic/scss/declaration-bang-space-after",
        )),
        "@stylistic/less/declaration-bang-space-after" => Some((
            "@stylistic/declaration-bang-space-after",
            "@stylistic/less/declaration-bang-space-after",
        )),
        "@stylistic/declaration-bang-space-before" => Some((
            "@stylistic/declaration-bang-space-before",
            "@stylistic/declaration-bang-space-before",
        )),
        "@stylistic/scss/declaration-bang-space-before" => Some((
            "@stylistic/declaration-bang-space-before",
            "@stylistic/scss/declaration-bang-space-before",
        )),
        "@stylistic/less/declaration-bang-space-before" => Some((
            "@stylistic/declaration-bang-space-before",
            "@stylistic/less/declaration-bang-space-before",
        )),
        "@stylistic/declaration-block-semicolon-newline-after" => Some((
            "@stylistic/declaration-block-semicolon-newline-after",
            "@stylistic/declaration-block-semicolon-newline-after",
        )),
        "@stylistic/scss/declaration-block-semicolon-newline-after" => Some((
            "@stylistic/declaration-block-semicolon-newline-after",
            "@stylistic/scss/declaration-block-semicolon-newline-after",
        )),
        "@stylistic/less/declaration-block-semicolon-newline-after" => Some((
            "@stylistic/declaration-block-semicolon-newline-after",
            "@stylistic/less/declaration-block-semicolon-newline-after",
        )),
        "@stylistic/declaration-block-semicolon-newline-before" => Some((
            "@stylistic/declaration-block-semicolon-newline-before",
            "@stylistic/declaration-block-semicolon-newline-before",
        )),
        "@stylistic/scss/declaration-block-semicolon-newline-before" => Some((
            "@stylistic/declaration-block-semicolon-newline-before",
            "@stylistic/scss/declaration-block-semicolon-newline-before",
        )),
        "@stylistic/less/declaration-block-semicolon-newline-before" => Some((
            "@stylistic/declaration-block-semicolon-newline-before",
            "@stylistic/less/declaration-block-semicolon-newline-before",
        )),
        "@stylistic/declaration-block-semicolon-space-after" => Some((
            "@stylistic/declaration-block-semicolon-space-after",
            "@stylistic/declaration-block-semicolon-space-after",
        )),
        "@stylistic/scss/declaration-block-semicolon-space-after" => Some((
            "@stylistic/declaration-block-semicolon-space-after",
            "@stylistic/scss/declaration-block-semicolon-space-after",
        )),
        "@stylistic/less/declaration-block-semicolon-space-after" => Some((
            "@stylistic/declaration-block-semicolon-space-after",
            "@stylistic/less/declaration-block-semicolon-space-after",
        )),
        "@stylistic/declaration-block-semicolon-space-before" => Some((
            "@stylistic/declaration-block-semicolon-space-before",
            "@stylistic/declaration-block-semicolon-space-before",
        )),
        "@stylistic/scss/declaration-block-semicolon-space-before" => Some((
            "@stylistic/declaration-block-semicolon-space-before",
            "@stylistic/scss/declaration-block-semicolon-space-before",
        )),
        "@stylistic/less/declaration-block-semicolon-space-before" => Some((
            "@stylistic/declaration-block-semicolon-space-before",
            "@stylistic/less/declaration-block-semicolon-space-before",
        )),
        "@stylistic/declaration-block-single-line-max-declarations" => Some((
            "@stylistic/declaration-block-single-line-max-declarations",
            "@stylistic/declaration-block-single-line-max-declarations",
        )),
        "@stylistic/scss/declaration-block-single-line-max-declarations" => Some((
            "@stylistic/declaration-block-single-line-max-declarations",
            "@stylistic/scss/declaration-block-single-line-max-declarations",
        )),
        "@stylistic/less/declaration-block-single-line-max-declarations" => Some((
            "@stylistic/declaration-block-single-line-max-declarations",
            "@stylistic/less/declaration-block-single-line-max-declarations",
        )),
        "@stylistic/declaration-block-trailing-semicolon" => Some((
            "@stylistic/declaration-block-trailing-semicolon",
            "@stylistic/declaration-block-trailing-semicolon",
        )),
        "@stylistic/scss/declaration-block-trailing-semicolon" => Some((
            "@stylistic/declaration-block-trailing-semicolon",
            "@stylistic/scss/declaration-block-trailing-semicolon",
        )),
        "@stylistic/less/declaration-block-trailing-semicolon" => Some((
            "@stylistic/declaration-block-trailing-semicolon",
            "@stylistic/less/declaration-block-trailing-semicolon",
        )),
        "@stylistic/declaration-colon-newline-after" => Some((
            "@stylistic/declaration-colon-newline-after",
            "@stylistic/declaration-colon-newline-after",
        )),
        "@stylistic/scss/declaration-colon-newline-after" => Some((
            "@stylistic/declaration-colon-newline-after",
            "@stylistic/scss/declaration-colon-newline-after",
        )),
        "@stylistic/less/declaration-colon-newline-after" => Some((
            "@stylistic/declaration-colon-newline-after",
            "@stylistic/less/declaration-colon-newline-after",
        )),
        "@stylistic/declaration-colon-space-after" => Some((
            "@stylistic/declaration-colon-space-after",
            "@stylistic/declaration-colon-space-after",
        )),
        "@stylistic/scss/declaration-colon-space-after" => Some((
            "@stylistic/declaration-colon-space-after",
            "@stylistic/scss/declaration-colon-space-after",
        )),
        "@stylistic/less/declaration-colon-space-after" => Some((
            "@stylistic/declaration-colon-space-after",
            "@stylistic/less/declaration-colon-space-after",
        )),
        "@stylistic/declaration-colon-space-before" => Some((
            "@stylistic/declaration-colon-space-before",
            "@stylistic/declaration-colon-space-before",
        )),
        "@stylistic/scss/declaration-colon-space-before" => Some((
            "@stylistic/declaration-colon-space-before",
            "@stylistic/scss/declaration-colon-space-before",
        )),
        "@stylistic/less/declaration-colon-space-before" => Some((
            "@stylistic/declaration-colon-space-before",
            "@stylistic/less/declaration-colon-space-before",
        )),
        "@stylistic/function-comma-newline-after" => Some((
            "@stylistic/function-comma-newline-after",
            "@stylistic/function-comma-newline-after",
        )),
        "@stylistic/scss/function-comma-newline-after" => Some((
            "@stylistic/function-comma-newline-after",
            "@stylistic/scss/function-comma-newline-after",
        )),
        "@stylistic/less/function-comma-newline-after" => Some((
            "@stylistic/function-comma-newline-after",
            "@stylistic/less/function-comma-newline-after",
        )),
        "@stylistic/function-comma-newline-before" => Some((
            "@stylistic/function-comma-newline-before",
            "@stylistic/function-comma-newline-before",
        )),
        "@stylistic/scss/function-comma-newline-before" => Some((
            "@stylistic/function-comma-newline-before",
            "@stylistic/scss/function-comma-newline-before",
        )),
        "@stylistic/less/function-comma-newline-before" => Some((
            "@stylistic/function-comma-newline-before",
            "@stylistic/less/function-comma-newline-before",
        )),
        "@stylistic/function-comma-space-after" => Some((
            "@stylistic/function-comma-space-after",
            "@stylistic/function-comma-space-after",
        )),
        "@stylistic/scss/function-comma-space-after" => Some((
            "@stylistic/function-comma-space-after",
            "@stylistic/scss/function-comma-space-after",
        )),
        "@stylistic/less/function-comma-space-after" => Some((
            "@stylistic/function-comma-space-after",
            "@stylistic/less/function-comma-space-after",
        )),
        "@stylistic/function-comma-space-before" => Some((
            "@stylistic/function-comma-space-before",
            "@stylistic/function-comma-space-before",
        )),
        "@stylistic/scss/function-comma-space-before" => Some((
            "@stylistic/function-comma-space-before",
            "@stylistic/scss/function-comma-space-before",
        )),
        "@stylistic/less/function-comma-space-before" => Some((
            "@stylistic/function-comma-space-before",
            "@stylistic/less/function-comma-space-before",
        )),
        "@stylistic/function-max-empty-lines" => Some((
            "@stylistic/function-max-empty-lines",
            "@stylistic/function-max-empty-lines",
        )),
        "@stylistic/scss/function-max-empty-lines" => Some((
            "@stylistic/function-max-empty-lines",
            "@stylistic/scss/function-max-empty-lines",
        )),
        "@stylistic/less/function-max-empty-lines" => Some((
            "@stylistic/function-max-empty-lines",
            "@stylistic/less/function-max-empty-lines",
        )),
        "@stylistic/function-parentheses-newline-inside" => Some((
            "@stylistic/function-parentheses-newline-inside",
            "@stylistic/function-parentheses-newline-inside",
        )),
        "@stylistic/scss/function-parentheses-newline-inside" => Some((
            "@stylistic/function-parentheses-newline-inside",
            "@stylistic/scss/function-parentheses-newline-inside",
        )),
        "@stylistic/less/function-parentheses-newline-inside" => Some((
            "@stylistic/function-parentheses-newline-inside",
            "@stylistic/less/function-parentheses-newline-inside",
        )),
        "@stylistic/function-parentheses-space-inside" => Some((
            "@stylistic/function-parentheses-space-inside",
            "@stylistic/function-parentheses-space-inside",
        )),
        "@stylistic/scss/function-parentheses-space-inside" => Some((
            "@stylistic/function-parentheses-space-inside",
            "@stylistic/scss/function-parentheses-space-inside",
        )),
        "@stylistic/less/function-parentheses-space-inside" => Some((
            "@stylistic/function-parentheses-space-inside",
            "@stylistic/less/function-parentheses-space-inside",
        )),
        "@stylistic/function-whitespace-after" => Some((
            "@stylistic/function-whitespace-after",
            "@stylistic/function-whitespace-after",
        )),
        "@stylistic/scss/function-whitespace-after" => Some((
            "@stylistic/function-whitespace-after",
            "@stylistic/scss/function-whitespace-after",
        )),
        "@stylistic/less/function-whitespace-after" => Some((
            "@stylistic/function-whitespace-after",
            "@stylistic/less/function-whitespace-after",
        )),
        "@stylistic/indentation" => Some(("@stylistic/indentation", "@stylistic/indentation")),
        "@stylistic/scss/indentation" => {
            Some(("@stylistic/indentation", "@stylistic/scss/indentation"))
        }
        "@stylistic/less/indentation" => {
            Some(("@stylistic/indentation", "@stylistic/less/indentation"))
        }
        "@stylistic/linebreaks" => Some(("@stylistic/linebreaks", "@stylistic/linebreaks")),
        "@stylistic/scss/linebreaks" => {
            Some(("@stylistic/linebreaks", "@stylistic/scss/linebreaks"))
        }
        "@stylistic/less/linebreaks" => {
            Some(("@stylistic/linebreaks", "@stylistic/less/linebreaks"))
        }
        "@stylistic/max-empty-lines" => {
            Some(("@stylistic/max-empty-lines", "@stylistic/max-empty-lines"))
        }
        "@stylistic/scss/max-empty-lines" => Some((
            "@stylistic/max-empty-lines",
            "@stylistic/scss/max-empty-lines",
        )),
        "@stylistic/less/max-empty-lines" => Some((
            "@stylistic/max-empty-lines",
            "@stylistic/less/max-empty-lines",
        )),
        "@stylistic/max-line-length" => {
            Some(("@stylistic/max-line-length", "@stylistic/max-line-length"))
        }
        "@stylistic/scss/max-line-length" => Some((
            "@stylistic/max-line-length",
            "@stylistic/scss/max-line-length",
        )),
        "@stylistic/less/max-line-length" => Some((
            "@stylistic/max-line-length",
            "@stylistic/less/max-line-length",
        )),
        "@stylistic/media-feature-colon-space-after" => Some((
            "@stylistic/media-feature-colon-space-after",
            "@stylistic/media-feature-colon-space-after",
        )),
        "@stylistic/scss/media-feature-colon-space-after" => Some((
            "@stylistic/media-feature-colon-space-after",
            "@stylistic/scss/media-feature-colon-space-after",
        )),
        "@stylistic/less/media-feature-colon-space-after" => Some((
            "@stylistic/media-feature-colon-space-after",
            "@stylistic/less/media-feature-colon-space-after",
        )),
        "@stylistic/media-feature-colon-space-before" => Some((
            "@stylistic/media-feature-colon-space-before",
            "@stylistic/media-feature-colon-space-before",
        )),
        "@stylistic/scss/media-feature-colon-space-before" => Some((
            "@stylistic/media-feature-colon-space-before",
            "@stylistic/scss/media-feature-colon-space-before",
        )),
        "@stylistic/less/media-feature-colon-space-before" => Some((
            "@stylistic/media-feature-colon-space-before",
            "@stylistic/less/media-feature-colon-space-before",
        )),
        "@stylistic/media-feature-name-case" => Some((
            "@stylistic/media-feature-name-case",
            "@stylistic/media-feature-name-case",
        )),
        "@stylistic/scss/media-feature-name-case" => Some((
            "@stylistic/media-feature-name-case",
            "@stylistic/scss/media-feature-name-case",
        )),
        "@stylistic/less/media-feature-name-case" => Some((
            "@stylistic/media-feature-name-case",
            "@stylistic/less/media-feature-name-case",
        )),
        "@stylistic/media-feature-parentheses-space-inside" => Some((
            "@stylistic/media-feature-parentheses-space-inside",
            "@stylistic/media-feature-parentheses-space-inside",
        )),
        "@stylistic/scss/media-feature-parentheses-space-inside" => Some((
            "@stylistic/media-feature-parentheses-space-inside",
            "@stylistic/scss/media-feature-parentheses-space-inside",
        )),
        "@stylistic/less/media-feature-parentheses-space-inside" => Some((
            "@stylistic/media-feature-parentheses-space-inside",
            "@stylistic/less/media-feature-parentheses-space-inside",
        )),
        "@stylistic/media-feature-range-operator-space-after" => Some((
            "@stylistic/media-feature-range-operator-space-after",
            "@stylistic/media-feature-range-operator-space-after",
        )),
        "@stylistic/scss/media-feature-range-operator-space-after" => Some((
            "@stylistic/media-feature-range-operator-space-after",
            "@stylistic/scss/media-feature-range-operator-space-after",
        )),
        "@stylistic/less/media-feature-range-operator-space-after" => Some((
            "@stylistic/media-feature-range-operator-space-after",
            "@stylistic/less/media-feature-range-operator-space-after",
        )),
        "@stylistic/media-feature-range-operator-space-before" => Some((
            "@stylistic/media-feature-range-operator-space-before",
            "@stylistic/media-feature-range-operator-space-before",
        )),
        "@stylistic/scss/media-feature-range-operator-space-before" => Some((
            "@stylistic/media-feature-range-operator-space-before",
            "@stylistic/scss/media-feature-range-operator-space-before",
        )),
        "@stylistic/less/media-feature-range-operator-space-before" => Some((
            "@stylistic/media-feature-range-operator-space-before",
            "@stylistic/less/media-feature-range-operator-space-before",
        )),
        "@stylistic/media-feature-slash-space-after" => Some((
            "@stylistic/media-feature-slash-space-after",
            "@stylistic/media-feature-slash-space-after",
        )),
        "@stylistic/scss/media-feature-slash-space-after" => Some((
            "@stylistic/media-feature-slash-space-after",
            "@stylistic/scss/media-feature-slash-space-after",
        )),
        "@stylistic/less/media-feature-slash-space-after" => Some((
            "@stylistic/media-feature-slash-space-after",
            "@stylistic/less/media-feature-slash-space-after",
        )),
        "@stylistic/media-feature-slash-space-before" => Some((
            "@stylistic/media-feature-slash-space-before",
            "@stylistic/media-feature-slash-space-before",
        )),
        "@stylistic/scss/media-feature-slash-space-before" => Some((
            "@stylistic/media-feature-slash-space-before",
            "@stylistic/scss/media-feature-slash-space-before",
        )),
        "@stylistic/less/media-feature-slash-space-before" => Some((
            "@stylistic/media-feature-slash-space-before",
            "@stylistic/less/media-feature-slash-space-before",
        )),
        "@stylistic/media-query-list-comma-newline-after" => Some((
            "@stylistic/media-query-list-comma-newline-after",
            "@stylistic/media-query-list-comma-newline-after",
        )),
        "@stylistic/scss/media-query-list-comma-newline-after" => Some((
            "@stylistic/media-query-list-comma-newline-after",
            "@stylistic/scss/media-query-list-comma-newline-after",
        )),
        "@stylistic/less/media-query-list-comma-newline-after" => Some((
            "@stylistic/media-query-list-comma-newline-after",
            "@stylistic/less/media-query-list-comma-newline-after",
        )),
        "@stylistic/media-query-list-comma-newline-before" => Some((
            "@stylistic/media-query-list-comma-newline-before",
            "@stylistic/media-query-list-comma-newline-before",
        )),
        "@stylistic/scss/media-query-list-comma-newline-before" => Some((
            "@stylistic/media-query-list-comma-newline-before",
            "@stylistic/scss/media-query-list-comma-newline-before",
        )),
        "@stylistic/less/media-query-list-comma-newline-before" => Some((
            "@stylistic/media-query-list-comma-newline-before",
            "@stylistic/less/media-query-list-comma-newline-before",
        )),
        "@stylistic/media-query-list-comma-space-after" => Some((
            "@stylistic/media-query-list-comma-space-after",
            "@stylistic/media-query-list-comma-space-after",
        )),
        "@stylistic/scss/media-query-list-comma-space-after" => Some((
            "@stylistic/media-query-list-comma-space-after",
            "@stylistic/scss/media-query-list-comma-space-after",
        )),
        "@stylistic/less/media-query-list-comma-space-after" => Some((
            "@stylistic/media-query-list-comma-space-after",
            "@stylistic/less/media-query-list-comma-space-after",
        )),
        "@stylistic/media-query-list-comma-space-before" => Some((
            "@stylistic/media-query-list-comma-space-before",
            "@stylistic/media-query-list-comma-space-before",
        )),
        "@stylistic/scss/media-query-list-comma-space-before" => Some((
            "@stylistic/media-query-list-comma-space-before",
            "@stylistic/scss/media-query-list-comma-space-before",
        )),
        "@stylistic/less/media-query-list-comma-space-before" => Some((
            "@stylistic/media-query-list-comma-space-before",
            "@stylistic/less/media-query-list-comma-space-before",
        )),
        "@stylistic/named-grid-areas-alignment" => Some((
            "@stylistic/named-grid-areas-alignment",
            "@stylistic/named-grid-areas-alignment",
        )),
        "@stylistic/scss/named-grid-areas-alignment" => Some((
            "@stylistic/named-grid-areas-alignment",
            "@stylistic/scss/named-grid-areas-alignment",
        )),
        "@stylistic/less/named-grid-areas-alignment" => Some((
            "@stylistic/named-grid-areas-alignment",
            "@stylistic/less/named-grid-areas-alignment",
        )),
        "@stylistic/no-empty-first-line" => Some((
            "@stylistic/no-empty-first-line",
            "@stylistic/no-empty-first-line",
        )),
        "@stylistic/scss/no-empty-first-line" => Some((
            "@stylistic/no-empty-first-line",
            "@stylistic/scss/no-empty-first-line",
        )),
        "@stylistic/less/no-empty-first-line" => Some((
            "@stylistic/no-empty-first-line",
            "@stylistic/less/no-empty-first-line",
        )),
        "@stylistic/no-eol-whitespace" => Some((
            "@stylistic/no-eol-whitespace",
            "@stylistic/no-eol-whitespace",
        )),
        "@stylistic/scss/no-eol-whitespace" => Some((
            "@stylistic/no-eol-whitespace",
            "@stylistic/scss/no-eol-whitespace",
        )),
        "@stylistic/less/no-eol-whitespace" => Some((
            "@stylistic/no-eol-whitespace",
            "@stylistic/less/no-eol-whitespace",
        )),
        "@stylistic/no-extra-semicolons" => Some((
            "@stylistic/no-extra-semicolons",
            "@stylistic/no-extra-semicolons",
        )),
        "@stylistic/scss/no-extra-semicolons" => Some((
            "@stylistic/no-extra-semicolons",
            "@stylistic/scss/no-extra-semicolons",
        )),
        "@stylistic/less/no-extra-semicolons" => Some((
            "@stylistic/no-extra-semicolons",
            "@stylistic/less/no-extra-semicolons",
        )),
        "@stylistic/no-missing-end-of-source-newline" => Some((
            "@stylistic/no-missing-end-of-source-newline",
            "@stylistic/no-missing-end-of-source-newline",
        )),
        "@stylistic/scss/no-missing-end-of-source-newline" => Some((
            "@stylistic/no-missing-end-of-source-newline",
            "@stylistic/scss/no-missing-end-of-source-newline",
        )),
        "@stylistic/less/no-missing-end-of-source-newline" => Some((
            "@stylistic/no-missing-end-of-source-newline",
            "@stylistic/less/no-missing-end-of-source-newline",
        )),
        "@stylistic/no-multiple-whitespaces" => Some((
            "@stylistic/no-multiple-whitespaces",
            "@stylistic/no-multiple-whitespaces",
        )),
        "@stylistic/scss/no-multiple-whitespaces" => Some((
            "@stylistic/no-multiple-whitespaces",
            "@stylistic/scss/no-multiple-whitespaces",
        )),
        "@stylistic/less/no-multiple-whitespaces" => Some((
            "@stylistic/no-multiple-whitespaces",
            "@stylistic/less/no-multiple-whitespaces",
        )),
        "@stylistic/number-leading-zero" => Some((
            "@stylistic/number-leading-zero",
            "@stylistic/number-leading-zero",
        )),
        "@stylistic/scss/number-leading-zero" => Some((
            "@stylistic/number-leading-zero",
            "@stylistic/scss/number-leading-zero",
        )),
        "@stylistic/less/number-leading-zero" => Some((
            "@stylistic/number-leading-zero",
            "@stylistic/less/number-leading-zero",
        )),
        "@stylistic/number-no-trailing-zeros" => Some((
            "@stylistic/number-no-trailing-zeros",
            "@stylistic/number-no-trailing-zeros",
        )),
        "@stylistic/scss/number-no-trailing-zeros" => Some((
            "@stylistic/number-no-trailing-zeros",
            "@stylistic/scss/number-no-trailing-zeros",
        )),
        "@stylistic/less/number-no-trailing-zeros" => Some((
            "@stylistic/number-no-trailing-zeros",
            "@stylistic/less/number-no-trailing-zeros",
        )),
        "@stylistic/property-case" => {
            Some(("@stylistic/property-case", "@stylistic/property-case"))
        }
        "@stylistic/scss/property-case" => {
            Some(("@stylistic/property-case", "@stylistic/scss/property-case"))
        }
        "@stylistic/less/property-case" => {
            Some(("@stylistic/property-case", "@stylistic/less/property-case"))
        }
        "@stylistic/selector-attribute-brackets-space-inside" => Some((
            "@stylistic/selector-attribute-brackets-space-inside",
            "@stylistic/selector-attribute-brackets-space-inside",
        )),
        "@stylistic/scss/selector-attribute-brackets-space-inside" => Some((
            "@stylistic/selector-attribute-brackets-space-inside",
            "@stylistic/scss/selector-attribute-brackets-space-inside",
        )),
        "@stylistic/less/selector-attribute-brackets-space-inside" => Some((
            "@stylistic/selector-attribute-brackets-space-inside",
            "@stylistic/less/selector-attribute-brackets-space-inside",
        )),
        "@stylistic/selector-attribute-operator-space-after" => Some((
            "@stylistic/selector-attribute-operator-space-after",
            "@stylistic/selector-attribute-operator-space-after",
        )),
        "@stylistic/scss/selector-attribute-operator-space-after" => Some((
            "@stylistic/selector-attribute-operator-space-after",
            "@stylistic/scss/selector-attribute-operator-space-after",
        )),
        "@stylistic/less/selector-attribute-operator-space-after" => Some((
            "@stylistic/selector-attribute-operator-space-after",
            "@stylistic/less/selector-attribute-operator-space-after",
        )),
        "@stylistic/selector-attribute-operator-space-before" => Some((
            "@stylistic/selector-attribute-operator-space-before",
            "@stylistic/selector-attribute-operator-space-before",
        )),
        "@stylistic/scss/selector-attribute-operator-space-before" => Some((
            "@stylistic/selector-attribute-operator-space-before",
            "@stylistic/scss/selector-attribute-operator-space-before",
        )),
        "@stylistic/less/selector-attribute-operator-space-before" => Some((
            "@stylistic/selector-attribute-operator-space-before",
            "@stylistic/less/selector-attribute-operator-space-before",
        )),
        "@stylistic/selector-combinator-space-after" => Some((
            "@stylistic/selector-combinator-space-after",
            "@stylistic/selector-combinator-space-after",
        )),
        "@stylistic/scss/selector-combinator-space-after" => Some((
            "@stylistic/selector-combinator-space-after",
            "@stylistic/scss/selector-combinator-space-after",
        )),
        "@stylistic/less/selector-combinator-space-after" => Some((
            "@stylistic/selector-combinator-space-after",
            "@stylistic/less/selector-combinator-space-after",
        )),
        "@stylistic/selector-combinator-space-before" => Some((
            "@stylistic/selector-combinator-space-before",
            "@stylistic/selector-combinator-space-before",
        )),
        "@stylistic/scss/selector-combinator-space-before" => Some((
            "@stylistic/selector-combinator-space-before",
            "@stylistic/scss/selector-combinator-space-before",
        )),
        "@stylistic/less/selector-combinator-space-before" => Some((
            "@stylistic/selector-combinator-space-before",
            "@stylistic/less/selector-combinator-space-before",
        )),
        "@stylistic/selector-descendant-combinator-no-non-space" => Some((
            "@stylistic/selector-descendant-combinator-no-non-space",
            "@stylistic/selector-descendant-combinator-no-non-space",
        )),
        "@stylistic/scss/selector-descendant-combinator-no-non-space" => Some((
            "@stylistic/selector-descendant-combinator-no-non-space",
            "@stylistic/scss/selector-descendant-combinator-no-non-space",
        )),
        "@stylistic/less/selector-descendant-combinator-no-non-space" => Some((
            "@stylistic/selector-descendant-combinator-no-non-space",
            "@stylistic/less/selector-descendant-combinator-no-non-space",
        )),
        "@stylistic/selector-list-comma-newline-after" => Some((
            "@stylistic/selector-list-comma-newline-after",
            "@stylistic/selector-list-comma-newline-after",
        )),
        "@stylistic/scss/selector-list-comma-newline-after" => Some((
            "@stylistic/selector-list-comma-newline-after",
            "@stylistic/scss/selector-list-comma-newline-after",
        )),
        "@stylistic/less/selector-list-comma-newline-after" => Some((
            "@stylistic/selector-list-comma-newline-after",
            "@stylistic/less/selector-list-comma-newline-after",
        )),
        "@stylistic/selector-list-comma-newline-before" => Some((
            "@stylistic/selector-list-comma-newline-before",
            "@stylistic/selector-list-comma-newline-before",
        )),
        "@stylistic/scss/selector-list-comma-newline-before" => Some((
            "@stylistic/selector-list-comma-newline-before",
            "@stylistic/scss/selector-list-comma-newline-before",
        )),
        "@stylistic/less/selector-list-comma-newline-before" => Some((
            "@stylistic/selector-list-comma-newline-before",
            "@stylistic/less/selector-list-comma-newline-before",
        )),
        "@stylistic/selector-list-comma-space-after" => Some((
            "@stylistic/selector-list-comma-space-after",
            "@stylistic/selector-list-comma-space-after",
        )),
        "@stylistic/scss/selector-list-comma-space-after" => Some((
            "@stylistic/selector-list-comma-space-after",
            "@stylistic/scss/selector-list-comma-space-after",
        )),
        "@stylistic/less/selector-list-comma-space-after" => Some((
            "@stylistic/selector-list-comma-space-after",
            "@stylistic/less/selector-list-comma-space-after",
        )),
        "@stylistic/selector-list-comma-space-before" => Some((
            "@stylistic/selector-list-comma-space-before",
            "@stylistic/selector-list-comma-space-before",
        )),
        "@stylistic/scss/selector-list-comma-space-before" => Some((
            "@stylistic/selector-list-comma-space-before",
            "@stylistic/scss/selector-list-comma-space-before",
        )),
        "@stylistic/less/selector-list-comma-space-before" => Some((
            "@stylistic/selector-list-comma-space-before",
            "@stylistic/less/selector-list-comma-space-before",
        )),
        "@stylistic/selector-max-empty-lines" => Some((
            "@stylistic/selector-max-empty-lines",
            "@stylistic/selector-max-empty-lines",
        )),
        "@stylistic/scss/selector-max-empty-lines" => Some((
            "@stylistic/selector-max-empty-lines",
            "@stylistic/scss/selector-max-empty-lines",
        )),
        "@stylistic/less/selector-max-empty-lines" => Some((
            "@stylistic/selector-max-empty-lines",
            "@stylistic/less/selector-max-empty-lines",
        )),
        "@stylistic/selector-pseudo-class-case" => Some((
            "@stylistic/selector-pseudo-class-case",
            "@stylistic/selector-pseudo-class-case",
        )),
        "@stylistic/scss/selector-pseudo-class-case" => Some((
            "@stylistic/selector-pseudo-class-case",
            "@stylistic/scss/selector-pseudo-class-case",
        )),
        "@stylistic/less/selector-pseudo-class-case" => Some((
            "@stylistic/selector-pseudo-class-case",
            "@stylistic/less/selector-pseudo-class-case",
        )),
        "@stylistic/selector-pseudo-class-parentheses-space-inside" => Some((
            "@stylistic/selector-pseudo-class-parentheses-space-inside",
            "@stylistic/selector-pseudo-class-parentheses-space-inside",
        )),
        "@stylistic/scss/selector-pseudo-class-parentheses-space-inside" => Some((
            "@stylistic/selector-pseudo-class-parentheses-space-inside",
            "@stylistic/scss/selector-pseudo-class-parentheses-space-inside",
        )),
        "@stylistic/less/selector-pseudo-class-parentheses-space-inside" => Some((
            "@stylistic/selector-pseudo-class-parentheses-space-inside",
            "@stylistic/less/selector-pseudo-class-parentheses-space-inside",
        )),
        "@stylistic/selector-pseudo-element-case" => Some((
            "@stylistic/selector-pseudo-element-case",
            "@stylistic/selector-pseudo-element-case",
        )),
        "@stylistic/scss/selector-pseudo-element-case" => Some((
            "@stylistic/selector-pseudo-element-case",
            "@stylistic/scss/selector-pseudo-element-case",
        )),
        "@stylistic/less/selector-pseudo-element-case" => Some((
            "@stylistic/selector-pseudo-element-case",
            "@stylistic/less/selector-pseudo-element-case",
        )),
        "@stylistic/string-quotes" => {
            Some(("@stylistic/string-quotes", "@stylistic/string-quotes"))
        }
        "@stylistic/scss/string-quotes" => {
            Some(("@stylistic/string-quotes", "@stylistic/scss/string-quotes"))
        }
        "@stylistic/less/string-quotes" => {
            Some(("@stylistic/string-quotes", "@stylistic/less/string-quotes"))
        }
        "@stylistic/unicode-bom" => Some(("@stylistic/unicode-bom", "@stylistic/unicode-bom")),
        "@stylistic/scss/unicode-bom" => {
            Some(("@stylistic/unicode-bom", "@stylistic/scss/unicode-bom"))
        }
        "@stylistic/less/unicode-bom" => {
            Some(("@stylistic/unicode-bom", "@stylistic/less/unicode-bom"))
        }
        "@stylistic/unit-case" => Some(("@stylistic/unit-case", "@stylistic/unit-case")),
        "@stylistic/scss/unit-case" => Some(("@stylistic/unit-case", "@stylistic/scss/unit-case")),
        "@stylistic/less/unit-case" => Some(("@stylistic/unit-case", "@stylistic/less/unit-case")),
        "@stylistic/value-list-comma-newline-after" => Some((
            "@stylistic/value-list-comma-newline-after",
            "@stylistic/value-list-comma-newline-after",
        )),
        "@stylistic/scss/value-list-comma-newline-after" => Some((
            "@stylistic/value-list-comma-newline-after",
            "@stylistic/scss/value-list-comma-newline-after",
        )),
        "@stylistic/less/value-list-comma-newline-after" => Some((
            "@stylistic/value-list-comma-newline-after",
            "@stylistic/less/value-list-comma-newline-after",
        )),
        "@stylistic/value-list-comma-newline-before" => Some((
            "@stylistic/value-list-comma-newline-before",
            "@stylistic/value-list-comma-newline-before",
        )),
        "@stylistic/scss/value-list-comma-newline-before" => Some((
            "@stylistic/value-list-comma-newline-before",
            "@stylistic/scss/value-list-comma-newline-before",
        )),
        "@stylistic/less/value-list-comma-newline-before" => Some((
            "@stylistic/value-list-comma-newline-before",
            "@stylistic/less/value-list-comma-newline-before",
        )),
        "@stylistic/value-list-comma-space-after" => Some((
            "@stylistic/value-list-comma-space-after",
            "@stylistic/value-list-comma-space-after",
        )),
        "@stylistic/scss/value-list-comma-space-after" => Some((
            "@stylistic/value-list-comma-space-after",
            "@stylistic/scss/value-list-comma-space-after",
        )),
        "@stylistic/less/value-list-comma-space-after" => Some((
            "@stylistic/value-list-comma-space-after",
            "@stylistic/less/value-list-comma-space-after",
        )),
        "@stylistic/value-list-comma-space-before" => Some((
            "@stylistic/value-list-comma-space-before",
            "@stylistic/value-list-comma-space-before",
        )),
        "@stylistic/scss/value-list-comma-space-before" => Some((
            "@stylistic/value-list-comma-space-before",
            "@stylistic/scss/value-list-comma-space-before",
        )),
        "@stylistic/less/value-list-comma-space-before" => Some((
            "@stylistic/value-list-comma-space-before",
            "@stylistic/less/value-list-comma-space-before",
        )),
        "@stylistic/value-list-max-empty-lines" => Some((
            "@stylistic/value-list-max-empty-lines",
            "@stylistic/value-list-max-empty-lines",
        )),
        "@stylistic/scss/value-list-max-empty-lines" => Some((
            "@stylistic/value-list-max-empty-lines",
            "@stylistic/scss/value-list-max-empty-lines",
        )),
        "@stylistic/less/value-list-max-empty-lines" => Some((
            "@stylistic/value-list-max-empty-lines",
            "@stylistic/less/value-list-max-empty-lines",
        )),
        "@stylistic/value-slash-newline-after" => Some((
            "@stylistic/value-slash-newline-after",
            "@stylistic/value-slash-newline-after",
        )),
        "@stylistic/scss/value-slash-newline-after" => Some((
            "@stylistic/value-slash-newline-after",
            "@stylistic/scss/value-slash-newline-after",
        )),
        "@stylistic/less/value-slash-newline-after" => Some((
            "@stylistic/value-slash-newline-after",
            "@stylistic/less/value-slash-newline-after",
        )),
        "@stylistic/value-slash-newline-before" => Some((
            "@stylistic/value-slash-newline-before",
            "@stylistic/value-slash-newline-before",
        )),
        "@stylistic/scss/value-slash-newline-before" => Some((
            "@stylistic/value-slash-newline-before",
            "@stylistic/scss/value-slash-newline-before",
        )),
        "@stylistic/less/value-slash-newline-before" => Some((
            "@stylistic/value-slash-newline-before",
            "@stylistic/less/value-slash-newline-before",
        )),
        "@stylistic/value-slash-space-after" => Some((
            "@stylistic/value-slash-space-after",
            "@stylistic/value-slash-space-after",
        )),
        "@stylistic/scss/value-slash-space-after" => Some((
            "@stylistic/value-slash-space-after",
            "@stylistic/scss/value-slash-space-after",
        )),
        "@stylistic/less/value-slash-space-after" => Some((
            "@stylistic/value-slash-space-after",
            "@stylistic/less/value-slash-space-after",
        )),
        "@stylistic/value-slash-space-before" => Some((
            "@stylistic/value-slash-space-before",
            "@stylistic/value-slash-space-before",
        )),
        "@stylistic/scss/value-slash-space-before" => Some((
            "@stylistic/value-slash-space-before",
            "@stylistic/scss/value-slash-space-before",
        )),
        "@stylistic/less/value-slash-space-before" => Some((
            "@stylistic/value-slash-space-before",
            "@stylistic/less/value-slash-space-before",
        )),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::rules::{is_known_rule, rule::RuleEnum};

    #[test]
    fn all_stylelint_stylistic_rules_are_registered() {
        let names = [
            "aspect-ratio-notation",
            "at-rule-name-case",
            "at-rule-name-newline-after",
            "at-rule-name-space-after",
            "at-rule-semicolon-newline-after",
            "at-rule-semicolon-space-before",
            "block-closing-brace-empty-line-before",
            "block-closing-brace-newline-after",
            "block-closing-brace-newline-before",
            "block-closing-brace-space-after",
            "block-closing-brace-space-before",
            "block-opening-brace-newline-after",
            "block-opening-brace-newline-before",
            "block-opening-brace-space-after",
            "block-opening-brace-space-before",
            "color-hex-case",
            "declaration-bang-space-after",
            "declaration-bang-space-before",
            "declaration-block-semicolon-newline-after",
            "declaration-block-semicolon-newline-before",
            "declaration-block-semicolon-space-after",
            "declaration-block-semicolon-space-before",
            "declaration-block-single-line-max-declarations",
            "declaration-block-trailing-semicolon",
            "declaration-colon-newline-after",
            "declaration-colon-space-after",
            "declaration-colon-space-before",
            "function-comma-newline-after",
            "function-comma-newline-before",
            "function-comma-space-after",
            "function-comma-space-before",
            "function-max-empty-lines",
            "function-parentheses-newline-inside",
            "function-parentheses-space-inside",
            "function-whitespace-after",
            "indentation",
            "linebreaks",
            "max-empty-lines",
            "max-line-length",
            "media-feature-colon-space-after",
            "media-feature-colon-space-before",
            "media-feature-name-case",
            "media-feature-parentheses-space-inside",
            "media-feature-range-operator-space-after",
            "media-feature-range-operator-space-before",
            "media-feature-slash-space-after",
            "media-feature-slash-space-before",
            "media-query-list-comma-newline-after",
            "media-query-list-comma-newline-before",
            "media-query-list-comma-space-after",
            "media-query-list-comma-space-before",
            "named-grid-areas-alignment",
            "no-empty-first-line",
            "no-eol-whitespace",
            "no-extra-semicolons",
            "no-missing-end-of-source-newline",
            "no-multiple-whitespaces",
            "number-leading-zero",
            "number-no-trailing-zeros",
            "property-case",
            "selector-attribute-brackets-space-inside",
            "selector-attribute-operator-space-after",
            "selector-attribute-operator-space-before",
            "selector-combinator-space-after",
            "selector-combinator-space-before",
            "selector-descendant-combinator-no-non-space",
            "selector-list-comma-newline-after",
            "selector-list-comma-newline-before",
            "selector-list-comma-space-after",
            "selector-list-comma-space-before",
            "selector-max-empty-lines",
            "selector-pseudo-class-case",
            "selector-pseudo-class-parentheses-space-inside",
            "selector-pseudo-element-case",
            "string-quotes",
            "unicode-bom",
            "unit-case",
            "value-list-comma-newline-after",
            "value-list-comma-newline-before",
            "value-list-comma-space-after",
            "value-list-comma-space-before",
            "value-list-max-empty-lines",
            "value-slash-newline-after",
            "value-slash-newline-before",
            "value-slash-space-after",
            "value-slash-space-before",
        ];
        for name in names {
            let core = format!("@stylistic/{name}");
            assert!(is_known_rule(&core), "{core}");
            assert!(
                is_known_rule(&format!("@stylistic/scss/{name}")),
                "scss {name}"
            );
            assert!(
                is_known_rule(&format!("@stylistic/less/{name}")),
                "less {name}"
            );
            assert!(RuleEnum::is_registered(&core), "{core}");
        }
    }
}
