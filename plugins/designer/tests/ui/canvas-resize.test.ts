import { describe, expect, it } from 'vitest';

import { DOCUMENT_LIMIT } from '../../ui/utils/canvas-geometry.js';
import {
  CORNER_HANDLE_HIT_HALF_PX,
  type CornerHandle,
  EDGE_HANDLE_HIT_HALF_PX,
  type EdgeHandle,
  handleCursor,
  hitCanvasTarget,
  hitResizeHandle,
  IDLE_GROUP_RESIZE,
  IDLE_RESIZE,
  MIN_ELEMENT_SIZE,
  reduceGroupResize,
  reduceResize,
  resizedRectangle,
  resizedSelection,
  type ResizeHandle,
} from '../../ui/utils/canvas-resize.js';
import { clientPoint, type View } from '../../ui/utils/canvas-selection.js';

const rect = {
  height: 160,
  width: 240,
  x: 64,
  y: 64,
};
const bounds = {
  height: 1600,
  width: 2000,
  x: 20,
  y: 30,
};
const clip = {
  height: 1600,
  width: 2000,
  x: 20,
  y: 30,
};

const CORNER_HANDLES: readonly CornerHandle[] = ['nw', 'ne', 'se', 'sw'];
const EDGE_HANDLES: readonly EdgeHandle[] = ['n', 'e', 's', 'w'];
const ALL_HANDLES: readonly ResizeHandle[] = [...CORNER_HANDLES, ...EDGE_HANDLES];

function expectWithinBounds(target: { height: number; width: number; x: number; y: number }): void {
  expect(target.width).toBeGreaterThanOrEqual(MIN_ELEMENT_SIZE);
  expect(target.height).toBeGreaterThanOrEqual(MIN_ELEMENT_SIZE);
  expect(target.x).toBeGreaterThanOrEqual(-DOCUMENT_LIMIT);
  expect(target.y).toBeGreaterThanOrEqual(-DOCUMENT_LIMIT);
  expect(target.x + target.width).toBeLessThanOrEqual(DOCUMENT_LIMIT);
  expect(target.y + target.height).toBeLessThanOrEqual(DOCUMENT_LIMIT);
}

