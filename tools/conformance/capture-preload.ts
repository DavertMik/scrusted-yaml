// Preloaded into `bun test` of the reference by capture.ts. It watches the public calls of the
// library (validate, validateText, load, loadText, loadTextSync, Document.resolve/test/merged) and
// records what each test handed it: the text, the file name, the files read, the markers and the
// variables. Nothing is changed in what the library does or returns.
import { afterAll } from 'bun:test';
import { readFileSync, writeFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import ts from '../../reference/scripted-yaml/node_modules/typescript/lib/typescript.js';
import { Document } from '../../reference/scripted-yaml/src/document.ts';
import { ScriptedYaml } from '../../reference/scripted-yaml/src/scripted-yaml.ts';

const REF = resolve(import.meta.dir, '../../reference/scripted-yaml');
Error.stackTraceLimit = 200;

interface Span {
  kind: 'describe' | 'test';
  name: string;
  start: number;
  end: number;
}

interface Record {
  testFile: string;
  describe: string[];
  test: string;
  testLine: number;
  seq: number;
  method: string;
  input: unknown;
  inputKind: 'text' | 'data' | 'path';
  entry: string | null;
  base: boolean;
  setup: { markers: string[]; markersByName: boolean; computed: string[]; strict: boolean; files: string };
  reads: { path: string; from: string | null; file?: string; text?: string; error?: string }[];
  /** Each resolve of the loaded document, with the test that made it (often not the one that loaded it). */
  resolves: { vars: unknown; functions: string[]; serializable: boolean; testFile: string; describe: string[]; test: string }[];
  tested: boolean;
  merged: boolean;
}

const records: Record[] = [];
let seq = 0;
let depth = 0;
const spans = new Map<string, Span[]>();

/** The `describe` and `test` calls of a test file, with the lines they span. */
function spansOf(file: string): Span[] {
  let found = spans.get(file);
  if (found) return found;
  found = [];
  const text = readFileSync(file, 'utf8');
  const source = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true);
  const line = (pos: number) => source.getLineAndCharacterOfPosition(pos).line + 1;
  const visit = (node: ts.Node): void => {
    if (ts.isCallExpression(node) && ts.isIdentifier(node.expression) && ['describe', 'test', 'it'].includes(node.expression.text) && node.arguments.length > 0) {
      const first = node.arguments[0]!;
      const name = ts.isStringLiteral(first) || ts.isNoSubstitutionTemplateLiteral(first) ? first.text : first.getText(source);
      found!.push({ kind: node.expression.text === 'describe' ? 'describe' : 'test', name, start: line(node.getStart(source)), end: line(node.getEnd()) });
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  spans.set(file, found);
  return found;
}

/** The test whose body made this call: the innermost `test(...)` around a frame of a test file. */
function where(): { testFile: string; describe: string[]; test: string; testLine: number } {
  const stack = new Error().stack ?? '';
  let first: string | undefined;
  for (const match of stack.matchAll(/(\/[^\s()]+\.test\.ts):(\d+):\d+/g)) {
    const file = match[1]!;
    first ??= file;
    const at = Number(match[2]);
    const all = spansOf(file);
    const tests = all.filter((span) => span.kind === 'test' && span.start <= at && at <= span.end);
    if (tests.length === 0) continue;
    const inner = tests.reduce((a, b) => (b.start >= a.start ? b : a));
    const describes = all.filter((span) => span.kind === 'describe' && span.start <= inner.start && inner.end <= span.end).sort((a, b) => a.start - b.start);
    return { testFile: relative(REF, file), describe: describes.map((span) => span.name), test: inner.name, testLine: inner.start };
  }
  // A call made outside any test, by a helper the tests share.
  return { testFile: first ? relative(REF, first) : '(unknown)', describe: [], test: '(shared helper)', testLine: 0 };
}

const name = (file: string | undefined): string | null => {
  if (file === undefined) return null;
  return file.startsWith('/') && file.startsWith(`${REF}/`) ? relative(REF, file) : file;
};

/** Plain data, or undefined when the value holds anything else (a function, an object of a class). */
function plain(value: unknown): { ok: boolean; value: unknown } {
  if (value === null || ['string', 'number', 'boolean'].includes(typeof value)) return { ok: true, value };
  if (value === undefined) return { ok: true, value: null };
  if (Array.isArray(value)) {
    const items = value.map(plain);
    return { ok: items.every((item) => item.ok), value: items.map((item) => item.value) };
  }
  if (typeof value === 'object' && [Object.prototype, null].includes(Object.getPrototypeOf(value))) {
    const out: { [key: string]: unknown } = {};
    let ok = true;
    for (const [key, item] of Object.entries(value as object)) {
      const one = plain(item);
      ok &&= one.ok;
      out[key] = one.value;
    }
    return { ok, value: out };
  }
  return { ok: false, value: null };
}

const documents = new WeakMap<object, Record>();

function wrap(method: 'validate' | 'validateText' | 'load' | 'loadText' | 'loadTextSync'): void {
  const original = (ScriptedYaml.prototype as never as { [key: string]: (...args: unknown[]) => unknown })[method]!;
  (ScriptedYaml.prototype as never as { [key: string]: unknown })[method] = function (this: never, ...args: unknown[]) {
    if (depth > 0) return original.apply(this, args);
    const self = this as { markers: object; computed: Set<string>; strict: boolean; files: { read: (...a: unknown[]) => unknown; constructor: { name: string } } };
    const [input, options] = args as [unknown, { file?: string; base?: unknown } | undefined];
    const byPath = method === 'validate' || method === 'load';
    const markers = Object.keys(self.markers);
    const record: Record = {
      ...where(),
      seq: seq++,
      method,
      input: byPath ? name(input as string) : typeof input === 'string' ? input : plain(input).value,
      inputKind: byPath ? 'path' : typeof input === 'string' ? 'text' : 'data',
      entry: byPath ? name(input as string) : name(options?.file),
      base: options?.base !== undefined,
      setup: {
        markers,
        markersByName: markers.every((marker) => (self.markers as { [key: string]: unknown })[marker] === undefined) && markers.length > 0,
        computed: [...self.computed],
        strict: self.strict,
        files: self.files.constructor.name,
      },
      reads: [],
      resolves: [],
      tested: false,
      merged: false,
    };
    records.push(record);
    const files = self.files;
    const own = Object.hasOwn(files, 'read');
    const read = files.read;
    files.read = function (path: unknown, from: unknown) {
      const entry: Record['reads'][number] = { path: path as string, from: name(from as string | undefined) };
      record.reads.push(entry);
      try {
        const found = read.call(files, path, from) as { file: string; text: string } | undefined;
        if (found) {
          entry.file = name(found.file)!;
          entry.text = found.text;
        }
        return found;
      } catch (error) {
        entry.error = (error as Error).message;
        throw error;
      }
    };
    depth++;
    let result: unknown;
    try {
      result = original.apply(this, args);
    } finally {
      depth--;
      if (own) files.read = read;
      else delete (files as { read?: unknown }).read;
    }
    if (result instanceof Promise) result.then((document) => document instanceof Document && documents.set(document, record), () => undefined);
    else if (result instanceof Document) documents.set(result, record);
    return result;
  };
}

for (const method of ['validate', 'validateText', 'load', 'loadText', 'loadTextSync'] as const) wrap(method);

const resolveOriginal = Document.prototype.resolve;
Document.prototype.resolve = function (this: Document, options: { vars?: unknown; functions?: { [key: string]: unknown } } = {}) {
  const record = documents.get(this);
  if (record) {
    const vars = plain(options.vars ?? {});
    const at = where();
    record.resolves.push({ vars: vars.value, functions: Object.keys(options.functions ?? {}), serializable: vars.ok, testFile: at.testFile, describe: at.describe, test: at.test });
  }
  return resolveOriginal.call(this, options);
};
const testOriginal = Document.prototype.test;
Document.prototype.test = function (this: Document, options = {}) {
  const record = documents.get(this);
  if (record) record.tested = true;
  return testOriginal.call(this, options);
};
const mergedOriginal = Document.prototype.merged;
Document.prototype.merged = function (this: Document) {
  const record = documents.get(this);
  if (record) record.merged = true;
  return mergedOriginal.call(this);
};

// In a preload, afterAll runs once, after every test file.
afterAll(() => {
  const out = process.env.CAPTURE_OUT;
  if (out) writeFileSync(out, JSON.stringify(records));
});
