// Shared by the conformance scripts: paths, the reference library, the file source the cases run
// against, the tagged JSON encoding of values, and the writer of the output files.
import { mkdirSync, readFileSync, rmSync, writeFileSync, existsSync, readdirSync } from 'node:fs';
import { dirname, join, posix, resolve } from 'node:path';
import { type FileText, Files, type Marker, ScriptedYaml, ScriptedYamlError } from '../../reference/scripted-yaml/src/core.ts';

export { ResolveFailed, ScriptedYaml, ScriptedYamlError, ValidationFailed, type Document, type Problem } from '../../reference/scripted-yaml/src/core.ts';
export { evaluate } from '../../reference/scripted-yaml/node_modules/feelin/dist/index.js';
export { parse as parseYaml, stringify as stringifyYaml } from '../../reference/scripted-yaml/node_modules/yaml/dist/index.js';

/** The repository root, and the read-only reference every case is generated from. */
export const REPO = resolve(import.meta.dir, '../..');
export const REF = join(REPO, 'reference/scripted-yaml');
export const OUT = join(REPO, 'conformance');
export const GENERATOR = 'tools/conformance/generate.ts';

/** The prefix of the bundled templates, as a file names them (`$extends: scripted-yaml/forms`). */
export const TEMPLATE_PREFIX = 'scripted-yaml/';

export const templateNames = (): string[] =>
  readdirSync(join(REF, 'templates'))
    .filter((file) => file.endsWith('.yml'))
    .map((file) => file.slice(0, -4))
    .sort();

export const readRef = (path: string): string => readFileSync(join(REF, path), 'utf8');

/** A path written in a file, as the name of the file it names. Relative to the naming file's folder. */
export function resolveName(path: string, from: string | undefined): string {
  const joined = from === undefined ? path : posix.join(posix.dirname(from), path);
  const normal = posix.normalize(joined);
  return normal.startsWith('./') ? normal.slice(2) : normal;
}

/**
 * The files a case runs against, by name. `scripted-yaml/<name>` is a bundled template; any other
 * path is relative to the folder of the file that names it. A name that is not in the map does not
 * exist. Every template that is read is added to the map, so the case carries it.
 */
export class CaseFiles extends Files {
  constructor(
    readonly texts: Record<string, string>,
    /** Only for scripted-yaml's own answer in differs/: `.ts` and `.js` modules from the disk. */
    private readonly modules = false,
  ) {
    super();
  }

  read(path: string, from: string | undefined): FileText | undefined {
    if (path.startsWith(TEMPLATE_PREFIX)) {
      const name = path.slice(TEMPLATE_PREFIX.length);
      const names = templateNames();
      if (!names.includes(name)) throw new Error(`cannot read "${path}": there is no such template (only ${names.map((one) => TEMPLATE_PREFIX + one).join(', ')})`);
      const text = readRef(`templates/${name}.yml`);
      this.texts[path] = text;
      return { file: path, text };
    }
    const file = resolveName(path, from);
    const text = this.texts[file];
    return text === undefined ? undefined : { file, text };
  }

  override async module(file: string): Promise<Record<string, unknown>> {
    if (!this.modules) throw new Error(`"${file}" is a module, and modules are not imported here`);
    return import(join(REF, file));
  }
}

/** A marked value as the command line shows it (src/cli.ts): a formula that reads it sees the text written. */
export class MarkedValue {
  constructor(
    readonly marker: string,
    readonly source: unknown,
  ) {}

  toString(): string {
    return typeof this.source === 'string' ? this.source : JSON.stringify(this.source);
  }
}

/** One placeholder function per marker name, as `scripted-yaml parse --markers` registers them. */
export function placeholders(names: string[]): Record<string, Marker> {
  const markers: Record<string, Marker> = {};
  for (const name of names) markers[name] = (source) => new MarkedValue(name, source);
  return markers;
}

export interface Setup {
  markers: string[];
  computed: string[];
  strict: boolean;
}

export function library(texts: Record<string, string>, setup: Setup, modules = false): ScriptedYaml {
  return new ScriptedYaml({
    markers: placeholders([...new Set([...setup.markers, ...setup.computed])]),
    computed: setup.computed,
    strict: setup.strict,
    files: new CaseFiles(texts, modules),
  });
}

/** A problem as a case records it. */
export interface CaseProblem {
  file: string;
  line: number;
  key: string;
  severity: string;
  message: string;
}

