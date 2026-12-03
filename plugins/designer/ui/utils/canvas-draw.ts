import type { LayerRect } from '@mannie/plugin-sdk/surface';

import { DOCUMENT_LIMIT, sameGeometry } from './canvas-geometry.js';
import type { ShortcutKeyInput } from './canvas-history.js';
import { documentPoint, IDENTITY_VIEW, type Point, type View } from './canvas-selection.js';

/** Minimum pointer movement in CSS pixels before a rectangle draw begins. */
export const DRAW_THRESHOLD_CSS = 3;
/** Smallest valid width or height of a drawn rectangle in document units. */
export const MIN_DRAW_SIZE = 1;

export type CanvasTool = 'rectangle' | 'select';

export interface DrawIdle {
  kind: 'idle';
}

export interface DrawPending {
  bounds: LayerRect;
  kind: 'pending';
  pointerId: number;
  shift: boolean;
  startClient: Point;
  startDoc: Point;
  view: View;
}

export interface DrawActive {
  bounds: LayerRect;
  current: LayerRect;
  kind: 'drawing';
  lastClient: Point;
  pointerId: number;
  shift: boolean;
  startClient: Point;
  startDoc: Point;
  view: View;
}

export type DrawState = DrawActive | DrawIdle | DrawPending;

export type DrawEvent =
  | { bounds: LayerRect; client: Point; kind: 'down'; pointerId: number; shift?: boolean; view?: View }
  | { client: Point; kind: 'move'; pointerId: number; shift?: boolean }
  | { client: Point; kind: 'up'; pointerId: number; shift?: boolean }
  | { kind: 'cancel'; pointerId?: number }
  | { kind: 'modifiers'; shift: boolean };

export type DrawEffect =
  { kind: 'clear' } | { kind: 'commit'; rect: LayerRect } | { kind: 'none' } | { kind: 'preview'; rect: LayerRect };

export interface DrawTransition {
  effect: DrawEffect;
  state: DrawState;
  suppressClick: boolean;
}

export const IDLE_DRAW: DrawIdle = { kind: 'idle' };

function normalizeZero(value: number): number {
  return value === 0 ? 0 : value;
}

function clampCoord(value: number): number {
  if (!Number.isFinite(value)) {
    return 0;
  }
  return normalizeZero(Math.min(Math.max(value, -DOCUMENT_LIMIT), DOCUMENT_LIMIT));
}

/** Normalizes any pair of start/end document points into a valid bounded rectangle. */
export function drawnRectangle(startDoc: Point, endDoc: Point, shift = false): LayerRect {
  const startX = clampCoord(startDoc.x);
  const startY = clampCoord(startDoc.y);
  let targetX = clampCoord(endDoc.x);
  let targetY = clampCoord(endDoc.y);

  if (shift) {
    const dx = targetX - startX;
    const dy = targetY - startY;
    const side = Math.max(Math.abs(dx), Math.abs(dy), MIN_DRAW_SIZE);
    const signX = dx < 0 ? -1 : 1;
    const signY = dy < 0 ? -1 : 1;
    const maxSideX = signX < 0 ? startX + DOCUMENT_LIMIT : DOCUMENT_LIMIT - startX;
    const maxSideY = signY < 0 ? startY + DOCUMENT_LIMIT : DOCUMENT_LIMIT - startY;
    const boundedSide = Math.max(MIN_DRAW_SIZE, Math.min(side, maxSideX, maxSideY));
    targetX = clampCoord(startX + signX * boundedSide);
    targetY = clampCoord(startY + signY * boundedSide);
  }

  let left = Math.min(startX, targetX);
  let right = Math.max(startX, targetX);
  let top = Math.min(startY, targetY);
  let bottom = Math.max(startY, targetY);

  if (right - left < MIN_DRAW_SIZE) {
    if (left + MIN_DRAW_SIZE <= DOCUMENT_LIMIT) {
      right = left + MIN_DRAW_SIZE;
    } else {
      left = right - MIN_DRAW_SIZE;
    }
  }
  if (bottom - top < MIN_DRAW_SIZE) {
    if (top + MIN_DRAW_SIZE <= DOCUMENT_LIMIT) {
      bottom = top + MIN_DRAW_SIZE;
    } else {
      top = bottom - MIN_DRAW_SIZE;
    }
  }

  return {
    height: normalizeZero(bottom - top),
    width: normalizeZero(right - left),
    x: normalizeZero(left),
    y: normalizeZero(top),
  };
}