describe('resize handle hit testing and cursors', () => {
  it('hits all four corners and four edges in CSS pixels at 0.5, 1 and 4 zoom', () => {
    for (const zoom of [0.5, 1, 4]) {
      const view: View = { origin: { x: 16, y: 12 }, zoom };
      const nw = clientPoint({ x: rect.x, y: rect.y }, bounds, view);
      const ne = clientPoint({ x: rect.x + rect.width, y: rect.y }, bounds, view);
      const se = clientPoint({ x: rect.x + rect.width, y: rect.y + rect.height }, bounds, view);
      const sw = clientPoint({ x: rect.x, y: rect.y + rect.height }, bounds, view);

      expect(hitResizeHandle(nw, bounds, rect, clip, view)).toBe('nw');
      expect(
        hitResizeHandle(
          { x: nw.x - CORNER_HANDLE_HIT_HALF_PX, y: nw.y - CORNER_HANDLE_HIT_HALF_PX },
          bounds,
          rect,
          clip,
          view,
        ),
      ).toBe('nw');
      expect(
        hitResizeHandle({ x: nw.x - CORNER_HANDLE_HIT_HALF_PX - 1, y: nw.y }, bounds, rect, clip, view),
      ).toBeNull();
      expect(hitResizeHandle(ne, bounds, rect, clip, view)).toBe('ne');
      expect(hitResizeHandle(se, bounds, rect, clip, view)).toBe('se');
      expect(hitResizeHandle(sw, bounds, rect, clip, view)).toBe('sw');

      const midX = (nw.x + ne.x) / 2;
      const midY = (nw.y + sw.y) / 2;
      expect(hitResizeHandle({ x: midX, y: nw.y - EDGE_HANDLE_HIT_HALF_PX }, bounds, rect, clip, view)).toBe('n');
      expect(hitResizeHandle({ x: midX, y: sw.y + EDGE_HANDLE_HIT_HALF_PX }, bounds, rect, clip, view)).toBe('s');
      expect(hitResizeHandle({ x: nw.x - EDGE_HANDLE_HIT_HALF_PX, y: midY }, bounds, rect, clip, view)).toBe('w');
      expect(hitResizeHandle({ x: ne.x + EDGE_HANDLE_HIT_HALF_PX, y: midY }, bounds, rect, clip, view)).toBe('e');
      expect(hitResizeHandle({ x: midX, y: nw.y - EDGE_HANDLE_HIT_HALF_PX - 1 }, bounds, rect, clip, view)).toBeNull();
      expect(hitResizeHandle({ x: midX, y: midY }, bounds, rect, clip, view)).toBeNull();
    }
  });

  it('gives handles priority over overlapping elements and ignores hits outside the clip', () => {
    const selected = {
      height: 100,
      width: 120,
      x: 50,
      y: 50,
    };
    // A second element stacked above the selected one covers its bottom-right corner handle.
    const overlapping = {
      height: 100,
      width: 100,
      x: 140,
      y: 120,
    };
    const seClient = clientPoint({ x: selected.x + selected.width, y: selected.y + selected.height }, bounds);

    expect(hitCanvasTarget(seClient, bounds, clip, [selected, overlapping], selected)).toEqual({
      handle: 'se',
      kind: 'handle',
    });

    // Clicking inside the overlapping element away from handles hits the topmost element.
    const overlapBody = clientPoint({ x: 200, y: 180 }, bounds);
    expect(hitCanvasTarget(overlapBody, bounds, clip, [selected, overlapping], selected)).toEqual({
      index: 1,
      kind: 'element',
    });

    // Without a selection, the exact same corner point hits the overlapping element.
    expect(hitCanvasTarget(seClient, bounds, clip, [selected, overlapping], null)).toEqual({
      index: 1,
      kind: 'element',
    });

    const tightClip = {
      height: 40,
      width: 40,
      x: 20,
      y: 30,
    };
    expect(hitCanvasTarget(seClient, bounds, tightClip, [selected, overlapping], selected)).toEqual({ kind: 'none' });
  });

  it('maps every handle to its directional cursor', () => {
    expect(handleCursor('nw')).toBe('nwse-resize');
    expect(handleCursor('se')).toBe('nwse-resize');
    expect(handleCursor('ne')).toBe('nesw-resize');
    expect(handleCursor('sw')).toBe('nesw-resize');
    expect(handleCursor('n')).toBe('ns-resize');
    expect(handleCursor('s')).toBe('ns-resize');
    expect(handleCursor('e')).toBe('ew-resize');
    expect(handleCursor('w')).toBe('ew-resize');
    expect(handleCursor(null)).toBe('default');
  });
});

