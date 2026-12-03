import type { LayerRect } from '@mannie/plugin-sdk/surface';

/** Maximum number of completed edits kept per project for the window session. */
export const MAX_HISTORY_ENTRIES = 100;

export type HistoryDirection = 'redo' | 'undo';

export interface SnapshotElement {
  fill: string;
  height: number;
  id: string;
  rotation: number;
  width: number;
  x: number;
  y: number;
}

export interface IndexedElement {
  element: SnapshotElement;
  index: number;
}

export interface SnapshotTransform {
  elementId: string;
  height: number;
  rotation: number;
  width: number;
  x: number;
  y: number;
}

export type CanvasHistoryEntry =
  | { after: LayerRect; before: LayerRect; elementId: string; kind: 'geometry' }
  | { after: number; before: number; elementId: string; kind: 'rotation' }
  | { after: readonly SnapshotTransform[]; before: readonly SnapshotTransform[]; kind: 'transforms' }
  | { after: readonly string[]; before: readonly string[]; kind: 'order' }
  | { after: string; before: string; elementId: string; kind: 'fill' }
  | { created: readonly IndexedElement[]; kind: 'create' }
  | { deleted: readonly IndexedElement[]; kind: 'delete' };

export interface HistoryStack<T> {
  readonly future: readonly T[];
  readonly past: readonly T[];
}

export interface ShortcutKeyInput {
  altKey: boolean;
  ctrlKey: boolean;
  isComposing?: boolean;
  key: string;
  metaKey: boolean;
  shiftKey: boolean;
}

export function emptyHistory<T>(): HistoryStack<T> {
  return { future: [], past: [] };
}

export function canUndo<T>(stack: HistoryStack<T>): boolean {
  return stack.past.length > 0;
}

export function canRedo<T>(stack: HistoryStack<T>): boolean {
  return stack.future.length > 0;
}

/** Appends a completed edit, trims oldest entries beyond the cap and clears the redo branch. */
export function pushHistory<T>(stack: HistoryStack<T>, entry: T, limit = MAX_HISTORY_ENTRIES): HistoryStack<T> {
  if (limit <= 0) {
    return emptyHistory();
  }
  const nextPast = [...stack.past, entry];
  const trimmed = nextPast.length > limit ? nextPast.slice(nextPast.length - limit) : nextPast;
  return { future: [], past: trimmed };
}

export function peekUndo<T>(stack: HistoryStack<T>): T | null {
  return stack.past.at(-1) ?? null;
}

export function peekRedo<T>(stack: HistoryStack<T>): T | null {
  return stack.future.at(-1) ?? null;
}

/** Moves the newest undo entry onto the redo branch after its inverse command succeeds. */
export function commitUndo<T>(stack: HistoryStack<T>): HistoryStack<T> {
  if (stack.past.length === 0) {
    return stack;
  }
  const entry = stack.past.at(-1);
  if (entry === undefined) {
    return stack;
  }
  return {
    future: [...stack.future, entry],
    past: stack.past.slice(0, -1),
  };
}

/** Moves the newest redo entry back onto the undo branch after its command succeeds. */
export function commitRedo<T>(stack: HistoryStack<T>, limit = MAX_HISTORY_ENTRIES): HistoryStack<T> {
  if (stack.future.length === 0) {
    return stack;
  }
  const entry = stack.future.at(-1);
  if (entry === undefined) {
    return stack;
  }
  const nextPast = [...stack.past, entry];
  const trimmed = nextPast.length > limit ? nextPast.slice(nextPast.length - limit) : nextPast;
  return {
    future: stack.future.slice(0, -1),
    past: trimmed,
  };
}

/** Matches Ctrl/Cmd+Z for undo and Ctrl/Cmd+Shift+Z or Ctrl+Y for redo. */
export function historyShortcutOf(input: ShortcutKeyInput): HistoryDirection | null {
  const hasPrimaryModifier = input.ctrlKey || input.metaKey;
  if (input.isComposing || input.altKey || !hasPrimaryModifier) {
    return null;
  }
  const lower = input.key.toLowerCase();
  if (lower === 'z') {
    return input.shiftKey ? 'redo' : 'undo';
  }
  const isCtrlY = lower === 'y' && input.ctrlKey && !input.metaKey && !input.shiftKey;
  if (isCtrlY) {
    return 'redo';
  }
  return null;
}
