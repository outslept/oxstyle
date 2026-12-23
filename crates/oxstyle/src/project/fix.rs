//! Fix application: `Safe` selection, rollback on broken syntax, fixpoint loop.

use std::path::Path;

use oxc_css_parser::{Span, Syntax};

#[cfg(test)]
use super::pass::lint_once_with;
use super::pass::{LintPass, lint_once_with_path, lint_once_with_path_lax};
use crate::{
    diagnostic::{Edit, Fix, FixKind},
    lint::{DisableScope, LintOptions},
    rules::RuleSet,
};

/// How `--fix` treats syntax errors (stylelint: `strict` by default, or `lax`).
///
/// In stylelint, `lax` parses the file with `postcss-safe-parser`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum FixMode {
    /// Fixes only files without syntax errors; the result must also parse without errors.
    #[default]
    Strict,
    /// Recovers syntax errors like `postcss-safe-parser`; rolls back only if the
    /// error count grows.
    Lax,
}

/// Applies non-overlapping fixes in a single pass, or `None` if nothing changes.
///
/// A multi-edit [`Fix`] is first normalized into a single [`Edit`] over
/// `[min_start, max_end]`, so it can never interleave with edits from other rules.
/// With `safe_only`, fixes that are not [`FixKind::Safe`] are skipped. Edits that are
/// out of range or not on char boundaries are dropped.
fn apply_fixes(source: &str, fixes: &[Fix], safe_only: bool) -> Option<String> {
    let mut edits: Vec<Edit> = fixes
        .iter()
        .filter(|fix| !safe_only || fix.kind == FixKind::Safe)
        .filter_map(|fix| fix.normalize_to_single_edit(source))
        .collect();
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|edit| (edit.span.start, edit.span.end));

    let mut out = String::with_capacity(source.len());
    // End of the last accepted edit.
    let mut cursor = 0usize;
    let mut last_was_insertion = false;
    for edit in &edits {
        let (start, end) = (edit.span.start as usize, edit.span.end as usize);
        if start < cursor
            || start > end
            || !source.is_char_boundary(start)
            || !source.is_char_boundary(end)
        {
            continue;
        }
        // Never take two zero-width insertions at the same offset from different rules.
        if edit.is_insertion() && last_was_insertion && start == cursor {
            continue;
        }
        out.push_str(&source[cursor..start]);
        out.push_str(&edit.replacement);
        cursor = end;
        last_was_insertion = edit.is_insertion();
    }
    out.push_str(&source[cursor..]);
    (out != source).then_some(out)
}

/// Byte length of the longest common prefix of `a` and `b`, in whole characters.
fn common_prefix_len(a: &str, b: &str) -> usize {
    let mut len = 0;
    for (x, y) in a.chars().zip(b.chars()) {
        if x != y {
            break;
        }
        len += x.len_utf8();
    }
    len
}

/// Byte length of the longest common suffix of `a` and `b`, in whole characters.
fn common_suffix_len(a: &str, b: &str) -> usize {
    let mut len = 0;
    for (x, y) in a.chars().rev().zip(b.chars().rev()) {
        if x != y {
            break;
        }
        len += x.len_utf8();
    }
    len
}

/// Precomputed UTF-16 offset conversion for one source text.
///
/// Byte offsets on ASCII sources map directly to UTF-16 code units. For
/// non-ASCII sources, only the cumulative delta at each non-ASCII character end
/// is stored, so lookups are O(log k) instead of rescanning the prefix.
pub(crate) struct Utf16Index {
    non_ascii: Vec<(usize, i64)>,
}

impl Utf16Index {
    pub(crate) fn new(source: &str) -> Self {
        if source.is_ascii() {
            return Self {
                non_ascii: Vec::new(),
            };
        }
        let mut non_ascii = Vec::new();
        let mut delta = 0i64;
        for (index, character) in source.char_indices() {
            if !character.is_ascii() {
                delta += character.len_utf16() as i64 - character.len_utf8() as i64;
                non_ascii.push((index + character.len_utf8(), delta));
            }
        }
        Self { non_ascii }
    }

    fn offset(&self, byte_offset: usize) -> u32 {
        if self.non_ascii.is_empty() {
            return u32::try_from(byte_offset).unwrap_or(u32::MAX);
        }
        let index = self
            .non_ascii
            .partition_point(|&(end, _)| end <= byte_offset);
        if index == 0 {
            return u32::try_from(byte_offset).unwrap_or(u32::MAX);
        }
        let delta = self.non_ascii[index - 1].1;
        let units = i64::try_from(byte_offset)
            .unwrap_or(i64::MAX)
            .saturating_add(delta);
        u32::try_from(units).unwrap_or(u32::MAX)
    }
}