describe('corner resize (Phase 2.5)', () => {
  it('resizes each corner around the opposite anchor at 0.5, 1 and 4 zoom', () => {
    const right = rect.x + rect.width;
    const bottom = rect.y + rect.height;

    for (const zoom of [0.5, 1, 4]) {
      const view: View = { origin: { x: 0, y: 0 }, zoom };
      const deltaCss = 20;
      const deltaDoc = deltaCss / zoom;

      const nw = reduceResize(IDLE_RESIZE, {
        client: { x: 100, y: 100 },
        handle: 'nw',
        kind: 'down',
        pointerId: 1,
        rect,
        view,
      });
      const nwEnd = reduceResize(nw.state, {
        client: { x: 100 - deltaCss, y: 100 - deltaCss },
        kind: 'move',
        pointerId: 1,
      });
      expect(nwEnd.effect).toEqual({
        kind: 'preview',
        rect: {
          height: rect.height + deltaDoc,
          width: rect.width + deltaDoc,
          x: rect.x - deltaDoc,
          y: rect.y - deltaDoc,
        },
      });
      if (nwEnd.effect.kind === 'preview') {
        expect(nwEnd.effect.rect.x + nwEnd.effect.rect.width).toBe(right);
        expect(nwEnd.effect.rect.y + nwEnd.effect.rect.height).toBe(bottom);
      }

      const ne = resizedRectangle(rect, 'ne', deltaDoc, -deltaDoc);
      expect(ne).toEqual({
        height: rect.height + deltaDoc,
        width: rect.width + deltaDoc,
        x: rect.x,
        y: rect.y - deltaDoc,
      });
      expect(ne.x).toBe(rect.x);
      expect(ne.y + ne.height).toBe(bottom);

      const se = resizedRectangle(rect, 'se', deltaDoc, deltaDoc);
      expect(se).toEqual({
        height: rect.height + deltaDoc,
        width: rect.width + deltaDoc,
        x: rect.x,
        y: rect.y,
      });

      const sw = resizedRectangle(rect, 'sw', -deltaDoc, deltaDoc);
      expect(sw).toEqual({
        height: rect.height + deltaDoc,
        width: rect.width + deltaDoc,
        x: rect.x - deltaDoc,
        y: rect.y,
      });
      expect(sw.x + sw.width).toBe(right);
      expect(sw.y).toBe(rect.y);
    }
  });

  it('stops at minimum size without inverting when dragged past the opposite anchor and clamps to document bounds', () => {
    const right = rect.x + rect.width;
    const bottom = rect.y + rect.height;

    expect(resizedRectangle(rect, 'nw', 500, 500)).toEqual({
      height: MIN_ELEMENT_SIZE,
      width: MIN_ELEMENT_SIZE,
      x: right - MIN_ELEMENT_SIZE,
      y: bottom - MIN_ELEMENT_SIZE,
    });
    expect(resizedRectangle(rect, 'ne', -500, 500)).toEqual({
      height: MIN_ELEMENT_SIZE,
      width: MIN_ELEMENT_SIZE,
      x: rect.x,
      y: bottom - MIN_ELEMENT_SIZE,
    });
    expect(resizedRectangle(rect, 'se', -500, -500)).toEqual({
      height: MIN_ELEMENT_SIZE,
      width: MIN_ELEMENT_SIZE,
      x: rect.x,
      y: rect.y,
    });
    expect(resizedRectangle(rect, 'sw', 500, -500)).toEqual({
      height: MIN_ELEMENT_SIZE,
      width: MIN_ELEMENT_SIZE,
      x: right - MIN_ELEMENT_SIZE,
      y: rect.y,
    });

    const clampedNw = resizedRectangle(rect, 'nw', -100_000, -100_000);
    expect(clampedNw).toEqual({
      height: bottom + DOCUMENT_LIMIT,
      width: right + DOCUMENT_LIMIT,
      x: -DOCUMENT_LIMIT,
      y: -DOCUMENT_LIMIT,
    });
    expectWithinBounds(clampedNw);

    const clampedSe = resizedRectangle(rect, 'se', 100_000, 100_000);
    expect(clampedSe).toEqual({
      height: DOCUMENT_LIMIT - rect.y,
      width: DOCUMENT_LIMIT - rect.x,
      x: rect.x,
      y: rect.y,
    });
    expectWithinBounds(clampedSe);
  });
});

