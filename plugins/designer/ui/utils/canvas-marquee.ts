import type { LayerRect } from '@mannie/plugin-sdk/surface';

import type { DocumentElement } from '../generated/bindings.js';

import { DOCUMENT_LIMIT, sameGeometry } from './canvas-geometry.js';
import {
  documentPoint,
  hasGeometry,
  IDENTITY_VIEW,
  type Point,
  rectCenter,
  type RotatableGraphicsRect,
  rotatePoint,
  type View,
} from './canvas-selection.js';

/** Minimum pointer movement in CSS pixels before a marquee selection begins. */
export const MARQUEE_THRESHOLD_CSS = 3;

export interface MarqueeIdle {
  kind: 'idle';
}

export interface MarqueePending {
  baseSelection: readonly string[];
  bounds: LayerRect;
  kind: 'pending';
  pointerId: number;
  shift: boolean;
  startClient: Point;
  startDoc: Point;
  view: View;
}

export interface MarqueeActive {
  baseSelection: readonly string[];
  bounds: LayerRect;
  current: LayerRect;
  hitRect: LayerRect;
  kind: 'marqueeing';
  lastClient: Point;
  pointerId: number;
  shift: boolean;
  startClient: Point;
  startDoc: Point;
  view: View;
}

export type MarqueeState = MarqueeActive | MarqueeIdle | MarqueePending;

export type MarqueeEvent =
  | {
      baseSelection: readonly string[];
      bounds: LayerRect;
      client: Point;
      kind: 'down';
      pointerId: number;
      shift?: boolean;
      view?: View;
    }
  | { client: Point; kind: 'move'; pointerId: number; shift?: boolean }
  | { client: Point; kind: 'up'; pointerId: number; shift?: boolean }
  | { kind: 'cancel'; pointerId?: number }
  | { kind: 'modifiers'; shift: boolean };

export type MarqueeEffect =
  | { baseSelection: readonly string[]; kind: 'cancel' }
  | { hitRect: LayerRect; kind: 'commit'; shift: boolean }
  | { hitRect: LayerRect; kind: 'preview'; overlayRect: LayerRect; shift: boolean }
  | { kind: 'none' };

export interface MarqueeTransition {
  effect: MarqueeEffect;
  state: MarqueeState;
  suppressClick: boolean;
}

export const IDLE_MARQUEE: MarqueeIdle = { kind: 'idle' };

function normalizeZero(value: number): number {
  return value === 0 ? 0 : value;
}

function clampCoord(value: number): number {
  if (!Number.isFinite(value)) {
    return 0;
  }
  return normalizeZero(Math.min(Math.max(value, -DOCUMENT_LIMIT), DOCUMENT_LIMIT));
}

function rangesOverlap(minA: number, maxA: number, minB: number, maxB: number): boolean {
  const startsBeforeEnd = minA <= maxB;
  const endsAfterStart = maxA >= minB;
  return startsBeforeEnd && endsAfterStart;
}