/// Range and replacement text of a pure insertion or deletion of the text `extra`
/// (the non-empty one of `removed` and `added`) at byte `at`, as a diff of the whole
/// file reports it: slid forward over text that repeats `extra`.
///
/// `removed` is the deleted text that starts at `at`; it is empty for an insertion.
fn slid_edit(source: &str, at: usize, removed: &str, added: &str) -> (usize, usize, String) {
    let extra = if removed.is_empty() { added } else { removed };
    let tail = &source[at + removed.len()..];
    // Length of the common prefix of `tail` and `extra + tail`.
    let slide: usize = tail
        .chars()
        .zip(extra.chars().chain(tail.chars()))
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let from = at + slide;
    if removed.is_empty() {
        let text = if slide >= extra.len() {
            tail[slide - extra.len()..slide].to_owned()
        } else {
            format!("{}{}", &extra[slide..], &tail[..slide])
        };
        (from, from, text)
    } else {
        (from, from + removed.len(), String::new())
    }
}

/// Stylelint `computeEditInfo`: `(start_utf16, end_utf16, replacement)` for a single [`Fix`].
///
/// The range is the smallest differing piece of the fix's edit, so it never splits a
/// surrogate pair. Like a diff of the whole file, a pure insertion or deletion slides
/// forward over text equal to the inserted or deleted text. An empty range (a pure
/// insertion) is widened by one character.
/// Only the edited region is diffed, so the cost does not depend on the file size
/// beyond one scan to convert the byte offset to UTF-16.
///
/// `None` for fixes that are out of range or change nothing.
#[cfg(test)]
fn edit_info(source: &str, fix: &Fix) -> Option<(u32, u32, String)> {
    edit_info_with_index(source, &Utf16Index::new(source), fix)
}

fn edit_info_with_index(source: &str, utf16: &Utf16Index, fix: &Fix) -> Option<(u32, u32, String)> {
    if let Some(section) = fix.html_section {
        return html_section_edit_info(source, utf16, fix, section);
    }
    let edit = fix.normalize_to_single_edit(source)?;
    let (start, end) = (edit.span.start as usize, edit.span.end as usize);
    if start > end
        || end > source.len()
        || !source.is_char_boundary(start)
        || !source.is_char_boundary(end)
    {
        return None;
    }

    let old = &source[start..end];
    let new = edit.replacement.as_str();
    if old == new {
        return None;
    }
    let prefix = common_prefix_len(old, new);
    let (mut from, mut to, inserted) = if prefix < old.len().min(new.len()) {
        // The texts differ inside both: the common suffix bounds the changed piece.
        let suffix = common_suffix_len(&old[prefix..], &new[prefix..]);
        let inserted = new[prefix..new.len() - suffix].to_owned();
        (start + prefix, end - suffix, inserted)
    } else {
        // One text is a prefix of the other: a pure insertion or deletion.
        slid_edit(source, start + prefix, &old[prefix..], &new[prefix..])
    };

    // Context characters kept around a pure insertion. Stylelint widens toward
    // the right when the insertion starts at the fixed node, otherwise toward the
    // left, falling back to the other side at the source edge.
    let (mut before, mut after) = ("", "");
    if from == to {
        let at_node_start = fix.node.is_some_and(|node| node.start as usize == from);
        let right = if at_node_start {
            source[to..].chars().next().map(|ch| to + ch.len_utf8())
        } else {
            None
        };
        if let Some(widened) = right {
            after = &source[to..widened];
            to = widened;
        } else if let Some(ch) = source[..from].chars().next_back() {
            let widened = from - ch.len_utf8();
            before = &source[widened..from];
            from = widened;
        } else if let Some(ch) = source[to..].chars().next() {
            let widened = to + ch.len_utf8();
            after = &source[to..widened];
            to = widened;
        }
    }

    let mut text = String::with_capacity(before.len() + inserted.len() + after.len());
    text.push_str(before);
    text.push_str(&inserted);
    text.push_str(after);

    Some((utf16.offset(from), utf16.offset(to), text))
}

