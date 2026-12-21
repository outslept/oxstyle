import assert from 'node:assert/strict';
import test from 'node:test';

import stylelint from '../../../src-js/index.js';

import { caseFilePath } from '../systemTestUtils.mjs';

const CASE_NUMBER = '007';

// TypeScript config modules are evaluated through Node and can use defineConfig.
test('typescript_config_with_define_config_is_loaded_through_node', async () => {
	const result = await stylelint.lint({
		files: caseFilePath(CASE_NUMBER, 'fixtures/stylesheet.css'),
		configFile: caseFilePath(CASE_NUMBER, 'fixtures/config.ts'),
	});
	assert.equal(result.results.length, 1);
	assert.equal(result.results[0].warnings[0].rule, 'color-named');
});
