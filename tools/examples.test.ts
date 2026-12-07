import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, it } from 'vitest';

/**
 * What an example may not use: Tauri, and the parts of Qordia that are not its public SDK, for
 * apps or for modules.
 */
const PRIVATE =
  /__TAURI|__QORDIA__|@tauri-apps|plugin:qordia|@qordia\/(?!(?:platform|react|module|ui-kit|testing|source)(?![\w-]))/;

it('the examples use only the public SDK', () => {
  const args = ['ls-files', '--cached', '--others', '--exclude-standard', 'examples'];
  const files = execFileSync('git', args, { encoding: 'utf8' }).trim().split('\n');
  const sources = files.filter((file) => /\.(html|css|js|ts|tsx)$/.test(file));

  expect(sources).toContain('examples/chart/src/chart.tsx');
  expect(sources.filter((file) => PRIVATE.test(readFileSync(file, 'utf8')))).toEqual([]);
});

it('the chart builds, with no Tauri code in it', () => {
  const out = mkdtempSync(join(tmpdir(), 'qordia-chart-'));
  try {
    const build = `pnpm --filter @qordia/example-chart exec vite build --outDir ${out} --emptyOutDir`;
    execFileSync(build, { stdio: 'pipe', shell: true });
    const scripts = readdirSync(join(out, 'assets')).filter((name) => name.endsWith('.js'));

    expect(scripts).toHaveLength(1);
    const bundle = readFileSync(join(out, 'assets', scripts[0] ?? ''), 'utf8');
    expect(bundle).not.toMatch(/__TAURI|@tauri-apps|plugin:qordia/);
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
});
