// The IPC entry point Tauri injects into every webview. The launcher page has no bundler, so
// it calls this directly; apps use `@qordia/protocol` instead.
interface Window {
  readonly __TAURI_INTERNALS__: {
    invoke(command: string, args?: Record<string, unknown>): Promise<unknown>;
  };
}
