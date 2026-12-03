import { describe, expect, it } from 'vitest';

import type { DocumentElement } from '../../ui/generated/bindings.js';
import {
  collectSnapTargets,
  sameGuides,
  SNAP_THRESHOLD_CSS,
  snapMove,
  snapResize,
} from '../../ui/utils/canvas-snap.js';

const VIEWPORT = { height: 600, width: 800, x: 0, y: 0 };
const IDENTITY = { origin: { x: 0, y: 0 }, zoom: 1 };

function makeElement(id: string, x: number, y: number, width: number, height: number, rotation = 0): DocumentElement {
  return { fill: '#ff0000', height, id, rotation, width, x, y };
}

describe('snapping and guides (Row 27)', () => {
  it('snaps moves to canvas edges, canvas center and other elements edges and centers, ignoring near misses', () => {
    const other = makeElement('other', 200, 120, 100, 80);
    const targets = collectSnapTargets(VIEWPORT, IDENTITY, [other]);
    const moving = { height: 60, width: 80, x: 50, y: 50 };

    // 1. Snap left edge to canvas left edge (0) when 4px away.
    const toCanvasLeft = snapMove(moving, -46, 0, targets, IDENTITY);
    expect(toCanvasLeft.snappedX).toBe(true);
    expect(moving.x + toCanvasLeft.dx).toBe(0);
    expect(toCanvasLeft.guides).toHaveLength(1);
    expect(toCanvasLeft.guides[0]?.x1).toBe(0);

    // 2. Snap center to canvas center (400, 300) when 3px off.
    const toCanvasCenter = snapMove(moving, 313, 217, targets, IDENTITY);
    expect(toCanvasCenter.snappedX).toBe(true);
    expect(toCanvasCenter.snappedY).toBe(true);
    expect(moving.x + toCanvasCenter.dx + moving.width / 2).toBe(400);
    expect(moving.y + toCanvasCenter.dy + moving.height / 2).toBe(300);
    expect(toCanvasCenter.guides).toHaveLength(2);

    // 3. Snap right edge to other element's left edge (200) and top edge to other's top edge (120).
    const toOtherEdge = snapMove(moving, 74, 67, targets, IDENTITY);
    expect(moving.x + toOtherEdge.dx + moving.width).toBe(200);
    expect(moving.y + toOtherEdge.dy).toBe(120);
    expect(toOtherEdge.guides).toHaveLength(2);

    // 4. Snap center to other element's horizontal center (250).
    const toOtherCenter = snapMove(moving, 157, 0, targets, IDENTITY);
    expect(moving.x + toOtherCenter.dx + moving.width / 2).toBe(250);

    // 5. Near miss outside 6 CSS px tolerance does not snap and emits no guides.
    const miss = snapMove(moving, 70 - (SNAP_THRESHOLD_CSS + 1), 0, targets, IDENTITY);
    expect(miss.snappedX).toBe(false);
    expect(miss.snappedY).toBe(false);
    expect(miss.dx).toBe(70 - (SNAP_THRESHOLD_CSS + 1));
    expect(miss.guides).toEqual([]);

    // 6. Bypass modifier disables snapping and emits no guides even on an exact match.
    const bypassed = snapMove(moving, 70, 70, targets, IDENTITY, true);
    expect(bypassed.snappedX).toBe(false);
    expect(bypassed.snappedY).toBe(false);
    expect(bypassed.guides).toEqual([]);
  });

  it('scales snapping tolerance with zoom and snaps against rotated elements bounds', () => {
    // 100x40 rotated 90 deg at center (200, 120) -> rotated bounds [180..220] x [70..170].
    const rotated = makeElement('rot', 150, 100, 100, 40, 90);
    const zoomed = { origin: { x: 0, y: 0 }, zoom: 2 };
    const targets = collectSnapTargets(VIEWPORT, zoomed, [rotated]);
    const moving = { height: 40, width: 60, x: 50, y: 50 };

    // At 200% zoom, tolerance is 3 doc units: 2.5 units from x=180 snaps, 4 units misses.
    const hits = snapMove(moving, 67.5, 0, targets, zoomed);
    expect(hits.snappedX).toBe(true);
    expect(moving.x + hits.dx + moving.width).toBe(180);

    const misses = snapMove(moving, 66, 0, targets, zoomed);
    expect(misses.snappedX).toBe(false);
  });

  it('snaps resize handles to other elements and canvas lines while keeping Shift aspect ratio and bypass working', () => {
    const other = makeElement('other', 320, 240, 80, 60);
    const targets = collectSnapTargets(VIEWPORT, IDENTITY, [other]);
    const start = { height: 100, width: 200, x: 60, y: 60 };

    // Resizing SE near other's left edge (320) and top edge (240) snaps right and bottom edges.
    const candidate = { height: 177, width: 256, x: 60, y: 60 };
    const snapped = snapResize(start, candidate, 'se', targets, IDENTITY);
    expect(snapped.snappedX).toBe(true);
    expect(snapped.snappedY).toBe(true);
    expect(snapped.rect).toEqual({ height: 180, width: 260, x: 60, y: 60 });
    expect(snapped.guides).toHaveLength(2);
    expect(sameGuides(snapped.guides, snapped.guides)).toBe(true);

    // Shift keeps exact 2:1 aspect ratio when snapping to x = 320 (width 260 -> height 130).
    const aspectSnapped = snapResize(start, { height: 128, width: 256, x: 60, y: 60 }, 'se', targets, IDENTITY, {
      alt: false,
      shift: true,
    });
    expect(aspectSnapped.rect.width).toBe(260);
    expect(aspectSnapped.rect.height).toBe(130);

    // Bypass returns candidate unchanged with no guides.
    const bypassed = snapResize(start, candidate, 'se', targets, IDENTITY, { alt: false, shift: false }, true);
    expect(bypassed.rect).toEqual(candidate);
    expect(bypassed.guides).toEqual([]);
  });
});
