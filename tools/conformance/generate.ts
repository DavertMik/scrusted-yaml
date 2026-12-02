// Generates conformance/ from the read-only reference in reference/scripted-yaml (SPEC 11).
//
//   bun tools/conformance/generate.ts        (from the repository root)
//
// Every answer is computed here, by running scripted-yaml 0.3.0 and feelin: nothing is copied by
// hand. The output is deterministic: running it twice gives the same bytes. conformance/feel/dsntk.json
// is made by dsntk.ts from a download and is left as it is (see conformance/README.md).
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { ListNode, MapNode, type Node, ScalarNode } from '../../reference/scripted-yaml/src/node.ts';
import { Problems } from '../../reference/scripted-yaml/src/problem.ts';
import { SourceReader } from '../../reference/scripted-yaml/src/reader.ts';
import {
  type CaseProblem,
  clean,
  evaluate,
  floaty,
  GENERATOR,
  library,
  markerNames,
  OUT,
  parseYaml,
  problemsOf,
  REF,
  readRef,
  ResolveFailed,
  type Setup,
  slug,
  stringifyYaml,
  tag,
  thrownProblems,
  write,
} from './lib.ts';

// ════════════════════════════════════════════════════════════════════════════════════════════
// Tables: what Scrusted-yaml refuses (SPEC 3.8), the binary-float cases, the variables per file.
// ════════════════════════════════════════════════════════════════════════════════════════════

/** The messages of SPEC 3.8, one per form Scrusted-yaml refuses. */
const REFUSED = {
  equals: 'equals is one `=`',
  not: '`not` is a function: write `not(x)`',
  inThen: 'put the `in` test in brackets: `(x in [..]) and y`',
  js: 'write `and`, `or`, `not(a)`',
  ternary: 'write `if c then a else b`',
  quotes: 'text is in double quotes',
  ifElse: '`if` needs an `else`',
  zero: 'positions start at 1',
  callFilter: 'compare it: `[not(x) = true]`',
  tag: 'a YAML tag (`!x`) is not allowed: put the value in quotes',
  code: 'Scrusted-yaml does not import code. Declare `fileExists(path)` under `$functions` without `!`, and pass it to `resolve`.',
} as const;

/**
 * The examples of docs/examples/ that Scrusted-yaml refuses although feelin accepts them, by file and
 * position (1-based). They go to differs/, not feel/. `feel` is checked against the file, so the
 * table cannot drift. Traps that feelin refuses as well (single quotes, `&&`, ternary, `if` without
 * `else`, `$vars`) stay in feel/ as error cases: both libraries refuse them.
 */
const DIFFERING_EXAMPLES: Record<string, { feel: string; refused: string; why: string }> = {
  '5-traps/1': { feel: 'vars.method == "GET"', refused: REFUSED.equals, why: 'SPEC 2.3 row "a == b"; SPEC 3.8 row "a == b"' },
  '5-traps/5': { feel: 'not prerequisites.testomatio', refused: REFUSED.not, why: 'SPEC 2.3 row "not x without brackets"; SPEC 3.8 row "not x"' },
  '5-traps/8': {
    feel: 'vars.user.role in ["admin", "editor"] and prerequisites.coverage',
    refused: REFUSED.inThen,
    why: 'SPEC 2.3 row "x in [..] and y without brackets"; SPEC 3.8 row "x in [..] and y"',
  },
  '5-traps/9': { feel: 'vars.user.role in ["admin"] or prerequisites.coverage', refused: REFUSED.inThen, why: 'SPEC 2.3 row "x in [..] and y without brackets"; SPEC 3.8 row "x in [..] or y"' },
  '5-traps/19': { feel: 'cart.items[0].name', refused: REFUSED.zero, why: 'SPEC 3.8 row "list[0] with a literal 0"' },
  '5-traps/23': { feel: 'cart.items[not(on_sale)].name', refused: REFUSED.callFilter, why: 'SPEC 3.8 row "a filter that is only a call"' },
  '5-traps/25': {
    feel: 'diff.files[glob(item, "src/**")]',
    refused: REFUSED.callFilter,
    why: 'SPEC 3.8 row "a filter that is only a call"; feelin crashes in the host function at evaluation, Scrusted-yaml refuses at validation',
  },
};

/**
 * Examples where feelin warns and scripted-yaml turns the warning into a resolve error, but SPEC 3.4
 * says the case is "null, not reported": a missing map key. Scrusted-yaml gives the value FEEL gives,
 * with no error (an error only under `strict_nulls`).
 */
const QUIET_EXAMPLES: Record<string, { feel: string; result: unknown; why: string }> = {
  '5-traps/21': { feel: 'cart.items.length', result: [null, null, null, null], why: 'SPEC 3.4 row "A missing map key: {a: 1}.b": null, not reported' },
  '5-traps/34': { feel: 'cart.subtotl > 100', result: null, why: 'SPEC 3.4 row "A missing map key: {a: 1}.b": null, not reported (in a file, a misspelt key of the file is a validation error, 4.3)' },
  '5-traps/37': {
    feel: 'vars.missing_user != null and vars.missing_user.role = "admin"',
    result: false,
    why: 'SPEC 3.4 rows "A missing map key" and "A field of null": null, not reported; in a file, an undeclared variable is a validation warning (4.5)',
  },
};

/**
 * Inputs whose resolve fails in scripted-yaml with a warning of feelin that SPEC 3.4 lists as
 * "null, not reported": they go to differs/ with Scrusted-yaml's result, by the id of the case.
 */
const QUIET_RESOLVES: Record<string, { why: string; result: unknown }> = {
  'scripted-yaml/resolve/a-feel-warning-is-an-error-that-names-the-key': {
    why: 'SPEC 3.4 row "A missing map key: {a: 1}.b": null, not reported; `strict_nulls` makes it an error',
    result: { big: null },
  },
};

/** Answers that depend on binary floating point, beyond the long fractions found by `floaty`. */
const FLOAT: Record<string, string> = {
  'round half down(2.345, 2)': 'feelin computes 2.345 as the double 2.34500000000000019984, which rounds down to 2.35; in decimal 2.345 is exact and rounds half down to 2.34 (SPEC 11)',
};
const FLOAT_LONG = 'the answer has a long fraction computed with binary doubles (an irrational or periodic number); decimals give other last digits';

/** The functions the cookbook examples call that are not FEEL: the application's, as test/examples.test.ts defines them. */
class HostFunctions {
  fileExists = (path: string) => path === 'coverage.tests.yml';
  ownerOf = (service: string) => (service === 'checkout' ? 'payments' : 'platform');
  truncate = (text: string, length: number) => (text.length > length ? `${text.slice(0, length)}…` : text);
  glob = (path: string, pattern: string) => new Bun.Glob(pattern).match(path);
}

type Vars = Record<string, unknown>;
interface VarSet {
  about: string;
  vars: Vars;
}

