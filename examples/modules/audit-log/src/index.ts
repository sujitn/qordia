/**
 * An example module: logs each context the desk's apps broadcast, through an interceptor, in its
 * window. It lets every broadcast through.
 *
 * @packageDocumentation
 */
import { defineModule } from '@qordia/module';
import { adoptKit } from '@qordia/ui-kit';

/** How many lines the window keeps. */
export const KEPT = 200;

export default defineModule({
  async activate({ interceptors, commands, window }) {
    adoptKit('ol { margin: 0; padding: 8px 16px 8px 40px; font-family: monospace; }');
    const log = document.body.appendChild(document.createElement('ol'));
    await interceptors.handle('acme.audit-log.broadcasts', ({ source, channelId, context }) => {
      const item = log.appendChild(document.createElement('li'));
      item.textContent = `${new Date().toISOString()} ${source.appId} on ${channelId}: ${context.type}`;
      if (log.childElementCount > KEPT) {
        log.firstElementChild?.remove();
      }
      return { action: 'pass' };
    });
    await commands.handle('acme.audit-log.show', () => window.show({ focus: true }));
  },
});
