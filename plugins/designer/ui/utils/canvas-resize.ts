import type { LayerRect } from '@mannie/plugin-sdk/surface';

import type { GraphicsRect } from '../generated/bindings.js';

import { DOCUMENT_LIMIT, sameGeometry } from './canvas-geometry.js';
import {
  clientPoint,
  containsPoint,
  hasGeometry,
  hitsElement,
  IDENTITY_VIEW,
  type Point,
  rectCenter,
  type RotatableGraphicsRect,
  rotatePoint,
  rotateVector,
  type View,
} from './canvas-selection.js';

/** Visual size of each corner handle square, in CSS pixels (matches the Rust scene). */
export const HANDLE_SIZE_PX = 8;
/** Half-width of each corner handle's hit box, in CSS pixels. */
export const CORNER_HANDLE_HIT_HALF_PX = 6;
/** Half-thickness of each edge handle's hit strip, in CSS pixels. */
export const EDGE_HANDLE_HIT_HALF_PX = 4;
/** Drag tolerance in CSS pixels before a handle press begins resizing. */
export const RESIZE_THRESHOLD_PX = 3;
/** Minimum width and height in document units (Designer ADR-0002). */
export const MIN_ELEMENT_SIZE = 1;

export type CornerHandle = 'ne' | 'nw' | 'se' | 'sw';
export type EdgeHandle = 'e' | 'n' | 's' | 'w';
export type ResizeHandle = CornerHandle | EdgeHandle;
export type ResizeCursor = 'default' | 'ew-resize' | 'grab' | 'grabbing' | 'nesw-resize' | 'ns-resize' | 'nwse-resize';

export interface ResizeModifiers {
  alt: boolean;
  shift: boolean;
}

export interface ResizeIdle {
  kind: 'idle';
}

export interface ResizePending {
  handle: ResizeHandle;
  kind: 'pending';
  modifiers: ResizeModifiers;
  pointerId: number;
  rotation: number;
  startClient: Point;
  startRect: LayerRect;
  view: View;
}

export interface ResizeActive {
  current: LayerRect;
  handle: ResizeHandle;
  kind: 'resizing';
  lastClient: Point;
  modifiers: ResizeModifiers;
  pointerId: number;
  rotation: number;
  startClient: Point;
  startRect: LayerRect;
  view: View;
}

export type ResizeState = ResizeActive | ResizeIdle | ResizePending;

export type ResizeEvent =
  | { alt: boolean; kind: 'modifiers'; shift: boolean }
  | {
      alt?: boolean;
      client: Point;
      handle: ResizeHandle;
      kind: 'down';
      pointerId: number;
      rect: LayerRect;
      rotation?: number;
      shift?: boolean;
      view?: View;
    }
  | { alt?: boolean; client: Point; kind: 'move'; pointerId: number; shift?: boolean }
  | { alt?: boolean; client: Point; kind: 'up'; pointerId: number; shift?: boolean }
  | { kind: 'cancel'; pointerId?: number };

export type ResizeEffect =
  { kind: 'commit'; rect: LayerRect } | { kind: 'none' } | { kind: 'preview'; rect: LayerRect } | { kind: 'restore' };

export interface ResizeTransition {
  effect: ResizeEffect;
  state: ResizeState;
  suppressClick: boolean;
}

export type CanvasHitTarget =
  { handle: ResizeHandle; kind: 'handle' } | { index: number; kind: 'element' } | { kind: 'none' };

interface AxisSpan {
  origin: number;
  size: number;
}

interface Dimensions {
  height: number;
  width: number;
}

interface CornerCandidate {
  handle: CornerHandle;
  point: Point;
}

interface EdgeCandidate {
  distance: number;
  handle: EdgeHandle;
}

export const IDLE_RESIZE: ResizeIdle = { kind: 'idle' };
export const NO_MODIFIERS: ResizeModifiers = { alt: false, shift: false };

