import type { Connection } from '@qordia/protocol';

/**
 * Putting the desk's app windows on user channels, as a channel picker does. Needs the
 * `channels.manage` permission.
 */
export interface UserChannels {
  /**
   * Puts the app in the window `instanceId`, open or opening, on the user channel `channelId`, or
   * with `null` on none. The app hears of it as if it had joined or left itself, and the window's
   * `window.channelChanged` event follows.
   */
  join(instanceId: string, channelId: string | null): Promise<void>;
}

export function createChannels(connection: Connection): UserChannels {
  return {
    join: (instanceId, channelId) => connection.invoke('join_channel', { instanceId, channelId }),
  };
}
