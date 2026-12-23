// Compile-time tests for src-js/index.d.ts; run with `pnpm --dir napi test:types`.
import oxstyle, { defineConfig, formatters, lint, resolveConfig } from "../src-js/index.js";
import type {
  CacheStrategy,
  ConfigOverride,
  DisableSettings,
  FixMode,
  FixOption,
  Formatter,
  FormatterName,
  FormatterOption,
  Formatters,
  LanguageOptions,
  LintResult,
  LinterOptions,
  LinterResult,
  OneOrMany,
  PublicApi,
  ReferenceFiles,
  ResolveConfigOptions,
  RuleSecondaryOptions,
  RuleSetting,
  Rules,
  Severity,
  StringOrRegex,
  StylelintConfig,
  StylelintWarningType,
  SyntaxName,
  TextRange,
  Warning,
} from "../src-js/index.js";

type ExpectTrue<T extends true> = T;
type AssertNotAssignable<From, To> = [From] extends [To] ? false : true;
type AssertHasExtraKeys<Obj, Base> =
  Exclude<keyof Obj, keyof Base> extends never ? false : true;

declare const options: LinterOptions;
const linted: Promise<LinterResult> = lint(options);
const defaultLint: typeof lint = oxstyle.lint;
const customFormatter: Promise<Formatter> = formatters.compact;
const agentFormatter: Promise<Formatter> = formatters.agent;
const githubFormatter: Promise<Formatter> = formatters.github;
const gitlabFormatter: Promise<Formatter> = formatters.gitlab;
const config: Promise<StylelintConfig | undefined> = resolveConfig("a.css", {
  cwd: ".",
  config: { rules: {} },
});
void linted;
void defaultLint;
void customFormatter;
void agentFormatter;
void githubFormatter;
void gitlabFormatter;
void config;

const formatterName: FormatterName = "json";
const fixMode: FixMode = "lax";
const fixOption: FixOption = "strict";
const cacheStrategy: CacheStrategy = "content";
const syntaxName: SyntaxName = "postcss-sass";
const severity: Severity = "warning";
const stylelintType: StylelintWarningType = "parseError";
const range: TextRange = [0, 4];
const oneOrMany: OneOrMany<string> = ["color", "background"];
const pattern: StringOrRegex = /^--/;
void oneOrMany;
void pattern;

const secondary: RuleSecondaryOptions = {
  severity: "warning",
  message: "Custom message",
  url: "https://example.com/rule",
  reportDisables: true,
  disableFix: true,
};
void secondary;

const setting: RuleSetting<
  "short" | "long",
  { ignoreProperties: OneOrMany<StringOrRegex> }
> = ["short", { severity: "warning", ignoreProperties: "color" }];
void setting;

const rules: Rules = {
  "alpha-value-notation": "percentage",
  "block-no-empty": [true, { ignore: ["comments"], severity: "warning" }],
  "color-hex-length": "short",
  "custom-property-pattern": null,
  "max-nesting-depth": [2, { ignore: ["pseudo-classes"] }],
  "scss/at-else-empty-line-before": "never",
  "@stylistic/indentation": ["tab"],
  "custom/unknown-rule": true,
  "custom/null-rule": null,
};
void rules;

const override: ConfigOverride = {
  files: ["*.scss", "src/**"],
  name: "scss",
  rules: { "color-hex-length": "long" },
  defaultSeverity: "warning",
};
void override;