const HANDLE_SIGNS: Record<ResizeHandle, Point> = {
  e: { x: 1, y: 0 },
  n: { x: 0, y: -1 },
  ne: { x: 1, y: -1 },
  nw: { x: -1, y: -1 },
  s: { x: 0, y: 1 },
  se: { x: 1, y: 1 },
  sw: { x: -1, y: 1 },
  w: { x: -1, y: 0 },
};

function normalizeZero(value: number): number {
  return value === 0 ? 0 : value;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}

function isValidGeometry(rect: LayerRect): boolean {
  const { height, width, x, y } = rect;
  const finite = [x, y, width, height].every(Number.isFinite);
  if (!finite) {
    return false;
  }
  const sizeAllowed = width >= MIN_ELEMENT_SIZE && height >= MIN_ELEMENT_SIZE;
  const originAllowed = x >= -DOCUMENT_LIMIT && y >= -DOCUMENT_LIMIT;
  const farCornerAllowed = x + width <= DOCUMENT_LIMIT && y + height <= DOCUMENT_LIMIT;
  return sizeAllowed && originAllowed && farCornerAllowed;
}

const HANDLE_BASE_ANGLE: Record<ResizeHandle, number> = {
  e: 0,
  n: 90,
  ne: 135,
  nw: 45,
  s: 90,
  se: 45,
  sw: 135,
  w: 0,
};

const ANGLE_CURSORS: readonly ResizeCursor[] = ['ew-resize', 'nwse-resize', 'ns-resize', 'nesw-resize'];

export function handleCursor(handle: ResizeHandle | null, rotation = 0): ResizeCursor {
  if (handle === null) {
    return 'default';
  }
  const base = HANDLE_BASE_ANGLE[handle];
  const combined = (((base + (Number.isFinite(rotation) ? rotation : 0)) % 180) + 180) % 180;
  const bucket = Math.round(combined / 45) % 4;
  return ANGLE_CURSORS[bucket] ?? 'default';
}

function hitCornerHandle(client: Point, topLeft: Point, bottomRight: Point): CornerHandle | null {
  const corners: readonly CornerCandidate[] = [
    { handle: 'nw', point: { x: topLeft.x, y: topLeft.y } },
    { handle: 'ne', point: { x: bottomRight.x, y: topLeft.y } },
    { handle: 'se', point: { x: bottomRight.x, y: bottomRight.y } },
    { handle: 'sw', point: { x: topLeft.x, y: bottomRight.y } },
  ];

  let bestHandle: CornerHandle | null = null;
  let bestDistanceSq = Number.POSITIVE_INFINITY;

  for (const corner of corners) {
    const dx = Math.abs(client.x - corner.point.x);
    const dy = Math.abs(client.y - corner.point.y);
    const withinX = dx <= CORNER_HANDLE_HIT_HALF_PX;
    const withinY = dy <= CORNER_HANDLE_HIT_HALF_PX;
    if (withinX && withinY) {
      const distanceSq = dx * dx + dy * dy;
      if (distanceSq < bestDistanceSq) {
        bestDistanceSq = distanceSq;
        bestHandle = corner.handle;
      }
    }
  }

  return bestHandle;
}

function hitEdgeHandle(client: Point, topLeft: Point, bottomRight: Point): EdgeHandle | null {
  const candidates: EdgeCandidate[] = [];
  const withinX = client.x >= topLeft.x && client.x <= bottomRight.x;
  const withinY = client.y >= topLeft.y && client.y <= bottomRight.y;

  if (withinX) {
    const topDistance = Math.abs(client.y - topLeft.y);
    if (topDistance <= EDGE_HANDLE_HIT_HALF_PX) {
      candidates.push({ distance: topDistance, handle: 'n' });
    }
    const bottomDistance = Math.abs(client.y - bottomRight.y);
    if (bottomDistance <= EDGE_HANDLE_HIT_HALF_PX) {
      candidates.push({ distance: bottomDistance, handle: 's' });
    }
  }

  if (withinY) {
    const leftDistance = Math.abs(client.x - topLeft.x);
    if (leftDistance <= EDGE_HANDLE_HIT_HALF_PX) {
      candidates.push({ distance: leftDistance, handle: 'w' });
    }
    const rightDistance = Math.abs(client.x - bottomRight.x);
    if (rightDistance <= EDGE_HANDLE_HIT_HALF_PX) {
      candidates.push({ distance: rightDistance, handle: 'e' });
    }
  }

  let best: EdgeCandidate | null = null;
  for (const candidate of candidates) {
    const closer = best === null || candidate.distance < best.distance;
    if (closer) {
      best = candidate;
    }
  }
  return best?.handle ?? null;
}