/// Edit info for an HTML embedded section: compatibility with Stylelint's
/// `postcss-html` handling narrows the fix against the extracted section text
/// while node and edit offsets index the whole file.
fn html_section_edit_info(
    source: &str,
    utf16: &Utf16Index,
    fix: &Fix,
    section: Span,
) -> Option<(u32, u32, String)> {
    let node = fix.node?;
    let node_start = node.start as usize;
    let node_end = node.end as usize;
    if node_start > node_end
        || node_end > source.len()
        || !source.is_char_boundary(node_start)
        || !source.is_char_boundary(node_end)
    {
        return None;
    }
    let section_start = section.start as usize;
    let section_end = section.end as usize;
    let local_units: Vec<u16> = source
        .get(section_start..section_end)?
        .encode_utf16()
        .collect();

    let mut edits: Vec<&Edit> = fix.edits.iter().collect();
    edits.sort_by_key(|edit| (edit.span.start, edit.span.end));
    let mut fixed_node = String::with_capacity(node_end - node_start);
    let mut cursor = node_start;
    for edit in edits {
        let start = edit.span.start as usize;
        let end = edit.span.end as usize;
        if start < cursor || end > node_end || start > end {
            return None;
        }
        fixed_node.push_str(source.get(cursor..start)?);
        fixed_node.push_str(&edit.replacement);
        cursor = end;
    }
    fixed_node.push_str(source.get(cursor..node_end)?);

    let range_start = utf16.offset(node_start);
    let range_end = utf16.offset(node_end);
    let slice_start = (range_start as usize).min(local_units.len());
    let slice_end = (range_end as usize).min(local_units.len()).max(slice_start);
    let representation = &local_units[slice_start..slice_end];
    let text_units: Vec<u16> = fixed_node.encode_utf16().collect();

    let prefix = representation
        .iter()
        .zip(&text_units)
        .take_while(|(old, new)| old == new)
        .count();
    let suffix = representation[prefix..]
        .iter()
        .rev()
        .zip(text_units[prefix..].iter().rev())
        .take_while(|(old, new)| old == new)
        .count();
    let mut start_offset = range_start.saturating_add(u32::try_from(prefix).unwrap_or(u32::MAX));
    let mut end_offset = range_end.saturating_sub(u32::try_from(suffix).unwrap_or(u32::MAX));
    let mut replacement_start = prefix;
    let mut replacement_end = text_units.len() - suffix;
    // Keep at least one unit of context around a range narrowed to nothing.
    if start_offset == end_offset {
        if start_offset > range_start {
            start_offset -= 1;
            replacement_start -= 1;
        } else if end_offset < range_end {
            end_offset += 1;
            replacement_end += 1;
        }
    }
    let text = String::from_utf16(&text_units[replacement_start..replacement_end]).ok()?;
    Some((start_offset, end_offset, text))
}

/// The UTF-16 range of the byte `span`, or `None` if it is out of range or splits a char.
fn utf16_span(source: &str, utf16: &Utf16Index, span: Span) -> Option<(u32, u32)> {
    let (from, to) = (span.start as usize, span.end as usize);
    if from > to
        || to > source.len()
        || !source.is_char_boundary(from)
        || !source.is_char_boundary(to)
    {
        return None;
    }
    Some((utf16.offset(from), utf16.offset(to)))
}

/// Computes [`edit_info`] and records its UTF-16 range in `seen_ranges`
/// if it does not overlap any previously recorded range.
///
/// As in Stylelint's edit info, the range checked for an overlap is the one of the
/// fix's node (`Fix::node`) when the rule gave one, and otherwise the narrowed range
/// of the edit. The range recorded is always the narrowed one.
#[cfg(test)]
pub(crate) fn non_overlapping_edit_info(
    source: &str,
    fix: &Fix,
    seen_ranges: &mut Vec<(u32, u32)>,
) -> Option<(u32, u32, String)> {
    let utf16 = Utf16Index::new(source);
    non_overlapping_edit_info_with_index(source, &utf16, fix, seen_ranges)
}

pub(crate) fn non_overlapping_edit_info_with_index(
    source: &str,
    utf16: &Utf16Index,
    fix: &Fix,
    seen_ranges: &mut Vec<(u32, u32)>,
) -> Option<(u32, u32, String)> {
    let (start, end, text) = edit_info_with_index(source, utf16, fix)?;
    let (from, to) = fix
        .node
        .and_then(|node| utf16_span(source, utf16, node))
        .unwrap_or((start, end));
    // Kept sorted by start (with ends also non-decreasing for accepted non-overlapping
    // ranges): only the last range starting before `to` can reach `from`.
    let before = seen_ranges.partition_point(|&(s, _)| s < to);
    if before > 0 && seen_ranges[before - 1].1 > from {
        return None;
    }
    let insert = seen_ranges.partition_point(|&(s, _)| s < start);
    seen_ranges.insert(insert, (start, end));
    Some((start, end, text))
}

const MAX_FIX_PASSES: usize = 10;

