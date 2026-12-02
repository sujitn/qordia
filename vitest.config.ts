import { defineConfig } from 'vitest/config';

export default defineConfig({
  ssr: {
    resolve: {
      // Packages resolve to their source, so tests need no TypeScript build. The rest are
      // Vite's defaults for code that runs in Node.
      conditions: ['@qordia/source', 'module', 'node', 'development|production'],
    },
  },
  test: {
    globalSetup: ['tools/build-agent.ts'],
    include: ['{packages,modules,tools}/**/*.test.{ts,tsx,js}'],
  },
});
