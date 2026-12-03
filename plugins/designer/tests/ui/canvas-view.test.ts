import { describe, expect, it } from 'vitest';

import { clientPoint, documentPoint, IDENTITY_VIEW } from '../../ui/utils/canvas-selection.js';
import {
  clampOrigin,
  clampZoom,
  formatZoomPercent,
  IDLE_PAN,
  MAX_ZOOM,
  MIN_ZOOM,
  nextZoomStop,
  PAN_SHIFT_STEP_PX,
  PAN_STEP_PX,
  panByDirection,
  panView,
  reducePan,
  sameView,
  wheelZoomTarget,
  zoomAtPoint,
  zoomAtViewportCenter,
  zoomShortcutOf,
} from '../../ui/utils/canvas-view.js';

const BOUNDS = { height: 400, width: 600, x: 100, y: 50 };

describe('camera zoom calculations', () => {
  it('keeps the document point under the pointer fixed across zoom changes', () => {
    const cursor = { x: 260, y: 190 };
    const beforeDoc = documentPoint(cursor, BOUNDS, IDENTITY_VIEW);
    const zoomedIn = zoomAtPoint(IDENTITY_VIEW, BOUNDS, cursor, 2);
    const afterDoc = documentPoint(cursor, BOUNDS, zoomedIn);
    const projectedBack = clientPoint(beforeDoc, BOUNDS, zoomedIn);

    expect(afterDoc.x).toBeCloseTo(beforeDoc.x, 6);
    expect(afterDoc.y).toBeCloseTo(beforeDoc.y, 6);
    expect(projectedBack.x).toBeCloseTo(cursor.x, 6);
    expect(projectedBack.y).toBeCloseTo(cursor.y, 6);
    expect(zoomedIn.zoom).toBe(2);

    const zoomedOut = zoomAtPoint(zoomedIn, BOUNDS, cursor, 0.5);
    expect(documentPoint(cursor, BOUNDS, zoomedOut).x).toBeCloseTo(beforeDoc.x, 6);
    expect(documentPoint(cursor, BOUNDS, zoomedOut).y).toBeCloseTo(beforeDoc.y, 6);
  });

  it('clamps magnification to [0.05, 64] and origin to document limits', () => {
    expect(clampZoom(0.01)).toBe(MIN_ZOOM);
    expect(clampZoom(120)).toBe(MAX_ZOOM);
    expect(clampZoom(Number.NaN)).toBe(1);
    expect(clampOrigin(-40_000)).toBe(-32_768);
    expect(clampOrigin(40_000)).toBe(32_768);
    expect(Object.is(clampOrigin(-0), 0)).toBe(true);

    const atMin = zoomAtViewportCenter(IDENTITY_VIEW, BOUNDS, 0.001);
    expect(atMin.zoom).toBe(MIN_ZOOM);
    const atMax = zoomAtViewportCenter(IDENTITY_VIEW, BOUNDS, 999);
    expect(atMax.zoom).toBe(MAX_ZOOM);
    expect(sameView(atMin, atMax)).toBe(false);
  });

  it('steps discrete zoom presets and scales wheel deltas cleanly', () => {
    expect(nextZoomStop(1, 'in')).toBe(1.25);
    expect(nextZoomStop(1.5, 'in')).toBe(2);
    expect(nextZoomStop(MAX_ZOOM, 'in')).toBe(MAX_ZOOM);
    expect(nextZoomStop(1, 'out')).toBe(0.75);
    expect(nextZoomStop(MIN_ZOOM, 'out')).toBe(MIN_ZOOM);

    expect(wheelZoomTarget(1, -100)).toBeGreaterThan(1);
    expect(wheelZoomTarget(1, 100)).toBeLessThan(1);
    expect(wheelZoomTarget(1, 0)).toBe(1);
    expect(wheelZoomTarget(1, -100_000)).toBe(MAX_ZOOM);
    expect(wheelZoomTarget(1, 100_000)).toBe(MIN_ZOOM);
    const percent = new Intl.NumberFormat(undefined, { maximumFractionDigits: 0, style: 'percent' });
    expect(formatZoomPercent(1)).toBe(percent.format(1));
    expect(formatZoomPercent(2)).toBe(percent.format(2));
    expect(formatZoomPercent(0.05)).toBe(percent.format(0.05));
  });

  it('matches zoom keyboard shortcuts', () => {
    const base = { altKey: false, ctrlKey: false, metaKey: false, shiftKey: false };
    expect(zoomShortcutOf({ ...base, ctrlKey: true, key: '=' })).toBe('in');
    expect(zoomShortcutOf({ ...base, ctrlKey: true, key: '+' })).toBe('in');
    expect(zoomShortcutOf({ ...base, ctrlKey: true, key: '-' })).toBe('out');
    expect(zoomShortcutOf({ ...base, ctrlKey: true, key: '0' })).toBe('reset');
    expect(zoomShortcutOf({ ...base, key: '=', metaKey: true })).toBe('in');
    expect(zoomShortcutOf({ ...base, altKey: true, ctrlKey: true, key: '=' })).toBeNull();
    expect(zoomShortcutOf({ ...base, key: '=' })).toBeNull();
  });

  it('pans proportionally to zoom, clamps origins and supports keyboard steps and cancel rollback', () => {
    const viewAt2x = { origin: { x: 100, y: 50 }, zoom: 2 };
    // Dragging right by 40 CSS pixels at 2x moves origin left by 20 document units.
    expect(panView(viewAt2x, 40, -20)).toEqual({ origin: { x: 80, y: 60 }, zoom: 2 });
    expect(panView(IDENTITY_VIEW, -100_000, 100_000).origin).toEqual({ x: 32_768, y: -32_768 });

    // Keyboard pan moves viewport origin along the arrow direction.
    expect(panByDirection(IDENTITY_VIEW, 'right', false).origin).toEqual({ x: PAN_STEP_PX, y: 0 });
    expect(panByDirection(IDENTITY_VIEW, 'down', true).origin).toEqual({ x: 0, y: PAN_SHIFT_STEP_PX });

    // Pure pan reducer updates on move, suppresses trailing click on up and restores on cancel.
    const started = reducePan(IDLE_PAN, { client: { x: 50, y: 50 }, kind: 'down', pointerId: 1, view: IDENTITY_VIEW });
    const moved = reducePan(started.state, { client: { x: 110, y: 80 }, kind: 'move', pointerId: 1 });
    expect(moved.effect).toEqual({ kind: 'view', view: { origin: { x: -60, y: -30 }, zoom: 1 } });

    const cancelled = reducePan(moved.state, { kind: 'cancel', pointerId: 1 });
    expect(cancelled.state).toEqual(IDLE_PAN);
    expect(cancelled.effect).toEqual({ kind: 'view', view: IDENTITY_VIEW });
    expect(cancelled.suppressClick).toBe(true);

    const ended = reducePan(moved.state, { client: { x: 130, y: 80 }, kind: 'up', pointerId: 1 });
    expect(ended.state).toEqual(IDLE_PAN);
    expect(ended.effect).toEqual({ kind: 'view', view: { origin: { x: -80, y: -30 }, zoom: 1 } });
    expect(ended.suppressClick).toBe(true);
  });
});
