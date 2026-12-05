import type { Connection, WorkspaceInfo } from '@qordia/protocol';

/**
 * The desk's windows, with their places, channels and state, saved under a name. Every call needs
 * the `workspaces.manage` permission.
 */
export interface Workspaces {
  /** Saves the desk as it is as `name`, over any workspace the user has there. */
  save(name: string): Promise<void>;
  /** Closes every window, this one too, and opens those of `name`. */
  restore(name: string): Promise<void>;
  /** The user's workspaces and the team's, by name. */
  list(): Promise<WorkspaceInfo[]>;
  /** Deletes the user's workspace `name`. The team's stay. */
  delete(name: string): Promise<void>;
  /** Chooses what the desk opens with when it has no last session: `name`, or nothing for `null`. */
  setDefault(name: string | null): Promise<void>;
}

export function createWorkspaces(connection: Connection): Workspaces {
  return {
    save: (name) => connection.invoke('save_workspace', { name }),
    restore: (name) => connection.invoke('restore_workspace', { name }),
    list: () => connection.invoke('list_workspaces'),
    delete: (name) => connection.invoke('delete_workspace', { name }),
    setDefault: (name) => connection.invoke('set_default_workspace', { name }),
  };
}
