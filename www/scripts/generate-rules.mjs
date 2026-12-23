// Syncs VitePress pages for every built-in rule from the
// define_oxstyle_rule! doc comments in crates/oxstyle/src/rules.
//
// Run explicitly with `pnpm --dir www run sync:rules` after changing rules,
// rule docs, or the generator. Generated files in docs/rules/ and
// docs/.vitepress/rules.generated.json are committed to the repository.
//
// Each page prefers the matching upstream README from tasks/conformance/repos
// and falls back to the Rust doc comment. oxstyle's "Known differences" section
// from the Rust docs is appended to upstream content.

import {
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, posix, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const wwwDir = resolve(scriptDir, "..");
const repoRoot = resolve(wwwDir, "..");

const rulesDir = resolve(repoRoot, "crates/oxstyle/src/rules");
const docsDir = resolve(wwwDir, "docs");
const generatedRulesDir = resolve(docsDir, "rules");
const generatedMetaPath = resolve(docsDir, ".vitepress/rules.generated.json");

const GROUPS = [
  {
    id: "standard",
    label: "Standard",
    prefix: "",
    description: "Core Stylelint-compatible rules.",
    referenceLabel: "Stylelint rule reference",
  },
  {
    id: "order",
    label: "Order",
    prefix: "order/",
    description: "Ordering rules from stylelint-order.",
    referenceLabel: "stylelint-order reference",
  },
  {
    id: "scss",
    label: "SCSS",
    prefix: "scss/",
    description: "SCSS rules from stylelint-scss.",
    referenceLabel: "stylelint-scss reference",
  },
  {
    id: "less",
    label: "Less",
    prefix: "less/",
    description: "Less rules from stylelint-less.",
    referenceLabel: "stylelint-less reference",
  },
  {
    id: "stylistic",
    label: "Stylistic",
    prefix: "@stylistic/",
    description: "Formatting rules from @stylistic/stylelint-plugin.",
    referenceLabel: "@stylistic/stylelint-plugin reference",
  },
];

const UPSTREAM_REPOS = {
  standard: {
    repo: "stylelint",
    rulesDir: "lib/rules",
    repoUrl: "https://github.com/stylelint/stylelint",
    branch: "main",
  },
  order: {
    repo: "stylelint-order",
    rulesDir: "rules",
    repoUrl: "https://github.com/hudochenkov/stylelint-order",
    branch: "master",
  },
  scss: {
    repo: "stylelint-scss",
    rulesDir: "src/rules",
    repoUrl: "https://github.com/stylelint-scss/stylelint-scss",
    branch: "master",
  },
  less: {
    repo: "stylelint-less",
    rulesDir: "packages/stylelint-less/src/rules",
    repoUrl: "https://github.com/stylelint-less/stylelint-less",
    branch: "main",
  },
  stylistic: {
    repo: "stylelint-stylistic",
    rulesDir: "lib/rules",
    repoUrl: "https://github.com/stylelint-stylistic/stylelint-stylistic",
    branch: "main",
  },
};

const CONFORMANCE_REPOS_DIR = resolve(repoRoot, "tasks/conformance/repos");

function walkRustFiles(dir) {
  const out = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walkRustFiles(path));
    else if (entry.name.endsWith(".rs")) out.push(path);
  }
  return out;
}

function unescapeRustString(raw) {
  // Try JSON for full Rust string escapes; fall back to quotes and backslashes.
  try {
    return JSON.parse(`"${raw}"`);
  } catch {
    return raw.replace(/\\"/g, '"').replace(/\\\\/g, "\\");
  }
}

// Find the semicolon ending the macro header while ignoring semicolons inside
// quoted strings.
function headerTerminatorIndex(text) {
  let inString = false;
  let escaped = false;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (escaped) {
      escaped = false;
      continue;
    }
    if (inString && ch === "\\") {
      escaped = true;
      continue;
    }
    if (ch === '"') {
      inString = !inString;
      continue;
    }
    if (!inString && ch === ";") return i;
  }
  return -1;
}