/** The variables each whole file is resolved with, chosen so every required variable is set and the formulas take their branches. */
const VARS: Record<string, VarSet[]> = {
  'examples/discounts.yml': [
    { about: 'a VIP by ten orders, subtotal 120 (the example of SPEC 11)', vars: { customer: { orders: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10], tags: [] }, cart: { subtotal: 120 } } },
    { about: 'a regular customer with a small order: shipping is charged, no express', vars: { customer: { orders: [1, 2], tags: ['newsletter'] }, cart: { subtotal: 30 } } },
    { about: 'a new customer with a big order: the volume discount wins', vars: { customer: { orders: [], tags: [] }, cart: { subtotal: 250 } } },
    { about: 'a VIP by tag with a big order', vars: { customer: { orders: [], tags: ['vip'] }, cart: { subtotal: 400 } } },
  ],
  'examples/navbar.yml': [
    { about: 'the default plan, free', vars: {} },
    { about: 'the pro plan', vars: { plan: 'pro' } },
    { about: 'the team plan', vars: { plan: 'team' } },
  ],
  'examples/menu.yml': [
    { about: 'the first page, signed out', vars: {} },
    { about: 'an admin on a page in a dropdown of a dropdown', vars: { path: '/products/laptops/gaming', user: { role: 'admin' } } },
    { about: 'a viewer on a page that is not in the menu', vars: { path: '/nowhere', user: { role: 'viewer' } } },
  ],
  'examples/order-states.yml': [
    { about: 'a paid order out of stock cannot ship', vars: { state: 'paid', event: 'ship', order: { total: 20, in_stock: false } } },
    { about: 'cancelling a paid order refunds it', vars: { state: 'paid', event: 'cancel', order: { total: 20, in_stock: true } } },
    { about: 'no event: only what may happen', vars: { order: { total: 5, in_stock: true } } },
  ],
  'examples/rpg.yml': [
    {
      about: 'a knight of level 12 without gear',
      vars: { hero: { name: 'Sir Ada', class: 'knight', level: 12, might: 18, intellect: 8, personality: 9, endurance: 16, accuracy: 13, speed: 11, luck: 10 } },
    },
    {
      about: 'a sorcerer of level 6 with gear',
      vars: {
        hero: { name: 'Mira', class: 'sorcerer', level: 6, might: 7, intellect: 19, personality: 12, endurance: 9, accuracy: 12, speed: 14, luck: 17 },
        gear: [
          { stat: 'intellect', amount: 3 },
          { stat: 'armor', amount: 5 },
          { stat: 'fire', amount: 10 },
          { stat: 'damage', amount: 4 },
          { stat: 'intellect', amount: 1 },
        ],
      },
    },
    {
      about: 'a cleric of level 3',
      vars: { hero: { name: 'Bo', class: 'cleric', level: 3, might: 10, intellect: 10, personality: 18, endurance: 12, accuracy: 9, speed: 8, luck: 6 }, gear: [{ stat: 'mind', amount: 2 }] },
    },
  ],
  'examples/shop.yml': [
    {
      about: 'the cart of docs/examples/data.yml on 25 November, in the Netherlands',
      vars: {
        cart: {
          subtotal: 103,
          weight: 4,
          items: [
            { name: 'Dune', category: 'books', price: 12, qty: 2, on_sale: false },
            { name: 'Lamp', category: 'home', price: 40, qty: 1, on_sale: false },
            { name: 'Emma', category: 'books', price: 8, qty: 3, on_sale: true },
            { name: 'Socks', category: 'socks', price: 5, qty: 3, on_sale: false },
          ],
        },
        customer: { orders: [1001, 1002], tags: ['vip', 'newsletter'] },
        destination: { country: 'NL', city: 'Utrecht' },
        today: { year: 2026, month: 11, day: 25 },
      },
    },
    {
      about: 'a heavy summer order abroad: socks, a camera and a lens, a first order',
      vars: {
        cart: {
          subtotal: 640,
          weight: 25,
          items: [
            { name: 'Wool', category: 'socks', price: 6, on_sale: false },
            { name: 'Cotton', category: 'socks', price: 4, on_sale: false },
            { name: 'Silk', category: 'socks', price: 9, on_sale: false },
            { name: 'Bamboo', category: 'socks', price: 5, on_sale: true },
            { name: 'Linen', category: 'socks', price: 7, on_sale: false },
            { name: 'Merino', category: 'socks', price: 8, on_sale: false },
            { name: 'X100', category: 'camera', price: 450, on_sale: false },
            { name: '35mm', category: 'lens', price: 151, on_sale: false },
          ],
        },
        customer: { orders: [], tags: [] },
        destination: { country: 'US', city: 'Boston' },
        today: { year: 2026, month: 7, day: 3 },
      },
    },
    {
      about: 'an empty cart',
      vars: { cart: { subtotal: 0, weight: 0, items: [] }, customer: { orders: [], tags: [] }, destination: { country: 'BE' }, today: { year: 2026, month: 1, day: 1 } },
    },
  ],
  'examples/signup.yml': [
    { about: 'no values at all: the empty form', vars: {} },
    { about: 'good values', vars: { values: { email: 'ada@example.com', password: 'secret123', confirm: 'secret123', age: 36, plan: 'team', company: 'Acme' } } },
    { about: 'wrong values in every field', vars: { values: { email: 'ada', password: 'short', confirm: 'other', age: 'abc', plan: 'gold' } } },
    { about: 'a number given as text, too big; a plan without company', vars: { values: { email: 'a@b.co', password: 'longenough', confirm: 'longenough', age: '130', plan: 'free' } } },
  ],
  'examples/ui.yml': [
    { about: 'signed out, free plan', vars: {} },
    { about: 'an admin on the pro plan with two beta flags', vars: { user: { name: 'Ada', role: 'admin' }, plan: 'pro', flags: ['search', 'ai'] } },
    { about: 'a viewer on the free plan', vars: { user: { name: 'Bob', role: 'viewer' } } },
  ],
  'examples/pipelines/api-testing.yml': [
    { about: 'only the stage folder', vars: { STAGE_DIR: '/tmp/stage' } },
    {
      about: 'everything set',
      vars: { STAGE_DIR: '/tmp/stage', EXPLORBOT_URL: 'https://staging.example.com', OPENAPI_SPEC: 'openapi.yml', EXPLORBOT_AUTH: 'Bearer x', EXPLORBOT_AI_PROVIDER: 'openai', EXPLORBOT_VERSION: '1.2.0' },
    },
  ],
  'examples/pipelines/pipeline.dsl.yml': [{ about: 'a DSL file gives no value; its own required variable STAGE_DIR is set', vars: { STAGE_DIR: '/tmp/stage' } }],
  'test/parsers/pipeline/fixtures/pipeline.dsl.yml': [{ about: 'a DSL file gives no value; its own required variable STAGE_DIR is set', vars: { STAGE_DIR: '/tmp/stage' } }],
  'examples/pipelines/web-testing.yml': [
    { about: 'only the stage folder', vars: { STAGE_DIR: '/tmp/stage' } },
    { about: 'a staging URL and an AI provider', vars: { STAGE_DIR: '/tmp/stage', EXPLORBOT_URL: 'https://staging.example.com', EXPLORBOT_AI_PROVIDER: 'openai' } },
  ],
  'examples/pipelines/web-testing-smoke.yml': [
    { about: 'a release branch with a staging URL', vars: { STAGE_DIR: '/tmp/stage', GIT_BRANCH: 'release/2.4', EXPLORBOT_URL: 'https://staging.example.com', EXPLORBOT_AI_PROVIDER: 'openai' } },
    { about: 'the main branch, with a Slack hook', vars: { STAGE_DIR: '/tmp/stage', GIT_BRANCH: 'main', SLACK_HOOK: 'https://hooks.example.com/x' } },
  ],
  'examples/pipelines/regression.yml': [{ about: 'a Testomat.io project and a test command', vars: { STAGE_DIR: '/tmp/stage', TESTOMATIO: 'key', TEST_COMMAND: 'npx playwright test' } }],
  'examples/router.yml': [
    { about: 'an editor of the project (test/files.test.ts)', vars: { user: { role: 'editor', projects: ['shop'] }, method: 'PATCH', project: 'shop', token: 't', test: 1, run: 2, member: 3 } },
  ],
  'templates/forms.yml': [{ about: 'the template alone: no fields', vars: {} }],
  'templates/navigation-ui.yml': [
    { about: 'the template alone: an empty menu', vars: {} },
    { about: 'a path, and still no menu', vars: { path: '/x' } },
  ],
  'templates/state-machine.yml': [
    { about: 'the template alone: no transitions', vars: { state: 'draft' } },
    { about: 'an event no transition takes', vars: { state: 'a', event: 'go' } },
  ],
  'test/fixtures/base.yml': [
    { about: 'the default level', vars: {} },
    { about: 'level 0: the build stage is off', vars: { LEVEL: 0 } },
  ],
  'test/fixtures/cli/good.yml': [
    { about: 'as `parse good.yml --markers sh --var URL=https://x.test`', vars: { URL: 'https://x.test' } },
    { about: 'as `--var URL=a=b --var BRANCH=dev`', vars: { URL: 'a=b', BRANCH: 'dev' } },
    { about: 'no variables', vars: {} },
  ],
  'test/fixtures/cli/typed.yml': [
    { about: 'as `parse typed.yml --vars vars.json --var label=cli`', vars: { amount: 4, items: ['a', 'b', 'c'], label: 'cli' } },
    { about: 'as `parse typed.yml`: required variables missing', vars: {} },
    { about: 'a number given as text', vars: { amount: '4', items: [] } },
  ],
  'test/fixtures/cli/failing.yml': [{ about: 'a big order', vars: { subtotal: 240 } }],
  'test/fixtures/cli/tested.yml': [{ about: 'a big order', vars: { subtotal: 300 } }],
  'test/parsers/pipeline/fixtures/release.yml': [
    { about: 'the stage folder only', vars: { STAGE_DIR: '/tmp/stage' } },
    { about: 'an npm token and a node version', vars: { STAGE_DIR: '/tmp/stage', NPM_TOKEN: 'npm_x', NODE_VERSION: '20', GIT_BRANCH: 'release/1.0' } },
  ],
  'test/parsers/ui/fixtures/dashboard.yml': [
    { about: 'signed out', vars: {} },
    { about: 'signed in with two projects, dark theme', vars: { user: { name: 'Ada', role: 'admin' }, projects: [{ name: 'shop', failed: 3, archived: false }, { name: 'blog', failed: 0, archived: false }, { name: 'docs', failed: 1, archived: true }], theme: 'dark' } },
  ],
  'test/parsers/router/fixtures/router.yml': [{ about: 'a member of the project', vars: { user: { role: 'editor', projects: ['shop'] }, method: 'GET', project: 'shop', run: 1 } }],
};

