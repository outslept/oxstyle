const assert = require('node:assert/strict');
const test = require('node:test');
const path = require('node:path');

// CommonJS config modules are evaluated through Node, including RegExp rule options.
test(
	'commonjs_config_is_loaded_through_node',
	async () => {
		const { default: stylelint } = await import('../../../src-js/index.js');
		const result = await stylelint.lint({
			files: [caseFilePath('stylesheet.css')],
			configFile: caseFilePath('config.cjs'),
		});
		assert.equal(result.results.length, 1);
		assert.ok(result.results[0].warnings.length > 0);
	},
	{ timeout: 20000 },
);

function caseFilePath(basename) {
	return path.join(__dirname, basename).replaceAll('\\', '/');
}