/**
 * Parses one `define_oxstyle_rule!` invocation: doc comments, optional metadata
 * flags, summary, reference URL and body after removing the summary/Reference
 * lines.
 */
function extractRule(file, groupId) {
  const lines = readFileSync(file, "utf8").split(/\r?\n/);
  for (let index = 0; index < lines.length; index++) {
    if (!/^\s*(?:crate::)?define_oxstyle_rule!\s*\{/.test(lines[index])) continue;

    const docLines = [];
    let next = index + 1;
    for (; next < lines.length; next++) {
      const doc = lines[next].match(/^\s*\/\/\/ ?(.*)$/);
      if (doc) {
        docLines.push(doc[1]);
        continue;
      }
      if (lines[next].trim() === "") continue;
      break;
    }
    if (next >= lines.length) continue;

    let header = lines[next];
    let end = next;
    let terminator = headerTerminatorIndex(header);
    while (terminator === -1) {
      end++;
      if (end >= lines.length) throw new Error(`Unterminated rule header in ${file}`);
      header += `\n${lines[end]}`;
      terminator = headerTerminatorIndex(header);
    }
    header = header.slice(0, terminator);

    const parsed = header.match(
      /^\s*"([^"]+)"\s*,\s*(correctness|suspicious|style|restriction)\b([\s\S]*)$/,
    );
    if (!parsed) continue;

    const name = parsed[1];
    const rest = parsed[3];
    const fixed = rest.match(/\bfix\s*=\s*(fix|conditional|none)\b/)?.[1] ?? "none";
    const recommended = rest.match(/\brecommended\s*=\s*(true|false)\b/)?.[1] === "true";
    const shortDescription = rest.match(/\bshort_description\s*=\s*"((?:[^"\\]|\\.)*)"/)?.[1];
    const summaryIndex = docLines.findIndex((line) => line.trim().length > 0);
    const summary = summaryIndex === -1 ? "" : docLines[summaryIndex].trim();
    const reference =
      docLines
        .map((line) => line.trim())
        .find((line) => /^Reference:/.test(line))
        ?.match(/<?(https?:\/\/[^>\s]+)>?/)?.[1] ??
      docLines.join("\n").match(/https?:\/\/[^\s)>]+/)?.[0] ??
      null;
    const body = docLines
      .filter(
        (line, lineIndex) =>
          lineIndex !== summaryIndex && !/^\s*Reference:\s*<?https?:\/\//.test(line),
      )
      .join("\n")
      .replace(/^\n+/, "")
      .replace(/\n+$/, "")
      .replace(/^### /gm, "## ");

    return {
      file,
      groupId,
      name,
      category: parsed[2],
      fix: fixed,
      recommended,
      shortDescription: shortDescription ? unescapeRustString(shortDescription) : "",
      summary,
      reference,
      body,
    };
  }
  return null;
}

