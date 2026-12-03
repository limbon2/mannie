import { describe, expect, it } from 'vitest';

import {
  adjacentLayerId,
  canReorder,
  layerOrderShortcutOf,
  layerRows,
  reorderedIds,
} from '../../ui/utils/canvas-layers.js';

function makeElement(id: string) {
  return { fill: '#ff0000', height: 100, id, rotation: 0, width: 100, x: 0, y: 0 };
}

describe('layers list ordering and keyboard navigation', () => {
  it('lists elements frontmost first with 1-based layer numbers matching stacking position', () => {
    const elements = [makeElement('bottom'), makeElement('middle'), makeElement('top')];
    const rows = layerRows(elements);

    expect(rows.map((row) => ({ id: row.id, number: row.number, stackingIndex: row.stackingIndex }))).toEqual([
      { id: 'top', number: 3, stackingIndex: 2 },
      { id: 'middle', number: 2, stackingIndex: 1 },
      { id: 'bottom', number: 1, stackingIndex: 0 },
    ]);
    expect(layerRows([])).toEqual([]);
  });

  it('moves up and down through rows and clamps at both ends', () => {
    const rows = layerRows([makeElement('a'), makeElement('b'), makeElement('c')]);
    expect(adjacentLayerId([], null, 'down')).toBeNull();
    expect(adjacentLayerId(rows, null, 'down')).toBe('c');
    expect(adjacentLayerId(rows, null, 'up')).toBe('a');
    expect(adjacentLayerId(rows, 'c', 'down')).toBe('b');
    expect(adjacentLayerId(rows, 'b', 'down')).toBe('a');
    expect(adjacentLayerId(rows, 'a', 'down')).toBe('a');
    expect(adjacentLayerId(rows, 'a', 'up')).toBe('b');
    expect(adjacentLayerId(rows, 'c', 'up')).toBe('c');
    expect(adjacentLayerId(rows, 'missing', 'down')).toBe('c');
  });

  it('reorders elements forward, backward, to front and to back with boundary no-ops and shortcuts', () => {
    const ids = ['a', 'b', 'c'];
    expect(reorderedIds(ids, ['a'], 'forward')).toEqual(['b', 'a', 'c']);
    expect(reorderedIds(ids, ['a'], 'front')).toEqual(['b', 'c', 'a']);
    expect(reorderedIds(ids, ['a'], 'backward')).toBeNull();
    expect(reorderedIds(ids, ['a'], 'back')).toBeNull();
    expect(canReorder(ids, ['a'], 'backward')).toBe(false);
    expect(canReorder(ids, ['a'], 'forward')).toBe(true);

    expect(reorderedIds(ids, ['c'], 'backward')).toEqual(['a', 'c', 'b']);
    expect(reorderedIds(ids, ['c'], 'back')).toEqual(['c', 'a', 'b']);
    expect(reorderedIds(ids, ['c'], 'forward')).toBeNull();
    expect(reorderedIds(ids, ['c'], 'front')).toBeNull();

    // Multi-selection preserves relative order when bringing to front or sending backward.
    expect(reorderedIds(['a', 'b', 'c', 'd'], ['a', 'c'], 'front')).toEqual(['b', 'd', 'a', 'c']);
    expect(reorderedIds(['a', 'b', 'c', 'd'], ['b', 'd'], 'backward')).toEqual(['b', 'a', 'd', 'c']);

    const base = { altKey: false, ctrlKey: false, metaKey: false, shiftKey: false };
    expect(layerOrderShortcutOf({ ...base, ctrlKey: true, key: ']' })).toBe('forward');
    expect(layerOrderShortcutOf({ ...base, ctrlKey: true, key: '[' })).toBe('backward');
    expect(layerOrderShortcutOf({ ...base, ctrlKey: true, key: '}', shiftKey: true })).toBe('front');
    expect(layerOrderShortcutOf({ ...base, ctrlKey: true, key: '{', shiftKey: true })).toBe('back');
    expect(layerOrderShortcutOf({ ...base, key: ']', metaKey: true, shiftKey: true })).toBe('front');
    expect(layerOrderShortcutOf({ ...base, key: ']' })).toBeNull();
  });
});
