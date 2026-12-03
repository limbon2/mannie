import type { LayerRect } from '@mannie/plugin-sdk/surface';

import { DOCUMENT_LIMIT, sameGeometry } from './canvas-geometry.js';
import { IDENTITY_VIEW, type Point, type View } from './canvas-selection.js';

/** Drag tolerance in CSS pixels. Movement of 2 CSS pixels along either axis or diagonally moves nothing. */
export const MOVE_THRESHOLD_PX = 3;
export const NUDGE_STEP = 1;
export const NUDGE_SHIFT_STEP = 10;

export type NudgeDirection = 'down' | 'left' | 'right' | 'up';

export interface DragIdle {
  kind: 'idle';
}

export interface DragPending {
  kind: 'pending';
  pointerId: number;
  startClient: Point;
  startRect: LayerRect;
  view: View;
}

export interface DragActive {
  current: LayerRect;
  kind: 'dragging';
  pointerId: number;
  startClient: Point;
  startRect: LayerRect;
  view: View;
}

export type DragState = DragActive | DragIdle | DragPending;

export type DragEvent =
  | { client: Point; kind: 'down'; pointerId: number; rect: LayerRect; view?: View }
  | { client: Point; kind: 'move'; pointerId: number }
  | { client: Point; kind: 'up'; pointerId: number }
  | { kind: 'cancel'; pointerId?: number };

export type DragEffect =
  { kind: 'commit'; rect: LayerRect } | { kind: 'none' } | { kind: 'preview'; rect: LayerRect } | { kind: 'restore' };

export interface DragTransition {
  effect: DragEffect;
  state: DragState;
  suppressClick: boolean;
}

export interface NudgeIdle {
  kind: 'idle';
}

export interface NudgeActive {
  current: LayerRect;
  kind: 'nudging';
  startRect: LayerRect;
}

export type NudgeState = NudgeActive | NudgeIdle;

export type NudgeEvent =
  { direction: NudgeDirection; kind: 'step'; rect: LayerRect; shift: boolean } | { kind: 'cancel' } | { kind: 'flush' };

export type NudgeEffect =
  { kind: 'commit'; rect: LayerRect } | { kind: 'none' } | { kind: 'preview'; rect: LayerRect } | { kind: 'restore' };

export interface NudgeTransition {
  effect: NudgeEffect;
  state: NudgeState;
}

export const IDLE_DRAG: DragIdle = { kind: 'idle' };
export const IDLE_NUDGE: NudgeIdle = { kind: 'idle' };

const NUDGE_VECTORS: Record<NudgeDirection, Point> = {
  down: { x: 0, y: 1 },
  left: { x: -1, y: 0 },
  right: { x: 1, y: 0 },
  up: { x: 0, y: -1 },
};

function clampAxis(value: number, size: number): number {
  const min = -DOCUMENT_LIMIT;
  const max = DOCUMENT_LIMIT - size;
  let clamped = Math.min(Math.max(value, min), max);
  // Guard IEEE 754 rounding near the upper document limit so x + width never exceeds DOCUMENT_LIMIT.
  if (clamped + size > DOCUMENT_LIMIT) {
    clamped -= Number.EPSILON * DOCUMENT_LIMIT;
  }
  return clamped === 0 ? 0 : clamped;
}

export function movedRectangle(start: LayerRect, dx: number, dy: number): LayerRect {
  if (!Number.isFinite(dx) || !Number.isFinite(dy)) {
    return start;
  }
  return {
    height: start.height,
    width: start.width,
    x: clampAxis(start.x + dx, start.width),
    y: clampAxis(start.y + dy, start.height),
  };
}

export function nudgeDirectionOf(key: string): NudgeDirection | null {
  switch (key) {
    case 'ArrowLeft':
      return 'left';
    case 'ArrowRight':
      return 'right';
    case 'ArrowUp':
      return 'up';
    case 'ArrowDown':
      return 'down';
    default:
      return null;
  }
}