describe('edge resize (Phase 2.6)', () => {
  it('resizes each edge along its own axis and keeps the other axis untouched', () => {
    const right = rect.x + rect.width;
    const bottom = rect.y + rect.height;

    expect(resizedRectangle(rect, 'n', 999, -24)).toEqual({
      height: rect.height + 24,
      width: rect.width,
      x: rect.x,
      y: rect.y - 24,
    });
    expect(resizedRectangle(rect, 's', -999, 32)).toEqual({
      height: rect.height + 32,
      width: rect.width,
      x: rect.x,
      y: rect.y,
    });
    expect(resizedRectangle(rect, 'w', -18, 999)).toEqual({
      height: rect.height,
      width: rect.width + 18,
      x: rect.x - 18,
      y: rect.y,
    });
    expect(resizedRectangle(rect, 'e', 42, -999)).toEqual({
      height: rect.height,
      width: rect.width + 42,
      x: rect.x,
      y: rect.y,
    });

    // Dragging past the opposite edge stops at minimum size without altering the other axis.
    expect(resizedRectangle(rect, 'n', 0, 500)).toEqual({
      height: MIN_ELEMENT_SIZE,
      width: rect.width,
      x: rect.x,
      y: bottom - MIN_ELEMENT_SIZE,
    });
    expect(resizedRectangle(rect, 'w', 500, 0)).toEqual({
      height: rect.height,
      width: MIN_ELEMENT_SIZE,
      x: right - MIN_ELEMENT_SIZE,
      y: rect.y,
    });
    expect(resizedRectangle(rect, 's', 0, -500)).toEqual({
      height: MIN_ELEMENT_SIZE,
      width: rect.width,
      x: rect.x,
      y: rect.y,
    });
    expect(resizedRectangle(rect, 'e', -500, 0)).toEqual({
      height: rect.height,
      width: MIN_ELEMENT_SIZE,
      x: rect.x,
      y: rect.y,
    });
  });
});

describe('constrained resize with Shift (Phase 2.7)', () => {
  it('keeps the exact aspect ratio across every handle, including axis crossings and minimum size', () => {
    const startRects = [
      rect,
      {
        height: 250,
        width: 100,
        x: 40,
        y: 20,
      },
      // 1 / 49 * 49 rounds below 1 in IEEE 754; minimum constrained sizing must stay >= 1.
      {
        height: 49,
        width: 70,
        x: 10,
        y: 10,
      },
    ];
    const deltas = [
      { dx: 60, dy: 20 },
      { dx: -60, dy: 20 },
      { dx: 60, dy: -20 },
      { dx: -60, dy: -20 },
      { dx: 500, dy: -500 },
      { dx: -500, dy: 500 },
      { dx: -500, dy: -500 },
      { dx: 500, dy: 500 },
    ];

    for (const start of startRects) {
      const ratio = start.width / start.height;
      for (const handle of ALL_HANDLES) {
        for (const alt of [false, true]) {
          for (const { dx, dy } of deltas) {
            const next = resizedRectangle(start, handle, dx, dy, { alt, shift: true });
            expectWithinBounds(next);
            expect(next.width / next.height).toBeCloseTo(ratio, 10);
          }
        }
      }
    }
  });

  it('anchors the opposite corner or opposite edge and perpendicular center when Shift is held alone', () => {
    const right = rect.x + rect.width;
    const bottom = rect.y + rect.height;
    const cx = rect.x + rect.width / 2;
    const cy = rect.y + rect.height / 2;

    const se = resizedRectangle(rect, 'se', 120, 10, { alt: false, shift: true });
    expect(se).toEqual({
      height: 240,
      width: 360,
      x: rect.x,
      y: rect.y,
    });

    const nw = resizedRectangle(rect, 'nw', -120, -10, { alt: false, shift: true });
    expect(nw).toEqual({
      height: 240,
      width: 360,
      x: right - 360,
      y: bottom - 240,
    });

    // Edge handle + Shift pins the opposite edge and scales symmetrically around the perpendicular center.
    const east = resizedRectangle(rect, 'e', 60, 0, { alt: false, shift: true });
    expect(east).toEqual({
      height: 200,
      width: 300,
      x: rect.x,
      y: cy - 100,
    });

    const north = resizedRectangle(rect, 'n', 0, -40, { alt: false, shift: true });
    expect(north).toEqual({
      height: 200,
      width: 300,
      x: cx - 150,
      y: bottom - 200,
    });

    // Crossing one axis on a corner handle still preserves ratio and anchor.
    const crossedY = resizedRectangle(rect, 'se', 60, -400, { alt: false, shift: true });
    expect(crossedY).toEqual({
      height: 200,
      width: 300,
      x: rect.x,
      y: rect.y,
    });

    // Crossing both axes stops at minimum size while preserving ratio (1.5 x 1).
    const crossedBoth = resizedRectangle(rect, 'se', -400, -400, { alt: false, shift: true });
    expect(crossedBoth).toEqual({
      height: 1,
      width: 1.5,
      x: rect.x,
      y: rect.y,
    });
  });

  it('preserves aspect ratio when clamped against a document boundary', () => {
    const nearRight = {
      height: 100,
      width: 200,
      x: DOCUMENT_LIMIT - 250,
      y: 0,
    };
    const clamped = resizedRectangle(nearRight, 'se', 5000, 5000, { alt: false, shift: true });
    expectWithinBounds(clamped);
    expect(clamped.x + clamped.width).toBeCloseTo(DOCUMENT_LIMIT, 10);
    expect(clamped.width / clamped.height).toBeCloseTo(2, 10);
  });
});

