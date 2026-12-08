import type { DesktopAgent } from '@finos/fdc3-standard';
import { createPlatform } from '@qordia/platform';
import { type Connection, type ModuleInfo, QordiaError, connection } from '@qordia/protocol';

import { createContext, type ModuleContext } from './context';

/** A module's code. */
export interface ModuleDefinition {
  /**
   * Runs once, as the module's window loads. Its window opens when someone signs in to the desk, or
   * as the desk starts if it has no sign-in, and starts hidden.
   */
  activate(context: ModuleContext): void | Promise<void>;
  /**
   * Runs once, after `activate` has, when the user signs out, whose session's module windows close
   * a second later, or when the page goes away, as when the desk quits. The page may be gone before
   * a promise it returns settles.
   */
  deactivate?(): void | Promise<void>;
}

/**
 * Runs `definition` in a module's window. Anywhere else, such as in an app's window or a test, it
 * only returns `definition`.
 */
export function defineModule(definition: ModuleDefinition): ModuleDefinition {
  const { fdc3 } = globalThis as { fdc3?: DesktopAgent };
  if (fdc3 !== undefined) {
    start(definition, fdc3).catch((error: unknown) => {
      console.error('Qordia: the module failed to start', error);
    });
  }
  return definition;
}

/**
 * Runs `definition` as the module whose page has `connection` and `fdc3`, and resolves once its
 * `activate` has. `defineModule` does this in a module's window, and `@qordia/testing` on a test
 * desk.
 */
export async function runModule(
  definition: ModuleDefinition,
  connection: Connection,
  fdc3: DesktopAgent,
): Promise<void> {
  const module = await connection.invoke<ModuleInfo | null>('current_module');
  if (module === null) {
    const message = "this page is an app's, not a module's";
    throw new QordiaError({ code: 'invalid_input', message });
  }
  await run(definition, module, connection, fdc3);
}

/** Runs `definition` on the page, if it is a module's: not an app's, or outside the runtime. */
async function start(definition: ModuleDefinition, fdc3: DesktopAgent): Promise<void> {
  const module = await connection
    .invoke<ModuleInfo | null>('current_module')
    .catch((error: unknown) => {
      if (QordiaError.from(error).code === 'unavailable') {
        return null;
      }
      throw error;
    });
  if (module !== null) {
    await run(definition, module, connection, fdc3);
  }
}

async function run(
  definition: ModuleDefinition,
  module: ModuleInfo,
  connection: Connection,
  fdc3: DesktopAgent,
): Promise<void> {
  await definition.activate(createContext(module, connection, fdc3));
  if (definition.deactivate === undefined) {
    return;
  }
  let active = true;
  const deactivate = (): void => {
    if (!active) {
      return;
    }
    active = false;
    new Promise<void>((resolve) => {
      resolve(definition.deactivate?.());
    }).catch((error: unknown) => {
      console.error(`Qordia: module ${module.id} failed to deactivate`, error);
    });
  };
  await createPlatform(connection).auth.onSignOut(deactivate);
  if ('addEventListener' in globalThis) {
    globalThis.addEventListener('pagehide', deactivate);
  }
}
