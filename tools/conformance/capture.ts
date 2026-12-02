// Runs the reference's own tests with capture-preload.ts and keeps what they handed the library:
// tools/conformance/data/captured.json. generate.ts turns it into cases, running each again.
// Run it when the reference changes: bun tools/conformance/capture.ts
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { REF } from './lib.ts';

/** The test files whose texts become cases. cli.test.ts runs the command in another process: its fixtures are taken directly. */
export const TEST_FILES = [
  'test/edge.test.ts',
  'test/scripted-yaml.test.ts',
  'test/core.test.ts',
  'test/files.test.ts',
  'test/templates.test.ts',
  'test/state-machine.test.ts',
  'test/functions.test.ts',
  'test/parsers/pipeline/pipeline.test.ts',
  'test/parsers/router/router.test.ts',
  'test/parsers/shop/shop.test.ts',
  'test/parsers/ui/ui.test.ts',
  'test/parsers/markdown/markdown.test.ts',
];

const out = join(tmpdir(), `scrusted-capture-${process.pid}.json`);
const run = Bun.spawnSync(['bun', 'test', `--preload=${join(import.meta.dir, 'capture-preload.ts')}`, ...TEST_FILES.map((file) => `./${file}`)], {
  cwd: REF,
  env: { ...process.env, CAPTURE_OUT: out },
  stdout: 'inherit',
  stderr: 'inherit',
});
if (run.exitCode !== 0) throw new Error(`the reference tests failed under capture (exit ${run.exitCode})`);

type Captured = { testFile: string; testLine: number; seq: number; [key: string]: unknown };
const records = JSON.parse(readFileSync(out, 'utf8')) as Captured[];
// The order of the files is the order above; within a file, the order the calls were made.
records.sort((a, b) => TEST_FILES.indexOf(a.testFile) - TEST_FILES.indexOf(b.testFile) || a.seq - b.seq);
const kept = records.map(({ seq: _seq, ...rest }) => rest);
mkdirSync(join(import.meta.dir, 'data'), { recursive: true });
writeFileSync(join(import.meta.dir, 'data/captured.json'), `${JSON.stringify(kept, null, 1)}\n`);
console.log(`captured ${kept.length} calls from ${TEST_FILES.length} test files`);