function rectForClient(state: DrawActive | DrawPending, client: Point, shift: boolean): LayerRect {
  const endDoc = documentPoint(client, state.bounds, state.view);
  return drawnRectangle(state.startDoc, endDoc, shift);
}

/** Pure reducer for dragging a new rectangle with the rectangle tool. */
export function reduceDrawRectangle(state: DrawState, event: DrawEvent): DrawTransition {
  const unchanged: DrawTransition = { effect: { kind: 'none' }, state, suppressClick: false };

  if (event.kind === 'down') {
    if (state.kind !== 'idle') {
      return unchanged;
    }
    const view = event.view ?? IDENTITY_VIEW;
    const startDoc = documentPoint(event.client, event.bounds, view);
    const nextState: DrawPending = {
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
    const effect: DrawEffect = state.kind === 'drawing' ? { kind: 'clear' } : { kind: 'none' };
    return { effect, state: IDLE_DRAW, suppressClick: true };
  }

  if (event.kind === 'modifiers') {
    if (state.kind === 'idle') {
      return unchanged;
    }
    if (state.kind === 'pending') {
      return { effect: { kind: 'none' }, state: { ...state, shift: event.shift }, suppressClick: false };
    }
    const nextRect = rectForClient(state, state.lastClient, event.shift);
    if (sameGeometry(nextRect, state.current)) {
      return { effect: { kind: 'none' }, state: { ...state, shift: event.shift }, suppressClick: false };
    }
    return {
      effect: { kind: 'preview', rect: nextRect },
      state: { ...state, current: nextRect, shift: event.shift },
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
      if (distance < DRAW_THRESHOLD_CSS) {
        return { effect: { kind: 'none' }, state: { ...state, shift }, suppressClick: false };
      }
      const rect = rectForClient(state, event.client, shift);
      const active: DrawActive = {
        bounds: state.bounds,
        current: rect,
        kind: 'drawing',
        lastClient: event.client,
        pointerId: state.pointerId,
        shift,
        startClient: state.startClient,
        startDoc: state.startDoc,
        view: state.view,
      };
      return { effect: { kind: 'preview', rect }, state: active, suppressClick: false };
    }

    const nextRect = rectForClient(state, event.client, shift);
    if (sameGeometry(nextRect, state.current)) {
      return { effect: { kind: 'none' }, state: { ...state, lastClient: event.client, shift }, suppressClick: false };
    }
    return {
      effect: { kind: 'preview', rect: nextRect },
      state: { ...state, current: nextRect, lastClient: event.client, shift },
      suppressClick: false,
    };
  }

  if (state.kind === 'pending') {
    return { effect: { kind: 'none' }, state: IDLE_DRAW, suppressClick: true };
  }

  const finalRect = rectForClient(state, event.client, shift);
  return { effect: { kind: 'commit', rect: finalRect }, state: IDLE_DRAW, suppressClick: true };
}

/** Matches bare V (select tool) and bare R (rectangle tool) shortcuts. */
export function toolShortcutOf(input: ShortcutKeyInput): CanvasTool | null {
  const hasModifier = input.ctrlKey || input.metaKey || input.altKey || input.shiftKey;
  if (input.isComposing || hasModifier) {
    return null;
  }
  const lower = input.key.toLowerCase();
  if (lower === 'v') {
    return 'select';
  }
  if (lower === 'r') {
    return 'rectangle';
  }
  return null;
}
