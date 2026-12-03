import type { LayerRect } from '@mannie/plugin-sdk/surface';

import { DOCUMENT_LIMIT, sameGeometry } from './canvas-geometry.js';
import type { SnapshotTransform } from './canvas-history.js';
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

export interface GroupDragIdle {
  kind: 'idle';
}

export interface GroupDragPending {
  kind: 'pending';
  pointerId: number;
  startClient: Point;
  startItems: readonly SnapshotTransform[];
  view: View;
}

export interface GroupDragActive {
  current: readonly SnapshotTransform[];
  kind: 'dragging';
  pointerId: number;
  startClient: Point;
  startItems: readonly SnapshotTransform[];
  view: View;
}

export type GroupDragState = GroupDragActive | GroupDragIdle | GroupDragPending;

export type GroupDragEvent =
  | { client: Point; items: readonly SnapshotTransform[]; kind: 'down'; pointerId: number; view?: View }
  | { client: Point; kind: 'move'; pointerId: number }
  | { client: Point; kind: 'up'; pointerId: number }
  | { kind: 'cancel'; pointerId?: number };

export type GroupDragEffect =
  | { kind: 'commit'; transforms: readonly SnapshotTransform[] }
  | { kind: 'none' }
  | { kind: 'preview'; transforms: readonly SnapshotTransform[] }
  | { kind: 'restore' };

export interface GroupDragTransition {
  effect: GroupDragEffect;
  state: GroupDragState;
  suppressClick: boolean;
}

export interface GroupNudgeIdle {
  kind: 'idle';
}

export interface GroupNudgeActive {
  current: readonly SnapshotTransform[];
  kind: 'nudging';
  startItems: readonly SnapshotTransform[];
}

export type GroupNudgeState = GroupNudgeActive | GroupNudgeIdle;

export type GroupNudgeEvent =
  | { direction: NudgeDirection; items: readonly SnapshotTransform[]; kind: 'step'; shift: boolean }
  | { kind: 'cancel' }
  | { kind: 'flush' };

export type GroupNudgeEffect =
  | { kind: 'commit'; transforms: readonly SnapshotTransform[] }
  | { kind: 'none' }
  | { kind: 'preview'; transforms: readonly SnapshotTransform[] }
  | { kind: 'restore' };

export interface GroupNudgeTransition {
  effect: GroupNudgeEffect;
  state: GroupNudgeState;
}

export const IDLE_GROUP_DRAG: GroupDragIdle = { kind: 'idle' };
export const IDLE_GROUP_NUDGE: GroupNudgeIdle = { kind: 'idle' };

function normalizeZero(value: number): number {
  return value === 0 ? 0 : value;
}

export function sameTransform(left: SnapshotTransform, right: SnapshotTransform): boolean {
  const sameId = left.elementId === right.elementId;
  const sameRot = left.rotation === right.rotation;
  return sameId && sameRot && sameGeometry(left, right);
}

export function sameTransforms(left: readonly SnapshotTransform[], right: readonly SnapshotTransform[]): boolean {
  if (left.length !== right.length) {
    return false;
  }
  return left.every((item, index) => sameTransform(item, right[index]));
}

/** Clamps a shared (dx, dy) delta to the intersection of all members' legal bounds so relative spacing never collapses. */
export function clampSelectionDelta(items: readonly LayerRect[], dx: number, dy: number): Point {
  const empty = items.length === 0;
  const invalidDelta = !Number.isFinite(dx) || !Number.isFinite(dy);
  if (empty || invalidDelta) {
    return { x: 0, y: 0 };
  }
  let minDx = Number.NEGATIVE_INFINITY;
  let maxDx = Number.POSITIVE_INFINITY;
  let minDy = Number.NEGATIVE_INFINITY;
  let maxDy = Number.POSITIVE_INFINITY;
  for (const item of items) {
    minDx = Math.max(minDx, -DOCUMENT_LIMIT - item.x);
    maxDx = Math.min(maxDx, DOCUMENT_LIMIT - (item.x + item.width));
    minDy = Math.max(minDy, -DOCUMENT_LIMIT - item.y);
    maxDy = Math.min(maxDy, DOCUMENT_LIMIT - (item.y + item.height));
  }
  const impossibleX = minDx > maxDx;
  const impossibleY = minDy > maxDy;
  if (impossibleX || impossibleY) {
    return { x: 0, y: 0 };
  }
  let clampedDx = Math.min(Math.max(dx, minDx), maxDx);
  let clampedDy = Math.min(Math.max(dy, minDy), maxDy);
  const eps = Number.EPSILON * DOCUMENT_LIMIT;
  for (const item of items) {
    if (item.x + clampedDx + item.width > DOCUMENT_LIMIT) {
      clampedDx -= eps;
    }
    if (item.x + clampedDx < -DOCUMENT_LIMIT) {
      clampedDx += eps;
    }
    if (item.y + clampedDy + item.height > DOCUMENT_LIMIT) {
      clampedDy -= eps;
    }
    if (item.y + clampedDy < -DOCUMENT_LIMIT) {
      clampedDy += eps;
    }
  }
  return { x: normalizeZero(clampedDx), y: normalizeZero(clampedDy) };
}

