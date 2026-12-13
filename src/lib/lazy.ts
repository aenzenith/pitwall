// A page or a dialog of the main window whose code is a chunk of its own: not read while the window
// comes up, only when it first shows or once the window has had its first moments (`warm`). Once
// loaded it renders at once, as a component imported by name does: never an empty frame first.

import { defineAsyncComponent, type Component } from "vue";

type Loader = () => Promise<unknown>;

/** Each lazy component's own loader: what `warm` reads ahead. */
const loaders = new WeakMap<Component, Loader>();

/** A component loaded on its first use, typed as the one it stands for. */
export function lazy<T extends Component>(load: () => Promise<{ default: T }>): T {
  const component = defineAsyncComponent(load);
  loaders.set(component, load);
  return component;
}

/** Loads them ahead, one at a time and each in a moment the window has to spare, so none takes a
 * frame from the road or a click. Each is read first on its own; only one that came in is handed to
 * its component (Vue keeps a failed load for good), so one that failed here loads on its first use. */
export function warm(components: Component[]): void {
  const queue = [...components];
  const idle = (run: () => void): void => {
    if (typeof window.requestIdleCallback === "function") window.requestIdleCallback(run, { timeout: 2000 });
    else window.setTimeout(run, 50);
  };
  const next = (): void => {
    const component = queue.shift();
    if (!component) return;
    const load = loaders.get(component);
    const resolve = (component as { __asyncLoader?: () => Promise<unknown> }).__asyncLoader;
    if (!load || !resolve) return idle(next);
    load()
      .then(() => resolve())
      .then(
        () => idle(next),
        () => idle(next),
      );
  };
  idle(next);
}
