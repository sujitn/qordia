/**
 * Qordia's inspector, for a desk started with `--dev`: what the desk is doing, read again each
 * second while its window shows.
 *
 * @packageDocumentation
 */
import { type DeskSnapshot, type ModuleContext, QordiaError, defineModule } from '@qordia/module';
import { adoptKit, failures, serially } from '@qordia/ui-kit';

import { CSS, View } from './view';

/** How long the inspector waits after reading the desk before it reads it again, in ms. */
export const EVERY = 1000;
/** How long it waits after a read failed while its window shows, as when the desk locks, in ms. */
export const AFTER_FAILURE = 5000;

const failed = failures('the inspector');

/** Reads the desk into its view, again and again while its window shows. */
class Inspector {
  readonly #ctx: ModuleContext;
  readonly #view = new View(document.body);
  /** Reads the desk now, one read at a time. */
  readonly read = serially(() => this.#readOnce(), failed('read the desk'));
  /** The next read, while one is due. */
  #due: ReturnType<typeof setTimeout> | undefined;
  /** Whether its window shows, as far as the inspector knows. */
  #shown = false;

  constructor(ctx: ModuleContext) {
    this.#ctx = ctx;
  }

  /** Shows the window, and reads the desk until it hides. */
  async show(): Promise<void> {
    await this.#ctx.window.show({ focus: true });
    this.#shown = true;
    this.read();
  }

  async #readOnce(): Promise<void> {
    clearTimeout(this.#due);
    const wait = await this.#snapshot();
    if (wait !== undefined) {
      this.#due = setTimeout(this.read, wait);
    }
  }

  /**
   * Reads the desk into the view. Answers how long to wait before the next read, or `undefined`
   * once the window has hidden, or when the desk never lets the inspector read it.
   */
  async #snapshot(): Promise<number | undefined> {
    let snapshot: DeskSnapshot;
    try {
      snapshot = await this.#ctx.inspector.snapshot();
    } catch (error) {
      const { code, message } = QordiaError.from(error);
      this.#view.failed(message);
      return code !== 'permission_denied' && this.#shown ? AFTER_FAILURE : undefined;
    }
    this.#view.show(snapshot);
    const me = snapshot.modules.find(({ id }) => id === this.#ctx.module.id);
    this.#shown = me?.shown === true;
    return this.#shown ? EVERY : undefined;
  }
}

export default defineModule({
  async activate(ctx) {
    adoptKit(CSS);
    const inspector = new Inspector(ctx);
    await ctx.commands.handle(`${ctx.module.id}.show`, () => inspector.show());
    // A window that shows already, after its page reloaded say, goes on being read.
    inspector.read();
  },
});
