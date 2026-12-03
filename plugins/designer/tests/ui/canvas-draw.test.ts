import { describe, expect, it } from 'vitest';

import {
  DRAW_THRESHOLD_CSS,
  drawnRectangle,
  IDLE_DRAW,
  MIN_DRAW_SIZE,
  reduceDrawRectangle,
  toolShortcutOf,
} from '../../ui/utils/canvas-draw.js';
import { DOCUMENT_LIMIT } from '../../ui/utils/canvas-geometry.js';

const BOUNDS = { height: 400, width: 600, x: 100, y: 50 };

describe('drawing rectangles with the rectangle tool', () => {
  it('ignores clicks shorter than the threshold and creates nothing on release or Escape', () => {
    const down = reduceDrawRectangle(IDLE_DRAW, {
      bounds: BOUNDS,
      client: { x: 200, y: 150 },
      kind: 'down',
      pointerId: 1,
    });
    expect(down.state.kind).toBe('pending');

    const jitter = reduceDrawRectangle(down.state, {
      client: { x: 200 + DRAW_THRESHOLD_CSS - 1, y: 150 },
      kind: 'move',
      pointerId: 1,
    });
    expect(jitter.state.kind).toBe('pending');
    expect(jitter.effect).toEqual({ kind: 'none' });

    const up = reduceDrawRectangle(jitter.state, {
      client: { x: 200 + DRAW_THRESHOLD_CSS - 1, y: 150 },
      kind: 'up',
      pointerId: 1,
    });
    expect(up.state).toEqual(IDLE_DRAW);
    expect(up.effect).toEqual({ kind: 'none' });
    expect(up.suppressClick).toBe(true);

    const moved = reduceDrawRectangle(down.state, {
      client: { x: 260, y: 210 },
      kind: 'move',
      pointerId: 1,
    });
    expect(moved.effect).toEqual({
      kind: 'preview',
      rect: { height: 60, width: 60, x: 100, y: 100 },
    });

    const cancelled = reduceDrawRectangle(moved.state, { kind: 'cancel', pointerId: 1 });
    expect(cancelled.state).toEqual(IDLE_DRAW);
    expect(cancelled.effect).toEqual({ kind: 'clear' });
    expect(cancelled.suppressClick).toBe(true);
  });

  it('normalizes drags in all four directions, supports Shift squares and respects view zoom and bounds', () => {
    // Drag up-left from (300, 200) to (220, 140) in client coords -> doc (200, 150) to (120, 90).
    const down = reduceDrawRectangle(IDLE_DRAW, {
      bounds: BOUNDS,
      client: { x: 300, y: 200 },
      kind: 'down',
      pointerId: 2,
    });
    const moved = reduceDrawRectangle(down.state, {
      client: { x: 220, y: 140 },
      kind: 'move',
      pointerId: 2,
    });
    expect(moved.effect).toEqual({
      kind: 'preview',
      rect: { height: 60, width: 80, x: 120, y: 90 },
    });

    // Toggling Shift constrains to an 80x80 square anchored at (200, 150).
    const shifted = reduceDrawRectangle(moved.state, { kind: 'modifiers', shift: true });
    expect(shifted.effect).toEqual({
      kind: 'preview',
      rect: { height: 80, width: 80, x: 120, y: 70 },
    });

    const committed = reduceDrawRectangle(shifted.state, {
      client: { x: 220, y: 140 },
      kind: 'up',
      pointerId: 2,
      shift: true,
    });
    expect(committed.state).toEqual(IDLE_DRAW);
    expect(committed.effect).toEqual({
      kind: 'commit',
      rect: { height: 80, width: 80, x: 120, y: 70 },
    });

    // Clamping preserves minimum size at the document edge.
    expect(
      drawnRectangle({ x: DOCUMENT_LIMIT, y: DOCUMENT_LIMIT }, { x: DOCUMENT_LIMIT + 50, y: DOCUMENT_LIMIT + 50 }),
    ).toEqual({
      height: MIN_DRAW_SIZE,
      width: MIN_DRAW_SIZE,
      x: DOCUMENT_LIMIT - MIN_DRAW_SIZE,
      y: DOCUMENT_LIMIT - MIN_DRAW_SIZE,
    });
  });

  it('matches bare V and R tool shortcuts only', () => {
    const base = { altKey: false, ctrlKey: false, metaKey: false, shiftKey: false };
    expect(toolShortcutOf({ ...base, key: 'v' })).toBe('select');
    expect(toolShortcutOf({ ...base, key: 'r' })).toBe('rectangle');
    expect(toolShortcutOf({ ...base, key: 'R', shiftKey: true })).toBeNull();
    expect(toolShortcutOf({ ...base, ctrlKey: true, key: 'r' })).toBeNull();
    expect(toolShortcutOf({ ...base, altKey: true, key: 'v' })).toBeNull();
  });
});
