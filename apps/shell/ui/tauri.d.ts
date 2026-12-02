// The IPC entry point Tauri injects into every webview. The shell's own pages have no bundler,
// so they call this directly; apps use `@qordia/protocol` instead.
interface Window {
  readonly __TAURI_INTERNALS__: {
    invoke(command: string, args?: Record<string, unknown>): Promise<unknown>;
  };
  /** The choices the intent resolver shows, which the runtime injects into its window. */
  readonly __QORDIA_CHOICES__?: Choice[];
}

/** One app, or one of its open windows, that can handle an intent. */
interface Choice {
  /** The intent's name for the user. */
  label: string;
  /** The app's title. */
  title: string;
  /** Whether this is a window already open, not a new one. */
  running: boolean;
}
