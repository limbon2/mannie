import { describe, expect, it } from 'vitest';

import { DOCUMENT_LIMIT } from '../../ui/utils/canvas-geometry.js';
import {
  clampSelectionDelta,
  IDLE_DRAG,
  IDLE_GROUP_DRAG,
  IDLE_GROUP_NUDGE,
  IDLE_NUDGE,
  movedRectangle,
  movedSelection,
  nudgeDirectionOf,
  reduceDrag,
  reduceGroupDrag,
  reduceGroupNudge,
  reduceNudge,
} from '../../ui/utils/canvas-move.js';

const rect = {
  height: 160,
  width: 240,
  x: 64,
  y: 64,
};

describe('pointer drag move reducer', () => {
  it('ignores movement of 2 CSS pixels in any direction and writes nothing on release', () => {
    const start = reduceDrag(IDLE_DRAG, {
      client: { x: 100, y: 100 },
      kind: 'down',
      pointerId: 1,
      rect,
    });
    expect(start.state.kind).toBe('pending');
    expect(start.effect).toEqual({ kind: 'none' });

    for (const offset of [
      { x: 2, y: 0 },
      { x: 0, y: -2 },
      { x: 2, y: 2 },
      { x: -2, y: 2 },
    ]) {
      const moved = reduceDrag(start.state, {
        client: { x: 100 + offset.x, y: 100 + offset.y },
        kind: 'move',
        pointerId: 1,
      });
      expect(moved.state.kind).toBe('pending');
      expect(moved.effect).toEqual({ kind: 'none' });
      expect(moved.suppressClick).toBe(false);
    }

    const released = reduceDrag(start.state, {
      client: { x: 102, y: 100 },
      kind: 'up',
      pointerId: 1,
    });
    expect(released.state).toEqual(IDLE_DRAG);
    expect(released.effect).toEqual({ kind: 'none' });
    expect(released.suppressClick).toBe(false);
  });

  it('activates at 3 CSS pixels, scales deltas by zoom and commits once on release', () => {
    const view = { origin: { x: 10, y: 20 }, zoom: 2 };
    let transition = reduceDrag(IDLE_DRAG, {
      client: { x: 100, y: 120 },
      kind: 'down',
      pointerId: 4,
      rect,
      view,
    });

    // 2 CSS pixels is below threshold even at 2x zoom because tolerances stay in CSS pixels.
    transition = reduceDrag(transition.state, {
      client: { x: 102, y: 120 },
      kind: 'move',
      pointerId: 4,
    });
    expect(transition.state.kind).toBe('pending');

    transition = reduceDrag(transition.state, {
      client: { x: 103, y: 120 },
      kind: 'move',
      pointerId: 4,
    });
    expect(transition.state.kind).toBe('dragging');
    expect(transition.effect).toEqual({
      kind: 'preview',
      rect: { ...rect, x: 65.5, y: 64 },
    });

    transition = reduceDrag(transition.state, {
      client: { x: 120, y: 110 },
      kind: 'move',
      pointerId: 4,
    });
    expect(transition.effect).toEqual({
      kind: 'preview',
      rect: { ...rect, x: 74, y: 59 },
    });

    const released = reduceDrag(transition.state, {
      client: { x: 124, y: 110 },
      kind: 'up',
      pointerId: 4,
    });
    expect(released.state).toEqual(IDLE_DRAG);
    expect(released.effect).toEqual({
      kind: 'commit',
      rect: { ...rect, x: 76, y: 59 },
    });
    expect(released.suppressClick).toBe(true);
  });

  it('clamps past both document bounds independently and keeps the grab anchor', () => {
    let transition = reduceDrag(IDLE_DRAG, {
      client: { x: 100, y: 100 },
      kind: 'down',
      pointerId: 1,
      rect,
    });

    transition = reduceDrag(transition.state, {
      client: { x: 100 + 50_000, y: 100 - 50_000 },
      kind: 'move',
      pointerId: 1,
    });
    expect(transition.effect).toEqual({
      kind: 'preview',
      rect: { ...rect, x: DOCUMENT_LIMIT - rect.width, y: -DOCUMENT_LIMIT },
    });

    // Moving further past the same bound emits no duplicate preview.
    const further = reduceDrag(transition.state, {
      client: { x: 100 + 60_000, y: 100 - 60_000 },
      kind: 'move',
      pointerId: 1,
    });
    expect(further.effect).toEqual({ kind: 'none' });

    // Fractional dimensions near the upper bound never push the far corner past DOCUMENT_LIMIT.
    const fractional = movedRectangle(
      {
        height: 100.3,
        width: 100.3,
        x: 32_600,
        y: 32_600,
      },
      500,
      500,
    );
    expect(fractional.x + fractional.width).toBeLessThanOrEqual(DOCUMENT_LIMIT);
    expect(fractional.y + fractional.height).toBeLessThanOrEqual(DOCUMENT_LIMIT);
  });

  it('restores the start without writing on cancel or release back at the starting point', () => {
    let transition = reduceDrag(IDLE_DRAG, {
      client: { x: 100, y: 100 },
      kind: 'down',
      pointerId: 2,
      rect,
    });

    transition = reduceDrag(transition.state, {
      client: { x: 140, y: 120 },
      kind: 'move',
      pointerId: 2,
    });
    expect(transition.state.kind).toBe('dragging');

    // A different pointer ID does not interfere with the active drag.
    expect(reduceDrag(transition.state, { kind: 'cancel', pointerId: 99 }).state).toEqual(transition.state);
    expect(reduceDrag(transition.state, { client: { x: 200, y: 200 }, kind: 'move', pointerId: 99 }).state).toEqual(
      transition.state,
    );

    const cancelled = reduceDrag(transition.state, { kind: 'cancel' });
    expect(cancelled.state).toEqual(IDLE_DRAG);
    expect(cancelled.effect).toEqual({ kind: 'restore' });
    expect(cancelled.suppressClick).toBe(true);

    const returned = reduceDrag(transition.state, {
      client: { x: 100, y: 100 },
      kind: 'up',
      pointerId: 2,
    });
    expect(returned.state).toEqual(IDLE_DRAG);
    expect(returned.effect).toEqual({ kind: 'restore' });
    expect(returned.suppressClick).toBe(true);
  });

  it('suppresses the trailing click when dragging at a document bound even if position did not change', () => {
    const atRightEdge = { ...rect, x: DOCUMENT_LIMIT - rect.width };
    let transition = reduceDrag(IDLE_DRAG, {
      client: { x: 50, y: 50 },
      kind: 'down',
      pointerId: 1,
      rect: atRightEdge,
    });

    transition = reduceDrag(transition.state, {
      client: { x: 90, y: 50 },
      kind: 'move',
      pointerId: 1,
    });
    expect(transition.state.kind).toBe('dragging');
    expect(transition.effect).toEqual({ kind: 'none' });

    const released = reduceDrag(transition.state, {
      client: { x: 90, y: 50 },
      kind: 'up',
      pointerId: 1,
    });
    expect(released.effect).toEqual({ kind: 'restore' });
    expect(released.suppressClick).toBe(true);
  });
});

