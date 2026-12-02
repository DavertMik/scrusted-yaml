// Turns the FEEL expressions of dsntk's evaluator tests into conformance/feel/dsntk.json (SPEC 10.1, 11).
//
//   bun tools/conformance/dsntk.ts <dsntk-feel-evaluator source folder>
//
// The folder is the crate unpacked from crates.io, e.g.
//   curl -sSL https://crates.io/api/v1/crates/dsntk-feel-evaluator/0.3.0/download | tar xz -C /tmp/dsntk
//   bun tools/conformance/dsntk.ts /tmp/dsntk/dsntk-feel-evaluator-0.3.0
// It reads src/tests/**/*.rs. Each `te_*(trace, scope, "expression", expected…)` call whose scope is
// empty or a FEEL context literal becomes a case: the expression run through feelin, with dsntk's
// expected value as the test writes it. Not part of generate.ts, since it needs the download.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { evaluate, floaty, GENERATOR, tag, write } from './lib.ts';

const root = process.argv[2];
if (!root) throw new Error('usage: bun tools/conformance/dsntk.ts <dsntk-feel-evaluator source folder>');
const tests = join(root, 'src/tests');
const version = /^version\s*=\s*"([^"]+)"/m.exec(readFileSync(join(root, 'Cargo.toml'), 'utf8'))?.[1] ?? 'unknown';

