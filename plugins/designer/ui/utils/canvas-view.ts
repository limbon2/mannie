import type { LayerRect } from '@mannie/plugin-sdk/surface';

import { DOCUMENT_LIMIT } from './canvas-geometry.js';
import type { ShortcutKeyInput } from './canvas-history.js';
import { documentPoint, IDENTITY_VIEW, type Point, type View } from './canvas-selection.js';

/** Smallest supported viewport magnification (ADR-0087). */
export const MIN_ZOOM = 0.05;
/** Largest supported viewport magnification (ADR-0087). */
export const MAX_ZOOM = 64;

const ZOOM_STOPS: readonly number[] = [0.05, 0.1, 0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64];

const WHEEL_SENSITIVITY = 0.002;
const WHEEL_LINE_PX = 16;
const WHEEL_PAGE_PX = 240;

const percentFormat = new Intl.NumberFormat(undefined, {
  maximumFractionDigits: 0,
  style: 'percent',
});

export type ZoomShortcut = 'in' | 'out' | 'reset';

function normalizeZero(value: number): number {
  return value === 0 ? 0 : value;
}

export function clampOrigin(value: number): number {
  if (!Number.isFinite(value)) {
    return 0;
  }
  const clamped = Math.min(Math.max(value, -DOCUMENT_LIMIT), DOCUMENT_LIMIT);
  return normalizeZero(clamped);
}

export function clampZoom(zoom: number): number {
  if (!Number.isFinite(zoom)) {
    return 1;
  }
  return Math.min(Math.max(zoom, MIN_ZOOM), MAX_ZOOM);
}

export function sameView(left: View, right: View): boolean {
  const sameOrigin = left.origin.x === right.origin.x && left.origin.y === right.origin.y;
  const sameZoom = left.zoom === right.zoom;
  return sameOrigin && sameZoom;
}

/** Zooms to targetZoom while keeping the document point under client fixed on screen. */
export function zoomAtPoint(view: View, bounds: LayerRect, client: Point, targetZoom: number): View {
  const nextZoom = clampZoom(targetZoom);
  const anchor = documentPoint(client, bounds, view);
  const originX = clampOrigin(anchor.x - (client.x - bounds.x) / nextZoom);
  const originY = clampOrigin(anchor.y - (client.y - bounds.y) / nextZoom);
  return {
    origin: { x: originX, y: originY },
    zoom: nextZoom,
  };
}

/** Zooms about the center of the full viewport. */
export function zoomAtViewportCenter(view: View, bounds: LayerRect, targetZoom: number): View {
  const center: Point = {
    x: bounds.x + bounds.width / 2,
    y: bounds.y + bounds.height / 2,
  };
  return zoomAtPoint(view, bounds, center, targetZoom);
}

/** Picks the next discrete zoom preset in the requested direction. */
export function nextZoomStop(currentZoom: number, direction: 'in' | 'out'): number {
  const clamped = clampZoom(currentZoom);
  const epsilon = 1e-6;
  if (direction === 'in') {
    for (const stop of ZOOM_STOPS) {
      if (stop > clamped + epsilon) {
        return stop;
      }
    }
    return MAX_ZOOM;
  }
  for (let index = ZOOM_STOPS.length - 1; index >= 0; index -= 1) {
    const stop = ZOOM_STOPS[index];
    if (stop < clamped - epsilon) {
      return stop;
    }
  }
  return MIN_ZOOM;
}

/** Converts a DOM wheel delta into the next clamped zoom magnification. */
export function wheelZoomTarget(currentZoom: number, deltaY: number, deltaMode = 0): number {
  const noDelta = !Number.isFinite(deltaY) || deltaY === 0;
  if (noDelta) {
    return clampZoom(currentZoom);
  }
  let pixels = deltaY;
  if (deltaMode === 1) {
    pixels = deltaY * WHEEL_LINE_PX;
  } else if (deltaMode === 2) {
    pixels = deltaY * WHEEL_PAGE_PX;
  }
  const factor = Math.exp(-pixels * WHEEL_SENSITIVITY);
  return clampZoom(currentZoom * factor);
}

/** Formats magnification as a localized percentage string (e.g., 100%, 200%). */
export function formatZoomPercent(zoom: number): string {
  return percentFormat.format(clampZoom(zoom));
}

/** Returns the identity starting view at 100% magnification. */
export function resetViewToIdentity(): View {
  return IDENTITY_VIEW;
}

/** Matches Ctrl/Cmd + = / +, Ctrl/Cmd + -, and Ctrl/Cmd + 0 zoom shortcuts. */
export function zoomShortcutOf(input: ShortcutKeyInput): ZoomShortcut | null {
  const hasPrimaryModifier = input.ctrlKey || input.metaKey;
  if (input.isComposing || input.altKey || !hasPrimaryModifier) {
    return null;
  }
  const isZoomIn = input.key === '+' || input.key === '=';
  if (isZoomIn) {
    return 'in';
  }
  const isZoomOut = input.key === '-' || input.key === '_';
  if (isZoomOut) {
    return 'out';
  }
  if (input.key === '0') {
    return 'reset';
  }
  return null;
}