describe('keyboard nudge reducer', () => {
  it('maps arrow keys and ignores other keys', () => {
    expect(nudgeDirectionOf('ArrowLeft')).toBe('left');
    expect(nudgeDirectionOf('ArrowRight')).toBe('right');
    expect(nudgeDirectionOf('ArrowUp')).toBe('up');
    expect(nudgeDirectionOf('ArrowDown')).toBe('down');
    expect(nudgeDirectionOf('Escape')).toBeNull();
    expect(nudgeDirectionOf('a')).toBeNull();
  });

  it('nudges by 1 unit or 10 units with Shift and commits a run once on flush', () => {
    let transition = reduceNudge(IDLE_NUDGE, {
      direction: 'right',
      kind: 'step',
      rect,
      shift: false,
    });
    expect(transition.effect).toEqual({ kind: 'preview', rect: { ...rect, x: 65, y: 64 } });

    transition = reduceNudge(transition.state, {
      direction: 'down',
      kind: 'step',
      rect,
      shift: true,
    });
    expect(transition.effect).toEqual({ kind: 'preview', rect: { ...rect, x: 65, y: 74 } });

    transition = reduceNudge(transition.state, {
      direction: 'left',
      kind: 'step',
      rect,
      shift: true,
    });
    expect(transition.effect).toEqual({ kind: 'preview', rect: { ...rect, x: 55, y: 74 } });

    const flushed = reduceNudge(transition.state, { kind: 'flush' });
    expect(flushed.state).toEqual(IDLE_NUDGE);
    expect(flushed.effect).toEqual({ kind: 'commit', rect: { ...rect, x: 55, y: 74 } });
  });

  it('clamps at document bounds and skips committing when nudged back to start', () => {
    const nearLeft = { ...rect, x: -DOCUMENT_LIMIT + 3 };
    const clamped = reduceNudge(IDLE_NUDGE, {
      direction: 'left',
      kind: 'step',
      rect: nearLeft,
      shift: true,
    });
    expect(clamped.effect).toEqual({ kind: 'preview', rect: { ...rect, x: -DOCUMENT_LIMIT } });

    const atLeft = reduceNudge(clamped.state, {
      direction: 'left',
      kind: 'step',
      rect: nearLeft,
      shift: false,
    });
    expect(atLeft.effect).toEqual({ kind: 'none' });

    let roundTrip = reduceNudge(IDLE_NUDGE, {
      direction: 'up',
      kind: 'step',
      rect,
      shift: false,
    });

    roundTrip = reduceNudge(roundTrip.state, {
      direction: 'down',
      kind: 'step',
      rect,
      shift: false,
    });
    const flushed = reduceNudge(roundTrip.state, { kind: 'flush' });
    expect(flushed.state).toEqual(IDLE_NUDGE);
    expect(flushed.effect).toEqual({ kind: 'restore' });
  });
});

