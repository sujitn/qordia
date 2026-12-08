import type { Connection, DeskEvent, ModuleInfo } from '@qordia/protocol';
import { vi } from 'vitest';

/** A module, as the runtime describes it to its page. */
export const audit: ModuleInfo = {
  id: 'acme.audit',
  version: '1.0.0',
  title: 'Audit log',
  permissions: [],
};

/**
 * A page's connection to a fake runtime, which answers each command with its entry in `answers`,
 * rejects with an entry that is an error, and otherwise answers `null`. `calls` records the
 * commands, `hear` sends the page an event, and `unwatched` is called as a watcher stops.
 */
export function fakePage(answers: Record<string, unknown> = {}) {
  const calls: [string, unknown][] = [];
  const watchers: ((event: DeskEvent) => void)[] = [];
  const unwatched = vi.fn(() => Promise.resolve());
  const connection: Connection = {
    invoke: <T>(command: string, args?: Record<string, unknown>) => {
      calls.push([command, args]);
      const answer = answers[command] ?? null;
      return (
        answer instanceof Error ? Promise.reject(answer) : Promise.resolve(answer)
      ) as Promise<T>;
    },
    watch: (handler) => {
      watchers.push(handler);
      return Promise.resolve({
        unsubscribe: () => {
          watchers.splice(watchers.indexOf(handler), 1);
          return unwatched();
        },
      });
    },
  };
  const hear = (event: DeskEvent): void => {
    for (const watcher of [...watchers]) {
      watcher(event);
    }
  };
  return { connection, calls, hear, unwatched, watchers };
}
