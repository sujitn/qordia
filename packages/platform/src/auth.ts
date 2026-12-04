import type { Listener } from '@finos/fdc3-standard';
import type { Connection, SessionState, User } from '@qordia/protocol';

/** The user who signed in to the desk. The app's `auth.scopes` in the manifest say what it gets. */
export interface Auth {
  /**
   * An access token good for `scopes`. The runtime reuses and renews tokens, so ask for one each
   * time you call a service. Ask for the scopes of one API at a time, as some providers give no
   * token for several.
   */
  getToken(scopes: string[]): Promise<string>;
  /** Who signed in. Needs the `openid` scope. */
  getUser(): Promise<User>;
  /** Signs the user out of the desk, which closes its apps. Needs the `auth.signOut` permission. */
  signOut(): Promise<void>;
  /** Calls `handler` when the user signs out. The app closes a second later. */
  onSignOut(handler: () => void): Promise<Listener>;
  /** Calls `handler` when the session changes, such as when the desk locks. */
  onSessionChange(handler: (state: SessionState) => void): Promise<Listener>;
}

export function createAuth(connection: Connection): Auth {
  const onSessionChange: Auth['onSessionChange'] = (handler) =>
    connection.watch((event) => {
      if ('state' in event) {
        handler(event.state);
      }
    });
  return {
    getToken: (scopes) => connection.invoke('get_token', { scopes }),
    getUser: () => connection.invoke('get_user'),
    signOut: () => connection.invoke('sign_out'),
    onSignOut: (handler) =>
      onSessionChange((state) => {
        if (state === 'signedOut') {
          handler();
        }
      }),
    onSessionChange,
  };
}