export const problemsOf = (list: { file: string; line: number; key: string; severity: string; message: string }[]): CaseProblem[] =>
  list.map((problem) => ({ file: problem.file, line: problem.line, key: problem.key, severity: problem.severity, message: problem.message }));

/** The problems a thrown library error carries; anything else is rethrown. */
export function thrownProblems(error: unknown): CaseProblem[] {
  if (error instanceof ScriptedYamlError) return problemsOf(error.problems);
  throw error;
}

// ── tagged JSON ──

const TEMPORAL: Record<string, string> = {
  FeelDate: 'date',
  FeelTime: 'time',
  FeelDateTime: 'date and time',
};

/**
 * A value as the cases write it: JSON for null, booleans, numbers, text, lists and maps; an object
 * with `$type` for FEEL's other values; `{ marker, source }` for a marked value of a placeholder.
 */
export function tag(value: unknown): unknown {
  if (value === null || value === undefined) return null;
  if (typeof value === 'boolean' || typeof value === 'string') return value;
  if (typeof value === 'number') {
    if (Number.isNaN(value)) return { $type: 'number', value: 'NaN' };
    if (!Number.isFinite(value)) return { $type: 'number', value: value > 0 ? 'Infinity' : '-Infinity' };
    return Object.is(value, -0) ? 0 : value;
  }
  if (typeof value === 'function') return { $type: 'function' };
  if (Array.isArray(value)) return value.map(tag);
  if (typeof value !== 'object') throw new Error(`cannot encode a ${typeof value}`);
  if (value instanceof MarkedValue) return { marker: value.marker, source: tag(value.source) };
  const kind = value.constructor?.name;
  if (kind && TEMPORAL[kind]) return { $type: TEMPORAL[kind], value: String(value) };
  if (kind === 'FeelDuration') {
    const yearsMonths = (value as { yearsMonths: boolean }).yearsMonths;
    return { $type: yearsMonths ? 'years and months duration' : 'days and time duration', value: String(value) };
  }
  if (kind === 'FeelRange') {
    const range = value as Record<string, unknown>;
    return { $type: 'range', start: tag(range.start), end: tag(range.end), startIncluded: range['start included'], endIncluded: range['end included'] };
  }
  if (kind === 'FeelFunction') return { $type: 'function' };
  const prototype = Object.getPrototypeOf(value);
  if (prototype !== Object.prototype && prototype !== null) throw new Error(`cannot encode an object of class ${kind}`);
  const out: Record<string, unknown> = {};
  for (const [key, item] of Object.entries(value)) out[key] = tag(item);
  return out;
}

/** True when a tagged value holds a number whose digits come from binary floating point. */
export function floaty(value: unknown): boolean {
  if (typeof value === 'number') {
    const text = String(Math.abs(value));
    return text.includes('e') || text.replace('.', '').replace(/^0+/, '').length >= 15;
  }
  if (Array.isArray(value)) return value.some(floaty);
  if (value && typeof value === 'object') return Object.values(value).some(floaty);
  return false;
}

// ── output ──

export const json = (value: unknown): string => `${JSON.stringify(value, null, 2)}\n`;

export function write(path: string, value: unknown): void {
  const full = join(OUT, path);
  mkdirSync(dirname(full), { recursive: true });
  writeFileSync(full, typeof value === 'string' ? value : json(value));
}

export function clean(path: string): void {
  const full = join(OUT, path);
  if (existsSync(full)) rmSync(full, { recursive: true });
}

/** A name for a file or an id: lower case words joined by dashes. */
export function slug(text: string, max = 60): string {
  const words = text
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
  if (words.length <= max) return words || 'x';
  return words.slice(0, max).replace(/-[^-]*$/, '') || words.slice(0, max);
}

/** The marker names a YAML text uses: the part of a key after its last `!`. */
export function markerNames(text: string, parse: (text: string) => unknown): string[] {
  const found = new Set<string>();
  const walk = (value: unknown): void => {
    if (Array.isArray(value)) value.forEach(walk);
    else if (value && typeof value === 'object') {
      for (const [key, item] of Object.entries(value)) {
        const at = key.lastIndexOf('!');
        if (at >= 0 && at < key.length - 1) found.add(key.slice(at + 1));
        walk(item);
      }
    }
  };
  try {
    walk(parse(text));
  } catch {
    // not YAML: no markers
  }
  return [...found].sort();
}
