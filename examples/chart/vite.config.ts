import { defaultClientConditions, defineConfig } from 'vite';

export default defineConfig({
  // The runtime serves the folder the built page is in.
  base: './',
  // In this repository the SDK builds from source. An app outside it needs no such line.
  resolve: { conditions: ['@qordia/source', ...defaultClientConditions] },
});