const disableSettings: DisableSettings[] = [
  true,
  { except: ["color-named"], severity: "warning" },
  [true],
  [false, { except: /^scss\// }],
];
void disableSettings;

const languageOptions: LanguageOptions = {
  syntax: {
    atRules: {
      "custom-rule": {
        comment: "Custom at-rule.",
        prelude: "<declaration-value>?",
        descriptors: { foo: "<number>" },
      },
    },
    cssWideKeywords: ["my-keyword"],
    properties: { "my-property": "<length>" },
    types: { "my-type": "<number>" },
    units: { custom: "px" },
  },
  directionality: { block: "top-to-bottom", inline: "left-to-right" },
};
void languageOptions;

const referenceFiles: ReferenceFiles = { files: ["src/**/*.css"] };
const referenceFilesForms: ReferenceFiles[] = [
  "src/tokens.css",
  ["src/a.css", "src/b.css"],
  { files: ["src/**/*.css"] },
  { files: ["src/tokens.scss"], customSyntax: "postcss-scss", loader: "postcss-import" },
];
void referenceFiles;
void referenceFilesForms;

const definedConfig = defineConfig({
  defaultSeverity: "warning",
  rules: {
    "color-hex-length": "short",
    "block-no-empty": [true, { severity: "warning", ignore: ["comments"] }],
  },
});
const definedSeverity: "warning" = definedConfig.defaultSeverity;
const definedRule: "short" = definedConfig.rules["color-hex-length"];
const definedOptions = defineConfig({
  extends: [defineConfig({ rules: { "block-no-empty": true } })],
  overrides: [{ files: ["*.scss"], rules: { "color-hex-length": "long" } }],
});
const definedOverrideRule: "long" = definedOptions.overrides[0].rules?.["color-hex-length"];
void definedSeverity;
void definedRule;
void definedOverrideRule;
type _defineConfigRejectsInvalidRuleOptions = ExpectTrue<AssertNotAssignable<
  { rules: { "color-hex-length": "medium" } },
  StylelintConfig
>>;
type _defineConfigRejectsUnknownKeys = ExpectTrue<AssertHasExtraKeys<{ unknown: true }, StylelintConfig>>;

const fullConfig: StylelintConfig = {
  $schema: "https://example.com/schema.json",
  $import: ["./base.json"],
  extends: ["stylelint-config-standard", { rules: { "block-no-empty": null } }],
  plugins: ["stylelint-scss", "@stylistic/stylelint-plugin"],
  ignoreFiles: ["dist/**"],
  defaultSeverity: "warning",
  reportNeedlessDisables: [true, { except: ["color-named"] }],
  reportInvalidScopeDisables: { severity: "warning" },
  reportDescriptionlessDisables: false,
  reportUnscopedDisables: [true, { except: /^scss\// }],
  configurationComment: "custom-disable",
  quiet: false,
  formatter: "json",
  maxWarnings: 10,
  customSyntax: "scss",
  processors: [],
  referenceFiles,
  languageOptions,
  allowEmptyInput: true,
  cache: false,
  fix: true,
  computeEditInfo: true,
  validate: true,
  rules,
  overrides: [override],
};
void fullConfig;

const resolveOptions: ResolveConfigOptions = {
  cwd: ".",
  configBasedir: ".",
  configFile: "oxstyle.config.ts",
  config: { rules: {} },
};
void resolveOptions;

const customFormatterOption: FormatterOption = (results) => JSON.stringify(results);
const promisedFormatter: FormatterOption = formatters.json;
const resolvedOptions: LinterOptions = {
  code: "a {}",
  codeFilename: "a.css",
  config: fullConfig,
  formatter: customFormatterOption,
  fix: fixOption,
  cacheStrategy,
  files: ["**/*.css"],
  globbyOptions: { ignore: ["vendor/**"] },
  ignorePath: ["vendor/**"],
  ignorePattern: ["**/*.min.css"],
  maxWarnings: 0,
  customSyntax: syntaxName,
};
const promisedOptions: LinterOptions = { code: "a {}", formatter: promisedFormatter };
void resolvedOptions;
void promisedOptions;
void fixMode;

const api: PublicApi = {
  version: oxstyle.version,
  lint,
  resolveConfig,
  defineConfig,
  formatters,
};
void api;
const builtinFormatters: Formatters = formatters;
void builtinFormatters;

const warning: Warning = {
  line: 1,
  column: 1,
  rule: "block-no-empty",
  severity,
  text: "Unexpected empty block (block-no-empty)",
  fix: { range, text: "" },
  stylelintType,
};
const result: LintResult = {
  deprecations: [],
  invalidOptionWarnings: [],
  parseErrors: [],
  errored: true,
  warnings: [warning],
};
void result;

const resultMetadata: LinterResult["ruleMetadata"] = {
  "block-no-empty": { url: "https://stylelint.io/user-guide/rules/block-no-empty" },
};
void resultMetadata;

void lint({ formatter: "github" });
type _lintRequiresOptions = ExpectTrue<AssertNotAssignable<[], Parameters<typeof lint>>>;
type _lintRejectsNull = ExpectTrue<AssertNotAssignable<[null], Parameters<typeof lint>>>;
type _lintRejectsUnknownFormatter = ExpectTrue<AssertNotAssignable<
  [{ formatter: "sarif" }],
  Parameters<typeof lint>
>>;
type _lintRejectsUnknownFix = ExpectTrue<AssertNotAssignable<
  [{ fix: "always" }],
  Parameters<typeof lint>
>>;
type _lintRejectsUnknownCacheStrategy = ExpectTrue<AssertNotAssignable<
  [{ cacheStrategy: "files" }],
  Parameters<typeof lint>
>>;
type _lintRejectsUnknownCustomSyntax = ExpectTrue<AssertNotAssignable<
  [{ customSyntax: "postcss-html" }],
  Parameters<typeof lint>
>>;
type _lintRejectsUnknownOption = ExpectTrue<AssertHasExtraKeys<{ notAnOption: true }, LinterOptions>>;
type _defineConfigRejectsArrays = ExpectTrue<AssertNotAssignable<
  [],
  Parameters<typeof defineConfig>
>>;
type _resolveConfigRequiresPath = ExpectTrue<AssertNotAssignable<
  [],
  Parameters<typeof resolveConfig>
>>;
type _resolveConfigRejectsUnknownOption = ExpectTrue<AssertHasExtraKeys<{ unknown: true }, ResolveConfigOptions>>;
type _warningRejectsUnknownSeverity = ExpectTrue<AssertNotAssignable<
  { line: 1; column: 1; rule: "x"; severity: "info"; text: "x" },
  Warning
>>;
type _lintResultRequiresDocumentedArrays = ExpectTrue<AssertNotAssignable<
  { errored: false; warnings: [] },
  LintResult
>>;
type _rulesRejectInvalidColorHexLength = ExpectTrue<AssertNotAssignable<
  { "color-hex-length": "medium" },
  Rules
>>;
type _rulesRejectFalseBlockNoEmpty = ExpectTrue<AssertNotAssignable<
  { "block-no-empty": false },
  Rules
>>;
type _rulesRejectUnknownBlockIgnore = ExpectTrue<AssertNotAssignable<
  { "block-no-empty": [true, { ignore: ["nested"] }] },
  Rules
>>;
type _rulesRejectUnknownSecondaryOption = ExpectTrue<AssertHasExtraKeys<{ unknown: true }, RuleSecondaryOptions>>;
type _rulesRejectInfoSeverity = ExpectTrue<AssertNotAssignable<
  { "color-hex-length": ["short", { severity: "info" }] },
  Rules
>>;
type _rulesRejectStringMaxDepth = ExpectTrue<AssertNotAssignable<
  { "max-nesting-depth": "two" },
  Rules
>>;
type _overrideRequiresFiles = ExpectTrue<AssertNotAssignable<
  { rules: { "block-no-empty": true } },
  ConfigOverride
>>;
type _languageOptionsRejectDiagonal = ExpectTrue<AssertNotAssignable<
  { directionality: { block: "diagonal" } },
  LanguageOptions
>>;
type _disableSettingsRejectString = ExpectTrue<AssertNotAssignable<"yes", DisableSettings>>;
type _configRejectsUnknownCustomSyntax = ExpectTrue<AssertNotAssignable<
  { customSyntax: "postcss-html" },
  StylelintConfig
>>;
type _configRejectsNumericExtends = ExpectTrue<AssertNotAssignable<
  { extends: 42 },
  StylelintConfig
>>;
