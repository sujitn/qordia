import { defineConfig } from 'vitest/config';

export default defineConfig({
  test: {
    include: ['{packages,modules,tools}/**/*.test.{ts,tsx,js}'],
    // The SDK packages are stubs until M2/M3; their tests arrive with their code.
    passWithNoTests: true,
  },
});
