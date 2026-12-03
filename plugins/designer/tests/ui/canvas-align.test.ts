import { describe, expect, it } from 'vitest';

import { alignElements, alignShortcutOf } from '../../ui/utils/canvas-align.js';
import type { SnapshotTransform } from '../../ui/utils/canvas-history.js';
import { rotatedElementBounds } from '../../ui/utils/canvas-selection.js';

const baseSelection: readonly SnapshotTransform[] = [
  { elementId: 'a', height: 40, rotation: 0, width: 80, x: 10, y: 20 },
  { elementId: 'b', height: 100, rotation: 0, width: 60, x: 150, y: 80 },
  { elementId: 'c', height: 60, rotation: 0, width: 120, x: 90, y: 200 },
];

describe('aligning a selection', () => {
  it('aligns axis-aligned selections to all six aggregate edges and centers', () => {
    // Aggregate bounds: x=[10, 210] (center 110), y=[20, 260] (center 140).
    const left = alignElements(baseSelection, 'left');
    expect(left?.map((item) => [item.x, item.y])).toEqual([
      [10, 20],
      [10, 80],
      [10, 200],
    ]);

    const centerX = alignElements(baseSelection, 'center-x');
    expect(centerX?.map((item) => [item.x, item.y])).toEqual([
      [70, 20],
      [80, 80],
      [50, 200],
    ]);

    const right = alignElements(baseSelection, 'right');
    expect(right?.map((item) => [item.x, item.y])).toEqual([
      [130, 20],
      [150, 80],
      [90, 200],
    ]);

    const top = alignElements(baseSelection, 'top');
    expect(top?.map((item) => [item.x, item.y])).toEqual([
      [10, 20],
      [150, 20],
      [90, 20],
    ]);

    const centerY = alignElements(baseSelection, 'center-y');
    expect(centerY?.map((item) => [item.x, item.y])).toEqual([
      [10, 120],
      [150, 90],
      [90, 110],
    ]);

    const bottom = alignElements(baseSelection, 'bottom');
    expect(bottom?.map((item) => [item.x, item.y])).toEqual([
      [10, 220],
      [150, 160],
      [90, 200],
    ]);
  });

  it('aligns rotated elements by their visual bounding boxes without changing size or angle', () => {
    const items: readonly SnapshotTransform[] = [
      { elementId: 'straight', height: 40, rotation: 0, width: 80, x: 20, y: 30 },
      { elementId: 'rotated', height: 40, rotation: 90, width: 100, x: 160, y: 120 },
    ];
    // Rotated element center=(210, 140), rotated box is 40x100 => x=[190, 230], y=[90, 190].
    const aligned = alignElements(items, 'left');
    expect(aligned).not.toBeNull();
    const rotated = aligned?.[1];
    expect(rotated?.width).toBe(100);
    expect(rotated?.height).toBe(40);
    expect(rotated?.rotation).toBe(90);
    const box = rotated ? rotatedElementBounds(rotated) : null;
    expect(box?.x).toBeCloseTo(20, 6);
  });

  it('returns null for fewer than two elements or when already aligned', () => {
    expect(alignElements([], 'left')).toBeNull();
    expect(alignElements([baseSelection[0]], 'left')).toBeNull();

    const alignedLeft = alignElements(baseSelection, 'left');
    expect(alignedLeft).not.toBeNull();
    expect(alignElements(alignedLeft ?? [], 'left')).toBeNull();
  });

  it('matches Alt+A/H/D/W/V/S keyboard shortcuts including macOS physical key codes', () => {
    const base = { altKey: true, ctrlKey: false, isComposing: false, metaKey: false, shiftKey: false };
    expect(alignShortcutOf({ ...base, key: 'a' })).toBe('left');
    expect(alignShortcutOf({ ...base, key: 'h' })).toBe('center-x');
    expect(alignShortcutOf({ ...base, key: 'd' })).toBe('right');
    expect(alignShortcutOf({ ...base, key: 'w' })).toBe('top');
    expect(alignShortcutOf({ ...base, key: 'v' })).toBe('center-y');
    expect(alignShortcutOf({ ...base, key: 's' })).toBe('bottom');
    expect(alignShortcutOf({ ...base, code: 'KeyA', key: 'å' })).toBe('left');

    expect(alignShortcutOf({ ...base, altKey: false, key: 'a' })).toBeNull();
    expect(alignShortcutOf({ ...base, key: 'h', shiftKey: true })).toBeNull();
    expect(alignShortcutOf({ ...base, ctrlKey: true, key: 'a' })).toBeNull();
    expect(alignShortcutOf({ ...base, isComposing: true, key: 'a' })).toBeNull();
  });
});
