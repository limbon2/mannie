import { describe, expect, it } from 'vitest';

import { handleCursor, hitResizeHandle, resizedRectangle } from '../../ui/utils/canvas-resize.js';
import {
  commonRotation,
  hitRotationHandle,
  IDLE_GROUP_ROTATE,
  IDLE_ROTATE,
  normalizeRotation,
  parseRotationInput,
  rectCenter,
  reduceGroupRotate,
  reduceRotate,
  rotatedBoundingBox,
  rotatedCorners,
  rotatedSelection,
  rotationHandleClientPoint,
  snapRotation,
} from '../../ui/utils/canvas-rotate.js';
import { hitsElement } from '../../ui/utils/canvas-selection.js';

const BOUNDS = {
  height: 400,
  width: 600,
  x: 0,
  y: 0,
};
const RECT = {
  height: 40,
  width: 120,
  x: 60,
  y: 100,
};

describe('rotation math and hit testing', () => {
  it('normalizes, snaps and parses angles cleanly', () => {
    expect(normalizeRotation(0)).toBe(0);
    expect(normalizeRotation(-0)).toBe(0);
    expect(normalizeRotation(360)).toBe(0);
    expect(normalizeRotation(-45)).toBe(315);
    expect(normalizeRotation(405)).toBe(45);
    expect(normalizeRotation(Number.NaN)).toBe(0);

    expect(snapRotation(7)).toBe(0);
    expect(snapRotation(8)).toBe(15);
    expect(snapRotation(354)).toBe(0);
    expect(snapRotation(44)).toBe(45);

    expect(parseRotationInput('45')).toBe(45);
    expect(parseRotationInput('-45')).toBe(315);
    expect(parseRotationInput('360')).toBe(0);
    expect(parseRotationInput('-360')).toBe(0);
    expect(parseRotationInput('12.5')).toBe(12.5);
    expect(parseRotationInput('361')).toBeNull();
    expect(parseRotationInput('-361')).toBeNull();
    expect(parseRotationInput('')).toBeNull();
    expect(parseRotationInput('abc')).toBeNull();
  });

  it('computes rotated corners, bounding boxes and constant-offset handle coordinates across zooms', () => {
    const corners = rotatedCorners(RECT, 90);
    expect(corners[0].x).toBeCloseTo(140, 6);
    expect(corners[0].y).toBeCloseTo(60, 6);

    const box = rotatedBoundingBox(RECT, 90);
    expect(box.x).toBeCloseTo(100, 6);
    expect(box.y).toBeCloseTo(60, 6);
    expect(box.width).toBeCloseTo(40, 6);
    expect(box.height).toBeCloseTo(120, 6);

    const wideBounds = {
      height: 1000,
      width: 1000,
      x: 0,
      y: 0,
    };
    for (const zoom of [0.5, 1, 4]) {
      const view = { origin: { x: 20, y: 10 }, zoom };
      const handle0 = rotationHandleClientPoint(RECT, 0, wideBounds, view);
      const topCenter0Y = (RECT.y - view.origin.y) * zoom;
      expect(handle0.y).toBeCloseTo(topCenter0Y - 24, 6);
      expect(hitRotationHandle(handle0, wideBounds, { ...RECT, rotation: 0 }, wideBounds, view)).toBe(true);

      const handle90 = rotationHandleClientPoint(RECT, 90, wideBounds, view);
      const rightMid90X = (140 - view.origin.x) * zoom;
      expect(handle90.x).toBeCloseTo(rightMid90X + 24, 6);
      expect(hitRotationHandle(handle90, wideBounds, { ...RECT, rotation: 90 }, wideBounds, view)).toBe(true);
    }
  });

  it('hit-tests rotated bodies and handles at their drawn position instead of unrotated bounds', () => {
    const rotated = { ...RECT, rotation: 90 };
    // Inside the 90-degree vertical bar (top arm: x=120, y=75) hits; old left arm (x=75, y=120) misses.
    expect(hitsElement({ x: 120, y: 75 }, BOUNDS, rotated, BOUNDS)).toBe(true);
    expect(hitsElement({ x: 75, y: 120 }, BOUNDS, rotated, BOUNDS)).toBe(false);

    // Original NW corner (60, 100) rotated 90 degrees clockwise about (120, 120) moves to (140, 60).
    expect(hitResizeHandle({ x: 140, y: 60 }, BOUNDS, rotated, BOUNDS)).toBe('nw');
    expect(hitResizeHandle({ x: 60, y: 100 }, BOUNDS, rotated, BOUNDS)).toBeNull();
    expect(handleCursor('e', 90)).toBe('ns-resize');
    expect(handleCursor('n', 90)).toBe('ew-resize');

    // Dragging the rotated east edge downward (+20 in world Y = +20 in local X) grows width by 20.
    const resized = resizedRectangle(RECT, 'e', 0, 20, { alt: false, shift: false }, 90);
    expect(resized.width).toBeCloseTo(140, 6);
    expect(resized.height).toBeCloseTo(40, 6);
  });

  it('reduces pointer rotation with threshold, Shift snapping, live toggle, cancel and commit', () => {
    // Handle starts straight above center (120, 120) at (120, 76).
    let transition = reduceRotate(IDLE_ROTATE, {
      bounds: BOUNDS,
      client: { x: 120, y: 76 },
      kind: 'down',
      pointerId: 1,
      rect: RECT,
      rotation: 0,
      shift: false,
    });
    expect(transition.state.kind).toBe('pending');

    // 2px jitter stays pending.
    transition = reduceRotate(transition.state, { client: { x: 122, y: 76 }, kind: 'move', pointerId: 1 });
    expect(transition.state.kind).toBe('pending');
    expect(transition.effect.kind).toBe('none');

    // Move ~20 degrees clockwise from straight up (sin 20° ≈ 0.342, cos 20° ≈ 0.940 at radius 44).
    const pos20 = { x: 120 + 44 * Math.sin((20 * Math.PI) / 180), y: 120 - 44 * Math.cos((20 * Math.PI) / 180) };

    transition = reduceRotate(transition.state, {
      client: pos20,
      kind: 'move',
      pointerId: 1,
      shift: false,
    });
    expect(transition.state.kind).toBe('rotating');
    expect(transition.effect).toEqual({ kind: 'preview', rotation: 20 });

    // Toggling Shift mid-drag snaps immediately to 15 degrees.
    transition = reduceRotate(transition.state, { kind: 'modifiers', shift: true });
    expect(transition.effect).toEqual({ kind: 'preview', rotation: 15 });

    // Releasing commits the snapped angle.
    const ended = reduceRotate(transition.state, {
      client: pos20,
      kind: 'up',
      pointerId: 1,
      shift: true,
    });
    expect(ended.state).toEqual(IDLE_ROTATE);
    expect(ended.effect).toEqual({ kind: 'commit', rotation: 15 });
    expect(ended.suppressClick).toBe(true);

    // Cancelling restores without committing.
    const started = reduceRotate(IDLE_ROTATE, {
      bounds: BOUNDS,
      client: { x: 120, y: 76 },
      kind: 'down',
      pointerId: 2,
      rect: RECT,
      rotation: 30,
    });
    const moved = reduceRotate(started.state, { client: { x: 164, y: 120 }, kind: 'move', pointerId: 2 });
    expect(moved.effect).toEqual({ kind: 'preview', rotation: 120 });
    const cancelled = reduceRotate(moved.state, { kind: 'cancel', pointerId: 2 });
    expect(cancelled.effect).toEqual({ kind: 'restore' });
    expect(cancelled.state).toEqual(IDLE_ROTATE);
  });
});