/** Markers a file is checked with, where it differs from "every marker the file uses": the problem fixtures, as their tests register them. */
const MARKERS: Record<string, string[]> = {
  'test/fixtures/cli/bad.yml': ['sh'],
  'test/fixtures/cli/warn.yml': [],
  'test/parsers/pipeline/fixtures/broken.yml': ['sh'],
};

/** Inputs where a cli test registers fewer markers than the file uses: a problem case besides the file case. */
const EXTRA_PROBLEM_SETUPS: { file: string; markers: string[]; test: string }[] = [
  { file: 'test/fixtures/cli/good.yml', markers: [], test: 'test/cli.test.ts: a marker is known only when it is named' },
];

// ════════════════════════════════════════════════════════════════════════════════════════════
// Formulas: what Scrusted-yaml refuses (SPEC 3.8), found in the files of a case.
// ════════════════════════════════════════════════════════════════════════════════════════════

/** The rules of SPEC 3.8, over a formula whose strings and comments are blanked. */
const RULES: [RegExp, string][] = [
  [/==/, REFUSED.equals],
  [/&&|\|\||!(?!=)/, REFUSED.js],
  [/\bnot\s+(?!\()[A-Za-z_]/, REFUSED.not],
  [/\bin\s*\[[^\]]*\]\s*(and|or)\b/, REFUSED.inThen],
  [/\?/, REFUSED.ternary],
  [/'/, REFUSED.quotes],
  [/[\w)\]]\s*\[\s*0\s*\]/, REFUSED.zero],
  [/[\w)\]]\s*\[\s*[A-Za-z_][\w ]*\([^()[\]]*\)\s*\]/, REFUSED.callFilter],
];

function blank(formula: string): string {
  return formula
    .replace(/"(?:[^"\\]|\\.)*"/g, '""')
    .replace(/\/\/[^\n]*/g, '')
    .replace(/\/\*[\s\S]*?\*\//g, '');
}

/** The SPEC 3.8 messages for one formula, empty when Scrusted-yaml reads it. */
export function refusedIn(formula: string): string[] {
  const text = blank(formula);
  const found = RULES.filter(([rule]) => rule.test(text)).map(([, message]) => message);
  const ifs = text.match(/\bif\b/g)?.length ?? 0;
  const elses = text.match(/\belse\b/g)?.length ?? 0;
  if (ifs > elses) found.push(REFUSED.ifElse);
  return found;
}

