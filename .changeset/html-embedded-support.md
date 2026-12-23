---
"oxstyle": patch
---

Improve embedded HTML and `postcss-html` support. The conformance runner previously treated `postcss-html` as an unsupported custom syntax, so embedded HTML fixtures were skipped before evaluation. It now has a dedicated HTML syntax slot and lints those fixtures through the same embedded-markup pipeline used by the library, which extracts `<style>` blocks and inline `style` attributes and maps warning positions and fixes back to the original document. The by-syntax report and conformance summary now include an `html` bucket, and all 244 previously skipped `postcss-html` cases are evaluated.

Empty `<style>` blocks are now linted in HTML files. The section extractor used to drop blank blocks before the linter saw them, which meant rules such as `no-empty-source` had nothing to report on. HTML sections are now kept even when their text is empty, while other embedded file kinds continue to skip blank blocks.

Inline `style` attributes are now treated as declaration blocks. Their declarations live directly under the root node rather than inside a `SimpleBlock`, so several rules did not visit them. `declaration-block-no-duplicate-properties` now creates an implicit root block for the inline style root and removes the surrounding whitespace correctly when the first duplicate declaration is deleted. `declaration-block-no-redundant-longhand-properties` and `declaration-block-no-shorthand-property-overrides` also inspect the stylesheet root when the source is an inline style attribute, and the `order` rules build a root container so property ordering works on inline style declarations too. Regular stylesheet blocks keep the existing behavior.

`property-no-unknown` now checks template interpolation against the original source text. Inline style templates replace constructions like `{{unknown}}` with equal-length placeholder characters before parsing, and the rule previously read the sanitized identifier and reported it as an unknown property. It now skips identifiers whose original source contains interpolation, while still reporting real unknown properties.

`computeEditInfo` for `postcss-html` now matches Stylelint, including its handling of section-relative CSS input and document-wide node offsets. Fixes from embedded sections carry their section range, `fix.node` is shifted together with the edits, and edit-info calculation uses the same narrowing rules as Stylelint for HTML sections. Normal CSS, SCSS and Less edit-info output is unchanged.
