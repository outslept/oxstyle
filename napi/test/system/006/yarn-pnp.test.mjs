import assert from 'node:assert/strict';
import test from 'node:test';

import stylelint from '../../../src-js/index.js';

import { caseFilePath } from '../systemTestUtils.mjs';

const CASE_NUMBER = '006';

// The combined fixture's config.mjs extends a preset; module configs load through Node.
test('yarn_pnp_esm_config_is_loaded_through_node', async () => {
	const result = await stylelint.lint({
		files: caseFilePath(CASE_NUMBER, 'templates/combined/stylesheet.css'),
		configFile: caseFilePath(CASE_NUMBER, 'templates/combined/config.mjs'),
	});
	assert.equal(result.results.length, 1);
});