describe('centered resize with Alt and Shift+Alt (Phase 2.8)', () => {
  it('keeps the center fixed across every handle with Alt alone and Shift+Alt combined', () => {
    const cx = rect.x + rect.width / 2;
    const cy = rect.y + rect.height / 2;
    const ratio = rect.width / rect.height;

    for (const handle of ALL_HANDLES) {
      const centered = resizedRectangle(rect, handle, 20, -15, { alt: true, shift: false });
      expectWithinBounds(centered);
      expect(centered.x + centered.width / 2).toBeCloseTo(cx, 10);
      expect(centered.y + centered.height / 2).toBeCloseTo(cy, 10);

      const combined = resizedRectangle(rect, handle, 20, -15, { alt: true, shift: true });
      expectWithinBounds(combined);
      expect(combined.x + combined.width / 2).toBeCloseTo(cx, 10);
      expect(combined.y + combined.height / 2).toBeCloseTo(cy, 10);
      expect(combined.width / combined.height).toBeCloseTo(ratio, 10);
    }

    // Alt alone on an edge handle still leaves the perpendicular axis untouched.
    const centeredEast = resizedRectangle(rect, 'e', 30, 999, { alt: true, shift: false });
    expect(centeredEast).toEqual({
      height: rect.height,
      width: rect.width + 60,
      x: cx - (rect.width + 60) / 2,
      y: rect.y,
    });

    // Shift + Alt on a corner handle tracks the cursor symmetrically from center.
    const centeredSe = resizedRectangle(rect, 'se', 30, 20, { alt: true, shift: true });
    expect(centeredSe).toEqual({
      height: 200,
      width: 300,
      x: cx - 150,
      y: cy - 100,
    });
  });

  it('respects canvas bounds and minimum size while keeping the center fixed', () => {
    const nearLeft = {
      height: 100,
      width: 200,
      x: -DOCUMENT_LIMIT + 10,
      y: 0,
    };
    const cx = nearLeft.x + nearLeft.width / 2;
    const cy = nearLeft.y + nearLeft.height / 2;

    const clampedAlt = resizedRectangle(nearLeft, 'e', 5000, 0, { alt: true, shift: false });
    expectWithinBounds(clampedAlt);
    expect(clampedAlt.x).toBe(-DOCUMENT_LIMIT);
    expect(clampedAlt.x + clampedAlt.width / 2).toBeCloseTo(cx, 10);

    const clampedBoth = resizedRectangle(nearLeft, 'se', 5000, 5000, { alt: true, shift: true });
    expectWithinBounds(clampedBoth);
    expect(clampedBoth.x).toBeCloseTo(-DOCUMENT_LIMIT, 10);
    expect(clampedBoth.x + clampedBoth.width / 2).toBeCloseTo(cx, 10);
    expect(clampedBoth.y + clampedBoth.height / 2).toBeCloseTo(cy, 10);
    expect(clampedBoth.width / clampedBoth.height).toBeCloseTo(2, 10);

    // Dragging past the center shrinks to minimum size centered on (cx, cy).
    const shrunk = resizedRectangle(rect, 'se', -500, -500, { alt: true, shift: true });
    expect(shrunk).toEqual({
      height: 1,
      width: 1.5,
      x: rect.x + rect.width / 2 - 0.75,
      y: rect.y + rect.height / 2 - 0.5,
    });
  });
});

