import { describe, expect, it } from 'vitest';

import {
  documentPoint,
  hitTopElement,
  nextMultiSelection,
  nextSelection,
  rotatedElementBounds,
  sameSelection,
  selectionBounds,
  toggleSelectionId,
} from '../../ui/utils/canvas-selection.js';

const element = {
  fill: '#ff7300',
  height: 40,
  id: 'rect',
  rotation: 0,
  width: 50,
  x: -10,
  y: 20,
};
const bounds = {
  height: 80,
  width: 100,
  x: -5,
  y: 10,
};
const clip = {
  height: 60,
  width: 75,
  x: 10,
  y: 20,
};

describe('canvas selection in document coordinates', () => {
  it('converts CSS pixels relative to the full viewport through the inverse view', () => {
    expect(documentPoint({ x: 10, y: 32.5 }, bounds)).toEqual({ x: 15, y: 22.5 });
    const view = { origin: { x: -12.25, y: 100 }, zoom: 2.5 };
    expect(documentPoint({ x: 10, y: 32.5 }, bounds, view)).toEqual({ x: -6.25, y: 109 });
  });

  it('hits the visible part, clears on the background and ignores input outside the crop', () => {
    function click(x: number, y: number, current: string | null): string | null {
      return nextSelection(current, { bounds, client: { x, y }, kind: 'point' }, [element], clip);
    }

    expect(click(10, 30, null)).toBe('rect');
    expect(click(34.99, 69.99, 'rect')).toBe('rect');
    expect(click(35, 35, 'rect')).toBeNull();
    expect(click(10, 70, 'rect')).toBeNull();
    expect(click(9.99, 32, null)).toBeNull();
    expect(click(85, 60, 'rect')).toBe('rect');
  });

  it('selects the topmost element across every overlap of three elements including rotated fall-through', () => {
    const wideBounds = { height: 400, width: 600, x: 0, y: 0 };
    const bottom = { fill: '#ff0000', height: 120, id: 'bottom', rotation: 0, width: 120, x: 40, y: 40 };
    const middle = { fill: '#00ff00', height: 120, id: 'middle', rotation: 0, width: 120, x: 80, y: 80 };
    const top = { fill: '#0000ff', height: 120, id: 'top', rotation: 0, width: 120, x: 120, y: 40 };
    const stack = [bottom, middle, top];

    // Triple overlap (x in [120..160), y in [80..160)) selects top.
    expect(hitTopElement({ x: 140, y: 120 }, wideBounds, stack, wideBounds)?.id).toBe('top');
    // Pairwise bottom + middle (x in [80..120), y in [80..160)) selects middle.
    expect(hitTopElement({ x: 100, y: 120 }, wideBounds, stack, wideBounds)?.id).toBe('middle');
    // Pairwise bottom + top (x in [120..160), y in [40..80)) selects top.
    expect(hitTopElement({ x: 140, y: 60 }, wideBounds, stack, wideBounds)?.id).toBe('top');
    // Pairwise middle + top (x in [160..200), y in [80..160)) selects top.
    expect(hitTopElement({ x: 180, y: 120 }, wideBounds, stack, wideBounds)?.id).toBe('top');
    // Solo regions hit each element individually.
    expect(hitTopElement({ x: 60, y: 60 }, wideBounds, stack, wideBounds)?.id).toBe('bottom');
    expect(hitTopElement({ x: 100, y: 180 }, wideBounds, stack, wideBounds)?.id).toBe('middle');
    expect(hitTopElement({ x: 220, y: 60 }, wideBounds, stack, wideBounds)?.id).toBe('top');

    // Empty canvas clears selection.
    expect(
      nextSelection('top', { bounds: wideBounds, client: { x: 10, y: 10 }, kind: 'point' }, stack, wideBounds),
    ).toBeNull();

    // Rotating the top element exposes an underlying element at the vacated corner.
    const narrowTop = { fill: '#0000ff', height: 40, id: 'top', rotation: 90, width: 120, x: 80, y: 100 };
    const rotatedStack = [bottom, middle, narrowTop];
    // Original left arm of narrowTop at (90, 120) is vacated after 90-degree rotation, falling through to middle.
    expect(hitTopElement({ x: 90, y: 120 }, wideBounds, rotatedStack, wideBounds)?.id).toBe('middle');
    // Rotated vertical arm at (140, 75) hits top (and beats bottom underneath).
    expect(hitTopElement({ x: 140, y: 75 }, wideBounds, rotatedStack, wideBounds)?.id).toBe('top');

    // Zoomed and panned view preserves topmost overlap order.
    const zoomed = { origin: { x: 40, y: 40 }, zoom: 2 };
    // Doc (140, 120) maps to client (200, 160).
    expect(hitTopElement({ x: 200, y: 160 }, wideBounds, stack, wideBounds, zoomed)?.id).toBe('top');
    // Doc (100, 120) maps to client (120, 160).
    expect(hitTopElement({ x: 120, y: 160 }, wideBounds, stack, wideBounds, zoomed)?.id).toBe('middle');
  });

  it('selects from the keyboard, clears with Escape and refuses unavailable geometry', () => {
    expect(nextSelection(null, { kind: 'select' }, [element], clip)).toBe('rect');
    expect(nextSelection('rect', { kind: 'select' }, [element], clip)).toBe('rect');
    expect(nextSelection('rect', { kind: 'clear' }, [element], clip)).toBeNull();
    expect(nextSelection(null, { kind: 'select' }, [{ ...element, width: null }], clip)).toBeNull();
    expect(nextSelection(null, { kind: 'select' }, [], clip)).toBeNull();
  });

  it('toggles multi-selection with Shift-click, preserves it on Shift-background and computes rotated aggregate bounds', () => {
    const wideBounds = { height: 400, width: 600, x: 0, y: 0 };
    const first = { fill: '#ff0000', height: 60, id: 'first', rotation: 0, width: 100, x: 10, y: 20 };
    // 100x40 rotated 90 degrees around center (200, 120) spans x in [180..220], y in [70..170].
    const second = { fill: '#00ff00', height: 40, id: 'second', rotation: 90, width: 100, x: 150, y: 100 };
    const stack = [first, second];

    expect(toggleSelectionId([], 'first')).toEqual(['first']);
    expect(toggleSelectionId(['first'], 'second')).toEqual(['first', 'second']);
    expect(toggleSelectionId(['first', 'second'], 'first')).toEqual(['second']);
    expect(sameSelection(['first', 'second'], ['first', 'second'])).toBe(true);
    expect(sameSelection(['first', 'second'], ['second', 'first'])).toBe(false);

    // Plain click selects first, Shift-click adds second, Shift-click background keeps both, Shift-click first removes it.
    let sel = nextMultiSelection(
      [],
      { bounds: wideBounds, client: { x: 40, y: 40 }, kind: 'point' },
      stack,
      wideBounds,
    );
    expect(sel).toEqual(['first']);
    sel = nextMultiSelection(
      sel,
      { bounds: wideBounds, client: { x: 200, y: 85 }, kind: 'point', shift: true },
      stack,
      wideBounds,
    );
    expect(sel).toEqual(['first', 'second']);
    sel = nextMultiSelection(
      sel,
      { bounds: wideBounds, client: { x: 5, y: 5 }, kind: 'point', shift: true },
      stack,
      wideBounds,
    );
    expect(sel).toEqual(['first', 'second']);
    sel = nextMultiSelection(
      sel,
      { bounds: wideBounds, client: { x: 40, y: 40 }, kind: 'point', shift: true },
      stack,
      wideBounds,
    );
    expect(sel).toEqual(['second']);
    sel = nextMultiSelection(sel, { kind: 'clear' }, stack, wideBounds);
    expect(sel).toEqual([]);

    const rotated = rotatedElementBounds(second);
    expect(rotated?.x).toBeCloseTo(180, 6);
    expect(rotated?.y).toBeCloseTo(70, 6);
    expect(rotated?.width).toBeCloseTo(40, 6);
    expect(rotated?.height).toBeCloseTo(100, 6);

    const agg = selectionBounds([first, second]);
    expect(agg?.x).toBeCloseTo(10, 6);
    expect(agg?.y).toBeCloseTo(20, 6);
    expect(agg?.width).toBeCloseTo(210, 6);
    expect(agg?.height).toBeCloseTo(150, 6);
    expect(selectionBounds([])).toBeNull();
  });
});