/** Every formula and `{{ }}` block of the YAML files of a case that Scrusted-yaml refuses, as the problems it reports. */
function refusals(texts: Record<string, string>, computed: string[]): CaseProblem[] {
  const found: CaseProblem[] = [];
  for (const [file, text] of Object.entries(texts)) {
    if (/\.(ts|js|md)$/.test(file)) continue;
    const root = SourceReader.for(text, file, new Problems()).read();
    if (!root) continue;
    const add = (at: { line: number; path(): string }, messages: string[]) => {
      for (const message of messages) found.push({ file, line: at.line, key: at.path(), severity: 'error', message });
    };
    const walk = (node: Node): void => {
      if (node instanceof MapNode) {
        for (const entry of node.entries) {
          if (entry.name === '$tests') continue;
          // A marked value is the application's: nothing in it is read, unless the marker is computed.
          if (entry.key.kind === 'marked' && !computed.includes(entry.key.marker!)) continue;
          if (entry.key.kind === 'formula' && entry.value instanceof ScalarNode) add(entry, refusedIn(String(entry.value.source)));
          else walk(entry.value);
        }
      } else if (node instanceof ListNode) {
        node.items.forEach(walk);
      } else if (node instanceof ScalarNode && typeof node.value === 'string' && node.value.includes('{{')) {
        for (const block of node.value.matchAll(/\{\{([\s\S]*?)\}\}/g)) add(node.entry ?? node, refusedIn(block[1]!));
      }
    };
    walk(root);
  }
  return found;
}

/** YAML tags that scripted-yaml drops with a warning: Scrusted-yaml refuses them (SPEC 2.3, 4.12). */
const tagProblems = (problems: CaseProblem[]): CaseProblem[] =>
  problems.filter((problem) => problem.message.startsWith('Unresolved tag')).map((problem) => ({ ...problem, severity: 'error', message: REFUSED.tag }));

/** Imports of code or Markdown, which Scrusted-yaml refuses (SPEC 2.2): the line of each import entry. */
function codeImports(texts: Record<string, string>): CaseProblem[] {
  const found: CaseProblem[] = [];
  for (const [file, text] of Object.entries(texts)) {
    if (/\.(ts|js|md)$/.test(file)) continue;
    const root = SourceReader.for(text, file, new Problems()).read();
    const imports = root?.get('$import')?.value;
    if (!(imports instanceof MapNode)) continue;
    for (const entry of imports.entries) {
      if (/\.(ts|js|md)$/.test(entry.name)) found.push({ file, line: entry.line, key: entry.path(), severity: 'error', message: REFUSED.code });
    }
  }
  return found;
}

// ════════════════════════════════════════════════════════════════════════════════════════════
// 1. feel/
// ════════════════════════════════════════════════════════════════════════════════════════════

interface FeelAnswer {
  result: unknown;
  warns: boolean;
  error: boolean;
  /** feelin's warnings, by type. */
  warnings?: { type: string; message: string }[];
  /** Whether scripted-yaml reports it at resolve: any warning but reading a field of null (SPEC 3.4). */
  reported?: boolean;
  message?: string;
}

function feel(source: string, context: Record<string, unknown>): FeelAnswer {
  try {
    const { value, warnings } = evaluate(source, context);
    const list = warnings.map((warning: { type: string; message: string }) => ({ type: warning.type, message: warning.message }));
    const reported = warnings.some((warning: { type: string; details?: { values?: { target?: unknown } } }) => !(warning.type === 'NO_PROPERTY_FOUND' && warning.details?.values?.target === null));
    return { result: tag(value), warns: warnings.length > 0, error: false, warnings: list, reported };
  } catch (error) {
    return { result: null, warns: false, error: true, message: (error as Error).message };
  }
}

const counts: Record<string, number> = {};
const count = (folder: string, by = 1) => {
  counts[folder] = (counts[folder] ?? 0) + by;
};

interface Differ {
  name: string;
  body: Record<string, unknown>;
}
const differs: Differ[] = [];

function feelExamples(): void {
  const shared = parseYaml(readRef('docs/examples/data.yml')) as Record<string, unknown>;
  const cases: Record<string, unknown>[] = [];
  const files = readdirSync(join(REF, 'docs/examples'))
    .filter((name) => /^\d.*\.yml$/.test(name))
    .sort();
  const seen = new Set<string>();
  for (const file of files) {
    const stem = file.slice(0, -4);
    const examples = (parseYaml(readRef(`docs/examples/${file}`)) as { examples: { about: string; feel: string; data?: Record<string, unknown>; result?: unknown; error?: boolean }[] }).examples;
    examples.forEach((example, index) => {
      const id = `${stem}/${index + 1}`;
      const context = { ...shared, ...new HostFunctions(), ...example.data };
      const answer = feel(example.feel, context);
      const differing = DIFFERING_EXAMPLES[id];
      const refused = refusedIn(example.feel);
      const quiet = QUIET_EXAMPLES[id];
      if (quiet) {
        if (quiet.feel !== example.feel) throw new Error(`${id} is no longer "${quiet.feel}" but "${example.feel}": update QUIET_EXAMPLES`);
        if (!answer.reported) throw new Error(`${id}: scripted-yaml no longer reports "${example.feel}": remove it from QUIET_EXAMPLES`);
        seen.add(id);
        differs.push({
          name: `docs-examples-${stem}-${index + 1}`,
          body: {
            id: `examples/${id}`,
            why: quiet.why,
            about: example.about,
            feel: example.feel,
            ...(example.data ? { data: tag(example.data) } : {}),
            context: 'the context of feel/examples.json (docs/examples/data.yml and the host functions)',
            scriptedYaml: answer,
            scrusted: { result: tag(quiet.result) },
          },
        });
        return;
      }
      if (differing) {
        if (differing.feel !== example.feel) throw new Error(`${id} is no longer "${differing.feel}" but "${example.feel}": update DIFFERING_EXAMPLES`);
        if (!refused.includes(differing.refused)) throw new Error(`${id}: the rules of RULES do not find "${differing.refused}" in ${example.feel}`);
        seen.add(id);
        differs.push({
          name: `docs-examples-${stem}-${index + 1}`,
          body: {
            id: `examples/${id}`,
            why: differing.why,
            about: example.about,
            feel: example.feel,
            ...(example.data ? { data: tag(example.data) } : {}),
            context: 'the context of feel/examples.json (docs/examples/data.yml and the host functions)',
            scriptedYaml: answer,
            scrusted: { refused: differing.refused },
          },
        });
        return;
      }
      if (refused.length > 0 && !answer.error) throw new Error(`${id}: "${example.feel}" is refused by Scrusted-yaml (${refused.join('; ')}) and accepted by feelin: add it to DIFFERING_EXAMPLES`);
      const float = floaty(answer.result);
      cases.push({
        id,
        about: example.about,
        feel: example.feel,
        ...(example.data ? { data: tag(example.data) } : {}),
        ...answer,
        ...(float ? { float: true, why: FLOAT_LONG } : {}),
      });
    });
  }
  for (const id of [...Object.keys(DIFFERING_EXAMPLES), ...Object.keys(QUIET_EXAMPLES)]) if (!seen.has(id)) throw new Error(`DIFFERING_EXAMPLES names ${id}, which is not an example`);
  write('feel/examples.json', { generator: GENERATOR, source: 'docs/examples/[1-6]*.yml', context: tag(shared), cases });
  count('feel/examples.json', cases.length);
}