/// Everything the intermediate fixpoint passes need (the same options as the first pass).
pub(crate) struct FixRun<'a> {
    pub syntax: Syntax,
    pub rules: &'a RuleSet,
    pub quiet: bool,
    pub options: &'a LintOptions,
    pub scope: &'a DisableScope,
    pub path: Option<&'a Path>,
    pub mode: FixMode,
}

/// Fixpoint over `Safe` fixes, up to [`MAX_FIX_PASSES`] passes.
///
/// - A fatal parser error in the source: nothing is fixed.
/// - `Strict` and any recoverable error in the source: nothing is fixed.
/// - A pass that introduces a fatal error or increases the error count is rolled
///   back and the loop stops.
///
/// Returns the final text and the pass that corresponds exactly to it.
pub(crate) fn fix_with(source: &str, run: &FixRun<'_>, pass: LintPass) -> (String, LintPass) {
    let mut current = source.to_owned();
    if pass.parse_error.is_some() || (run.mode == FixMode::Strict && pass.syntax_errors > 0) {
        return (current, pass);
    }
    if run.rules.active.len() > 1 && run.rules.all_run_once() {
        let syntax_errors = pass.syntax_errors;
        let masked_parse_errors = pass.masked_parse_errors;
        drop(pass);
        return fix_with_sequential(source, run, syntax_errors, masked_parse_errors);
    }

    let mut pass = pass;
    let mut applied_fixers: Vec<(String, usize)> = Vec::new();
    for _ in 0..MAX_FIX_PASSES {
        let Some(next) = apply_fixes(&current, &pass.fixes, true) else {
            break;
        };
        let candidate = lint_fix_pass(
            &next,
            run.syntax,
            run.rules,
            run.quiet,
            run.options,
            run.scope,
            run.path,
            run.mode,
        );
        if candidate.parse_error.is_some()
            || candidate.syntax_errors > pass.syntax_errors
            || (run.mode == FixMode::Lax
                && candidate.masked_parse_errors > pass.masked_parse_errors)
        {
            break;
        }
        for &(rule, count) in &pass.fixers {
            match applied_fixers.iter_mut().find(|(name, _)| name == rule) {
                Some((_, total)) => *total += count,
                None => applied_fixers.push((rule.to_owned(), count)),
            }
        }
        current = next;
        pass = candidate;
    }
    pass.applied_fixers = applied_fixers;
    (current, pass)
}

/// Sequential fix runner for configurations made solely of `run_once` rules.
///
/// Stylelint mutates the PostCSS tree as each rule runs, so a later rule sees the
/// fixes earlier rules wrote. Running each rule alone on the current text and applying
/// its safe fixes before moving to the next rule reproduces that ordering, including
/// deferred lineness rules that decide whether a block is still single-line.
fn lint_fix_pass(
    input: &str,
    syntax: Syntax,
    rules: &RuleSet,
    quiet: bool,
    options: &LintOptions,
    scope: &DisableScope,
    path: Option<&Path>,
    mode: FixMode,
) -> LintPass {
    if mode == FixMode::Lax {
        lint_once_with_path_lax(input, syntax, rules, quiet, options, scope, path, true)
    } else {
        lint_once_with_path(input, syntax, rules, quiet, options, scope, path, true)
    }
}

fn fix_with_sequential(
    source: &str,
    run: &FixRun<'_>,
    allowed_syntax_errors: usize,
    allowed_masked_parse_errors: usize,
) -> (String, LintPass) {
    let mut current = source.to_owned();
    let empty_rules = RuleSet::default();
    let mut applied_fixers: Vec<(String, usize)> = Vec::new();

    for _ in 0..MAX_FIX_PASSES {
        let mut changed = false;
        for rule in &run.rules.active {
            let single = run.rules.with_only(rule);
            let step = lint_fix_pass(
                &current,
                run.syntax,
                &single,
                run.quiet,
                run.options,
                run.scope,
                run.path,
                run.mode,
            );
            if step.parse_error.is_some() {
                break;
            }
            let Some(next) = apply_fixes(&current, &step.fixes, true) else {
                continue;
            };
            let probe = if run.mode == FixMode::Lax {
                lint_once_with_path_lax(
                    &next,
                    run.syntax,
                    &empty_rules,
                    run.quiet,
                    run.options,
                    run.scope,
                    run.path,
                    false,
                )
            } else {
                lint_once_with_path(
                    &next,
                    run.syntax,
                    &empty_rules,
                    run.quiet,
                    run.options,
                    run.scope,
                    run.path,
                    false,
                )
            };
            if probe.parse_error.is_some()
                || probe.syntax_errors > allowed_syntax_errors
                || (run.mode == FixMode::Lax
                    && probe.masked_parse_errors > allowed_masked_parse_errors)
            {
                let mut lines_final = lint_fix_pass(
                    &current,
                    run.syntax,
                    run.rules,
                    run.quiet,
                    run.options,
                    run.scope,
                    run.path,
                    run.mode,
                );
                lines_final.applied_fixers = applied_fixers;
                return (current, lines_final);
            }
            for &(rule_name, count) in &step.fixers {
                match applied_fixers
                    .iter_mut()
                    .find(|(name, _)| name == rule_name)
                {
                    Some((_, total)) => *total += count,
                    None => applied_fixers.push((rule_name.to_owned(), count)),
                }
            }
            current = next;
            changed = true;
        }
        if !changed {
            break;
        }
    }

    let mut final_pass = lint_fix_pass(
        &current,
        run.syntax,
        run.rules,
        run.quiet,
        run.options,
        run.scope,
        run.path,
        run.mode,
    );
    final_pass.applied_fixers = applied_fixers;
    (current, final_pass)
}

