import type { LayerRect } from '@mannie/plugin-sdk/surface';

import { DOCUMENT_LIMIT } from './canvas-geometry.js';
import type { ShortcutKeyInput, SnapshotTransform } from './canvas-history.js';
import { type Point, rotatedElementBounds, selectionBounds } from './canvas-selection.js';

export type AlignKind = 'bottom' | 'center-x' | 'center-y' | 'left' | 'right' | 'top';
export type DistributeAxis = 'horizontal' | 'vertical';

export interface AlignShortcutInput extends ShortcutKeyInput {
  code?: string;
}

interface DistributeEntry {
  boxStart: number;
  index: number;
  item: SnapshotTransform;
  size: number;
}

const ALIGN_EPSILON = 1e-6;

const ALIGN_KEY_MAP: Partial<Record<string, AlignKind>> = {
  a: 'left',
  d: 'right',
  h: 'center-x',
  s: 'bottom',
  v: 'center-y',
  w: 'top',
};

const ALIGN_CODE_MAP: Partial<Record<string, AlignKind>> = {
  KeyA: 'left',
  KeyD: 'right',
  KeyH: 'center-x',
  KeyS: 'bottom',
  KeyV: 'center-y',
  KeyW: 'top',
};

function normalizeZero(value: number): number {
  return value === 0 ? 0 : value;
}

function clampOrigin(origin: number, size: number): number {
  const maxOrigin = DOCUMENT_LIMIT - size;
  const clamped = Math.min(maxOrigin, Math.max(-DOCUMENT_LIMIT, origin));
  return normalizeZero(clamped);
}

function alignmentDelta(box: LayerRect, aggregate: LayerRect, kind: AlignKind): Point {
  if (kind === 'left') {
    return { x: aggregate.x - box.x, y: 0 };
  }
  if (kind === 'center-x') {
    const targetCenter = aggregate.x + aggregate.width / 2;
    const itemCenter = box.x + box.width / 2;
    return { x: targetCenter - itemCenter, y: 0 };
  }
  if (kind === 'right') {
    return { x: aggregate.x + aggregate.width - (box.x + box.width), y: 0 };
  }
  if (kind === 'top') {
    return { x: 0, y: aggregate.y - box.y };
  }
  if (kind === 'center-y') {
    const targetCenter = aggregate.y + aggregate.height / 2;
    const itemCenter = box.y + box.height / 2;
    return { x: 0, y: targetCenter - itemCenter };
  }
  return { x: 0, y: aggregate.y + aggregate.height - (box.y + box.height) };
}

/**
 * Aligns two or more selected elements to the chosen edge or center of their aggregate bounding box.
 * Returns null when fewer than two elements are selected or every element is already aligned.
 */
export function alignElements(selected: readonly SnapshotTransform[], kind: AlignKind): SnapshotTransform[] | null {
  if (selected.length < 2) {
    return null;
  }
  const aggregate = selectionBounds(selected);
  if (aggregate === null) {
    return null;
  }

  let changed = false;
  const next: SnapshotTransform[] = [];
  for (const item of selected) {
    const box = rotatedElementBounds(item);
    if (box === null) {
      next.push(item);
      continue;
    }
    const delta = alignmentDelta(box, aggregate, kind);
    const nextX = clampOrigin(item.x + delta.x, item.width);
    const nextY = clampOrigin(item.y + delta.y, item.height);
    const movedX = Math.abs(nextX - item.x) > ALIGN_EPSILON;
    const movedY = Math.abs(nextY - item.y) > ALIGN_EPSILON;
    if (movedX || movedY) {
      changed = true;
      next.push({
        ...item,
        x: movedX ? nextX : item.x,
        y: movedY ? nextY : item.y,
      });
    } else {
      next.push(item);
    }
  }

  return changed ? next : null;
}