/** Hit-tests the four corner handles first, then the four edge handles, using CSS-pixel tolerances. */
export function hitResizeHandle(
  client: Point,
  bounds: LayerRect,
  element: RotatableGraphicsRect,
  clip: GraphicsRect,
  view: View = IDENTITY_VIEW,
): ResizeHandle | null {
  if (!hasGeometry(element) || !hasGeometry(clip) || !containsPoint(clip, client)) {
    return null;
  }

  const topLeft = clientPoint({ x: element.x, y: element.y }, bounds, view);
  const bottomRight = clientPoint({ x: element.x + element.width, y: element.y + element.height }, bounds, view);
  const rotation = element.rotation ?? 0;
  const hasRotation = Number.isFinite(rotation) && rotation !== 0;
  const centerClient = clientPoint(rectCenter(element), bounds, view);
  const localClient = hasRotation ? rotatePoint(client, centerClient, -rotation) : client;
  const corner = hitCornerHandle(localClient, topLeft, bottomRight);
  if (corner !== null) {
    return corner;
  }

  return hitEdgeHandle(localClient, topLeft, bottomRight);
}

/** Resolves pointer hits with selected handles taking priority over every element body. */
export function hitCanvasTarget(
  client: Point,
  bounds: LayerRect,
  clip: GraphicsRect,
  elements: readonly RotatableGraphicsRect[],
  selectedElement: RotatableGraphicsRect | null,
  view: View = IDENTITY_VIEW,
): CanvasHitTarget {
  if (!hasGeometry(clip) || !containsPoint(clip, client)) {
    return { kind: 'none' };
  }

  if (selectedElement !== null) {
    const handle = hitResizeHandle(client, bounds, selectedElement, clip, view);
    if (handle !== null) {
      return { handle, kind: 'handle' };
    }
  }

  for (let index = elements.length - 1; index >= 0; index -= 1) {
    const element = elements[index];
    if (hitsElement(client, bounds, element, clip, view)) {
      return { index, kind: 'element' };
    }
  }

  return { kind: 'none' };
}

function resizeAxis(origin: number, size: number, sign: number, delta: number, centered: boolean): AxisSpan {
  if (sign === 0) {
    return { origin, size };
  }

  if (centered) {
    const center = origin + size / 2;
    const maxSize = 2 * Math.min(center + DOCUMENT_LIMIT, DOCUMENT_LIMIT - center);
    let nextSize = clamp(size + 2 * sign * delta, MIN_ELEMENT_SIZE, maxSize);
    let nextOrigin = center - nextSize / 2;
    const underMin = nextOrigin < -DOCUMENT_LIMIT;
    const overMax = nextOrigin + nextSize > DOCUMENT_LIMIT;
    if (underMin || overMax) {
      nextSize = Math.max(MIN_ELEMENT_SIZE, nextSize - Number.EPSILON * DOCUMENT_LIMIT * 2);
      nextOrigin = center - nextSize / 2;
    }
    return { origin: normalizeZero(nextOrigin), size: nextSize };
  }

  if (sign > 0) {
    const maxSize = DOCUMENT_LIMIT - origin;
    let nextSize = clamp(size + delta, MIN_ELEMENT_SIZE, maxSize);
    if (origin + nextSize > DOCUMENT_LIMIT) {
      nextSize = Math.max(MIN_ELEMENT_SIZE, nextSize - Number.EPSILON * DOCUMENT_LIMIT);
    }
    return { origin: normalizeZero(origin), size: nextSize };
  }

  const anchor = origin + size;
  const maxSize = anchor + DOCUMENT_LIMIT;
  let nextSize = clamp(size - delta, MIN_ELEMENT_SIZE, maxSize);
  let nextOrigin = anchor - nextSize;
  if (nextOrigin < -DOCUMENT_LIMIT) {
    nextOrigin = -DOCUMENT_LIMIT;
    nextSize = Math.max(MIN_ELEMENT_SIZE, anchor - nextOrigin);
  }
  if (nextOrigin + nextSize > DOCUMENT_LIMIT) {
    nextSize = Math.max(MIN_ELEMENT_SIZE, DOCUMENT_LIMIT - nextOrigin);
    if (nextOrigin + nextSize > DOCUMENT_LIMIT) {
      nextSize = Math.max(MIN_ELEMENT_SIZE, nextSize - Number.EPSILON * DOCUMENT_LIMIT);
    }
  }
  return { origin: normalizeZero(nextOrigin), size: nextSize };
}

