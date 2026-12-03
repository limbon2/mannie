import type { LayerRect } from '@mannie/plugin-sdk/surface';

import { DOCUMENT_LIMIT } from './canvas-geometry.js';
import type { ShortcutKeyInput } from './canvas-history.js';
import type { NudgeDirection } from './canvas-move.js';
import { rotatedBoundingBox } from './canvas-rotate.js';
import {
  documentPoint,
  hasGeometry,
  IDENTITY_VIEW,
  type Point,
  type RotatableGraphicsRect,
  type View,
} from './canvas-selection.js';

/** Smallest supported viewport magnification (ADR-0087). */
export const MIN_ZOOM = 0.05;
/** Largest supported viewport magnification (ADR-0087). */
export const MAX_ZOOM = 64;
/** Keyboard pan step in CSS pixels. */
export const PAN_STEP_PX = 40;
/** Shift-accelerated keyboard pan step in CSS pixels. */
export const PAN_SHIFT_STEP_PX = 120;
/** Default viewport margin in CSS pixels when fitting elements into view. */
export const FIT_MARGIN_PX = 48;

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

export interface PanIdle {
  kind: 'idle';
}

export interface PanActive {
  current: View;
  kind: 'panning';
  pointerId: number;
  startClient: Point;
  startView: View;
}

export type PanState = PanActive | PanIdle;

export type PanEvent =
  | { client: Point; kind: 'down'; pointerId: number; view: View }
  | { client: Point; kind: 'move'; pointerId: number }
  | { client: Point; kind: 'up'; pointerId: number }
  | { kind: 'cancel'; pointerId?: number };

export type PanEffect = { kind: 'none' } | { kind: 'view'; view: View };

export interface PanTransition {
  effect: PanEffect;
  state: PanState;
  suppressClick: boolean;
}

export const IDLE_PAN: PanIdle = { kind: 'idle' };

const PAN_VECTORS: Record<NudgeDirection, Point> = {
  down: { x: 0, y: 1 },
  left: { x: -1, y: 0 },
  right: { x: 1, y: 0 },
  up: { x: 0, y: -1 },
};

/** Pans the view by a pointer drag delta in CSS pixels without changing element coordinates. */
export function panView(view: View, dxCss: number, dyCss: number): View {
  const validDelta = Number.isFinite(dxCss) && Number.isFinite(dyCss);
  if (!validDelta) {
    return view;
  }
  const zoom = clampZoom(view.zoom);
  return {
    origin: {
      x: clampOrigin(view.origin.x - dxCss / zoom),
      y: clampOrigin(view.origin.y - dyCss / zoom),
    },
    zoom,
  };
}

/** Pans the view in one cardinal direction for keyboard navigation. */
export function panByDirection(view: View, direction: NudgeDirection, shift = false): View {
  const stepCss = shift ? PAN_SHIFT_STEP_PX : PAN_STEP_PX;
  const vector = PAN_VECTORS[direction];
  return panView(view, -vector.x * stepCss, -vector.y * stepCss);
}

/** Pure pointer-pan reducer over plain pointer events. */
export function reducePan(state: PanState, event: PanEvent): PanTransition {
  const unchanged: PanTransition = { effect: { kind: 'none' }, state, suppressClick: false };

  if (event.kind === 'down') {
    if (state.kind !== 'idle') {
      return unchanged;
    }
    const nextState: PanActive = {
      current: event.view,
      kind: 'panning',
      pointerId: event.pointerId,
      startClient: event.client,
      startView: event.view,
    };
    return { effect: { kind: 'none' }, state: nextState, suppressClick: false };
  }

  if (event.kind === 'cancel') {
    if (state.kind === 'idle') {
      return unchanged;
    }
    const wrongPointer = event.pointerId !== undefined && state.pointerId !== event.pointerId;
    if (wrongPointer) {
      return unchanged;
    }
    const effect: PanEffect = sameView(state.current, state.startView)
      ? { kind: 'none' }
      : { kind: 'view', view: state.startView };
    return { effect, state: IDLE_PAN, suppressClick: true };
  }

  const inactive = state.kind === 'idle' || state.pointerId !== event.pointerId;
  if (inactive) {
    return unchanged;
  }

  if (event.kind === 'move') {
    const next = panView(state.startView, event.client.x - state.startClient.x, event.client.y - state.startClient.y);
    if (sameView(next, state.current)) {
      return unchanged;
    }
    return {
      effect: { kind: 'view', view: next },
      state: { ...state, current: next },
      suppressClick: false,
    };
  }

  const final = panView(state.startView, event.client.x - state.startClient.x, event.client.y - state.startClient.y);
  const effect: PanEffect = sameView(final, state.current) ? { kind: 'none' } : { kind: 'view', view: final };
  return { effect, state: IDLE_PAN, suppressClick: true };
}

/** Frames every finite element inside the viewport with a CSS pixel margin, or restores identity when empty. */
export function fitElementsView(
  elements: readonly RotatableGraphicsRect[],
  bounds: LayerRect,
  marginPx = FIT_MARGIN_PX,
): View {
  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;
  let count = 0;

  for (const element of elements) {
    if (!hasGeometry(element)) {
      continue;
    }
    const rotation = element.rotation ?? 0;
    const box = rotatedBoundingBox(element, Number.isFinite(rotation) ? rotation : 0);

    minX = Math.min(minX, box.x);
    minY = Math.min(minY, box.y);
    maxX = Math.max(maxX, box.x + box.width);
    maxY = Math.max(maxY, box.y + box.height);
    count += 1;
  }

  const validBounds = count > 0 && bounds.width > 0 && bounds.height > 0;
  if (!validBounds) {
    return IDENTITY_VIEW;
  }

  const boxWidth = Math.max(1, maxX - minX);
  const boxHeight = Math.max(1, maxY - minY);
  const margin = Math.max(0, marginPx);
  const availableWidth = Math.max(1, bounds.width - 2 * margin);
  const availableHeight = Math.max(1, bounds.height - 2 * margin);
  const zoom = clampZoom(Math.min(availableWidth / boxWidth, availableHeight / boxHeight));
  const centerX = (minX + maxX) / 2;
  const centerY = (minY + maxY) / 2;
  return {
    origin: {
      x: clampOrigin(centerX - bounds.width / (2 * zoom)),
      y: clampOrigin(centerY - bounds.height / (2 * zoom)),
    },
    zoom,
  };
}

/** Matches Shift+1 or Ctrl/Cmd+1 for fitting the drawing into view. */
export function fitShortcutOf(input: ShortcutKeyInput): boolean {
  if (input.isComposing || input.altKey) {
    return false;
  }
  const hasPrimaryModifier = input.ctrlKey || input.metaKey;
  const isCtrlOne = hasPrimaryModifier && !input.shiftKey && input.key === '1';
  const isShiftOneKey = input.key === '!' || input.key === '1';
  const isShiftOne = !hasPrimaryModifier && input.shiftKey && isShiftOneKey;
  return isCtrlOne || isShiftOne;
}
