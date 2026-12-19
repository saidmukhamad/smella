// Generated parsers repeatedly assign the same values between local variables.
// Keep the workload small enough to run on revisions that copy every alias.
import assert from 'node:assert/strict';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { analyze } from '../dist/index.mjs';
import { stats } from './bench-stats.mjs';

const root = await mkdtemp(join(tmpdir(), 'smella-aliases-'));
const options = { root, entries: { runtime: ['app.ts'], test: [], tooling: [] }, publicEntries: [] };
const samples = 20;
const results = [];

try {
  for (const file of ['left.ts', 'right.ts']) {
    await writeFile(join(root, file), 'export function run() {}');
  }
  for (const rounds of [5, 10, 12]) {
    const source = 'let a="./left", b="./right";\n' + 'a=b; b=a;\n'.repeat(rounds) + 'require(b).run();\n';
    await writeFile(join(root, 'app.ts'), source);
    const times = [];
    for (let i = 0; i <= samples; i++) {
      const start = performance.now();
      const report = await analyze(options);
      try {
        if (i > 0) times.push(performance.now() - start);
        assert.equal(report.coverage.status, 'complete');
        assert.deepEqual(report.findings(), []);
        for (const file of ['left.ts', 'right.ts']) {
          const explanation = report.explain({ file, exportName: 'run' });
          assert.deepEqual(explanation.usage.value, ['runtime']);
        }
      } finally {
        report.dispose();
      }
    }
    results.push({ rounds, analysisMs: stats(times) });
  }
  console.log(JSON.stringify({ fixture: 'aliases-v1', samples, results }));
} finally {
  await rm(root, { recursive: true, force: true });
}
