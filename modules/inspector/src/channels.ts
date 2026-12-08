import type { InspectedChannel, InspectedContext } from '@qordia/module';

import { element, table } from './dom';

function size(bytes: number): string {
  return bytes < 1024 ? `${String(bytes)} B` : `${(bytes / 1024).toFixed(1)} KiB`;
}

/** Who sent a context: its app, and its instance when its metadata names one. */
function sender({ metadata }: InspectedContext): string {
  const { source } = metadata;
  if (typeof source !== 'object' || source === null) {
    return '';
  }
  const { appId, instanceId } = source as Record<string, unknown>;
  return [appId, instanceId].filter((part) => typeof part === 'string').join(' ');
}

/** Sets the text of `element`, unless it has it, which would clear what the user selected. */
function setText(element: HTMLElement, text: string): void {
  if (element.textContent !== text) {
    element.textContent = text;
  }
}

/** A context as drawn: its type, size and sender, and its JSON while it is open. */
class Drawn {
  readonly details = document.createElement('details');
  readonly #summary = element('summary');
  readonly #json = element('pre');
  #kept: InspectedContext | undefined;

  /** Opens the context when `open` has `key`, and keeps `key` in `open` while it is open. */
  constructor(open: Set<string>, key: string) {
    this.details.append(this.#summary, this.#json);
    this.details.open = open.has(key);
    this.details.addEventListener('toggle', () => {
      if (this.details.open) {
        open.add(key);
        this.#fill();
      } else {
        open.delete(key);
      }
    });
  }

  /** Shows `kept`, the latest context of its channel and type. */
  update(kept: InspectedContext): void {
    this.#kept = kept;
    const about = [kept.type, size(kept.bytes), sender(kept)].filter((part) => part !== '');
    setText(this.#summary, about.join(' · '));
    if (this.details.open) {
      this.#fill();
    }
  }

  #fill(): void {
    if (this.#kept !== undefined) {
      const { context } = this.#kept;
      const json =
        context === null
          ? 'Left out: the snapshot has no room for it.'
          : JSON.stringify(context, null, 2);
      setText(this.#json, json);
    }
  }
}

/**
 * The channels and their contexts. They are drawn again when a channel comes or goes, or its
 * members or context types change; otherwise each context is updated where it is, so what the user
 * selected or focused stays.
 * A context's JSON shows once the user opens it, and stays open as the channels are drawn again.
 */
export class Channels {
  readonly #body: HTMLElement;
  /** The channels, their members and their context types, as drawn last. */
  #drawn: string | undefined;
  /** Each context drawn, by channel and type. */
  readonly #contexts = new Map<string, Drawn>();
  /** The contexts the user opened, by channel and type. */
  readonly #open = new Set<string>();

  constructor(body: HTMLElement) {
    this.#body = body;
  }

  draw(channels: InspectedChannel[]): void {
    const kinds = channels.map(({ id, type, members, contexts }) => [
      id,
      type,
      members,
      contexts.map((kept) => kept.type),
    ]);
    const drawn = JSON.stringify(kinds);
    if (drawn !== this.#drawn) {
      this.#drawn = drawn;
      this.#contexts.clear();
      const rows = channels.map(({ id, type, members, contexts }) => {
        const kept = contexts.map((context) => this.#add(id, context.type));
        return [id, type, members.join(', '), kept.length === 0 ? '' : element('div', ...kept)];
      });
      this.#body.replaceChildren(table(['Channel', 'Kind', 'Members', 'Contexts'], rows, 'None.'));
    }
    for (const { id, contexts } of channels) {
      for (const kept of contexts) {
        this.#contexts.get(`${id}\n${kept.type}`)?.update(kept);
      }
    }
  }

  #add(channel: string, contextType: string): HTMLElement {
    const key = `${channel}\n${contextType}`;
    const drawn = new Drawn(this.#open, key);
    this.#contexts.set(key, drawn);
    return drawn.details;
  }
}
