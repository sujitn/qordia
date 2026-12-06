/**
 * A standard FDC3 3.0 `window.fdc3`: the FINOS reference proxy over a Qordia transport.
 *
 * @packageDocumentation
 */
export { createDesktopAgent } from './api/v3';
export { type ChooseIntent, askUser } from './core/install';
export { type AgentMessage, QordiaMessaging, type Send } from './core/messaging';