function escapeHtml(text) {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

// Split TypeScript type syntax on a delimiter only at bracket depth zero and
// outside quotes.
function splitTopLevel(text, delimiter) {
  const parts = [];
  let start = 0;
  let depth = 0;
  let quote = null;
  let escaped = false;
  for (let index = 0; index < text.length; index++) {
    const ch = text[index];
    if (quote) {
      if (escaped) escaped = false;
      else if (ch === "\\") escaped = true;
      else if (ch === quote) quote = null;
      continue;
    }
    if (ch === "'" || ch === '"') {
      quote = ch;
      continue;
    }
    if (ch === "<" || ch === "{" || ch === "[" || ch === "(") depth++;
    else if (ch === ">" || ch === "}" || ch === "]" || ch === ")") depth--;
    else if (ch === delimiter && depth === 0) {
      parts.push(text.slice(start, index));
      start = index + 1;
    }
  }
  parts.push(text.slice(start));
  return parts.map((part) => part.trim());
}

// Reads the typed primary/secondary options from rules.d.ts, the same
// declarations VS Code gets, so docs stay in sync with published types.
function loadTypedRuleSettings() {
  const path = resolve(repoRoot, "napi/src-js/rules.d.ts");
  const settings = new Map();
  if (!existsSync(path)) return settings;
  for (const line of readFileSync(path, "utf8").split(/\r?\n/)) {
    const match = line.match(/^  '([^']+)'\?: (RuleSetting<.*>)$/);
    if (!match) continue;
    const inner = match[2].slice("RuleSetting<".length, -1);
    const [primaryType, secondaryType] = splitTopLevel(inner, ",");
    const secondaryProps = [];
    if (secondaryType) {
      const objectBody = secondaryType.trim().replace(/^\{/, "").replace(/\}$/, "");
      for (const property of splitTopLevel(objectBody, ";").filter(Boolean)) {
        const propertyMatch = property.match(/^([A-Za-z_$][\w$]*)\??:\s*([\s\S]+)$/);
        if (propertyMatch) {
          secondaryProps.push({
            name: propertyMatch[1],
            type: propertyMatch[2].trim(),
          });
        }
      }
    }
    settings.set(match[1], { primaryType, secondaryProps });
  }
  return settings;
}

function parseLiteralUnion(type) {
  const parts = splitTopLevel(type, "|");
  if (!parts.every((part) => /^'[^']*'$/.test(part))) return null;
  return parts.map((part) => part.slice(1, -1));
}

// Expand TypeScript aliases into display-friendly types for the docs JSON.
function formatRuleType(type) {
  const trimmed = type.trim();
  if (trimmed === "StringOrRegex") return "string | RegExp";

  const oneOrMany = trimmed.match(/^OneOrMany<([\s\S]+)>$/);
  if (oneOrMany) {
    const inner = formatRuleType(oneOrMany[1]);
    const array = inner.includes("|") ? `(${inner})[]` : `${inner}[]`;
    return `${inner} | ${array}`;
  }

  const record = trimmed.match(/^Record<\s*([^,]+?)\s*,\s*([\s\S]+)>$/);
  if (record) {
    return `Record<${record[1].trim()}, ${formatRuleType(record[2])}>`;
  }

  return trimmed.replace(/'([^']*)'/g, '"$1"');
}

// Pick the first valid example value from a TypeScript option type for the
// configuration snippet.
function sampleFromType(type) {
  const trimmed = type.trim();
  if (trimmed === "true" || trimmed === "false") return trimmed === "true";
  if (trimmed === "number") return 1;
  if (trimmed === "string") return "example";
  if (trimmed === "StringOrRegex") return "^[a-z]+$";

  const literals = parseLiteralUnion(trimmed);
  if (literals) return literals[0];

  const oneOrMany = trimmed.match(/^OneOrMany<([\s\S]+)>$/);
  if (oneOrMany) return sampleFromType(oneOrMany[1]);

  const record = trimmed.match(/^Record<\s*string\s*,\s*([\s\S]+)>$/);
  if (record) return { example: sampleFromType(record[1]) };

  return "example";
}

// Brace matcher that ignores strings, line comments and block comments so Rust
// method bodies can be inspected without a parser.
function findBlockBody(source, openIndex) {
  let depth = 0;
  let inString = false;
  let escaped = false;
  let inLineComment = false;
  let inBlockComment = false;
  for (let index = openIndex; index < source.length; index++) {
    const ch = source[index];
    const next = source[index + 1];
    if (inLineComment) {
      if (ch === "\n") inLineComment = false;
      continue;
    }
    if (inBlockComment) {
      if (ch === "*" && next === "/") {
        inBlockComment = false;
        index++;
      }
      continue;
    }
    if (inString) {
      if (escaped) escaped = false;
      else if (ch === "\\") escaped = true;
      else if (ch === '"') inString = false;
      continue;
    }
    if (ch === "/" && next === "/") {
      inLineComment = true;
      index++;
      continue;
    }
    if (ch === "/" && next === "*") {
      inBlockComment = true;
      index++;
      continue;
    }
    if (ch === '"') {
      inString = true;
      continue;
    }
    if (ch === "{") depth++;
    else if (ch === "}") {
      depth--;
      if (depth === 0) return source.slice(openIndex + 1, index);
    }
  }
  return null;
}

