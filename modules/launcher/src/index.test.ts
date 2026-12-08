// @vitest-environment happy-dom
import {
  type ModuleContext,
  type ModuleInfo,
  type ModuleManifest,
  defineModule,
} from '@qordia/module';
import { createDesk } from '@qordia/testing';
import { afterEach, describe, expect, it, vi } from 'vitest';

import manifest from '../qordia-module.json';
import launcher from './index';

/** A desk whose blotter may save workspaces. */
const desk: Parameters<typeof createDesk>[0] = {
  platform: { id: 'test', name: 'Test' },
  apps: [
    {
      appId: 'blotter',
      title: 'Blotter',
      type: 'web',
      details: { url: 'blotter/index.html' },
      permissions: ['workspaces.manage'],
    },
    { appId: 'chart', title: 'Chart', type: 'web', details: { url: 'chart/index.html' } },
  ],
};
/** A module with a command it handles, and one it does not. */
const audit: ModuleManifest = {
  id: 'acme.audit',
  version: '1.0.0',
  engine: '*',
  title: 'Audit',
  main: 'index.js',
  contributes: {
    commands: [
      { id: 'acme.audit.show', title: 'Show the audit log' },
      { id: 'acme.audit.export', title: 'Export the audit log' },
    ],
  },
};

/** A permission a desk may grant a module. */
type Permission = ModuleInfo['permissions'][number];

/**
 * A desk with the launcher and the audit module, where blotter is open and saved as the workspace
 * Morning. `launched` lists each app the desk opened since, and `show` and `hide` watch the
 * launcher's window. The launcher asks for none of the permissions `withheld`.
 */
async function launching(withheld: readonly Permission[] = []) {
  const own = manifest as ModuleManifest;
  const asks = (own.permissions ?? []).filter((asked) => !withheld.includes(asked));
  const launched: string[] = [];
  const audited = vi.fn();
  let context: ModuleContext | undefined;
  const watched = defineModule({
    activate(ctx) {
      context = ctx;
      return launcher.activate(ctx);
    },
  });
  const handles = defineModule({
    async activate({ commands }) {
      await commands.handle('acme.audit.show', audited);
    },
  });
  const started = await createDesk(desk, {
    modules: [
      { manifest: { ...own, permissions: asks }, definition: watched },
      { manifest: audit, definition: handles },
    ],
    onLaunch: (appId) => {
      launched.push(appId);
    },
  });
  const blotter = await started.connect('blotter');
  await blotter.workspaces.save('Morning');
  if (!context) throw new Error('the launcher has not activated');
  const show = vi.spyOn(context.window, 'show');
  const hide = vi.spyOn(context.window, 'hide');
  return { context, launched, show, hide, audited };
}

/** Shows the launcher with its command, as the tray does, once it has taken the keyboard. */
async function show(context: ModuleContext): Promise<HTMLInputElement> {
  if (document.activeElement instanceof HTMLElement) {
    document.activeElement.blur();
  }
  await context.commands.execute('qordia.launcher.show');
  return vi.waitFor(() => {
    const search = document.querySelector<HTMLInputElement>('.q-launcher-search');
    expect(search).not.toBeNull();
    expect(document.activeElement).toBe(search);
    return search as HTMLInputElement;
  });
}

/** What the launcher lists now: each match's title and what kind of thing it is. */
function listed(): string[] {
  const buttons = [...document.querySelectorAll('.q-pick-list button')];
  return buttons.map((button) => {
    const [title, detail] = [...button.children].map((part) => part.textContent);
    return `${String(title)} (${String(detail)})`;
  });
}

/** The result titled `title`. */
function result(title: string): HTMLButtonElement {
  const buttons = [...document.querySelectorAll<HTMLButtonElement>('.q-pick-list button')];
  const found = buttons.find((button) => button.firstElementChild?.textContent === title);
  if (!found) throw new Error(`no result ${title}`);
  return found;
}

function type(search: HTMLInputElement, text: string): void {
  search.value = text;
  search.dispatchEvent(new Event('input'));
}

