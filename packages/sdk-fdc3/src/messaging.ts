import { AbstractMessaging, type RegisterableListener } from '@finos/fdc3-agent-proxy';
import type { AppIdentifier } from '@finos/fdc3-standard';
import type { BrowserTypes } from '@finos/fdc3-schema';

type AppRequestMessage = BrowserTypes.AppRequestMessage;
type AgentMessage = BrowserTypes.AgentResponseMessage | BrowserTypes.AgentEventMessage;

/** Sends one message, as JSON, to the desktop agent. */
export type Send = (json: string) => void | Promise<void>;

/**
 * The FDC3 proxy's connection to the desktop agent over one transport. Messages go out one
 * after another in the order the app made its calls, and each message from the agent goes to
 * every listener that wants it.
 */
export class QordiaMessaging extends AbstractMessaging {
  readonly #send: Send;
  readonly #listeners = new Map<string, RegisterableListener>();
  #sending: Promise<void> = Promise.resolve();

  constructor(identity: AppIdentifier, send: Send) {
    super(identity);
    this.#send = send;
  }

  createUUID(): string {
    return crypto.randomUUID();
  }

  createMeta(): AppRequestMessage['meta'] {
    return {
      requestUuid: this.createUUID(),
      timestamp: new Date(),
      source: this.getAppIdentifier(),
    };
  }

  post(message: AppRequestMessage | BrowserTypes.WebConnectionProtocol6Goodbye): Promise<void> {
    // The goodbye belongs to the browser connection protocol; closing a window disconnects.
    if (message.type === 'WCP6Goodbye') {
      return Promise.resolve();
    }
    const json = JSON.stringify(message);
    // The proxy neither waits for nor catches `post`, so a failure is reported, not thrown. The
    // call that sent it then times out.
    this.#sending = this.#sending
      .then(() => this.#send(json))
      .catch((error: unknown) => {
        console.error('Qordia: the desktop agent did not take a message', error);
      });
    return this.#sending;
  }

  register(listener: RegisterableListener): void {
    if (listener.id !== null) {
      this.#listeners.set(listener.id, listener);
    }
  }

  unregister(id: string): void {
    this.#listeners.delete(id);
  }

  /** Delivers one message from the desktop agent. */
  receive(message: AgentMessage): void {
    for (const listener of [...this.#listeners.values()]) {
      if (listener.filter(message)) {
        listener.action(message);
      }
    }
  }

  disconnect(): Promise<void> {
    this.#listeners.clear();
    return Promise.resolve();
  }
}