describe('pointer resize reducer', () => {
  it('ignores jitter below 3 CSS pixels, suppresses click on handle release and commits once after dragging', () => {
    let transition = reduceResize(IDLE_RESIZE, {
      client: { x: 304, y: 224 },
      handle: 'se',
      kind: 'down',
      pointerId: 3,
      rect,
    });
    expect(transition.state.kind).toBe('pending');

    transition = reduceResize(transition.state, {
      client: { x: 306, y: 224 },
      kind: 'move',
      pointerId: 3,
    });
    expect(transition.state.kind).toBe('pending');
    expect(transition.effect).toEqual({ kind: 'none' });

    const jitterUp = reduceResize(transition.state, {
      client: { x: 306, y: 224 },
      kind: 'up',
      pointerId: 3,
    });
    expect(jitterUp).toEqual({ effect: { kind: 'none' }, state: IDLE_RESIZE, suppressClick: true });

    transition = reduceResize(transition.state, {
      client: { x: 334, y: 229 },
      kind: 'move',
      pointerId: 3,
    });
    expect(transition.state.kind).toBe('resizing');
    expect(transition.effect).toEqual({
      kind: 'preview',
      rect: {
        height: 165,
        width: 270,
        x: 64,
        y: 64,
      },
    });

    // Pressing Shift mid-drag updates the preview immediately without moving the pointer.
    transition = reduceResize(transition.state, { alt: false, kind: 'modifiers', shift: true });
    expect(transition.effect).toEqual({
      kind: 'preview',
      rect: {
        height: 180,
        width: 270,
        x: 64,
        y: 64,
      },
    });

    // Pressing Alt mid-drag switches immediately to centered + constrained resize.
    transition = reduceResize(transition.state, { alt: true, kind: 'modifiers', shift: true });
    expect(transition.effect).toEqual({
      kind: 'preview',
      rect: {
        height: 200,
        width: 300,
        x: 34,
        y: 44,
      },
    });

    const committed = reduceResize(transition.state, {
      alt: true,
      client: { x: 334, y: 229 },
      kind: 'up',
      pointerId: 3,
      shift: true,
    });
    expect(committed).toEqual({
      effect: {
        kind: 'commit',
        rect: {
          height: 200,
          width: 300,
          x: 34,
          y: 44,
        },
      },
      state: IDLE_RESIZE,
      suppressClick: true,
    });
  });

  it('restores the start without writing on cancel or release back at the starting geometry', () => {
    let transition = reduceResize(IDLE_RESIZE, {
      client: { x: 304, y: 144 },
      handle: 'e',
      kind: 'down',
      pointerId: 7,
      rect,
    });

    transition = reduceResize(transition.state, {
      client: { x: 344, y: 144 },
      kind: 'move',
      pointerId: 7,
    });
    expect(transition.state.kind).toBe('resizing');

    // Wrong pointer is ignored.
    expect(reduceResize(transition.state, { kind: 'cancel', pointerId: 99 }).state).toEqual(transition.state);

    const cancelled = reduceResize(transition.state, { kind: 'cancel' });
    expect(cancelled).toEqual({ effect: { kind: 'restore' }, state: IDLE_RESIZE, suppressClick: true });

    const returned = reduceResize(transition.state, {
      client: { x: 304, y: 144 },
      kind: 'up',
      pointerId: 7,
    });
    expect(returned).toEqual({ effect: { kind: 'restore' }, state: IDLE_RESIZE, suppressClick: true });
  });
});