const press = (target: EventTarget, key: string, isComposing = false) =>
  target.dispatchEvent(new KeyboardEvent('keydown', { key, isComposing, bubbles: true }));

afterEach(() => {
  vi.restoreAllMocks();
  document.body.replaceChildren();
  document.adoptedStyleSheets = [];
  Reflect.deleteProperty(globalThis, 'fdc3');
  Reflect.deleteProperty(globalThis, '__QORDIA__');
});

describe('the launcher', () => {
  it('lists the apps, the saved workspaces and the other modules’ commands, with the keyboard', async () => {
    const { context, show: shown } = await launching();
    await show(context);
    expect(listed()).toEqual([
      'Blotter (App)',
      'Chart (App)',
      'Morning (Workspace)',
      'Show the audit log (Command)',
      'Export the audit log (Command)',
    ]);
    expect(shown.mock.calls).toEqual([[{ focus: true }]]);
  });

  it('finds what the user types, and Enter opens the first match once and hides', async () => {
    const { context, launched, hide } = await launching();
    const search = await show(context);
    type(search, ' CHA ');
    expect(listed()).toEqual(['Chart (App)']);
    press(search, 'Enter');
    press(search, 'Enter');
    await vi.waitFor(() => {
      expect(hide).toHaveBeenCalledOnce();
    });
    expect(launched).toEqual(['chart']);
  });

  it('leaves Enter and Escape to an input method while it composes', async () => {
    const { context, launched, hide } = await launching();
    const search = await show(context);
    press(search, 'Enter', true);
    press(search, 'Escape', true);
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(launched).toEqual([]);
    expect(hide).not.toHaveBeenCalled();
  });

  it('moves from the search box to the results with the down arrow', async () => {
    const { context } = await launching();
    const search = await show(context);
    press(search, 'ArrowDown');
    expect(document.activeElement).toBe(result('Blotter'));
  });

  it('hides on Escape, and once the user goes to another window', async () => {
    const { context, hide } = await launching();
    press(await show(context), 'Escape');
    expect(hide).toHaveBeenCalledOnce();
    await show(context);
    globalThis.dispatchEvent(new Event('blur'));
    expect(hide).toHaveBeenCalledTimes(2);
  });
});

describe('the launcher, as the desk grants it', () => {
  const apps = ['Blotter (App)', 'Chart (App)'];
  const workspaces = ['Morning (Workspace)'];
  const commands = ['Show the audit log (Command)', 'Export the audit log (Command)'];
  it.each<[readonly Permission[], string[]]>([
    [['apps.launch'], [...workspaces, ...commands]],
    [['workspaces.manage'], [...apps, ...commands]],
    [['apps.launch', 'workspaces.manage'], commands],
  ])('lists what it may open without %j', async (withheld, expected) => {
    const logged = vi.spyOn(console, 'error');
    const { context } = await launching(withheld);
    await show(context);
    expect(listed()).toEqual(expected);
    expect(logged).not.toHaveBeenCalled();
  });
});

describe('what the user picks in the launcher', () => {
  it('restores a workspace and runs a command', async () => {
    const { context, launched, audited } = await launching();
    await show(context);
    expect(launched).toEqual([]);
    result('Morning').click();
    await vi.waitFor(() => {
      expect(launched).toContain('blotter');
    });
    await show(context);
    result('Show the audit log').click();
    await vi.waitFor(() => {
      expect(audited).toHaveBeenCalledOnce();
    });
  });

  it('says why a pick failed, and shows again with the keyboard', async () => {
    const { context, show: shown, hide } = await launching();
    await show(context);
    result('Export the audit log').click();
    const note = document.querySelector('[role="status"]');
    await vi.waitFor(() => {
      expect(note?.textContent).toBe('module `acme.audit` does not handle `acme.audit.export` now');
      expect(shown).toHaveBeenCalledTimes(2);
    });
    expect(shown).toHaveBeenLastCalledWith({ focus: true });
    expect(hide).not.toHaveBeenCalled();
  });
});
