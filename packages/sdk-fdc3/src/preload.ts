/**
 * The script the runtime injects into every app window, before the app's own scripts. The
 * runtime defines `QORDIA_IDENTITY`, the window's app instance, in a function scope around it.
 */
import type { AppIdentifier } from '@finos/fdc3-standard';
import { createConnection, installConnection } from '@qordia/protocol';
import { tauri } from '@qordia/protocol/tauri';

import { createDesktopAgent } from './api/v3';
import { install } from './core/install';

declare const QORDIA_IDENTITY: AppIdentifier;

const loaded = new Promise((resolve) => {
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', resolve, { once: true });
  } else {
    resolve(undefined);
  }
});
installConnection(createConnection(tauri));
install(window, QORDIA_IDENTITY, tauri, loaded, createDesktopAgent);
