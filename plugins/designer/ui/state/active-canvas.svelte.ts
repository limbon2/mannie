import type { ProjectViewport } from './viewport.svelte.js';

class ActiveCanvas {
  viewport = $state.raw<ProjectViewport | null>(null);

  attach(viewport: ProjectViewport): void {
    this.viewport = viewport;
  }

  detach(viewport: ProjectViewport): void {
    if (this.viewport === viewport) {
      this.viewport = null;
    }
  }
}

/** Bridges the currently mounted project viewport to the Designer sidebar layers list. */
export const activeCanvas = new ActiveCanvas();
