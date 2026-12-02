import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { evaluate } from 'feelin';
import { parse } from 'yaml';
const root = '/home/davert/projects/yamlscript';
const shared = parse(readFileSync(join(root, 'docs/examples/data.yml'), 'utf8'));
const host = {
  fileExists: (p: string) => p === 'coverage.tests.yml',
  ownerOf: (s: string) => (s === 'checkout' ? 'payments' : 'platform'),
  truncate: (t: string, n: number) => (t.length > n ? `${t.slice(0, n)}…` : t),
  glob: (p: string, pat: string) => new Bun.Glob(pat).match(p),
};
const cases: any[] = [];
for (const file of readdirSync(join(root, 'docs/examples')).filter((n) => /^\d.*\.yml$/.test(n)).sort()) {
  const { examples } = parse(readFileSync(join(root, 'docs/examples', file), 'utf8'));
  examples.forEach((e: any, i: number) => {
    const data = { ...shared, ...(e.data ?? {}) };
    let outcome: any;
    try { const r = evaluate(e.feel, { ...data, ...host }); outcome = { result: r.value ?? null, warns: r.warnings.length > 0 }; }
    catch { outcome = { error: true }; }
    cases.push({ id: `${file}#${i + 1}`, about: e.about, feel: e.feel, data, ...outcome });
  });
}
const page = readFileSync(join(root, 'docs/functions.md'), 'utf8');
for (const m of page.matchAll(/^\| `(.+)` \| `(.+)` \|$/gm)) {
  cases.push({ id: `functions.md#${m[1]}`, about: m[1], feel: m[1], data: {}, result_json: m[2], fn_row: true });
}
writeFileSync(process.argv[2], JSON.stringify(cases, null, 1));
console.log(cases.length, 'cases;', cases.filter((c) => c.error).length, 'errors;', cases.filter((c) => c.warns).length, 'warns;', cases.filter((c) => c.fn_row).length, 'function rows');
const usesHost = cases.filter((c) => /fileExists|ownerOf|truncate|glob\(/.test(c.feel)).length;
console.log(usesHost, 'cases call host functions');
