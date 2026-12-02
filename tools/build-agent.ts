import { execSync } from 'node:child_process';

/**
 * Vitest global setup: builds the agent that `@qordia/testing` loads, so tests never run an
 * old one. Cargo rebuilds only what changed.
 */
export default function buildAgent(): void {
  execSync('pnpm --filter @qordia/testing run build:agent', { stdio: 'pipe' });
}