describe('multi-selection rigid-body move and group reducers', () => {
  const three = [
    { elementId: 'a', height: 60, rotation: 0, width: 100, x: 50, y: 40 },
    { elementId: 'b', height: 80, rotation: 15, width: 120, x: 200, y: 120 },
    { elementId: 'c', height: 100, rotation: 0, width: 140, x: 32_500, y: 300 },
  ] as const;

  it('keeps exact relative spacing across three elements when any member hits document bounds', () => {
    // Member c has x + width = 32_640, so the maximum legal rightward delta for the whole group is 128.
    const delta = clampSelectionDelta(three, 500, -100);
    expect(delta).toEqual({ x: 128, y: -100 });

    const shifted = movedSelection(three, 500, -100);
    expect(shifted.map((item) => item.x)).toEqual([178, 328, 32_628]);
    expect(shifted.map((item) => item.y)).toEqual([-60, 20, 200]);
    expect(shifted[1]?.x - shifted[0]?.x).toBe(150);
    expect(shifted[2]?.x - shifted[1]?.x).toBe(32_300);
    expect(shifted[1]?.rotation).toBe(15);

    // Pushing past -DOCUMENT_LIMIT stops at member a's left edge (-32768).
    const shiftedLeft = movedSelection(three, -40_000, 0);
    expect(shiftedLeft[0]?.x).toBe(-DOCUMENT_LIMIT);
    expect(shiftedLeft[1]?.x - shiftedLeft[0]?.x).toBe(150);
    expect(shiftedLeft[2]?.x - shiftedLeft[1]?.x).toBe(32_300);
  });

  it('drags and nudges a group past threshold, commits once and restores on cancel', () => {
    const down = reduceGroupDrag(IDLE_GROUP_DRAG, {
      client: { x: 100, y: 100 },
      items: three,
      kind: 'down',
      pointerId: 1,
    });
    expect(down.state.kind).toBe('pending');
    // Sub-threshold click leaves suppressClick false so click narrows selection.
    const clicked = reduceGroupDrag(down.state, { client: { x: 101, y: 101 }, kind: 'up', pointerId: 1 });
    expect(clicked.suppressClick).toBe(false);
    expect(clicked.effect).toEqual({ kind: 'none' });

    // Dragging past 3px moves all three and commits once with suppressClick true.
    const moved = reduceGroupDrag(down.state, { client: { x: 130, y: 120 }, kind: 'move', pointerId: 1 });
    expect(moved.state.kind).toBe('dragging');
    expect(moved.effect.kind).toBe('preview');
    const cancelled = reduceGroupDrag(moved.state, { kind: 'cancel' });
    expect(cancelled.effect).toEqual({ kind: 'restore' });
    expect(cancelled.suppressClick).toBe(true);

    const committed = reduceGroupDrag(moved.state, { client: { x: 140, y: 125 }, kind: 'up', pointerId: 1 });
    expect(committed.suppressClick).toBe(true);
    expect(committed.effect).toEqual({
      kind: 'commit',
      transforms: movedSelection(three, 40, 25),
    });

    // Coalesced group nudge applies 1 and 10 unit steps across all members in one flush.
    let nudge = reduceGroupNudge(IDLE_GROUP_NUDGE, { direction: 'right', items: three, kind: 'step', shift: true });
    nudge = reduceGroupNudge(nudge.state, { direction: 'down', items: three, kind: 'step', shift: false });
    const flushed = reduceGroupNudge(nudge.state, { kind: 'flush' });
    expect(flushed.effect).toEqual({
      kind: 'commit',
      transforms: movedSelection(three, 10, 1),
    });
  });
});