/** Inputs for the one-word text functions, which must match change-case and @sindresorhus/slugify exactly (SPEC 3.6). */
const TRICKY_TEXTS = [
  '',
  ' ',
  '  Summer Sale ',
  'summer sale',
  'Summer Sale: 50% off!',
  'order lineItems',
  'order line_items',
  'XMLHttpRequest',
  'getHTTPResponseCode',
  'HTML5 parser',
  'iOS app',
  'version2Update',
  'v2.4.1-beta',
  '123 numbers 456',
  'a1b2c3',
  'ABC123def',
  'already_snake_case',
  'kebab-case-text',
  'camelCaseText',
  'PascalCaseText',
  'Title Case Text',
  'CONSTANT_CASE',
  'mixed_Case-separators here',
  '  multiple   spaces  ',
  'tab\tand\nnewline',
  'dots.and.dots',
  'foo--bar__baz',
  "I'm here, aren't I?",
  'Rock & Roll',
  '50% off @ the shop #1',
  'ÄÖÜ äöü ß',
  'Straße',
  'Crème Brûlée',
  'café-au-lait',
  'naïve résumé',
  'ÉCOLE',
  'İstanbul',
  'Ølberg Æble',
  'Łódź',
  'Привет мир',
  'Ελληνικά',
  '日本語 テキスト',
  'emoji 🎉 party',
  '😀',
  'x',
  'X',
];
const TEXT_FUNCTIONS = ['trim', 'lowercase', 'uppercase', 'capitalize', 'slug', 'snakecase', 'kebabcase', 'camelcase', 'pascalcase', 'titlecase'];

/** A formula computed as test/functions-doc.test.ts does: through the library, as the only key of a file. */
async function throughLibrary(call: string): Promise<FeelAnswer> {
  const text = stringifyYaml({ 'x!': call });
  try {
    const document = await library({ 'x.yml': text }, { markers: [], computed: [], strict: false }).loadText(text, { file: 'x.yml' });
    return { result: tag(document.resolve({ vars: {} }).x), warns: false, error: false };
  } catch (error) {
    return { result: null, warns: false, error: true, message: thrownProblems(error).map((problem) => problem.message).join('\n') };
  }
}

const feelString = (text: string) => JSON.stringify(text);

async function feelFunctions(): Promise<void> {
  const page = readRef('docs/functions.md');
  const rows = [...page.matchAll(/^\| `(.+)` \| `(.+)` \|$/gm)].map((match) => ({ call: match[1]!, result: match[2]! }));
  const cases: Record<string, unknown>[] = [];
  for (const [index, row] of rows.entries()) {
    const answer = await throughLibrary(row.call);
    const why = FLOAT[row.call] ?? (floaty(answer.result) ? FLOAT_LONG : undefined);
    cases.push({ id: `functions/${index + 1}`, about: `docs/functions.md, row ${index + 1}`, feel: row.call, ...answer, ...(why ? { float: true, why } : {}), doc: row.result });
  }
  for (const name of TEXT_FUNCTIONS) {
    for (const [index, text] of TRICKY_TEXTS.entries()) {
      const call = `${name}(${feelString(text)})`;
      cases.push({ id: `text/${name}/${index + 1}`, about: `${name} of a tricky text (SPEC 3.6)`, feel: call, ...(await throughLibrary(call)) });
    }
    for (const [index, other] of ['null', '42', 'true', '["a"]'].entries()) {
      const call = `${name}(${other})`;
      cases.push({ id: `text/${name}/not-text-${index + 1}`, about: `${name} of a value that is not text is null`, feel: call, ...(await throughLibrary(call)) });
    }
  }
  write('feel/functions.json', { generator: GENERATOR, source: 'docs/functions.md, and tricky texts for the one-word text functions', context: {}, cases });
  count('feel/functions.json', cases.length);
}

function feelDiffers(): void {
  const both = (formula: string) => feel(formula, {});
  differs.push({
    name: 'numbers-0-1-plus-0-2',
    body: {
      id: 'numbers/0.1+0.2',
      why: 'SPEC 2.3 row "Numbers": JavaScript doubles in scripted-yaml, decimals in Scrusted-yaml',
      feel: '0.1 + 0.2 = 0.3',
      scriptedYaml: both('0.1 + 0.2 = 0.3'),
      scrusted: { result: true },
    },
  });
  differs.push({
    name: 'numbers-0-1-plus-0-2-sum',
    body: { id: 'numbers/0.1+0.2-sum', why: 'SPEC 2.3 row "Numbers"', feel: '0.1 + 0.2', scriptedYaml: both('0.1 + 0.2'), scrusted: { result: 0.3 } },
  });
  differs.push({
    name: 'numbers-round-half-down',
    body: { id: 'numbers/round-half-down', why: `SPEC 11: ${FLOAT['round half down(2.345, 2)']}`, feel: 'round half down(2.345, 2)', scriptedYaml: both('round half down(2.345, 2)'), scrusted: { result: 2.34 } },
  });
}

// ════════════════════════════════════════════════════════════════════════════════════════════
// 2.–3. files/ and problems/
// ════════════════════════════════════════════════════════════════════════════════════════════

interface Input {
  /** The entry file, and the texts of every file it may name. */
  file: string;
  texts: Record<string, string>;
  setup: Setup;
}

interface Run {
  files: Record<string, string>;
  problems: CaseProblem[];
  load?: CaseProblem[];
  results: { vars: Vars; result?: unknown; resolveError?: CaseProblem[] }[];
  tests?: { about: string; passed: boolean; failures: string[] }[];
  merged?: unknown;
}

const isPatch = (text: string) => /^\$extends:/m.test(text);

/** Validates, loads and resolves one input with each set of variables, as scripted-yaml does. */
async function run(input: Input, varSets: Vars[], modules = false): Promise<Run> {
  const texts = { ...input.texts };
  const lib = library(texts, input.setup, modules);
  const problems = problemsOf(lib.validate(input.file));
  const out: Run = { files: texts, problems, results: [] };
  if (problems.some((problem) => problem.severity === 'error')) return out;
  let document: Awaited<ReturnType<typeof lib.load>>;
  try {
    document = await lib.load(input.file);
  } catch (error) {
    out.load = thrownProblems(error);
    return out;
  }
  for (const vars of varSets) {
    try {
      out.results.push({ vars, result: tag(document.resolve({ vars: structuredClone(vars) })) });
    } catch (error) {
      if (!(error instanceof ResolveFailed)) throw error;
      out.results.push({ vars, resolveError: thrownProblems(error) });
    }
  }
  const tests = document.test();
  if (tests.length > 0) out.tests = tests.map((test) => ({ about: test.about, passed: test.passed, failures: test.failures }));
  if (isPatch(texts[input.file] ?? '')) out.merged = tag(document.merged());
  return out;
}

