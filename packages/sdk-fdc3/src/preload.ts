/**
 * The script the runtime injects into every app window, before the app's own scripts. The
 * runtime defines `QORDIA_IDENTITY`, the window's app instance, in a function scope around it,
 * so it leaves no global behind.
 */
import type { AppIdentifier } from '@finos/fdc3-standard';
import { channel, invoke } from '@qordia/protocol';

import { install } from './install';

declare const QORDIA_IDENTITY: AppIdentifier;

const loaded = new Promise((resolve) => {
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', resolve, { once: true });
  } else {
    resolve(undefined);
  }
});
install(window, QORDIA_IDENTITY, { invoke, channel }, loaded);
