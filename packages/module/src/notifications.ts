import type { AppProvidableContextMetadata, Context, Listener } from '@finos/fdc3-standard';
import type { NotificationAction, Notifications } from '@qordia/platform';
import type { Connection, Notification } from '@qordia/protocol';

import { listening } from './listen';

/** A notification to show, as the desk gives it to its notification center. */
export type ShownNotification = Omit<Notification, 'context' | 'actions' | 'metadata'> & {
  context?: Context;
  /** Its buttons: those it asked for, then those the desk's modules contribute for its context. */
  actions: NotificationAction[];
  /** What to raise its buttons' intents with, as FDC3 metadata. */
  metadata?: AppProvidableContextMetadata;
};

/** Notifications: creating them, and showing them as the desk's notification center. */
export interface ModuleNotifications extends Notifications {
  /**
   * Calls `handler` with each notification the desk's apps and modules create from now on, to
   * show the user. Only the first module granted `notifications.manage` is given them. Until it
   * listens, each waits up to ten seconds, and then the operating system shows it.
   */
  onCreated(handler: (notification: ShownNotification) => void): Promise<Listener>;
  /**
   * Has the operating system show `notification`, such as one `onCreated` gave: without its
   * buttons, under the sender's name it gives, and while the desk is locked with only that name.
   * Resolves with whether it does, as it shows five in ten seconds at most. Only the module
   * `onCreated` gives notifications may call it.
   */
  showOnSystem(notification: ShownNotification): Promise<boolean>;
}

/** The module's notifications over `connection`, creating them with `notifications`. */
export function createModuleNotifications(
  connection: Connection,
  notifications: Notifications,
): ModuleNotifications {
  const listen = listening(connection, 'listen_notifications');
  return {
    ...notifications,
    onCreated: (handler) =>
      listen((event) => {
        if (event.type === 'notification.created') {
          // Its contexts, buttons' apps and metadata are FDC3's, which the wire leaves open.
          handler(event.notification as unknown as ShownNotification);
        }
      }),
    showOnSystem: (notification) => connection.invoke('show_on_system', { created: notification }),
  };
}