describe('multi-selection group rotation (Row 26)', () => {
  const members = [
    { elementId: 'a', height: 40, rotation: 0, width: 80, x: 60, y: 100 },
    { elementId: 'b', height: 40, rotation: 0, width: 80, x: 180, y: 100 },
  ] as const;
  // Aggregate bounds: x: 60, y: 100, width: 200, height: 40 -> center (160, 120).
  const agg = { height: 40, width: 200, x: 60, y: 100 };

  it('rotates member centers and orientations about the aggregate center while keeping relative distance', () => {
    expect(commonRotation(members)).toBe(0);
    expect(commonRotation([{ rotation: 45 }, { rotation: 45 }])).toBe(45);
    expect(commonRotation([{ rotation: 0 }, { rotation: 30 }])).toBe(0);

    const center = rectCenter(agg);
    const rotated = rotatedSelection(members, center, 90);
    // Original centers: (100, 120) and (220, 120), 60 left/right of (160, 120).
    // Rotating 90 deg CW puts centers at (160, 60) and (160, 180), each rotated 90 deg.
    const c0 = rectCenter(rotated[0]);
    const c1 = rectCenter(rotated[1]);
    expect(c0.x).toBeCloseTo(160, 6);
    expect(c0.y).toBeCloseTo(60, 6);
    expect(c1.x).toBeCloseTo(160, 6);
    expect(c1.y).toBeCloseTo(180, 6);
    expect(rotated[0].rotation).toBe(90);
    expect(rotated[1].rotation).toBe(90);
    expect(Math.hypot(c1.x - c0.x, c1.y - c0.y)).toBeCloseTo(120, 6);
  });

  it('reduces aggregate handle drags with live Shift 15-degree snapping, cancel and commit', () => {
    const handle = rotationHandleClientPoint(agg, 0, BOUNDS);
    const down = reduceGroupRotate(IDLE_GROUP_ROTATE, {
      aggregateBounds: agg,
      baseRotation: 0,
      bounds: BOUNDS,
      client: handle,
      items: members,
      kind: 'down',
      pointerId: 5,
    });
    expect(down.state.kind).toBe('pending');

    // Drag to +20 degrees clockwise around centerClient (160, 120).
    const pos20 = {
      x: 160 + 44 * Math.sin((20 * Math.PI) / 180),
      y: 120 - 44 * Math.cos((20 * Math.PI) / 180),
    };
    const moved = reduceGroupRotate(down.state, { client: pos20, kind: 'move', pointerId: 5 });
    expect(moved.state.kind).toBe('rotating');
    expect(moved.effect.kind).toBe('preview');
    if (moved.effect.kind === 'preview') {
      expect(moved.effect.rotation).toBe(20);
    }

    // Live Shift snaps to 15 degrees.
    const snapped = reduceGroupRotate(moved.state, { kind: 'modifiers', shift: true });
    expect(snapped.effect.kind).toBe('preview');
    if (snapped.effect.kind === 'preview') {
      expect(snapped.effect.rotation).toBe(15);
    }

    const cancelled = reduceGroupRotate(snapped.state, { kind: 'cancel' });
    expect(cancelled).toEqual({ effect: { kind: 'restore' }, state: IDLE_GROUP_ROTATE, suppressClick: true });

    const committed = reduceGroupRotate(snapped.state, { client: pos20, kind: 'up', pointerId: 5, shift: true });
    expect(committed.state).toEqual(IDLE_GROUP_ROTATE);
    expect(committed.suppressClick).toBe(true);
    expect(committed.effect).toEqual({
      kind: 'commit',
      transforms: rotatedSelection(members, rectCenter(agg), 15),
    });
  });
});
