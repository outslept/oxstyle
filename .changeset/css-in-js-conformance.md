---
"oxstyle": patch
---

Evaluate the `postcss-naive-css-in-js` fixture and the CSS custom-parser cases in the conformance runner. The runner now extracts each `css\`...\`;` template body, keeps warning and edit-info positions in the body's local coordinates, and splices fixes back into the host JavaScript text. Custom parser cases that remove PostCSS `raws.before` runs restore the whitespace PostCSS prints before checking the rules. This adds 77 evaluated conformance cases and reduces unsupported-syntax skips from 111 to 34.

`color-hex-length` fixes now carry their declaration node, so only the first overlapping fix in a declaration receives edit info, matching Stylelint. `custom-property-empty-line-before` treats declarations in an inline `style` attribute as first-nested for its `ignore` and `except` options. Inline style template masking now leaves CSS blocks such as `@media` intact for the parser while still masking `{{...}}` and preprocessor interpolations.