/** Shifts every selected element by the exact same clamped rigid-body delta. */
export function movedSelection(items: readonly SnapshotTransform[], dx: number, dy: number): SnapshotTransform[] {
  const delta = clampSelectionDelta(items, dx, dy);
  return items.map((item) => ({
    ...item,
    x: normalizeZero(item.x + delta.x),
    y: normalizeZero(item.y + delta.y),
  }));
}

function groupDragTarget(state: GroupDragActive | GroupDragPending, client: Point): SnapshotTransform[] {
  const dxDoc = (client.x - state.startClient.x) / state.view.zoom;
  const dyDoc = (client.y - state.startClient.y) / state.view.zoom;
  return movedSelection(state.startItems, dxDoc, dyDoc);
}

/** Pure pointer-drag move reducer for multi-element selections. */
export function reduceGroupDrag(state: GroupDragState, event: GroupDragEvent): GroupDragTransition {
  const unchanged: GroupDragTransition = { effect: { kind: 'none' }, state, suppressClick: false };

  if (event.kind === 'down') {
    const busy = state.kind !== 'idle';
    const empty = event.items.length === 0;
    if (busy || empty) {
      return unchanged;
    }
    const nextState: GroupDragPending = {
      kind: 'pending',
      pointerId: event.pointerId,
      startClient: event.client,
      startItems: event.items,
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
      return { effect: { kind: 'none' }, state: IDLE_GROUP_DRAG, suppressClick: false };
    }
    return { effect: { kind: 'restore' }, state: IDLE_GROUP_DRAG, suppressClick: true };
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
      const next = groupDragTarget(state, event.client);
      const nextState: GroupDragActive = {
        current: next,
        kind: 'dragging',
        pointerId: state.pointerId,
        startClient: state.startClient,
        startItems: state.startItems,
        view: state.view,
      };
      const effect: GroupDragEffect = sameTransforms(next, state.startItems)
        ? { kind: 'none' }
        : { kind: 'preview', transforms: next };
      return { effect, state: nextState, suppressClick: false };
    }

    const next = groupDragTarget(state, event.client);
    if (sameTransforms(next, state.current)) {
      return unchanged;
    }
    return {
      effect: { kind: 'preview', transforms: next },
      state: { ...state, current: next },
      suppressClick: false,
    };
  }

  if (state.kind === 'pending') {
    return { effect: { kind: 'none' }, state: IDLE_GROUP_DRAG, suppressClick: false };
  }

  const final = groupDragTarget(state, event.client);
  if (sameTransforms(final, state.startItems)) {
    return { effect: { kind: 'restore' }, state: IDLE_GROUP_DRAG, suppressClick: true };
  }
  return { effect: { kind: 'commit', transforms: final }, state: IDLE_GROUP_DRAG, suppressClick: true };
}

/** Pure keyboard-nudge reducer for multi-element selections. */
export function reduceGroupNudge(state: GroupNudgeState, event: GroupNudgeEvent): GroupNudgeTransition {
  const unchanged: GroupNudgeTransition = { effect: { kind: 'none' }, state };

  if (event.kind === 'cancel') {
    if (state.kind === 'idle') {
      return unchanged;
    }
    return { effect: { kind: 'restore' }, state: IDLE_GROUP_NUDGE };
  }

  if (event.kind === 'flush') {
    if (state.kind === 'idle') {
      return unchanged;
    }
    if (sameTransforms(state.current, state.startItems)) {
      return { effect: { kind: 'restore' }, state: IDLE_GROUP_NUDGE };
    }
    return { effect: { kind: 'commit', transforms: state.current }, state: IDLE_GROUP_NUDGE };
  }

  if (event.items.length === 0) {
    return unchanged;
  }
  const step = event.shift ? NUDGE_SHIFT_STEP : NUDGE_STEP;
  const vector = NUDGE_VECTORS[event.direction];
  const base = state.kind === 'nudging' ? state.current : event.items;
  const startItems = state.kind === 'nudging' ? state.startItems : event.items;
  const next = movedSelection(base, vector.x * step, vector.y * step);

  if (sameTransforms(next, base)) {
    return unchanged;
  }

  return {
    effect: { kind: 'preview', transforms: next },
    state: { current: next, kind: 'nudging', startItems },
  };
}
