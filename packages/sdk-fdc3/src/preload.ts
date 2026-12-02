/**
 * The script the runtime injects into every app window, before the app's own scripts. The
 * runtime defines `QORDIA_IDENTITY`, the window's app instance, in a function scope around it,
 * so it leaves no global behind.
 */
import type { AppIdentifier } from '@finos/fdc3-standard';
import { channel, invoke } from '@qordia/protocol';

import { install } from './install';

declare const QORDIA_IDENTITY: AppIdentifier;

install(window, QORDIA_IDENTITY, { invoke, channel });
