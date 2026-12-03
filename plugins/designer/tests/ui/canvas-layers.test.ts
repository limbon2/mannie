import { describe, expect, it } from 'vitest';

import { adjacentLayerId, layerRows } from '../../ui/utils/canvas-layers.js';

function makeElement(id: string) {
  return { height: 100, hue: 0, id, rotation: 0, width: 100, x: 0, y: 0 };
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
});
