// The IPC entry point Tauri injects into every webview. The shell's own pages have no bundler,
// so they call this directly; apps use `@qordia/protocol` instead.
interface Window {
  readonly __TAURI_INTERNALS__: {
    invoke(command: string, args?: Record<string, unknown>): Promise<unknown>;
  };
}