/** A Rust string literal starting at `at`: its value and where it ends. Undefined when there is none. */
function stringAt(text: string, at: number): { value: string; end: number } | undefined {
  const raw = /^r(#*)"/.exec(text.slice(at));
  if (raw) {
    const close = `"${raw[1]}`;
    const start = at + raw[0].length;
    const end = text.indexOf(close, start);
    return { value: text.slice(start, end), end: end + close.length };
  }
  if (text[at] !== '"') return undefined;
  let value = '';
  let i = at + 1;
  while (text[i] !== '"') {
    if (text[i] === '\\') {
      const next = text[i + 1]!;
      if (next === 'u') {
        const close = text.indexOf('}', i);
        value += String.fromCodePoint(Number.parseInt(text.slice(i + 3, close), 16));
        i = close + 1;
        continue;
      }
      if (next === '\n') {
        // A backslash at the end of a line skips the line break and the indentation after it.
        i += 2;
        while (/\s/.test(text[i]!)) i++;
        continue;
      }
      value += { n: '\n', t: '\t', r: '\r', '0': '\0', '\\': '\\', '"': '"', "'": "'" }[next] ?? next;
      i += 2;
      continue;
    }
    value += text[i];
    i++;
  }
  return { value, end: i + 1 };
}

/** A string literal that starts at `i`: `"…"`, or a raw `r"…"` / `r#"…"#` not inside a name. */
const stringStart = (text: string, i: number) =>
  text[i] === '"' || (text[i] === 'r' && /^r#*"/.test(text.slice(i, i + 8)) && (i === 0 || !/\w/.test(text[i - 1]!))) ? stringAt(text, i) : undefined;

/** The end of the bracketed group that opens at `at`, skipping strings, chars and comments. */
function closing(text: string, at: number): number {
  let depth = 0;
  for (let i = at; i < text.length; i++) {
    const string = stringStart(text, i);
    if (string) {
      i = string.end - 1;
      continue;
    }
    const ch = text[i]!;
    if (ch === '/' && text[i + 1] === '/') {
      i = text.indexOf('\n', i);
      continue;
    }
    if (ch === "'" && text[i + 2] === "'") {
      i += 2;
      continue;
    }
    if (ch === "'" && text[i + 1] === '\\' && text[i + 3] === "'") {
      i += 3;
      continue;
    }
    if ('([{'.includes(ch)) depth++;
    if (')]}'.includes(ch)) {
      depth--;
      if (depth === 0) return i;
    }
  }
  return -1;
}

/** The arguments of a call whose `(` is at `open`, as source text, split at the commas outside brackets and strings. */
function args(text: string, open: number): string[] {
  const close = closing(text, open);
  const out: string[] = [];
  let depth = 0;
  let start = open + 1;
  for (let i = open + 1; i < close; i++) {
    const string = stringStart(text, i);
    if (string) {
      i = string.end - 1;
      continue;
    }
    const ch = text[i]!;
    if ('([{'.includes(ch)) depth++;
    else if (')]}'.includes(ch)) depth--;
    else if (ch === ',' && depth === 0) {
      out.push(text.slice(start, i).trim());
      start = i + 1;
    }
  }
  const last = text.slice(start, close).trim();
  if (last !== '') out.push(last);
  return out;
}

const literal = (source: string): string | undefined => {
  const found = stringAt(source.trim(), 0);
  return found && found.end === source.trim().length ? found.value : undefined;
};

/** The scope of a `te_*` call as FEEL context text: "{}" for an empty one. Undefined when it is built in Rust. */
function scopeOf(argument: string, lets: Map<string, string>): string | undefined {
  const text = argument.replace(/^&/, '').trim();
  if (text === 'scope!()') return '{}';
  if (lets.has(text)) return lets.get(text);
  const inline = /^te_scope\(([\s\S]*)\)$/.exec(text);
  if (inline) return literal(inline[1]!);
  return undefined;
}

/** dsntk's expected number, `FeelNumber::new(num, scale)`, as a decimal text. */
function decimal(num: string, scale: string): string {
  const n = BigInt(num.replace(/_/g, ''));
  const s = Number(scale);
  if (s <= 0) return (n * 10n ** BigInt(-s)).toString();
  const negative = n < 0n;
  const digits = (negative ? -n : n).toString().padStart(s + 1, '0');
  let text = `${digits.slice(0, -s)}.${digits.slice(-s)}`.replace(/0+$/, '').replace(/\.$/, '');
  if (negative) text = `-${text}`;
  return text;
}

const HELPERS = new Set([
  'te_bool',
  'te_null',
  'te_number',
  'te_number_x',
  'te_string',
  'te_date',
  'te_date_time_local',
  'te_date_time_utc',
  'te_date_time_offset',
  'te_days_and_time_duration',
  'te_days_and_time_duration_x',
  'te_years_and_months_duration',
  'te_years_and_months_duration_x',
  'te_time',
  'te_value',
  'te_be_value',
  'te_context',
  'te_none',
  'te_range',
]);

/** dsntk's expected value as plain data, for the helpers where it is one; undefined otherwise. */
function expectedValue(helper: string, rest: string[]): unknown {
  switch (helper) {
    case 'te_bool':
      return rest[0] === 'true';
    case 'te_null':
      return null;
    case 'te_string':
      return literal(rest[0]!);
    case 'te_number':
      return decimal(rest[0]!, rest[1]!);
    case 'te_number_x':
      return literal(rest[0]!);
    case 'te_date':
      return { $type: 'date', value: `${rest[0]!.padStart(4, '0')}-${rest[1]!.padStart(2, '0')}-${rest[2]!.padStart(2, '0')}` };
    case 'te_years_and_months_duration_x':
    case 'te_days_and_time_duration_x':
      return { $type: helper.includes('years') ? 'years and months duration' : 'days and time duration', value: literal(rest[0]!) };
    default:
      return undefined;
  }
}

/** Whether feelin's answer is dsntk's, where both are plain: true, false, or null when they cannot be compared here. */
function agrees(helper: string, expected: unknown, answer: { result: unknown; error: boolean }): boolean | null {
  if (helper === 'te_none') return answer.error;
  if (expected === undefined || answer.error) return expected === undefined ? null : false;
  if (helper === 'te_number' || helper === 'te_number_x') {
    if (typeof answer.result !== 'number') return false;
    const want = Number(expected);
    return Math.abs(answer.result - want) <= 1e-12 * Math.max(1, Math.abs(want));
  }
  return JSON.stringify(answer.result) === JSON.stringify(expected);
}

const files: string[] = [];
const walk = (dir: string) => {
  for (const name of readdirSync(dir).sort()) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) walk(path);
    else if (name.endsWith('.rs') && name !== 'mod.rs') files.push(path);
  }
};
walk(tests);

