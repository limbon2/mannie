import type { DocumentElement } from '../generated/bindings.js';

import type { ShortcutKeyInput } from './canvas-history.js';

export type LayerOrderAction = 'back' | 'backward' | 'forward' | 'front';

export interface LayerRow {
  element: DocumentElement;
  id: string;
  number: number;
  stackingIndex: number;
}

/** Returns elements in topmost-first display order (end of elements array is top of list). */
export function layerRows(elements: readonly DocumentElement[]): LayerRow[] {
  const rows: LayerRow[] = [];
  for (let index = elements.length - 1; index >= 0; index -= 1) {
    const element = elements[index];
    rows.push({
      element,
      id: element.id,
      number: index + 1,
      stackingIndex: index,
    });
  }
  return rows;
}

/** Computes the next layer ID when stepping up or down through topmost-first rows. */
export function adjacentLayerId(
  rows: readonly LayerRow[],
  currentId: string | null,
  direction: 'down' | 'up',
): string | null {
  if (rows.length === 0) {
    return null;
  }
  if (currentId === null) {
    return direction === 'down' ? rows[0].id : rows[rows.length - 1].id;
  }
  const index = rows.findIndex((row) => row.id === currentId);
  if (index === -1) {
    return rows[0].id;
  }
  const nextIndex = direction === 'down' ? Math.min(rows.length - 1, index + 1) : Math.max(0, index - 1);
  return rows[nextIndex].id;
}

function sameIdOrder(left: readonly string[], right: readonly string[]): boolean {
  if (left.length !== right.length) {
    return false;
  }
  for (let index = 0; index < left.length; index += 1) {
    if (left[index] !== right[index]) {
      return false;
    }
  }
  return true;
}

/** Computes the next paint-order ID list (bottom to top), or null if the action is a no-op. */
export function reorderedIds(
  ids: readonly string[],
  selectedIds: readonly string[],
  action: LayerOrderAction,
): string[] | null {
  const tooFew = ids.length < 2;
  const noneSelected = selectedIds.length === 0;
  if (tooFew || noneSelected) {
    return null;
  }
  const selected = new Set(selectedIds);
  const hasSelection = ids.some((id) => selected.has(id));
  if (!hasSelection) {
    return null;
  }

  let next: string[];
  if (action === 'front') {
    const rest = ids.filter((id) => !selected.has(id));
    const moved = ids.filter((id) => selected.has(id));
    next = [...rest, ...moved];
  } else if (action === 'back') {
    const moved = ids.filter((id) => selected.has(id));
    const rest = ids.filter((id) => !selected.has(id));
    next = [...moved, ...rest];
  } else if (action === 'forward') {
    next = [...ids];
    for (let index = next.length - 2; index >= 0; index -= 1) {
      const currentSelected = selected.has(next[index]);
      const aboveUnselected = !selected.has(next[index + 1]);
      if (currentSelected && aboveUnselected) {
        const temp = next[index];
        next[index] = next[index + 1];
        next[index + 1] = temp;
      }
    }
  } else {
    next = [...ids];
    for (let index = 1; index < next.length; index += 1) {
      const currentSelected = selected.has(next[index]);
      const belowUnselected = !selected.has(next[index - 1]);
      if (currentSelected && belowUnselected) {
        const temp = next[index];
        next[index] = next[index - 1];
        next[index - 1] = temp;
      }
    }
  }

  return sameIdOrder(ids, next) ? null : next;
}

export function canReorder(ids: readonly string[], selectedIds: readonly string[], action: LayerOrderAction): boolean {
  return reorderedIds(ids, selectedIds, action) !== null;
}

/** Matches Ctrl/Cmd + [ / ] and Ctrl/Cmd + Shift + [ / ] for layer ordering. */
export function layerOrderShortcutOf(input: ShortcutKeyInput): LayerOrderAction | null {
  const hasPrimary = input.ctrlKey || input.metaKey;
  if (input.isComposing || input.altKey || !hasPrimary) {
    return null;
  }
  const isCloseBracket = input.key === ']' || input.key === '}';
  if (isCloseBracket) {
    const toFront = input.shiftKey || input.key === '}';
    return toFront ? 'front' : 'forward';
  }
  const isOpenBracket = input.key === '[' || input.key === '{';
  if (isOpenBracket) {
    const toBack = input.shiftKey || input.key === '{';
    return toBack ? 'back' : 'backward';
  }
  return null;
}
