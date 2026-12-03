import { SvelteMap } from 'svelte/reactivity';

import {
  canRedo,
  canUndo,
  type CanvasHistoryEntry,
  commitRedo,
  commitUndo,
  emptyHistory,
  type HistoryStack,
  MAX_HISTORY_ENTRIES,
  peekRedo,
  peekUndo,
  pushHistory,
} from '../utils/canvas-history.js';

/** Keeps separate session-only undo and redo stacks per project in window memory. */
class ProjectHistoryStore {
  readonly #stacks = new SvelteMap<string, HistoryStack<CanvasHistoryEntry>>();

  stack(projectId: string): HistoryStack<CanvasHistoryEntry> {
    return this.#stacks.get(projectId) ?? emptyHistory();
  }

  canUndo(projectId: string): boolean {
    return canUndo(this.stack(projectId));
  }

  canRedo(projectId: string): boolean {
    return canRedo(this.stack(projectId));
  }

  push(projectId: string, entry: CanvasHistoryEntry, limit = MAX_HISTORY_ENTRIES): void {
    this.#stacks.set(projectId, pushHistory(this.stack(projectId), entry, limit));
  }

  peekUndo(projectId: string): CanvasHistoryEntry | null {
    return peekUndo(this.stack(projectId));
  }

  peekRedo(projectId: string): CanvasHistoryEntry | null {
    return peekRedo(this.stack(projectId));
  }

  commitUndo(projectId: string): void {
    this.#stacks.set(projectId, commitUndo(this.stack(projectId)));
  }

  commitRedo(projectId: string, limit = MAX_HISTORY_ENTRIES): void {
    this.#stacks.set(projectId, commitRedo(this.stack(projectId), limit));
  }

  clearAll(): void {
    this.#stacks.clear();
  }
}

export const projectHistory = new ProjectHistoryStore();