/** The files of a case: the entry first, then the others by name. */
function ordered(files: Record<string, string>, entry: string): Record<string, string> {
  const out: Record<string, string> = { [entry]: files[entry]! };
  for (const name of Object.keys(files).sort()) if (name !== entry) out[name] = files[name]!;
  return out;
}

/** The tests of a file's `$tests`, as data. */
function testsOf(text: string): { about?: string; vars?: Vars }[] {
  try {
    const data = parseYaml(text) as { $tests?: unknown };
    return Array.isArray(data?.$tests) ? data.$tests : [];
  } catch {
    return [];
  }
}

const setupBody = (setup: Setup) => ({ markers: setup.markers, computed: setup.computed, strict: setup.strict });

let fileCases = 0;
let problemCases = 0;

/** The content of a case without its names: two cases with the same content are written once, the first. */
const written = new Set<string>();
function duplicate(folder: string, body: Record<string, unknown>): boolean {
  const { id: _id, test: _test, about: _about, ...content } = body;
  const key = `${folder} ${JSON.stringify(content)}`;
  if (written.has(key)) return true;
  written.add(key);
  return false;
}

const fileNames = new Set<string>();
function writeFileCase(name: string, body: Record<string, unknown>): void {
  if (duplicate('files', body)) return;
  let unique = name;
  for (let n = 2; fileNames.has(unique); n++) unique = `${name}-${n}`;
  fileNames.add(unique);
  write(`files/${unique}.json`, body);
  fileCases++;
}

