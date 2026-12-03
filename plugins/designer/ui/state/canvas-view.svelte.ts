import { SvelteMap } from 'svelte/reactivity';

import { IDENTITY_VIEW, type View } from '../utils/canvas-selection.js';

/** Keeps each project's camera view for the current window session. */
class ProjectViewStore {
  readonly #views = new SvelteMap<string, View>();

  get(projectId: string): View {
    return this.#views.get(projectId) ?? IDENTITY_VIEW;
  }

  set(projectId: string, view: View): void {
    this.#views.set(projectId, view);
  }

  clearAll(): void {
    this.#views.clear();
  }
}

export const projectViews = new ProjectViewStore();