/** Matches Alt+A/H/D/W/V/S outside text inputs to align the current multi-selection. */
export function alignShortcutOf(input: AlignShortcutInput): AlignKind | null {
  const onlyAlt = input.altKey && !input.ctrlKey && !input.metaKey && !input.shiftKey;
  if (input.isComposing || !onlyAlt) {
    return null;
  }
  if (input.code !== undefined) {
    const byCode = ALIGN_CODE_MAP[input.code];
    if (byCode !== undefined) {
      return byCode;
    }
  }
  return ALIGN_KEY_MAP[input.key.toLowerCase()] ?? null;
}

const DISTRIBUTE_KEY_MAP: Partial<Record<string, DistributeAxis>> = {
  h: 'horizontal',
  v: 'vertical',
};

const DISTRIBUTE_CODE_MAP: Partial<Record<string, DistributeAxis>> = {
  KeyH: 'horizontal',
  KeyV: 'vertical',
};

/**
 * Places three or more selected elements with equal bounding-box gaps along the chosen axis,
 * keeping the first and last ordered elements anchored. Returns null when fewer than three
 * elements are selected or gaps are already equal.
 */
export function distributeElements(
  selected: readonly SnapshotTransform[],
  axis: DistributeAxis,
): SnapshotTransform[] | null {
  if (selected.length < 3) {
    return null;
  }

  const entries: DistributeEntry[] = [];
  for (const [index, item] of selected.entries()) {
    const box = rotatedElementBounds(item);
    if (box === null) {
      return null;
    }
    entries.push({
      boxStart: axis === 'horizontal' ? box.x : box.y,
      index,
      item,
      size: axis === 'horizontal' ? box.width : box.height,
    });
  }

  const ordered = [...entries].sort((left, right) => {
    const startDiff = left.boxStart - right.boxStart;
    if (Math.abs(startDiff) > ALIGN_EPSILON) {
      return startDiff;
    }
    const endDiff = left.boxStart + left.size - (right.boxStart + right.size);
    if (Math.abs(endDiff) > ALIGN_EPSILON) {
      return endDiff;
    }
    return left.index - right.index;
  });

  const first = ordered[0];
  const last = ordered.at(-1);
  if (last === undefined) {
    return null;
  }

  const totalSpan = last.boxStart + last.size - first.boxStart;
  let totalSize = 0;
  for (const entry of ordered) {
    totalSize += entry.size;
  }
  const gap = (totalSpan - totalSize) / (ordered.length - 1);

  const next = [...selected];
  let cursor = first.boxStart + first.size + gap;
  let changed = false;

  for (let orderIndex = 1; orderIndex < ordered.length - 1; orderIndex += 1) {
    const entry = ordered[orderIndex];
    const delta = cursor - entry.boxStart;
    cursor += entry.size + gap;
    if (axis === 'horizontal') {
      const nextX = clampOrigin(entry.item.x + delta, entry.item.width);
      if (Math.abs(nextX - entry.item.x) > ALIGN_EPSILON) {
        changed = true;
        next[entry.index] = { ...entry.item, x: nextX };
      }
    } else {
      const nextY = clampOrigin(entry.item.y + delta, entry.item.height);
      if (Math.abs(nextY - entry.item.y) > ALIGN_EPSILON) {
        changed = true;
        next[entry.index] = { ...entry.item, y: nextY };
      }
    }
  }

  return changed ? next : null;
}

/** Matches Alt+Shift+H (horizontal) and Alt+Shift+V (vertical) outside text inputs. */
export function distributeShortcutOf(input: AlignShortcutInput): DistributeAxis | null {
  const onlyAltShift = input.altKey && input.shiftKey && !input.ctrlKey && !input.metaKey;
  if (input.isComposing || !onlyAltShift) {
    return null;
  }
  if (input.code !== undefined) {
    const byCode = DISTRIBUTE_CODE_MAP[input.code];
    if (byCode !== undefined) {
      return byCode;
    }
  }
  return DISTRIBUTE_KEY_MAP[input.key.toLowerCase()] ?? null;
}