const cases: Record<string, unknown>[] = [];
const skipped: Record<string, number> = {};
const skip = (why: string) => {
  skipped[why] = (skipped[why] ?? 0) + 1;
};
const scopes = new Map<string, { data?: unknown; error?: string }>();

for (const path of files) {
  const text = readFileSync(path, 'utf8');
  const file = relative(tests, path).replace(/\.rs$/, '');
  for (const match of text.matchAll(/fn (\w+)\(\)\s*\{/g)) {
    const open = match.index! + match[0].length - 1;
    const body = text.slice(open, closing(text, open) + 1);
    const lets = new Map<string, string>();
    for (const one of body.matchAll(/let (\w+) = &?te_scope\(/g)) {
      const value = literal(args(body, one.index! + one[0].length - 1)[0] ?? '');
      if (value !== undefined) lets.set(one[1]!, value);
    }
    for (const one of body.matchAll(/let (\w+) = &?scope!\(\);/g)) lets.set(one[1]!, '{}');
    let n = 0;
    for (const call of body.matchAll(/\b(te_\w+)\(/g)) {
      const helper = call[1]!;
      if (helper === 'te_scope') continue;
      if (!HELPERS.has(helper)) {
        skip(`a helper this script does not read: ${helper}`);
        continue;
      }
      const list = args(body, call.index! + call[0].length - 1);
      const [, scopeArg, expression, ...rest] = list;
      const feel = expression === undefined ? undefined : literal(expression);
      if (feel === undefined) {
        skip('an expression that is not a string literal');
        continue;
      }
      const scope = scopeOf(scopeArg!, lets);
      if (scope === undefined) {
        skip('a scope built in Rust');
        continue;
      }
      let context = scopes.get(scope);
      if (!context) {
        try {
          const value = scope.trim() === '{}' ? {} : evaluate(scope, {}).value;
          context = value !== null && typeof value === 'object' && !Array.isArray(value) ? { data: value } : { error: 'the scope is not a context in feelin' };
        } catch (error) {
          context = { error: `feelin cannot read the scope: ${(error as Error).message}` };
        }
        scopes.set(scope, context);
      }
      if (context.error) {
        skip(context.error.split(':')[0]!);
        continue;
      }
      n++;
      const data = context.data as Record<string, unknown>;
      let answer: { result: unknown; warns: boolean; error: boolean; warnings?: { type: string; message: string }[]; message?: string };
      try {
        const { value, warnings } = evaluate(feel, structuredClone(data));
        answer = { result: tag(value), warns: warnings.length > 0, error: false, warnings: warnings.map((warning: { type: string; message: string }) => ({ type: warning.type, message: warning.message })) };
      } catch (error) {
        answer = { result: null, warns: false, error: true, message: (error as Error).message };
      }
      const expected = expectedValue(helper, rest);
      cases.push({
        id: `dsntk/${file}/${match[1]!.replace(/^_/, '')}${n > 1 ? `.${n}` : ''}`,
        feel,
        ...(Object.keys(data).length > 0 ? { data: tag(data), scope } : {}),
        ...answer,
        ...(floaty(answer.result) ? { float: true, why: 'the answer has a long fraction computed with binary doubles; decimals give other last digits' } : {}),
        dsntk: helper === 'te_none' ? 'error' : rest.join(', '),
        dsntkHelper: helper,
        ...(expected !== undefined ? { dsntkValue: expected } : {}),
        agrees: agrees(helper, expected, answer),
      });
    }
  }
}

write('feel/dsntk.json', {
  generator: GENERATOR.replace('generate.ts', 'dsntk.ts'),
  source: `dsntk-feel-evaluator ${version} (crates.io), src/tests: the FEEL expressions of its evaluator tests, run through feelin`,
  context: {},
  cases,
});
console.log(`feel/dsntk.json: ${cases.length} cases from ${files.length} files`);
console.log('skipped:', skipped);
console.log('agrees:', cases.filter((one) => one.agrees === true).length, 'differs:', cases.filter((one) => one.agrees === false).length, 'not compared:', cases.filter((one) => one.agrees === null).length);