describe('multi-selection aggregate resize (Row 25)', () => {
  const members = [
    { elementId: 'a', height: 50, rotation: 0, width: 100, x: 100, y: 100 },
    { elementId: 'b', height: 100, rotation: 0, width: 100, x: 200, y: 150 },
  ] as const;
  // Aggregate box is x: 100, y: 100, width: 200, height: 150.
  const agg = { height: 150, width: 200, x: 100, y: 100 };

  it('scales every member about the opposite handle for corners, edges, Shift and Alt, and holds minimum size', () => {
    // Doubling from SE keeps (100, 100) fixed and scales both members by 2x.
    const doubledSe = resizedSelection(members, agg, 'se', 200, 150);
    expect(doubledSe).toEqual([
      { elementId: 'a', height: 100, rotation: 0, width: 200, x: 100, y: 100 },
      { elementId: 'b', height: 200, rotation: 0, width: 200, x: 300, y: 200 },
    ]);

    // Scaling from NW keeps bottom-right (300, 250) fixed.
    const shrunkNw = resizedSelection(members, agg, 'nw', 100, 75);
    expect(shrunkNw).toEqual([
      { elementId: 'a', height: 25, rotation: 0, width: 50, x: 200, y: 175 },
      { elementId: 'b', height: 50, rotation: 0, width: 50, x: 250, y: 200 },
    ]);

    // Shrinking past the opposite edge holds every member at >= MIN_ELEMENT_SIZE.
    const tiny = resizedSelection(members, agg, 'se', -1000, -1000);
    for (const item of tiny) {
      expect(item.width).toBeGreaterThanOrEqual(MIN_ELEMENT_SIZE);
      expect(item.height).toBeGreaterThanOrEqual(MIN_ELEMENT_SIZE);
    }

    // Alt scales symmetrically around aggregate center (200, 175).
    const centered = resizedSelection(members, agg, 'e', 50, 0, { alt: true, shift: false });
    expect(centered[0]?.width).toBeCloseTo(150, 6);
    expect(centered[0]?.x).toBeCloseTo(50, 6);
    expect(centered[1]?.x).toBeCloseTo(200, 6);
    expect(centered[1]?.width).toBeCloseTo(150, 6);

    // Every corner and edge handle scales members legally within bounds.
    for (const handle of ALL_HANDLES) {
      const scaled = resizedSelection(members, agg, handle, 20, -15, { alt: false, shift: true });
      for (const item of scaled) {
        expectWithinBounds(item);
      }
    }
  });

  it('reduces pointer drags across threshold, live modifier toggles, cancel and commit', () => {
    const down = reduceGroupResize(IDLE_GROUP_RESIZE, {
      bounds: agg,
      client: { x: 300, y: 250 },
      handle: 'se',
      items: members,
      kind: 'down',
      pointerId: 4,
    });
    expect(down.state.kind).toBe('pending');

    const moved = reduceGroupResize(down.state, {
      client: { x: 500, y: 300 },
      kind: 'move',
      pointerId: 4,
    });
    expect(moved.state.kind).toBe('resizing');
    expect(moved.effect.kind).toBe('preview');

    // Enabling Shift live locks aspect ratio (2x width -> 2x height).
    const shifted = reduceGroupResize(moved.state, { alt: false, kind: 'modifiers', shift: true });
    expect(shifted.effect).toEqual({
      kind: 'preview',
      transforms: resizedSelection(members, agg, 'se', 200, 50, { alt: false, shift: true }),
    });

    const cancelled = reduceGroupResize(shifted.state, { kind: 'cancel' });
    expect(cancelled).toEqual({ effect: { kind: 'restore' }, state: IDLE_GROUP_RESIZE, suppressClick: true });

    const committed = reduceGroupResize(shifted.state, {
      alt: false,
      client: { x: 500, y: 400 },
      kind: 'up',
      pointerId: 4,
      shift: false,
    });
    expect(committed.state).toEqual(IDLE_GROUP_RESIZE);
    expect(committed.suppressClick).toBe(true);
    expect(committed.effect).toEqual({
      kind: 'commit',
      transforms: resizedSelection(members, agg, 'se', 200, 150),
    });
  });
});