function dragTarget(state: DragActive | DragPending, client: Point): LayerRect {
  const dxDoc = (client.x - state.startClient.x) / state.view.zoom;
  const dyDoc = (client.y - state.startClient.y) / state.view.zoom;
  return movedRectangle(state.startRect, dxDoc, dyDoc);
}

/** Pure pointer-drag move reducer over plain pointer events. */
export function reduceDrag(state: DragState, event: DragEvent): DragTransition {
  const unchanged: DragTransition = { effect: { kind: 'none' }, state, suppressClick: false };

  if (event.kind === 'down') {
    if (state.kind !== 'idle') {
      return unchanged;
    }
    const nextState: DragPending = {
      kind: 'pending',
      pointerId: event.pointerId,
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
      return { effect: { kind: 'none' }, state: IDLE_DRAG, suppressClick: false };
    }
    return { effect: { kind: 'restore' }, state: IDLE_DRAG, suppressClick: true };
  }

  const inactive = state.kind === 'idle' || state.pointerId !== event.pointerId;
  if (inactive) {
    return unchanged;
  }

  if (event.kind === 'move') {
    if (state.kind === 'pending') {
      const distance = Math.hypot(event.client.x - state.startClient.x, event.client.y - state.startClient.y);
      if (distance < MOVE_THRESHOLD_PX) {
        return unchanged;
      }
      const next = dragTarget(state, event.client);
      const nextState: DragActive = {
        current: next,
        kind: 'dragging',
        pointerId: state.pointerId,
        startClient: state.startClient,
        startRect: state.startRect,
        view: state.view,
      };
      const effect: DragEffect = sameGeometry(next, state.startRect)
        ? { kind: 'none' }
        : { kind: 'preview', rect: next };
      return { effect, state: nextState, suppressClick: false };
    }

    const next = dragTarget(state, event.client);
    if (sameGeometry(next, state.current)) {
      return unchanged;
    }
    return {
      effect: { kind: 'preview', rect: next },
      state: { ...state, current: next },
      suppressClick: false,
    };
  }

  if (state.kind === 'pending') {
    return { effect: { kind: 'none' }, state: IDLE_DRAG, suppressClick: false };
  }

  const final = dragTarget(state, event.client);
  if (sameGeometry(final, state.startRect)) {
    return { effect: { kind: 'restore' }, state: IDLE_DRAG, suppressClick: true };
  }
  return { effect: { kind: 'commit', rect: final }, state: IDLE_DRAG, suppressClick: true };
}

/** Pure keyboard-nudge reducer that coalesces a consecutive run into one commit. */
export function reduceNudge(state: NudgeState, event: NudgeEvent): NudgeTransition {
  const unchanged: NudgeTransition = { effect: { kind: 'none' }, state };

  if (event.kind === 'cancel') {
    if (state.kind === 'idle') {
      return unchanged;
    }
    return { effect: { kind: 'restore' }, state: IDLE_NUDGE };
  }

  if (event.kind === 'flush') {
    if (state.kind === 'idle') {
      return unchanged;
    }
    if (sameGeometry(state.current, state.startRect)) {
      return { effect: { kind: 'restore' }, state: IDLE_NUDGE };
    }
    return { effect: { kind: 'commit', rect: state.current }, state: IDLE_NUDGE };
  }

  const step = event.shift ? NUDGE_SHIFT_STEP : NUDGE_STEP;
  const vector = NUDGE_VECTORS[event.direction];
  const base = state.kind === 'nudging' ? state.current : event.rect;
  const startRect = state.kind === 'nudging' ? state.startRect : event.rect;
  const next = movedRectangle(base, vector.x * step, vector.y * step);

  if (sameGeometry(next, base)) {
    return unchanged;
  }

  return {
    effect: { kind: 'preview', rect: next },
    state: { current: next, kind: 'nudging', startRect },
  };
}