/// Lints `source` with default options and applies `Safe` fixes (`Lax` mode).
#[cfg(test)]
pub(crate) fn lint_and_fix(
    source: &str,
    syntax: Syntax,
    rules: &RuleSet,
    quiet: bool,
) -> (String, LintPass) {
    lint_and_fix_with(
        source,
        syntax,
        rules,
        quiet,
        &LintOptions::default(),
        &DisableScope::default(),
    )
}

/// Lints `source` under `options` and `scope` and applies `Safe` fixes (`Lax` mode).
#[cfg(test)]
pub(crate) fn lint_and_fix_with(
    source: &str,
    syntax: Syntax,
    rules: &RuleSet,
    quiet: bool,
    options: &LintOptions,
    scope: &DisableScope,
) -> (String, LintPass) {
    let run = FixRun {
        syntax,
        rules,
        quiet,
        options,
        scope,
        path: None,
        mode: FixMode::Lax,
    };
    let pass = lint_once_with(source, syntax, rules, quiet, options, scope);
    fix_with(source, &run, pass)
}

#[cfg(test)]
mod tests {
    use oxc_css_parser::Span;

    use super::*;
    use crate::{
        config::{Config, ConfigStore},
        diagnostic::StylelintWarning,
        lint::LintPatch,
    };

    const RED: &str = "a { color: red; }";
    const ZERO_UNIT: &str = r#"{"rules":{"length-zero-no-unit":true}}"#;

    fn span(start: u32, end: u32) -> Span {
        Span { start, end }
    }

    fn pass_with(source: &str, fixes: Vec<Fix>) -> LintPass {
        let mut pass = lint_once_with(
            source,
            Syntax::Css,
            &RuleSet::default(),
            false,
            &LintOptions::default(),
            &DisableScope::default(),
        );
        pass.fixes = fixes;
        pass
    }