function minConstrainedDimensions(start: LayerRect): Dimensions {
  if (start.width <= start.height) {
    return {
      height: Math.max(MIN_ELEMENT_SIZE, (MIN_ELEMENT_SIZE * start.height) / start.width),
      width: MIN_ELEMENT_SIZE,
    };
  }
  return {
    height: MIN_ELEMENT_SIZE,
    width: Math.max(MIN_ELEMENT_SIZE, (MIN_ELEMENT_SIZE * start.width) / start.height),
  };
}

function resizeConstrained(
  start: LayerRect,
  sx: number,
  sy: number,
  dx: number,
  dy: number,
  centered: boolean,
): LayerRect {
  const left0 = start.x;
  const right0 = start.x + start.width;
  const top0 = start.y;
  const bottom0 = start.y + start.height;
  const cx0 = start.x + start.width / 2;
  const cy0 = start.y + start.height / 2;
  const centerX = centered || sx === 0;
  const centerY = centered || sy === 0;

  let maxW: number;
  if (centerX) {
    maxW = 2 * Math.min(cx0 + DOCUMENT_LIMIT, DOCUMENT_LIMIT - cx0);
  } else if (sx > 0) {
    maxW = DOCUMENT_LIMIT - left0;
  } else {
    maxW = right0 + DOCUMENT_LIMIT;
  }

  let maxH: number;
  if (centerY) {
    maxH = 2 * Math.min(cy0 + DOCUMENT_LIMIT, DOCUMENT_LIMIT - cy0);
  } else if (sy > 0) {
    maxH = DOCUMENT_LIMIT - top0;
  } else {
    maxH = bottom0 + DOCUMENT_LIMIT;
  }

  const minScale = Math.max(MIN_ELEMENT_SIZE / start.width, MIN_ELEMENT_SIZE / start.height);
  const maxScale = Math.min(maxW / start.width, maxH / start.height);
  const multiplier = centered ? 2 : 1;

  let rawScale: number;
  const dragsX = sx !== 0;
  const dragsY = sy !== 0;
  if (dragsX && dragsY) {
    const scaleX = (start.width + multiplier * sx * dx) / start.width;
    const scaleY = (start.height + multiplier * sy * dy) / start.height;

    rawScale = Math.max(scaleX, scaleY);
  } else if (dragsX) {
    rawScale = (start.width + multiplier * sx * dx) / start.width;
  } else {
    rawScale = (start.height + multiplier * sy * dy) / start.height;
  }

  const clampedScale = clamp(rawScale, minScale, maxScale);

  function place(width: number, height: number): LayerRect {
    let x: number;
    if (centerX) {
      x = cx0 - width / 2;
    } else if (sx > 0) {
      x = left0;
    } else {
      x = right0 - width;
    }

    let y: number;
    if (centerY) {
      y = cy0 - height / 2;
    } else if (sy > 0) {
      y = top0;
    } else {
      y = bottom0 - height;
    }

    return {
      height,
      width,
      x: normalizeZero(x),
      y: normalizeZero(y),
    };
  }

  let width: number;
  let height: number;
  if (clampedScale <= minScale) {
    ({ height, width } = minConstrainedDimensions(start));
  } else {
    width = clampedScale * start.width;
    height = clampedScale * start.height;
    const tooNarrow = width < MIN_ELEMENT_SIZE;
    const tooShort = height < MIN_ELEMENT_SIZE;
    if (tooNarrow || tooShort) {
      ({ height, width } = minConstrainedDimensions(start));
    }
  }

  function needsClamp(candidate: LayerRect, currentScale: number): boolean {
    const canShrink = currentScale > minScale;
    return !isValidGeometry(candidate) && canShrink;
  }

  let result = place(width, height);
  let safeScale = clampedScale;
  while (needsClamp(result, safeScale)) {
    safeScale = Math.max(minScale, safeScale * (1 - Number.EPSILON * 4));
    if (safeScale <= minScale) {
      const minimum = minConstrainedDimensions(start);

      result = place(minimum.width, minimum.height);
    } else {
      result = place(
        Math.max(MIN_ELEMENT_SIZE, safeScale * start.width),
        Math.max(MIN_ELEMENT_SIZE, safeScale * start.height),
      );
    }
  }

  return isValidGeometry(result) ? result : start;
}

