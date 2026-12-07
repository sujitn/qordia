import type {
  ActivityEntry,
  DeskSnapshot,
  InspectedInstance,
  InspectedListener,
  InspectedModule,
  WindowInfo,
} from '@qordia/module';

import { Channels } from './channels';
import { type Cell, element, lines, section, table } from './dom';

export const CSS = `
.q-inspector-section { padding: 0 16px 12px; }
.q-inspector-section h2 { margin: 12px 0 4px; font-size: 1em; font-weight: 600; }
.q-inspector-section table { width: 100%; border-collapse: collapse; font-size: 0.9em; }
.q-inspector-section th,
.q-inspector-section td { padding: 2px 8px 2px 0; text-align: start; vertical-align: top; }
.q-inspector-section th { font-weight: 600; opacity: 0.7; }
.q-inspector-section pre { margin: 4px 0; white-space: pre-wrap; overflow-wrap: anywhere; }
.q-inspector-lines > div { white-space: pre-line; }
`;

const CLOCK = new Intl.DateTimeFormat([], { timeStyle: 'medium' });

function listener({ kind, channel, intent, event, contextTypes }: InspectedListener): string {
  const types = contextTypes.length === 0 ? 'any type' : contextTypes.join(', ');
  const heard = event ?? 'any';
  const texts: Record<InspectedListener['kind'], string> = {
    context: `context: ${types}, on ${channel ?? 'its user channel'}`,
    intent: `intent ${intent ?? ''}: ${types}`,
    event: `event: ${heard}`,
    privateChannel: `private channel ${channel ?? ''}: ${heard}`,
  };
  return texts[kind];
}

const windowRow = (w: WindowInfo): Cell[] => [
  w.title,
  w.appId,
  w.instanceId,
  w.channel ?? '',
  w.focused ? 'yes' : '',
];

const moduleRow = (m: InspectedModule): Cell[] => [
  m.id,
  m.version,
  m.permissions.join(', '),
  m.instanceId ?? '',
  m.shown ? 'yes' : 'no',
];

const instanceRow = (i: InspectedInstance): Cell[] => [
  i.instanceId,
  i.appId,
  i.channel ?? '',
  lines(i.listeners.map(listener)),
];

const activityRow = (a: ActivityEntry): Cell[] => [
  CLOCK.format(a.at),
  a.instanceId ?? 'desk',
  a.what,
  a.detail,
  a.count > 1 ? `×${String(a.count)}` : '',
];

/** A section of the page, drawn again only when what it shows has changed. */
class Section {
  readonly #body = element('div');
  /** What it shows, as drawn last. */
  #drawn: string | undefined;

  constructor(parent: HTMLElement, heading: string) {
    parent.append(section(heading, this.#body));
  }

  /** Draws `content`, unless what it shows, `shows`, is what it drew last. */
  draw(shows: unknown, content: () => Cell[]): void {
    const drawn = JSON.stringify(shows);
    if (drawn !== this.#drawn) {
      this.#drawn = drawn;
      this.#body.replaceChildren(...content());
    }
  }
}

/**
 * The inspector's page: a section for each part of the desk, drawn again when it changes, so an
 * idle desk keeps what the user selected.
 */
export class View {
  readonly #status = element('p');
  readonly #windows: Section;
  readonly #modules: Section;
  readonly #channels: Channels;
  readonly #instances: Section;
  readonly #activity: Section;

  constructor(root: HTMLElement) {
    const heading = element('h1', 'Desk inspector');
    heading.className = 'q-heading';
    this.#status.className = 'q-muted';
    root.replaceChildren(heading, this.#status);
    this.#windows = new Section(root, 'Windows');
    this.#modules = new Section(root, 'Modules');
    const channels = element('div');
    root.append(section('Channels', channels));
    this.#channels = new Channels(channels);
    this.#instances = new Section(root, 'FDC3 instances');
    this.#activity = new Section(root, 'Activity');
  }

  /** Draws `snapshot`. */
  show({ windows, modules, leftOut, channels, instances, activity }: DeskSnapshot): void {
    this.#status.textContent = `As of ${CLOCK.format(Date.now())}`;
    this.#windows.draw(windows, () => [
      table(
        ['Title', 'App', 'Instance', 'Channel', 'Focused'],
        windows.map(windowRow),
        'None open.',
      ),
    ]);
    this.#modules.draw([modules, leftOut], () => [
      table(
        ['Module', 'Version', 'Permissions', 'Instance', 'Shows'],
        modules.map(moduleRow),
        'None loaded.',
      ),
      ...(leftOut.length === 0 ? [] : [element('h2', 'Left out'), lines(leftOut)]),
    ]);
    this.#channels.draw(channels);
    this.#instances.draw(instances, () => [
      table(
        ['Instance', 'App', 'Channel', 'Listeners'],
        instances.map(instanceRow),
        'None connected.',
      ),
    ]);
    this.#activity.draw(activity, () => [
      table(
        ['At', 'From', 'What', 'About', ''],
        [...activity].reverse().map(activityRow),
        'Nothing yet.',
      ),
    ]);
  }

  /** Shows why the desk could not be read, over what was read last. */
  failed(message: string): void {
    this.#status.textContent = message;
  }
}