    fn run_in<'a>(
        rules: &'a RuleSet,
        options: &'a LintOptions,
        scope: &'a DisableScope,
        mode: FixMode,
    ) -> FixRun<'a> {
        FixRun {
            syntax: Syntax::Css,
            rules,
            quiet: false,
            options,
            scope,
            path: None,
            mode,
        }
    }

    fn fatal_error() -> StylelintWarning {
        StylelintWarning {
            line: 1,
            column: 1,
            end_line: 1,
            end_column: 1,
            rule: "CssSyntaxError",
            severity: "error",
            text: String::new(),
            fix: None,
        }
    }

    /// `lint_and_fix` under a JSON config, returning only the fixed text.
    fn fixed(source: &str, config: &str) -> String {
        let store = ConfigStore::new(Config::from_json_str(config).unwrap(), LintPatch::default());
        let resolved = store.resolve(None);
        lint_and_fix(source, Syntax::Css, resolved.rule_set(), false).0
    }

    // ---- apply_fixes -----------------------------------------------------------------

    #[test]
    fn composite_fix_normalizes_and_prevents_partial_interleaving() {
        let source = "a { color: RGB(0, 0, 0); }";
        let composite = Fix::from_edits(vec![
            Edit::new(span(11, 14), "rgb"),
            Edit::new(span(22, 23), " /*ok*/)"),
        ]);
        let normalized = composite.normalize_to_single_edit(source).unwrap();
        assert_eq!(normalized.span, span(11, 23));
        assert_eq!(normalized.replacement, "rgb(0, 0, 0 /*ok*/)");

        // The interior edit is skipped because the composite fix covers [11..23].
        let interior = Fix::single(span(15, 16), "255");
        let fixed = apply_fixes(source, &[composite, interior], false).unwrap();
        assert_eq!(fixed, "a { color: rgb(0, 0, 0 /*ok*/); }");
    }

    #[test]
    fn duplicate_zero_width_insertions_at_same_offset_do_not_double_insert() {
        let source = "a { color: red }";
        let ins1 = Fix::insert_after(span(14, 14), ";");
        let ins2 = Fix::insert_after(span(14, 14), ";");
        let fixed = apply_fixes(source, &[ins1, ins2], false).unwrap();
        assert_eq!(fixed, "a { color: red; }");
    }

    #[test]
    fn edits_are_applied_in_source_order_regardless_of_input_order() {
        let source = "a { color: red; margin: 0px; }";
        let color = Fix::single(span(11, 14), "blue");
        let margin = Fix::single(span(24, 27), "0");
        let expected = "a { color: blue; margin: 0; }";

        let forward = apply_fixes(source, &[color.clone(), margin.clone()], false);
        let backward = apply_fixes(source, &[margin, color], false);
        assert_eq!(forward.as_deref(), Some(expected));
        assert_eq!(backward.as_deref(), Some(expected));
    }

    #[test]
    fn an_edit_that_overlaps_an_earlier_one_is_skipped() {
        let outer = Fix::single(span(11, 14), "blue");
        let inner = Fix::single(span(12, 13), "x");
        for fixes in [[outer.clone(), inner.clone()], [inner, outer]] {
            assert_eq!(
                apply_fixes(RED, &fixes, false).as_deref(),
                Some("a { color: blue; }")
            );
        }
    }

    #[test]
    fn edits_after_multibyte_text_land_on_the_right_bytes() {
        // `é` is two bytes.
        let fix = Fix::single(span(3, 4), "b");
        assert_eq!(apply_fixes("é a", &[fix], false).as_deref(), Some("é b"));
    }

    #[test]
    fn invalid_edits_are_dropped_instead_of_panicking() {
        let source = "é a";
        // Inside `é`, past the end, and inverted.
        for fix in [
            Fix::single(span(1, 1), "x"),
            Fix::single(span(0, 99), "x"),
            Fix::single(span(3, 2), "x"),
        ] {
            assert_eq!(apply_fixes(source, std::slice::from_ref(&fix), false), None);
            assert_eq!(edit_info(source, &fix), None);
        }
    }

    #[test]
    fn suggestions_are_not_applied_by_safe_fixing() {
        let fix = Fix::single(span(11, 14), "blue").suggestion();
        assert_eq!(apply_fixes(RED, std::slice::from_ref(&fix), true), None);
        // Without the `Safe` filter every kind is applied.
        assert_eq!(
            apply_fixes(RED, std::slice::from_ref(&fix), false).as_deref(),
            Some("a { color: blue; }")
        );
    }

    // ---- fix_with --------------------------------------------------------------------

    #[test]
    fn a_clean_pass_is_applied_in_both_modes() {
        let fix = Fix::single(span(11, 14), "blue");
        let (options, scope) = (LintOptions::default(), DisableScope::default());
        let rules = RuleSet::default();
        for mode in [FixMode::Strict, FixMode::Lax] {
            let run = run_in(&rules, &options, &scope, mode);
            let (out, _) = fix_with(RED, &run, pass_with(RED, vec![fix.clone()]));
            assert_eq!(out, "a { color: blue; }");
        }
    }

    #[test]
    fn a_pass_that_breaks_the_syntax_is_rolled_back() {
        // Deletes the opening `{`.
        let broken = Fix::delete(span(2, 3));
        let (options, scope) = (LintOptions::default(), DisableScope::default());
        let rules = RuleSet::default();
        for mode in [FixMode::Strict, FixMode::Lax] {
            let run = run_in(&rules, &options, &scope, mode);
            let (out, _) = fix_with(RED, &run, pass_with(RED, vec![broken.clone()]));
            assert_eq!(out, RED);
        }
    }

    #[test]
    fn strict_mode_refuses_recoverable_errors_and_lax_mode_fixes_anyway() {
        let fix = Fix::single(span(11, 14), "blue");
        let (options, scope) = (LintOptions::default(), DisableScope::default());
        let rules = RuleSet::default();
        // Pretend the parser recovered from one error in the source.
        let recovered = || {
            let mut pass = pass_with(RED, vec![fix.clone()]);
            pass.syntax_errors = 1;
            pass
        };

        let strict = run_in(&rules, &options, &scope, FixMode::Strict);
        assert_eq!(fix_with(RED, &strict, recovered()).0, RED);

        let lax = run_in(&rules, &options, &scope, FixMode::Lax);
        assert_eq!(fix_with(RED, &lax, recovered()).0, "a { color: blue; }");
    }

    #[test]
    fn a_fatal_error_blocks_fixing_in_both_modes() {
        let fix = Fix::single(span(11, 14), "blue");
        let (options, scope) = (LintOptions::default(), DisableScope::default());
        let rules = RuleSet::default();
        for mode in [FixMode::Strict, FixMode::Lax] {
            let run = run_in(&rules, &options, &scope, mode);
            let mut pass = pass_with(RED, vec![fix.clone()]);
            pass.parse_error = Some(fatal_error());
            assert_eq!(fix_with(RED, &run, pass).0, RED);
        }
    }

    // ---- lint_and_fix with a real rule ------------------------------------------------

    #[test]
    fn lint_and_fix_applies_a_rules_fix_end_to_end() {
        assert_eq!(fixed("a { margin: 0px; }", ZERO_UNIT), "a { margin: 0; }");
    }

    #[test]
    fn fixing_is_idempotent() {
        let once = fixed("a { margin: 0px; padding: 0em; }", ZERO_UNIT);
        assert_eq!(fixed(&once, ZERO_UNIT), once);
    }

    #[test]
    fn disabled_ranges_are_not_fixed() {
        let source = "/* stylelint-disable-next-line length-zero-no-unit */\na { margin: 0px; }\n";
        assert_eq!(fixed(source, ZERO_UNIT), source);
    }

    // ---- edit_info -------------------------------------------------------------------

    #[test]
    fn edit_info_never_splits_a_surrogate_pair() {
        // "x😀y" in UTF-16: x, D83D, DE00, y.
        let source = "x😀y";
        let insert = Fix::single(span(5, 5), "!");
        assert_eq!(edit_info(source, &insert), Some((1, 3, "😀!".to_owned())));

        let replace = Fix::single(span(1, 5), "😁");
        assert_eq!(edit_info(source, &replace), Some((1, 3, "😁".to_owned())));
    }

    #[test]
    fn edit_info_trims_the_unchanged_edges_of_a_replacement() {
        let source = "a { color: #ffffff; }";
        let shorten = Fix::single(span(11, 18), "#fff");
        assert_eq!(edit_info(source, &shorten), Some((15, 18, String::new())));

        // Offsets are UTF-16 units, not bytes: `é` is two bytes but one unit.
        let source = "é#ffffff";
        let shorten = Fix::single(span(2, 9), "#fff");
        assert_eq!(edit_info(source, &shorten), Some((5, 8, String::new())));
    }

    #[test]
    fn edit_info_widens_a_pure_insertion_by_one_char() {
        assert_eq!(
            edit_info("ab", &Fix::single(span(0, 0), "x")),
            Some((0, 1, "xa".to_owned()))
        );
        assert_eq!(
            edit_info("ab", &Fix::single(span(1, 1), "x")),
            Some((0, 1, "ax".to_owned()))
        );
    }

    #[test]
    fn edit_info_widens_a_pure_insertion_at_the_node_start_to_the_right() {
        let source = "a { a {} }";
        let insert = Fix::single(span(4, 4), "& ").with_node(span(4, 7));
        assert_eq!(edit_info(source, &insert), Some((4, 5, "& a".to_owned())));
    }

    #[test]
    fn edit_info_of_a_no_op_fix_is_none() {
        assert_eq!(edit_info(RED, &Fix::single(span(11, 14), "red")), None);
    }

    // ---- non_overlapping_edit_info ---------------------------------------------------

    #[test]
    fn non_overlapping_edit_info_records_ranges_and_rejects_overlaps() {
        let mut seen = Vec::new();
        let first = Fix::single(span(11, 14), "blue");
        let overlapping = Fix::single(span(12, 13), "x");
        let adjacent = Fix::single(span(14, 15), "!");

        assert_eq!(
            non_overlapping_edit_info(RED, &first, &mut seen),
            Some((11, 14, "blue".to_owned()))
        );
        assert_eq!(
            non_overlapping_edit_info(RED, &overlapping, &mut seen),
            None
        );
        assert_eq!(seen, [(11, 14)]);

        // Touching ranges do not overlap.
        assert_eq!(
            non_overlapping_edit_info(RED, &adjacent, &mut seen),
            Some((14, 15, "!".to_owned()))
        );
        assert_eq!(seen, [(11, 14), (14, 15)]);
    }

    #[test]
    fn an_insertion_slides_forward_over_equal_text() {
        // A diff cannot tell the new line from the one that follows it.
        assert_eq!(
            edit_info("a\nb", &Fix::single(span(1, 1), "\n")),
            Some((1, 2, "\n\n".to_owned()))
        );
        assert_eq!(
            edit_info("a--b", &Fix::single(span(1, 1), "-")),
            Some((2, 3, "--".to_owned()))
        );
    }

    #[test]
    fn a_deletion_slides_forward_over_equal_text() {
        assert_eq!(
            edit_info("a---b", &Fix::single(span(1, 2), "")),
            Some((3, 4, String::new()))
        );
    }

    #[test]
    fn a_fix_node_is_checked_for_overlap_but_the_narrowed_range_is_recorded() {
        // Stylelint compares the node of a fix, not the narrowed edit.
        let source = "a { color: red; top: 0; }";
        let mut seen = Vec::new();
        let first = Fix::single(span(11, 14), "blue").with_node(span(4, 15));
        let second = Fix::single(span(4, 9), "COLOR");

        assert_eq!(
            non_overlapping_edit_info(source, &first, &mut seen),
            Some((11, 14, "blue".to_owned()))
        );
        assert_eq!(seen, [(11, 14)]);

        // The node of the second fix covers the range of the first one: no edit info.
        let same_node = second.clone().with_node(span(4, 15));
        assert_eq!(
            non_overlapping_edit_info(source, &same_node, &mut seen),
            None
        );
        assert_eq!(seen, [(11, 14)]);

        // Without a node the narrowed ranges [4, 9] and [11, 14] do not overlap.
        assert_eq!(
            non_overlapping_edit_info(source, &second, &mut seen),
            Some((4, 9, "COLOR".to_owned()))
        );
    }

    #[test]
    fn fix_node_offsets_are_converted_to_utf16() {
        // The `é` is two bytes but one UTF-16 unit: the node ends at byte 14, which is unit 13.
        let source = "\u{e9} a { color: red; }";
        let mut seen = Vec::new();
        let first = Fix::single(span(14, 17), "blue");
        let second = Fix::single(span(7, 12), "COLOR").with_node(span(7, 14));

        assert_eq!(
            non_overlapping_edit_info(source, &first, &mut seen),
            Some((13, 16, "blue".to_owned()))
        );
        assert_eq!(
            non_overlapping_edit_info(source, &second, &mut seen),
            Some((6, 11, "COLOR".to_owned()))
        );
    }

    #[test]
    fn html_section_edit_info_trims_common_prefix_and_suffix() {
        let source = "abcdefghij";
        let mut fix = Fix::single(span(1, 3), "XY").with_node(span(0, 4));
        fix.html_section = Some(span(0, source.len() as u32));

        assert_eq!(edit_info(source, &fix), Some((1, 3, "XY".to_owned())));
    }

    #[test]
    fn html_section_edit_info_widens_a_pure_insertion() {
        let source = "abcd";
        let mut fix = Fix::single(span(0, 0), "X").with_node(span(0, 4));
        fix.html_section = Some(span(0, source.len() as u32));

        assert_eq!(edit_info(source, &fix), Some((0, 1, "Xa".to_owned())));
    }

    #[test]
    fn html_section_edit_info_requires_a_valid_node_and_edits() {
        let source = "abcdefghij";
        let mut no_node = Fix::single(span(1, 3), "XY");
        no_node.html_section = Some(span(0, source.len() as u32));
        assert_eq!(edit_info(source, &no_node), None);

        let mut outside_node = Fix::single(span(4, 6), "XY").with_node(span(0, 4));
        outside_node.html_section = Some(span(0, source.len() as u32));
        assert_eq!(edit_info(source, &outside_node), None);

        let mut overlapping =
            Fix::from_edits(vec![Edit::new(span(1, 4), "X"), Edit::new(span(3, 5), "Y")])
                .with_node(span(0, 4));
        overlapping.html_section = Some(span(0, source.len() as u32));
        assert_eq!(edit_info(source, &overlapping), None);

        let mut bad_section = Fix::single(span(1, 3), "XY").with_node(span(0, 4));
        bad_section.html_section = Some(span(0, source.len() as u32 + 1));
        assert_eq!(edit_info(source, &bad_section), None);
    }

    #[test]
    fn a_no_op_fix_does_not_reserve_a_range() {
        let mut seen = Vec::new();
        let no_op = Fix::single(span(11, 14), "red");
        assert_eq!(non_overlapping_edit_info(RED, &no_op, &mut seen), None);
        assert!(seen.is_empty());
    }
}