/** Computes the resized rectangle in document units without inverting or leaving document bounds. */
export function resizedRectangle(
  start: LayerRect,
  handle: ResizeHandle,
  dx: number,
  dy: number,
  modifiers: ResizeModifiers = NO_MODIFIERS,
  rotation = 0,
): LayerRect {
  if (!isValidGeometry(start) || !Number.isFinite(dx) || !Number.isFinite(dy)) {
    return start;
  }

  const hasRotation = Number.isFinite(rotation) && rotation !== 0;
  const localDelta = hasRotation ? rotateVector(dx, dy, -rotation) : { x: dx, y: dy };
  const { x: sx, y: sy } = HANDLE_SIGNS[handle];
  let localNext: LayerRect;
  if (modifiers.shift) {
    localNext = resizeConstrained(start, sx, sy, localDelta.x, localDelta.y, modifiers.alt);
  } else {
    const horizontal = resizeAxis(start.x, start.width, sx, localDelta.x, modifiers.alt);
    const vertical = resizeAxis(start.y, start.height, sy, localDelta.y, modifiers.alt);

    localNext = {
      height: vertical.size,
      width: horizontal.size,
      x: horizontal.origin,
      y: vertical.origin,
    };
  }
  if (!hasRotation) {
    return isValidGeometry(localNext) ? localNext : start;
  }

  const oldCenter = rectCenter(start);
  const newLocalCenter = rectCenter(localNext);
  const worldShift = rotateVector(newLocalCenter.x - oldCenter.x, newLocalCenter.y - oldCenter.y, rotation);
  const nextX = clamp(
    oldCenter.x + worldShift.x - localNext.width / 2,
    -DOCUMENT_LIMIT,
    DOCUMENT_LIMIT - localNext.width,
  );
  const nextY = clamp(
    oldCenter.y + worldShift.y - localNext.height / 2,
    -DOCUMENT_LIMIT,
    DOCUMENT_LIMIT - localNext.height,
  );
  const rotatedNext: LayerRect = {
    height: localNext.height,
    width: localNext.width,
    x: normalizeZero(nextX),
    y: normalizeZero(nextY),
  };
  return isValidGeometry(rotatedNext) ? rotatedNext : start;
}

function resizeTarget(state: ResizeActive | ResizePending, client: Point, modifiers: ResizeModifiers): LayerRect {
  const dxDoc = (client.x - state.startClient.x) / state.view.zoom;
  const dyDoc = (client.y - state.startClient.y) / state.view.zoom;
  return resizedRectangle(state.startRect, state.handle, dxDoc, dyDoc, modifiers, state.rotation);
}

