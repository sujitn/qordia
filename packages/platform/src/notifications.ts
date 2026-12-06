import type { AppIdentifier, AppProvidableContextMetadata, Context } from '@finos/fdc3-standard';
import type { Connection, NotificationButton, NotificationRequest } from '@qordia/protocol';

/** A button on a notification, which raises an FDC3 intent. */
export type NotificationAction = Omit<NotificationButton, 'context' | 'app'> & {
  /** The context to raise the intent with, if not the notification's. */
  context?: Context;
  /** The app, or its instance, to raise it at, if not the one the user picks. */
  app?: AppIdentifier;
};

/** A notification to show the user, of 64 KiB at most. */
export type NewNotification = Omit<NotificationRequest, 'context' | 'actions' | 'metadata'> & {
  /** What it is about: its buttons raise their intents with it, unless they have their own. */
  context?: Context;
  /** Its buttons, four at most. */
  actions?: NotificationAction[];
  /** Passed unchanged, as FDC3 metadata, to the apps that handle the intents its buttons raise. */
  metadata?: AppProvidableContextMetadata;
};

/** Notifications for the user. */
export interface Notifications {
  /**
   * Shows the user `notification`, and resolves with its id. The desk's notification center
   * shows it, or else the operating system, without its buttons.
   */
  create(notification: NewNotification): Promise<string>;
}

export function createNotifications(connection: Connection): Notifications {
  return {
    create: (notification) => connection.invoke('create_notification', { notification }),
  };
}