function extractFromConfigurationBody(source) {
  const match = source.match(
    /fn\s+from_configuration\s*\([^)]*\)\s*->\s*Option<Self>\s*\{/,
  );
  if (!match) return null;
  return findBlockBody(source, match.index + match[0].length - 1);
}

/**
 * Infers option types for plugin rules that have no typed declaration in
 * rules.d.ts by scanning the rule's `from_configuration` implementation for
 * literals, booleans, numbers, patterns and secondary option accessors.
 */
function inferPluginRuleConfiguration(source, rule) {
  const body = extractFromConfigurationBody(source) ?? "";
  const secondaryIndex = body.search(/\bsecondary\b/);
  const primaryPart = secondaryIndex === -1 ? body : body.slice(0, secondaryIndex);
  const secondaryPart = secondaryIndex === -1 ? "" : body.slice(secondaryIndex);

  const literals = [];
  const addLiteral = (literal) => {
    if (/^[a-z][a-z0-9-]*$/.test(literal) && !literals.includes(literal)) {
      literals.push(literal);
    }
  };
  for (const match of primaryPart.matchAll(/"([^"]+)"\s*=>/g)) addLiteral(match[1]);
  for (const match of primaryPart.matchAll(/(?:==|!=)\s*(?:Some\()?"([^"]+)"/g)) {
    addLiteral(match[1]);
  }

  const hasBool = /as_bool\(|Value::Bool\(true\)/.test(primaryPart);
  const hasNumber = /Value::Number|as_i64\(|as_f64\(|as_u64\(/.test(primaryPart);
  const hasPattern = /PatternMatcher|compile_pattern/.test(body);
  const hasStr = /as_str\(|Value::String/.test(primaryPart);
  const hasArray = /Value::Array|as_array\(\)|parse_primary_option_matchers/.test(primaryPart);
  const expectsArray = /primary option is an array/i.test(`${rule.summary}\n${rule.body}`);

  let primaryType;
  let primarySample;
  if (hasBool && literals.length === 0) {
    primaryType = "true";
    primarySample = true;
  } else if (literals.length > 0) {
    const parts = literals.map((literal) => `'${literal}'`);
    if (hasNumber) parts.push("number");
    primaryType = parts.join(" | ");
    primarySample = literals[0];
  } else if (hasNumber) {
    primaryType = "number";
    primarySample = 1;
  } else if (hasArray) {
    primaryType = "string | string[]";
    primarySample = "example";
  } else if (hasPattern) {
    primaryType = "string";
    primarySample = "^[a-z]+$";
  } else if (/Expectation::parse|expectation_from_primary|PrimaryOption::parse|::parse\(primary/.test(body)) {
    primaryType = "string";
    primarySample = "always";
  } else if (hasStr) {
    primaryType = "string";
    primarySample = "example";
  } else if (expectsArray || rule.groupId === "order") {
    primaryType = "string[]";
    primarySample = [];
  } else {
    primaryType = "unknown";
    primarySample = true;
  }

  const secondaryNames = [];
  const addSecondary = (name) => {
    if (name && !secondaryNames.includes(name)) secondaryNames.push(name);
  };
  for (const match of body.matchAll(
    /(?:secondary_has_flag|parse_option_matchers|secondary_str_list|secondary_bool)\s*\(\s*secondary\s*,\s*"([^"]+)"/g,
  )) {
    addSecondary(match[1]);
  }
  for (const match of body.matchAll(/parse_comma_secondary\s*\(\s*secondary\s*,\s*&\[([^\]]+)\]/g)) {
    for (const name of match[1].matchAll(/"([^"]+)"/g)) addSecondary(name[1]);
  }
  for (const match of secondaryPart.matchAll(/\.get\("([^"]+)"\)/g)) {
    addSecondary(match[1]);
  }
  if (/parse_ignore_secondary\(secondary\)/.test(body)) {
    addSecondary("ignoreFunctions");
    addSecondary("ignoreProperties");
  }

  return {
    primaryType,
    primarySample,
    secondaryProps: [],
    secondaryNames,
    exactSecondarySchema: false,
  };
}

// Pull the Known differences section out of Rust docs so it can follow upstream
// README content on generated pages.
function extractKnownDifferences(body) {
  const lines = body.split("\n");
  const start = lines.findIndex((line) =>
    /^## Known differences from stylelint\s*$/.test(line),
  );
  if (start === -1) return null;
  let end = lines.findIndex((line, index) => index > start && /^##\s+/.test(line));
  if (end === -1) end = lines.length;
  const section = lines.slice(start + 1, end).join("\n").trim();
  return section || null;
}

/**
 * Converts an upstream rule README for VitePress: strips the upstream `# Rule`
 * heading and intro paragraph, rewrites relative links to repository URLs or
 * local rule pages, and converts GitHub alert syntax to blockquote labels.
 */
function transformUpstreamReadme(raw, { groupId, slug, spec, knownSlugs, stylisticSlugs }) {
  let text = raw.replace(/^\uFEFF/, "").replace(/\r\n/g, "\n");
  text = text.replace(/<!--[\s\S]*?-->/g, "");
  const lines = text.split("\n");

  const headingIndex = lines.findIndex((line) => /^#\s+/.test(line));
  if (headingIndex !== -1) lines.splice(headingIndex, 1);

  let start = 0;
  while (start < lines.length && lines[start].trim() === "") start++;
  if (
    start < lines.length &&
    !/^(```|~~~|#|\s*[-*+] |\s*\d+\. |>|\||<)/.test(lines[start])
  ) {
    while (start < lines.length && lines[start].trim() !== "") start++;
    while (start < lines.length && lines[start].trim() === "") start++;
  }

  let body = lines.slice(start).join("\n");
  // Guide links and sibling rule READMEs stay in the docs site; other relative
  // paths point back to the upstream repository blob.
  body = body.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (full, label, target) => {
    // VitePress generates lowercase heading IDs.
    if (target.startsWith("#")) return `[${label}](${target.toLowerCase()})`;

    // stylelint.io only documents core rules.
    const coreRule = target.match(/^https:\/\/stylelint\.io\/user-guide\/rules\/([^/#]+)$/);
    if (coreRule && stylisticSlugs.has(coreRule[1])) {
      return `[${label}](/rules/stylistic/${coreRule[1]})`;
    }
    if (/^(https?:|mailto:)/.test(target)) return full;
    const hashIndex = target.indexOf("#");
    const pathPart = hashIndex === -1 ? target : target.slice(0, hashIndex);
    const hash = hashIndex === -1 ? "" : target.slice(hashIndex);

    const guide = pathPart.match(/^(?:\.\.\/)+docs\/user-guide\/(.+?)\.md$/);
    if (guide) {
      return `[${label}](https://stylelint.io/user-guide/${guide[1]}${hash})`;
    }

    const sibling = pathPart.match(/^\.\.\/([^/]+)\/README\.md$/);
    if (sibling && knownSlugs.has(sibling[1])) {
      return `[${label}](/rules/${groupId}/${sibling[1]}${hash})`;
    }

    const resolved = posix
      .resolve("/", spec.rulesDir, slug, pathPart)
      .replace(/^\/+/, "");
    return `[${label}](${spec.repoUrl}/blob/${spec.branch}/${resolved}${hash})`;
  });

  const alertLabels = {
    NOTE: "Note",
    TIP: "Tip",
    IMPORTANT: "Important",
    WARNING: "Warning",
    CAUTION: "Caution",
  };
  body = body.replace(
    /^> \[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\]\s*$/gm,
    (_, kind) => `> **${alertLabels[kind]}:**`,
  );

  return body.trim();
}

function ruleSlug(name, prefix) {
  if (!name.startsWith(prefix)) {
    throw new Error(`Rule "${name}" does not start with expected prefix "${prefix}"`);
  }
  const slug = name.slice(prefix.length);
  if (!/^[a-z0-9-]+$/.test(slug)) {
    throw new Error(`Rule "${name}" has an unsupported slug "${slug}"`);
  }
  return slug;
}

const typedRuleSettings = loadTypedRuleSettings();

const sourceByFile = new Map();
const sourceOf = (file) => {
  if (!sourceByFile.has(file)) sourceByFile.set(file, readFileSync(file, "utf8"));
  return sourceByFile.get(file);
};

const rules = [];
for (const file of walkRustFiles(rulesDir)) {
  const relativePath = relative(rulesDir, file);
  const groupId = relativePath.split(sep)[0];
  if (!GROUPS.some((group) => group.id === groupId)) continue;
  const rule = extractRule(file, groupId);
  if (!rule) continue;

  const typed = typedRuleSettings.get(rule.name);
  if (typed) {
    // selector-max-specificity takes a specificity string, not a generic word.
    const source = typed.primaryType === "string" && rule.name === "selector-max-specificity" ? "0,1,0" : undefined;
    rule.configuration = {
      primaryType: typed.primaryType,
      primarySample: source ?? sampleFromType(typed.primaryType),
      secondaryProps: typed.secondaryProps,
      secondaryNames: [],
      exactSecondarySchema: true,
    };
  } else {
    rule.configuration = inferPluginRuleConfiguration(sourceOf(file), rule);
  }
  rules.push(rule);
}

const groups = GROUPS.map((group) => {
  const groupRules = rules
    .filter((rule) => rule.groupId === group.id)
    .map((rule) => {
      const slug = ruleSlug(rule.name, group.prefix);
      return {
        ...rule,
        slug,
        link: `/rules/${group.id}/${slug}`,
      };
    })
    .sort((left, right) => left.name.localeCompare(right.name));
  return { ...group, rules: groupRules };
});

const seenNames = new Set();
const seenLinks = new Set();

for (const group of groups) {
  for (const rule of group.rules) {
    if (seenNames.has(rule.name)) throw new Error(`Duplicate rule "${rule.name}"`);
    if (seenLinks.has(rule.link)) throw new Error(`Duplicate rule link "${rule.link}"`);
    if (!rule.summary) throw new Error(`Rule "${rule.name}" has no summary`);
    if (!rule.reference) throw new Error(`Rule "${rule.name}" has no reference URL`);
    seenNames.add(rule.name);
    seenLinks.add(rule.link);
  }
}

if (rules.length === 0) throw new Error(`No rules found under ${rulesDir}`);

rmSync(generatedRulesDir, { recursive: true, force: true });
mkdirSync(generatedRulesDir, { recursive: true });

let upstreamDocCount = 0;

const missingUpstreamDocs = [];

const stylisticSlugs = new Set(
  groups.find((group) => group.id === "stylistic").rules.map((rule) => rule.slug),
);

for (const group of groups) {
  const groupDir = join(generatedRulesDir, group.id);
  mkdirSync(groupDir, { recursive: true });
  const knownSlugs = new Set(group.rules.map((rule) => rule.slug));
  const upstreamSpec = UPSTREAM_REPOS[group.id];
  for (const rule of group.rules) {
    const upstreamPath = upstreamSpec
      ? resolve(
          CONFORMANCE_REPOS_DIR,
          upstreamSpec.repo,
          upstreamSpec.rulesDir,
          rule.slug,
          "README.md",
        )
      : null;
    let upstreamBody = null;
    if (upstreamPath && existsSync(upstreamPath)) {
      upstreamBody = transformUpstreamReadme(readFileSync(upstreamPath, "utf8"), {
        groupId: group.id,
        slug: rule.slug,
        spec: upstreamSpec,
        knownSlugs,
        stylisticSlugs,
      });
      if (upstreamBody) upstreamDocCount++;
    }
    if (!upstreamBody) missingUpstreamDocs.push(rule.name);

    // Prefer upstream README content when the conformance checkout is present,
    // but keep oxstyle's Known differences section from the Rust docs.
    let bodyMarkdown = rule.body;
    if (upstreamBody) {
      const knownDifferences = extractKnownDifferences(rule.body);
      bodyMarkdown = [upstreamBody, knownDifferences ? `## Known differences from stylelint\n\n${knownDifferences}` : ""]
        .filter(Boolean)
        .join("\n\n");
    }
    const configuration = [
      "## Configuration",
      "",
      "Configure the rule under `rules` in `.oxstylerc.json`:",
      "",
      "```json",
      JSON.stringify({ rules: { [rule.name]: rule.configuration.primarySample } }, null, 2),
      "```",
      "",
      `<RuleOptions rule="${escapeHtml(rule.name)}" />`,
      "",
    ].join("\n");

    const reference = rule.reference
      ? ["## Reference", "", `[${group.referenceLabel}](${rule.reference})`, ""].join("\n")
      : "";

    const page = [
      "---",
      `title: ${JSON.stringify(rule.name)}`,
      `description: ${JSON.stringify(rule.shortDescription || rule.summary)}`,
      "outline: deep",
      "pageClass: rule-page",
      "---",
      "",
      "<!-- This file is auto-generated by scripts/generate-rules.mjs. Do not edit it manually. -->",
      "",
      `<RuleHeader rule="${escapeHtml(rule.name)}" />`,
      "",
      ...(bodyMarkdown ? [bodyMarkdown, ""] : []),
      configuration,
      ...(reference ? [reference] : []),
    ].join("\n");
    writeFileSync(join(groupDir, `${rule.slug}.md`), page);
  }
}

const indexGroups = groups.filter((group) => group.rules.length > 0);

const indexPage = [
  "---",
  "title: Rules",
  "description: Built-in Oxstyle rules",
  "outline: deep",
  "pageClass: rule-page",
  "---",
  "",
  "<!-- This file is auto-generated by scripts/generate-rules.mjs. Do not edit it manually. -->",
  "",
  "# Rules",
  "",
  `Oxstyle includes ${rules.length} built-in rules across ${indexGroups.length} groups. Filter by group, category, fixability or recommendation, or search by name or description.`,
  "",
  `<RuleExplorer />`,
  "",
].join("\n");

writeFileSync(join(generatedRulesDir, "index.md"), indexPage);

const metadata = {
  total: rules.length,
  groups: groups.map((group) => ({
    id: group.id,
    label: group.label,
    description: group.description,
    referenceLabel: group.referenceLabel,
    rules: group.rules.map((rule) => ({
      name: rule.name,
      link: rule.link,
      summary: rule.summary,
      category: rule.category,
      fix: rule.fix,
      recommended: rule.recommended,
      reference: rule.reference,
      configuration: {
        primaryType: formatRuleType(rule.configuration.primaryType),
        primarySample: rule.configuration.primarySample,
        secondaryProps: rule.configuration.secondaryProps.map((property) => ({
          name: property.name,
          type: formatRuleType(property.type),
        })),
        secondaryNames: rule.configuration.secondaryNames,
        exactSecondarySchema: rule.configuration.exactSecondarySchema,
      },
    })),
  })),
};
writeFileSync(generatedMetaPath, `${JSON.stringify(metadata, null, 2)}\n`);

console.log(
  `Generated ${rules.length} rule pages in docs/rules (${groups
    .map((group) => `${group.label}: ${group.rules.length}`)
    .join(", ")})`,
);
if (upstreamDocCount === 0) {
  console.warn(
    "No upstream rule READMEs found in tasks/conformance/repos; using Rust doc comments. Run `just conformance -- --clone` for the full docs.",
  );
} else if (missingUpstreamDocs.length > 0) {
  console.warn(
    `Upstream READMEs missing for: ${missingUpstreamDocs.join(", ")} (using Rust doc comments).`,
  );
}