/** Pure pointer-resize reducer over plain pointer and modifier events. */
export function reduceResize(state: ResizeState, event: ResizeEvent): ResizeTransition {
  const unchanged: ResizeTransition = { effect: { kind: 'none' }, state, suppressClick: false };

  if (event.kind === 'down') {
    if (state.kind !== 'idle') {
      return unchanged;
    }
    const nextState: ResizePending = {
      handle: event.handle,
      kind: 'pending',
      modifiers: { alt: Boolean(event.alt), shift: Boolean(event.shift) },
      pointerId: event.pointerId,
      rotation: event.rotation ?? 0,
      startClient: event.client,
      startRect: event.rect,
      view: event.view ?? IDENTITY_VIEW,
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
    if (state.kind === 'pending') {
      return { effect: { kind: 'none' }, state: IDLE_RESIZE, suppressClick: true };
    }
    return { effect: { kind: 'restore' }, state: IDLE_RESIZE, suppressClick: true };
  }

  if (event.kind === 'modifiers') {
    if (state.kind === 'idle') {
      return unchanged;
    }
    const nextModifiers: ResizeModifiers = { alt: event.alt, shift: event.shift };
    const sameModifiers = nextModifiers.alt === state.modifiers.alt && nextModifiers.shift === state.modifiers.shift;
    if (sameModifiers) {
      return unchanged;
    }
    if (state.kind === 'pending') {
      return { effect: { kind: 'none' }, state: { ...state, modifiers: nextModifiers }, suppressClick: false };
    }
    const next = resizeTarget(state, state.lastClient, nextModifiers);
    const nextState: ResizeActive = { ...state, current: next, modifiers: nextModifiers };
    const effect: ResizeEffect = sameGeometry(next, state.current) ? { kind: 'none' } : { kind: 'preview', rect: next };
    return { effect, state: nextState, suppressClick: false };
  }

  const inactive = state.kind === 'idle' || state.pointerId !== event.pointerId;
  if (inactive) {
    return unchanged;
  }

  const modifiers: ResizeModifiers = {
    alt: event.alt ?? state.modifiers.alt,
    shift: event.shift ?? state.modifiers.shift,
  };

  if (event.kind === 'move') {
    if (state.kind === 'pending') {
      const distance = Math.hypot(event.client.x - state.startClient.x, event.client.y - state.startClient.y);
      if (distance < RESIZE_THRESHOLD_PX) {
        const sameModifiers = modifiers.alt === state.modifiers.alt && modifiers.shift === state.modifiers.shift;
        if (sameModifiers) {
          return unchanged;
        }
        return { effect: { kind: 'none' }, state: { ...state, modifiers }, suppressClick: false };
      }

      const next = resizeTarget(state, event.client, modifiers);
      const nextState: ResizeActive = {
        current: next,
        handle: state.handle,
        kind: 'resizing',
        lastClient: event.client,
        modifiers,
        pointerId: state.pointerId,
        rotation: state.rotation,
        startClient: state.startClient,
        startRect: state.startRect,
        view: state.view,
      };
      const effect: ResizeEffect = sameGeometry(next, state.startRect)
        ? { kind: 'none' }
        : { kind: 'preview', rect: next };
      return { effect, state: nextState, suppressClick: false };
    }

    const next = resizeTarget(state, event.client, modifiers);
    const nextState: ResizeActive = {
      ...state,
      current: next,
      lastClient: event.client,
      modifiers,
    };
    if (sameGeometry(next, state.current)) {
      return { effect: { kind: 'none' }, state: nextState, suppressClick: false };
    }
    return { effect: { kind: 'preview', rect: next }, state: nextState, suppressClick: false };
  }

  if (state.kind === 'pending') {
    return { effect: { kind: 'none' }, state: IDLE_RESIZE, suppressClick: true };
  }

  const final = resizeTarget(state, event.client, modifiers);
  if (sameGeometry(final, state.startRect)) {
    return { effect: { kind: 'restore' }, state: IDLE_RESIZE, suppressClick: true };
  }
  return { effect: { kind: 'commit', rect: final }, state: IDLE_RESIZE, suppressClick: true };
}