/** Exact SAT intersection between an axis-aligned document marquee and a possibly rotated rectangle. */
export function rectIntersectsRotatedElement(marquee: LayerRect, element: RotatableGraphicsRect): boolean {
  if (!hasGeometry(element)) {
    return false;
  }
  const mx0 = marquee.x;
  const my0 = marquee.y;
  const mx1 = marquee.x + marquee.width;
  const my1 = marquee.y + marquee.height;
  const ex0 = element.x;
  const ey0 = element.y;
  const ex1 = element.x + element.width;
  const ey1 = element.y + element.height;

  const rotation = element.rotation ?? 0;
  const hasRotation = Number.isFinite(rotation) && rotation !== 0;
  if (!hasRotation) {
    return rangesOverlap(mx0, mx1, ex0, ex1) && rangesOverlap(my0, my1, ey0, ey1);
  }

  const center = rectCenter(element);
  const rotatedCorners = [
    rotatePoint({ x: ex0, y: ey0 }, center, rotation),
    rotatePoint({ x: ex1, y: ey0 }, center, rotation),
    rotatePoint({ x: ex1, y: ey1 }, center, rotation),
    rotatePoint({ x: ex0, y: ey1 }, center, rotation),
  ];

  // Separating axes 1 and 2: world X and Y (marquee normals).
  let rMinX = Number.POSITIVE_INFINITY;
  let rMinY = Number.POSITIVE_INFINITY;
  let rMaxX = Number.NEGATIVE_INFINITY;
  let rMaxY = Number.NEGATIVE_INFINITY;
  for (const corner of rotatedCorners) {
    rMinX = Math.min(rMinX, corner.x);
    rMinY = Math.min(rMinY, corner.y);
    rMaxX = Math.max(rMaxX, corner.x);
    rMaxY = Math.max(rMaxY, corner.y);
  }
  if (!rangesOverlap(mx0, mx1, rMinX, rMaxX) || !rangesOverlap(my0, my1, rMinY, rMaxY)) {
    return false;
  }

  // Separating axes 3 and 4: element local X and Y axes.
  const localMarqueeCorners = [
    rotatePoint({ x: mx0, y: my0 }, center, -rotation),
    rotatePoint({ x: mx1, y: my0 }, center, -rotation),
    rotatePoint({ x: mx1, y: my1 }, center, -rotation),
    rotatePoint({ x: mx0, y: my1 }, center, -rotation),
  ];
  let mMinX = Number.POSITIVE_INFINITY;
  let mMinY = Number.POSITIVE_INFINITY;
  let mMaxX = Number.NEGATIVE_INFINITY;
  let mMaxY = Number.NEGATIVE_INFINITY;
  for (const corner of localMarqueeCorners) {
    mMinX = Math.min(mMinX, corner.x);
    mMinY = Math.min(mMinY, corner.y);
    mMaxX = Math.max(mMaxX, corner.x);
    mMaxY = Math.max(mMaxY, corner.y);
  }
  return rangesOverlap(mMinX, mMaxX, ex0, ex1) && rangesOverlap(mMinY, mMaxY, ey0, ey1);
}

/** Computes the selection IDs touched by a marquee, adding to baseSelection when additive is true. */
export function marqueeSelectedIds(
  marquee: LayerRect,
  elements: readonly DocumentElement[],
  baseSelection: readonly string[],
  additive: boolean,
): string[] {
  const touched: string[] = [];
  for (const element of elements) {
    if (rectIntersectsRotatedElement(marquee, element)) {
      touched.push(element.id);
    }
  }
  if (!additive) {
    return touched;
  }
  const next = [...baseSelection];
  for (const id of touched) {
    if (!next.includes(id)) {
      next.push(id);
    }
  }
  return next;
}

interface MarqueeRects {
  hitRect: LayerRect;
  overlayRect: LayerRect;
}

/** Computes exact hit bounds and a positive-size visual overlay rectangle in document space. */
export function marqueeRects(startDoc: Point, endDoc: Point, view: View = IDENTITY_VIEW): MarqueeRects {
  const startX = clampCoord(startDoc.x);
  const startY = clampCoord(startDoc.y);
  const endX = clampCoord(endDoc.x);
  const endY = clampCoord(endDoc.y);

  const left = Math.min(startX, endX);
  const right = Math.max(startX, endX);
  const top = Math.min(startY, endY);
  const bottom = Math.max(startY, endY);

  const hitRect: LayerRect = {
    height: normalizeZero(bottom - top),
    width: normalizeZero(right - left),
    x: normalizeZero(left),
    y: normalizeZero(top),
  };

  const minSpan = Math.min(1, 1 / Math.max(view.zoom, 0.25));
  let overlayLeft = left;
  let overlayRight = right;
  let overlayTop = top;
  let overlayBottom = bottom;

  if (overlayRight - overlayLeft < minSpan) {
    if (overlayLeft + minSpan <= DOCUMENT_LIMIT) {
      overlayRight = overlayLeft + minSpan;
    } else {
      overlayLeft = overlayRight - minSpan;
    }
  }
  if (overlayBottom - overlayTop < minSpan) {
    if (overlayTop + minSpan <= DOCUMENT_LIMIT) {
      overlayBottom = overlayTop + minSpan;
    } else {
      overlayTop = overlayBottom - minSpan;
    }
  }

  const overlayRect: LayerRect = {
    height: normalizeZero(overlayBottom - overlayTop),
    width: normalizeZero(overlayRight - overlayLeft),
    x: normalizeZero(overlayLeft),
    y: normalizeZero(overlayTop),
  };

  return { hitRect, overlayRect };
}