const problemNames = new Set<string>();
function writeProblemCase(id: string, body: Record<string, unknown>): void {
  if (duplicate('problems', body)) return;
  let name = id.replace(/\//g, '.');
  for (let n = 2; problemNames.has(name); n++) name = `${id.replace(/\//g, '.')}-${n}`;
  problemNames.add(name);
  write(`problems/${name}.json`, { id, ...body });
  problemCases++;
}

/**
 * Where an input goes when Scrusted-yaml answers it otherwise: an import of code or Markdown, a YAML
 * tag, or a formula SPEC 3.8 refuses that scripted-yaml does not already refuse on the same line.
 */
function scrustedRefuses(texts: Record<string, string>, problems: CaseProblem[], computed: string[]): { why: string; problems: CaseProblem[] } | undefined {
  const code = codeImports(texts);
  if (code.length > 0) return { why: 'SPEC 2.2: no $import of .ts, .js or .md', problems: code };
  const tags = tagProblems(problems);
  if (tags.length > 0) return { why: 'SPEC 2.3 row "A value that starts with !x (a YAML tag)"; SPEC 4.12', problems: tags };
  const errors = problems.filter((problem) => problem.severity === 'error');
  const refused = refusals(texts, computed).filter((refusal) => !errors.some((error) => error.file === refusal.file && error.line === refusal.line));
  if (refused.length > 0) return { why: 'SPEC 3.8: a form scripted-yaml accepts and Scrusted-yaml refuses at validation', problems: refused };
  return undefined;
}

/** One input with its variable sets: a files/ case per set, or a problems/ case; differs/ when Scrusted-yaml refuses it. */
async function emit(input: Input, sets: VarSet[], naming: { file: string; problem: string; test?: string; about?: string }, resolveFailures: 'files' | 'problems'): Promise<void> {
  const answer = await run(input, sets.map((set) => set.vars), true);
  const refused = scrustedRefuses(answer.files, answer.problems, input.setup.computed);
  if (refused) {
    differs.push({
      name: naming.file,
      body: {
        id: naming.problem,
        why: refused.why,
        ...(naming.test ? { test: naming.test } : {}),
        file: input.file,
        files: ordered(answer.files, input.file),
        ...setupBody(input.setup),
        scriptedYaml: {
          problems: answer.problems,
          ...(answer.load ? { loadError: answer.load } : {}),
          ...(answer.results.length > 0 ? { results: answer.results.map((one) => ({ vars: tag(one.vars), ...(one.resolveError ? { resolveError: one.resolveError } : { result: one.result }) })) } : {}),
        },
        scrusted: { problems: refused.problems.map(({ file, line, key, severity, message }) => ({ file, line, key, severity, message })) },
      },
    });
    return;
  }
  // The answer without modules: the same, since no file imports one.
  const files = ordered(answer.files, input.file);
  const common = { ...(naming.test ? { test: naming.test } : {}), file: input.file, files, ...setupBody(input.setup) };
  if (answer.problems.length > 0) writeProblemCase(naming.problem, { ...common, stage: 'validate', problems: answer.problems });
  if (answer.problems.some((problem) => problem.severity === 'error')) return;
  if (answer.load) {
    writeProblemCase(naming.problem, { ...common, stage: 'load', problems: answer.load });
    return;
  }
  let index = 0;
  for (const [n, one] of answer.results.entries()) {
    const quiet = QUIET_RESOLVES[naming.problem];
    if (one.resolveError && quiet) {
      differs.push({
        name: naming.file,
        body: { id: naming.problem, why: quiet.why, ...common, vars: tag(one.vars), scriptedYaml: { resolveError: one.resolveError }, scrusted: { result: tag(quiet.result) } },
      });
      continue;
    }
    if (one.resolveError && resolveFailures === 'problems') {
      writeProblemCase(naming.problem, { ...common, stage: 'resolve', vars: tag(one.vars), functions: [], problems: one.resolveError });
      continue;
    }
    index++;
    writeFileCase(`${naming.file}${answer.results.length > 1 || resolveFailures === 'files' ? `-${index}` : ''}`, {
      id: `${naming.problem}${answer.results.length > 1 || resolveFailures === 'files' ? `/${index}` : ''}`,
      about: sets[n]!.about,
      ...common,
      vars: tag(one.vars),
      functions: [],
      problems: answer.problems,
      ...(one.resolveError ? { resolveError: one.resolveError } : { result: one.result }),
      ...(answer.tests ? { tests: answer.tests } : {}),
      ...(answer.merged !== undefined ? { merged: answer.merged } : {}),
    });
  }
}

/** Every .yml under a folder of the reference, by path. */
function ymlFiles(folder: string): string[] {
  const found: string[] = [];
  const walk = (dir: string) => {
    for (const name of readdirSync(join(REF, dir)).sort()) {
      const path = `${dir}/${name}`;
      if (statSync(join(REF, path)).isDirectory()) walk(path);
      else if (name.endsWith('.yml')) found.push(path);
    }
  };
  walk(folder);
  return found;
}

/** The texts a file on disk names, followed through $extends, $dsl and $import, read from the reference. */
function siblings(file: string): Record<string, string> {
  const texts: Record<string, string> = {};
  const visit = (name: string) => {
    if (name in texts || name.startsWith('scripted-yaml/')) return;
    let text: string;
    try {
      text = readRef(name);
    } catch {
      return;
    }
    texts[name] = text;
    if (!/\.ya?ml$/.test(name)) return;
    let data: Record<string, unknown> | undefined;
    try {
      data = parseYaml(text) as Record<string, unknown>;
    } catch {
      return;
    }
    if (!data || typeof data !== 'object') return;
    const named: string[] = [];
    for (const key of ['$extends', '$dsl']) if (typeof data[key] === 'string') named.push(data[key] as string);
    if (data.$import && typeof data.$import === 'object') named.push(...Object.keys(data.$import));
    for (const path of named) {
      if (path.startsWith('scripted-yaml/')) continue;
      const target = join(name, '..', path).replace(/^\.\//, '');
      visit(target);
    }
  };
  visit(file);
  return texts;
}

/** The markers a case registers: every marker its files use. */
function markersOf(texts: Record<string, string>): string[] {
  const names = new Set<string>();
  for (const [file, text] of Object.entries(texts)) if (/\.ya?ml$/.test(file)) for (const name of markerNames(text, parseYaml)) names.add(name);
  return [...names].sort();
}

async function wholeFiles(): Promise<void> {
  const entries = [
    ...ymlFiles('examples'),
    ...ymlFiles('templates'),
    ...ymlFiles('test/fixtures'),
    ...['markdown', 'pipeline', 'router', 'shop', 'ui'].flatMap((parser) => ymlFiles(`test/parsers/${parser}/fixtures`)),
  ];
  for (const file of entries) {
    const texts = siblings(file);
    // Templates are named the way a file names them, so the problems name them the same way.
    const withTemplates: Record<string, string> = { ...texts };
    const setup: Setup = { markers: MARKERS[file] ?? markersOf(texts), computed: [], strict: false };
    const base = file.replace(/\.yml$/, '').replace(/^test\/fixtures\//, 'fixtures/').replace(/^test\/parsers\//, 'parsers/').replace(/\/fixtures\//, '/');
    const name = slug(base.replace(/\//g, ' '), 80);
    const own = testsOf(texts[file]!);
    const sets: VarSet[] = [
      ...own.map((test, index) => ({ about: `$tests[${index + 1}]: ${test.about ?? `test ${index + 1}`}`, vars: (test.vars ?? {}) as Vars })),
      ...(VARS[file] ?? (own.length > 0 ? [] : [{ about: 'no variables', vars: {} }])),
    ];
    await emit({ file, texts: withTemplates, setup }, sets, { file: name, problem: base }, 'files');
  }
  for (const extra of EXTRA_PROBLEM_SETUPS) {
    const texts = siblings(extra.file);
    const answer = await run({ file: extra.file, texts, setup: { markers: extra.markers, computed: [], strict: false } }, []);
    writeProblemCase(`cli/${slug(extra.test.split(': ')[1]!)}`, {
      test: extra.test,
      file: extra.file,
      files: ordered(answer.files, extra.file),
      markers: extra.markers,
      computed: [],
      strict: false,
      stage: 'validate',
      problems: answer.problems,
    });
  }
}

/** Cases Scrusted-yaml answers otherwise that are written here, not found in a file of the reference. */
async function fileDiffers(): Promise<void> {
  const lazy = [
    '# A reference in an `if` branch that is not taken (SPEC 2.3, 4.4).',
    '$vars:',
    '  user: { optional: true }',
    'signed_in!: vars.user != null',
    'account:',
    '  $if!: signed_in',
    "  greeting!: '\"Welcome back, \" + vars.user.name'",
    'title!: if signed_in then account.greeting else "Welcome"',
    '',
  ].join('\n');
  const setup: Setup = { markers: [], computed: [], strict: false };
  const answer = await run({ file: 'x.yml', texts: { 'x.yml': lazy }, setup }, [{}, { user: { name: 'Ada' } }]);
  differs.push({
    name: 'lazy-if-branch-not-taken',
    body: {
      id: 'lazy/if-branch-not-taken',
      why: 'SPEC 2.3 row "A reference in an if branch not taken": feelin reads every name first, so scripted-yaml computes account.greeting and fails; Scrusted-yaml computes only the branch taken',
      file: 'x.yml',
      files: { 'x.yml': lazy },
      ...setupBody(setup),
      scriptedYaml: { problems: answer.problems, results: answer.results.map((one) => ({ vars: tag(one.vars), ...(one.resolveError ? { resolveError: one.resolveError } : { result: one.result }) })) },
      scrusted: {
        results: [
          { vars: {}, result: { signed_in: false, title: 'Welcome' } },
          { vars: { user: { name: 'Ada' } }, result: answer.results[1]!.result },
        ],
      },
    },
  });
  const tagged = 'note: !x hello\nflag: !important\nn!: !x 1 + 1\n';
  await emit({ file: 'x.yml', texts: { 'x.yml': tagged }, setup }, [{ about: 'no variables', vars: {} }], { file: 'yaml-tag-values', problem: 'yaml/tag-values' }, 'problems');
}

/** Whole-file cases written here for questions the reference's files leave open. */
const WRITTEN: { name: string; about: string; text: string }[] = [
  {
    name: 'spec-function-values',
    about: 'SPEC 14, open question 4: a key whose formula gives a function is kept in the result, as a function value',
    text: '$functions:\n  double(n)!: n * 2\nf!: function(x) x * 2\ng!: double\nh!: f(2) + g(3)\n',
  },
  {
    name: 'spec-temporal-values',
    about: 'dates, times, durations and ranges in a result; in text, a value that is not text is written as JSON',
    text: 'd!: date("2026-11-25")\nt!: time("14:30:00")\ndt!: date and time("2026-11-25T14:30:00")\ndur!: duration("P1DT12H")\nym!: duration("P1Y2M")\nr!: "[1..5)"\nlater!: d + duration("P5D")\ntext: on {{ d }} for {{ dur }}, {{ 1.50 }} and {{ [1, "a"] }}\n',
  },
];

async function writtenCases(): Promise<void> {
  for (const one of WRITTEN) {
    await emit({ file: 'x.yml', texts: { 'x.yml': one.text }, setup: { markers: [], computed: [], strict: false } }, [{ about: one.about, vars: {} }], { file: one.name, problem: one.name.replace('-', '/') }, 'problems');
  }
}

// ── the cases the reference's own tests hand the library ──

interface Where {
  testFile: string;
  describe: string[];
  test: string;
}

interface Captured {
  testFile: string;
  describe: string[];
  test: string;
  method: string;
  input: unknown;
  inputKind: 'text' | 'data' | 'path';
  entry: string | null;
  base: boolean;
  setup: { markers: string[]; markersByName: boolean; computed: string[]; strict: boolean; files: string };
  reads: { path: string; from: string | null; file?: string; text?: string; error?: string }[];
  resolves: ({ vars: Vars; functions: string[]; serializable: boolean } & Where)[];
  tested: boolean;
  merged: boolean;
}

const skipped: Record<string, number> = {};
const skip = (why: string) => {
  skipped[why] = (skipped[why] ?? 0) + 1;
};

/** Files classes of the tests whose names this suite cannot follow: they map names their own way. */
const OWN_NAMING = ['Pipelines', 'Bundled'];

async function capturedCases(): Promise<void> {
  const captured = JSON.parse(readFileSync(join(import.meta.dir, 'data/captured.json'), 'utf8')) as Captured[];
  const inputs = new Map<string, { input: Input; records: Captured[]; groups: Map<string, { at: Where; sets: Map<string, Vars> }> }>();
  for (const record of captured) {
    if (record.base) {
      skip('passes `base` (FileOptions.base), which a case cannot hold');
      continue;
    }
    if (record.inputKind === 'data') {
      skip('passes data already parsed, not text');
      continue;
    }
    if (OWN_NAMING.includes(record.setup.files)) {
      skip('uses a Files class that names files its own way');
      continue;
    }
    const entry = record.entry ?? '(text)';
    const texts: Record<string, string> = {};
    for (const read of record.reads) if (read.file !== undefined && read.text !== undefined && !read.file.startsWith('scripted-yaml/')) texts[read.file] = read.text;
    if (record.inputKind === 'text') texts[entry] = record.input as string;
    if (texts[entry] === undefined) {
      skip('names a file that cannot be read');
      continue;
    }
    if (Object.keys(texts).some((name) => /\.(ts|js|md)$/.test(name)) || record.reads.some((read) => /\.(ts|js|md)$/.test(read.path))) {
      skip('depends on a .ts, .js or .md import');
      continue;
    }
    if (codeImports(texts).length > 0) {
      skip('depends on a .ts, .js or .md import');
      continue;
    }
    const setup: Setup = { markers: [...record.setup.markers].sort(), computed: record.setup.computed, strict: record.setup.strict };
    const key = JSON.stringify([entry, Object.entries(texts).sort(), setup]);
    let found = inputs.get(key);
    if (!found) inputs.set(key, (found = { input: { file: entry, texts, setup }, records: [], groups: new Map() }));
    found.records.push(record);
    for (const resolve of record.resolves) {
      if (!resolve.serializable) {
        skip('resolves with variables that are not plain data');
        continue;
      }
      if (resolve.functions.length > 0) {
        skip('resolves with host functions passed by the test');
        continue;
      }
      // Named after the test that resolves, which is often not the one that loaded the file.
      const at: Where = resolve.test === '(shared helper)' ? record : resolve;
      const group = JSON.stringify([at.testFile, at.describe, at.test]);
      if (!found.groups.has(group)) found.groups.set(group, { at, sets: new Map() });
      found.groups.get(group)!.sets.set(JSON.stringify(resolve.vars), resolve.vars);
    }
  }
  const used = new Map<string, number>();
  const idOf = (at: Where) => {
    const stem = at.testFile.replace(/^test\//, '').replace(/\.test\.ts$/, '').replace(/^parsers\/(\w+)\/\1$/, 'parsers-$1');
    const base = `${stem}/${slug(at.describe.join(' ') || 'top', 40)}/${slug(at.test, 60)}`;
    const n = (used.get(base) ?? 0) + 1;
    used.set(base, n);
    return { id: n === 1 ? base : `${base}/${n}`, test: `${at.testFile}: ${[...at.describe, at.test].join(' > ')}` };
  };
  for (const { input, records, groups } of inputs.values()) {
    if (groups.size === 0) {
      // An input only validated or loaded: resolved with no variables when that works.
      const { id, test } = idOf(records[0]!);
      await emitCaptured(input, [{ about: 'no variables (the test only validates or loads)', vars: {} }], id, test, 'quiet');
      continue;
    }
    for (const { at, sets } of groups.values()) {
      const { id, test } = idOf(at);
      await emitCaptured(input, [...sets.values()].map((vars) => ({ about: `the variables of the test: ${at.test}`, vars })), id, test, 'problems');
    }
  }
}

async function emitCaptured(input: Input, sets: VarSet[], id: string, test: string, resolveFailures: 'problems' | 'quiet'): Promise<void> {
  const name = id.replace(/\//g, '-');
  if (resolveFailures === 'problems') return emit(input, sets, { file: name, problem: id, test }, 'problems');
  // Validated only: the problems matter; a resolve that fails for want of variables is no case.
  const answer = await run(input, sets.map((set) => set.vars));
  const quiet = answer.results.every((one) => one.resolveError) && answer.results.length > 0;
  if (quiet && !scrustedRefuses(answer.files, answer.problems, input.setup.computed)) {
    if (answer.problems.length === 0) {
      skip('validated without problems and does not resolve without variables');
      return;
    }
    const files = ordered(answer.files, input.file);
    writeProblemCase(id, { test, file: input.file, files, ...setupBody(input.setup), stage: 'validate', problems: answer.problems });
    return;
  }
  return emit(input, sets, { file: name, problem: id, test }, 'problems');
}

// ════════════════════════════════════════════════════════════════════════════════════════════
// 4. differs/, and the README
// ════════════════════════════════════════════════════════════════════════════════════════════

function writeDiffers(): void {
  const names = new Set<string>();
  for (const differ of differs) {
    if (duplicate('differs', differ.body)) continue;
    let name = differ.name;
    for (let n = 2; names.has(name); n++) name = `${differ.name}-${n}`;
    names.add(name);
    write(`differs/${name}.json`, differ.body);
  }
  count('differs', names.size);
}

function readme(): string {
  const template = readFileSync(join(import.meta.dir, 'README.template.md'), 'utf8');
  let dsntk = 0;
  try {
    dsntk = (JSON.parse(readFileSync(join(OUT, 'feel/dsntk.json'), 'utf8')) as { cases: unknown[] }).cases.length;
  } catch {
    dsntk = 0;
  }
  const rows = [
    ['feel/examples.json', counts['feel/examples.json'] ?? 0],
    ['feel/functions.json', counts['feel/functions.json'] ?? 0],
    ['feel/dsntk.json', dsntk],
    ['files/', fileCases],
    ['problems/', problemCases],
    ['differs/', counts.differs ?? 0],
  ];
  const table = ['| Where | Cases |', '|---|---|', ...rows.map(([where, n]) => `| \`${where}\` | ${n} |`)].join('\n');
  const skips = Object.entries(skipped)
    .sort()
    .map(([why, n]) => `- ${n}: ${why}`)
    .join('\n');
  return template.replace('{{COUNTS}}', table).replace('{{SKIPPED}}', skips);
}

async function main(): Promise<void> {
  for (const folder of ['feel/examples.json', 'feel/functions.json', 'files', 'problems', 'differs']) clean(folder);
  feelExamples();
  await feelFunctions();
  feelDiffers();
  await wholeFiles();
  await fileDiffers();
  await writtenCases();
  await capturedCases();
  writeDiffers();
  write('README.md', readme());
  console.log(`feel/examples.json ${counts['feel/examples.json']}, feel/functions.json ${counts['feel/functions.json']}, files/ ${fileCases}, problems/ ${problemCases}, differs/ ${counts.differs}`);
  console.log('skipped:', skipped);
}

await main();
