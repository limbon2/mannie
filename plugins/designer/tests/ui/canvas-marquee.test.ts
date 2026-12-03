import { describe, expect, it } from 'vitest';

import type { DocumentElement } from '../../ui/generated/bindings.js';
import {
  IDLE_MARQUEE,
  MARQUEE_THRESHOLD_CSS,
  marqueeRects,
  marqueeSelectedIds,
  rectIntersectsRotatedElement,
  reduceMarquee,
} from '../../ui/utils/canvas-marquee.js';

const BOUNDS = { height: 600, width: 800, x: 100, y: 50 };

function makeElement(id: string, x: number, y: number, width: number, height: number, rotation = 0): DocumentElement {
  return {
    fill: '#ff0000',
    height,
    id,
    rotation,
    width,
    x,
    y,
  };
}

describe('canvas marquee selection', () => {
  it('selects touched elements for axis-aligned rectangles and skips non-overlapping ones', () => {
    const first = makeElement('el-1', 20, 20, 100, 60);
    const second = makeElement('el-2', 200, 20, 100, 60);
    const third = makeElement('el-3', 400, 200, 80, 80);

    // Partial overlap touches first and second, misses third.
    expect(marqueeSelectedIds({ height: 20, width: 120, x: 100, y: 40 }, [first, second, third], [], false)).toEqual([
      'el-1',
      'el-2',
    ]);
    // Grazing exact edge counts as touching.
    expect(rectIntersectsRotatedElement({ height: 40, width: 20, x: 120, y: 20 }, first)).toBe(true);
    // Just past edge misses.
    expect(rectIntersectsRotatedElement({ height: 40, width: 20, x: 120.5, y: 20 }, first)).toBe(false);
  });

  it('uses exact rotated geometry rather than only axis-aligned bounds', () => {
    // 100x20 bar centered at (100, 100), rotated 45 deg clockwise.
    const diagonal = makeElement('diag', 50, 90, 100, 20, 45);

    // Corner of its axis-aligned bounding box is empty space and must not intersect.
    expect(rectIntersectsRotatedElement({ height: 10, width: 10, x: 130, y: 60 }, diagonal)).toBe(false);
    // Center of the bar intersects.
    expect(rectIntersectsRotatedElement({ height: 10, width: 10, x: 95, y: 95 }, diagonal)).toBe(true);
    // Along the bottom-right diagonal arm intersects.
    expect(rectIntersectsRotatedElement({ height: 8, width: 8, x: 122, y: 122 }, diagonal)).toBe(true);
  });

  it('adds touched elements to the starting selection when additive is enabled', () => {
    const first = makeElement('el-1', 20, 20, 60, 60);
    const second = makeElement('el-2', 120, 20, 60, 60);
    const third = makeElement('el-3', 240, 20, 60, 60);

    expect(
      marqueeSelectedIds({ height: 80, width: 140, x: 110, y: 10 }, [first, second, third], ['el-1', 'el-2'], true),
    ).toEqual(['el-1', 'el-2', 'el-3']);
  });

  it('handles 4-quadrant drags, thin drags, threshold, live Shift toggle, and Escape cancel', () => {
    const down = reduceMarquee(IDLE_MARQUEE, {
      baseSelection: ['el-1'],
      bounds: BOUNDS,
      client: { x: 300, y: 250 },
      kind: 'down',
      pointerId: 1,
      shift: false,
    });
    expect(down.state.kind).toBe('pending');
    expect(down.effect).toEqual({ kind: 'none' });

    // Below 3 CSS px threshold does not open marquee; releasing allows click through to clear.
    const smallMove = reduceMarquee(down.state, {
      client: { x: 300 + MARQUEE_THRESHOLD_CSS - 1, y: 250 },
      kind: 'move',
      pointerId: 1,
    });
    expect(smallMove.state.kind).toBe('pending');
    const clickUp = reduceMarquee(smallMove.state, {
      client: { x: 300 + MARQUEE_THRESHOLD_CSS - 1, y: 250 },
      kind: 'up',
      pointerId: 1,
    });
    expect(clickUp.state).toEqual(IDLE_MARQUEE);
    expect(clickUp.suppressClick).toBe(false);

    // Dragging into the upper-left quadrant normalizes coordinates cleanly.
    const active = reduceMarquee(down.state, {
      client: { x: 200, y: 150 },
      kind: 'move',
      pointerId: 1,
    });
    expect(active.state.kind).toBe('marqueeing');
    expect(active.effect).toEqual({
      hitRect: { height: 100, width: 100, x: 100, y: 100 },
      kind: 'preview',
      overlayRect: { height: 100, width: 100, x: 100, y: 100 },
      shift: false,
    });

    // Toggling Shift mid-drag emits a live preview with shift: true.
    const shifted = reduceMarquee(active.state, { kind: 'modifiers', shift: true });
    expect(shifted.effect).toEqual({
      hitRect: { height: 100, width: 100, x: 100, y: 100 },
      kind: 'preview',
      overlayRect: { height: 100, width: 100, x: 100, y: 100 },
      shift: true,
    });

    // Cancelling restores the base selection and suppresses click.
    const cancelled = reduceMarquee(shifted.state, { kind: 'cancel' });
    expect(cancelled.state).toEqual(IDLE_MARQUEE);
    expect(cancelled.suppressClick).toBe(true);
    expect(cancelled.effect).toEqual({ baseSelection: ['el-1'], kind: 'cancel' });

    // Releasing an active marquee commits the final hit rectangle and suppresses click.
    const finished = reduceMarquee(shifted.state, {
      client: { x: 220, y: 170 },
      kind: 'up',
      pointerId: 1,
      shift: true,
    });
    expect(finished.state).toEqual(IDLE_MARQUEE);
    expect(finished.suppressClick).toBe(true);
    expect(finished.effect).toEqual({
      hitRect: { height: 80, width: 80, x: 120, y: 120 },
      kind: 'commit',
      shift: true,
    });

    // Perfectly horizontal drags keep positive overlay height for native validation.
    const thin = marqueeRects({ x: 10, y: 50 }, { x: 110, y: 50 });
    expect(thin.hitRect).toEqual({ height: 0, width: 100, x: 10, y: 50 });
    expect(thin.overlayRect.height).toBeGreaterThan(0);
    expect(thin.overlayRect.width).toBe(100);
  });
});