function rectsForClient(state: MarqueeActive | MarqueePending, client: Point): MarqueeRects {
  const endDoc = documentPoint(client, state.bounds, state.view);
  return marqueeRects(state.startDoc, endDoc, state.view);
}

/** Pure reducer for empty-canvas marquee selection with a 3 CSS pixel threshold and live Shift toggling. */
export function reduceMarquee(state: MarqueeState, event: MarqueeEvent): MarqueeTransition {
  const unchanged: MarqueeTransition = { effect: { kind: 'none' }, state, suppressClick: false };

  if (event.kind === 'down') {
    if (state.kind !== 'idle') {
      return unchanged;
    }
    const view = event.view ?? IDENTITY_VIEW;
    const startDoc = documentPoint(event.client, event.bounds, view);
    const nextState: MarqueePending = {
      baseSelection: [...event.baseSelection],
      bounds: event.bounds,
      kind: 'pending',
      pointerId: event.pointerId,
      shift: event.shift === true,
      startClient: event.client,
      startDoc: { x: clampCoord(startDoc.x), y: clampCoord(startDoc.y) },
      view,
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
    const effect: MarqueeEffect =
      state.kind === 'marqueeing' ? { baseSelection: state.baseSelection, kind: 'cancel' } : { kind: 'none' };
    return { effect, state: IDLE_MARQUEE, suppressClick: true };
  }

  if (event.kind === 'modifiers') {
    if (state.kind === 'idle') {
      return unchanged;
    }
    if (state.kind === 'pending') {
      return { effect: { kind: 'none' }, state: { ...state, shift: event.shift }, suppressClick: false };
    }
    if (state.shift === event.shift) {
      return unchanged;
    }
    return {
      effect: {
        hitRect: state.hitRect,
        kind: 'preview',
        overlayRect: state.current,
        shift: event.shift,
      },
      state: { ...state, shift: event.shift },
      suppressClick: false,
    };
  }

  const inactive = state.kind === 'idle' || state.pointerId !== event.pointerId;
  if (inactive) {
    return unchanged;
  }

  const shift = event.shift ?? state.shift;

  if (event.kind === 'move') {
    if (state.kind === 'pending') {
      const distance = Math.hypot(event.client.x - state.startClient.x, event.client.y - state.startClient.y);
      if (distance < MARQUEE_THRESHOLD_CSS) {
        return { effect: { kind: 'none' }, state: { ...state, shift }, suppressClick: false };
      }
      const { hitRect, overlayRect } = rectsForClient(state, event.client);
      const active: MarqueeActive = {
        baseSelection: state.baseSelection,
        bounds: state.bounds,
        current: overlayRect,
        hitRect,
        kind: 'marqueeing',
        lastClient: event.client,
        pointerId: state.pointerId,
        shift,
        startClient: state.startClient,
        startDoc: state.startDoc,
        view: state.view,
      };
      return {
        effect: { hitRect, kind: 'preview', overlayRect, shift },
        state: active,
        suppressClick: false,
      };
    }

    const { hitRect, overlayRect } = rectsForClient(state, event.client);
    const sameOverlay = sameGeometry(overlayRect, state.current);
    const sameHit = sameGeometry(hitRect, state.hitRect);
    const sameShift = shift === state.shift;
    if (sameOverlay && sameHit && sameShift) {
      return { effect: { kind: 'none' }, state: { ...state, lastClient: event.client }, suppressClick: false };
    }
    return {
      effect: { hitRect, kind: 'preview', overlayRect, shift },
      state: { ...state, current: overlayRect, hitRect, lastClient: event.client, shift },
      suppressClick: false,
    };
  }

  if (state.kind === 'pending') {
    return { effect: { kind: 'none' }, state: IDLE_MARQUEE, suppressClick: false };
  }

  const { hitRect } = rectsForClient(state, event.client);
  return {
    effect: { hitRect, kind: 'commit', shift },
    state: IDLE_MARQUEE,
    suppressClick: true,
  };
}
