/**
 * Answers a function that runs `task`, one run at a time: calls made while it runs make it run
 * once more after. Each failure goes to `failed`.
 */
export function serially(task: () => Promise<void>, failed: (error: unknown) => void): () => void {
  let turn = Promise.resolve();
  let due = false;
  const run = (): Promise<void> => {
    due = false;
    return task();
  };
  return () => {
    if (!due) {
      due = true;
      // Run even after `failed` threw.
      turn = turn.then(run, run).catch(failed);
    }
  };
}

/** Calls `changed` each time the page's scale changes, as when its window moves monitor. */
export function onScaleChange(changed: () => void): void {
  const current = () => matchMedia(`(resolution: ${String(globalThis.devicePixelRatio)}dppx)`);
  let scale = current();
  const heard = (): void => {
    scale.removeEventListener('change', heard);
    scale = current();
    scale.addEventListener('change', heard);
    changed();
  };
  scale.addEventListener('change', heard);
}
