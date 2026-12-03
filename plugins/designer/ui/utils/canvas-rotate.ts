import type { LayerRect } from '@mannie/plugin-sdk/surface';

import type { GraphicsRect } from '../generated/bindings.js';

import { DOCUMENT_LIMIT } from './canvas-geometry.js';
import type { SnapshotTransform } from './canvas-history.js';
import { sameTransforms } from './canvas-move.js';
import {
  clientPoint,
  containsPoint,
  hasGeometry,
  IDENTITY_VIEW,
  type Point,
  rectCenter,
  type RotatableGraphicsRect,
  rotatePoint,
  rotateVector,
  type View,
} from './canvas-selection.js';

export { rectCenter, rotatePoint, rotateVector };

/** Screen-space distance in CSS pixels from the top-center edge to the rotation handle. */
export const ROTATION_HANDLE_OFFSET_PX = 24;
/** Hit radius of the circular rotation handle, in CSS pixels. */
export const ROTATION_HANDLE_HIT_RADIUS_PX = 8;
/** Drag tolerance in CSS pixels before a handle press begins rotating. */
export const ROTATION_THRESHOLD_PX = 3;
/** Fixed angle snap increment in degrees when Shift is held during pointer rotation. */
export const ROTATION_SNAP_DEGREES = 15;
/** Maximum absolute angle accepted by the text field before normalization. */
export const MAX_ROTATION_INPUT_DEGREES = 360;

export type RotatableRect = RotatableGraphicsRect;

export interface RotateIdle {
  kind: 'idle';
}

export interface RotatePending {
  centerClient: Point;
  kind: 'pending';
  pointerId: number;
  shift: boolean;
  startAngle: number;
  startClient: Point;
  startRotation: number;
}

export interface RotateActive {
  centerClient: Point;
  current: number;
  kind: 'rotating';
  lastClient: Point;
  pointerId: number;
  shift: boolean;
  startAngle: number;
  startClient: Point;
  startRotation: number;
}

export type RotateState = RotateActive | RotateIdle | RotatePending;

export type RotateEvent =
  | {
      bounds: LayerRect;
      client: Point;
      kind: 'down';
      pointerId: number;
      rect: LayerRect;
      rotation: number;
      shift?: boolean;
      view?: View;
    }
  | { client: Point; kind: 'move'; pointerId: number; shift?: boolean }
  | { client: Point; kind: 'up'; pointerId: number; shift?: boolean }
  | { kind: 'cancel'; pointerId?: number }
  | { kind: 'modifiers'; shift: boolean };

export type RotateEffect =
  { kind: 'commit'; rotation: number } | { kind: 'none' } | { kind: 'preview'; rotation: number } | { kind: 'restore' };

export interface RotateTransition {
  effect: RotateEffect;
  state: RotateState;
  suppressClick: boolean;
}

export const IDLE_ROTATE: RotateIdle = { kind: 'idle' };

const numbers = new Intl.NumberFormat(undefined, {
  maximumSignificantDigits: 17,
  numberingSystem: 'latn',
  useGrouping: false,
});
const symbols = numbers.formatToParts(-1.5);
const decimal = symbols.find((part) => part.type === 'decimal')?.value ?? '.';
const minus = symbols.find((part) => part.type === 'minusSign')?.value ?? '-';

/** Normalizes any finite angle in degrees into the half-open interval [0, 360). */
export function normalizeRotation(degrees: number): number {
  if (!Number.isFinite(degrees)) {
    return 0;
  }
  const wrapped = ((degrees % 360) + 360) % 360;
  const wrapsToZero = wrapped >= 360 || wrapped === 0;
  return wrapsToZero ? 0 : wrapped;
}

export function snapRotation(degrees: number, increment = ROTATION_SNAP_DEGREES): number {
  const validIncrement = Number.isFinite(increment) && increment > 0;
  if (!Number.isFinite(degrees) || !validIncrement) {
    return normalizeRotation(degrees);
  }
  return normalizeRotation(Math.round(degrees / increment) * increment);
}

/** Parses an angle field entry in [-360, 360] and normalizes it into [0, 360). */
export function parseRotationInput(text: string): number | null {
  const normalized = text.trim().replace(minus, '-').replace(decimal, '.');
  if (!/^[+-]?(?:\d+|\d*\.\d+)$/.test(normalized)) {
    return null;
  }
  const value = Number(normalized);
  const finite = Number.isFinite(value);
  const withinBounds = value >= -MAX_ROTATION_INPUT_DEGREES && value <= MAX_ROTATION_INPUT_DEGREES;
  if (!finite || !withinBounds) {
    return null;
  }
  return normalizeRotation(value);
}

export function rotatedCorners(rect: LayerRect, rotation: number): readonly [Point, Point, Point, Point] {
  const center = rectCenter(rect);
  const right = rect.x + rect.width;
  const bottom = rect.y + rect.height;
  return [
    rotatePoint({ x: rect.x, y: rect.y }, center, rotation),
    rotatePoint({ x: right, y: rect.y }, center, rotation),
    rotatePoint({ x: right, y: bottom }, center, rotation),
    rotatePoint({ x: rect.x, y: bottom }, center, rotation),
  ];
}

export function rotatedBoundingBox(rect: LayerRect, rotation: number): LayerRect {
  if (rotation === 0) {
    return rect;
  }
  const corners = rotatedCorners(rect, rotation);
  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;
  for (const corner of corners) {
    minX = Math.min(minX, corner.x);
    minY = Math.min(minY, corner.y);
    maxX = Math.max(maxX, corner.x);
    maxY = Math.max(maxY, corner.y);
  }
  return {
    height: maxY - minY,
    width: maxX - minX,
    x: minX,
    y: minY,
  };
}

/** Projects the rotation handle center into CSS client pixels at any zoom. */
export function rotationHandleClientPoint(
  rect: LayerRect,
  rotation: number,
  bounds: LayerRect,
  view: View = IDENTITY_VIEW,
): Point {
  const center = rectCenter(rect);
  const topCenterDoc = rotatePoint({ x: center.x, y: rect.y }, center, rotation);
  const topCenterClient = clientPoint(topCenterDoc, bounds, view);
  const radians = (rotation * Math.PI) / 180;
  return {
    x: topCenterClient.x + ROTATION_HANDLE_OFFSET_PX * Math.sin(radians),
    y: topCenterClient.y - ROTATION_HANDLE_OFFSET_PX * Math.cos(radians),
  };
}

export function hitRotationHandle(
  client: Point,
  bounds: LayerRect,
  element: RotatableRect,
  clip: GraphicsRect,
  view: View = IDENTITY_VIEW,
): boolean {
  if (!hasGeometry(element) || !hasGeometry(clip) || !containsPoint(clip, client)) {
    return false;
  }
  const rotation = normalizeRotation(element.rotation ?? 0);
  const handle = rotationHandleClientPoint(element, rotation, bounds, view);
  return Math.hypot(client.x - handle.x, client.y - handle.y) <= ROTATION_HANDLE_HIT_RADIUS_PX;
}

function rotationTarget(state: RotateActive | RotatePending, client: Point, shift: boolean): number {
  const dx = client.x - state.centerClient.x;
  const dy = client.y - state.centerClient.y;
  const atCenter = dx === 0 && dy === 0;
  if (atCenter) {
    return state.startRotation;
  }
  const angle = Math.atan2(dy, dx);
  const deltaDegrees = ((angle - state.startAngle) * 180) / Math.PI;
  const raw = normalizeRotation(state.startRotation + deltaDegrees);
  if (shift) {
    return snapRotation(raw);
  }
  return normalizeRotation(Math.round(raw * 100) / 100);
}

/** Pure pointer-rotation reducer over plain pointer and Shift modifier events. */
export function reduceRotate(state: RotateState, event: RotateEvent): RotateTransition {
  const unchanged: RotateTransition = { effect: { kind: 'none' }, state, suppressClick: false };

  if (event.kind === 'down') {
    if (state.kind !== 'idle') {
      return unchanged;
    }
    const view = event.view ?? IDENTITY_VIEW;
    const centerClient = clientPoint(rectCenter(event.rect), event.bounds, view);
    const startAngle = Math.atan2(event.client.y - centerClient.y, event.client.x - centerClient.x);
    const nextState: RotatePending = {
      centerClient,
      kind: 'pending',
      pointerId: event.pointerId,
      shift: Boolean(event.shift),
      startAngle,
      startClient: event.client,
      startRotation: normalizeRotation(event.rotation),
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
      return { effect: { kind: 'none' }, state: IDLE_ROTATE, suppressClick: true };
    }
    return { effect: { kind: 'restore' }, state: IDLE_ROTATE, suppressClick: true };
  }

  if (event.kind === 'modifiers') {
    const unchangedShift = state.kind === 'idle' || state.shift === event.shift;
    if (unchangedShift) {
      return unchanged;
    }
    if (state.kind === 'pending') {
      return { effect: { kind: 'none' }, state: { ...state, shift: event.shift }, suppressClick: false };
    }
    const next = rotationTarget(state, state.lastClient, event.shift);
    const nextState: RotateActive = { ...state, current: next, shift: event.shift };
    const effect: RotateEffect = next === state.current ? { kind: 'none' } : { kind: 'preview', rotation: next };
    return { effect, state: nextState, suppressClick: false };
  }

  const inactive = state.kind === 'idle' || state.pointerId !== event.pointerId;
  if (inactive) {
    return unchanged;
  }

  const shift = event.shift ?? state.shift;

  if (event.kind === 'move') {
    if (state.kind === 'pending') {
      const distance = Math.hypot(event.client.x - state.startClient.x, event.client.y - state.startClient.y);
      if (distance < ROTATION_THRESHOLD_PX) {
        if (shift === state.shift) {
          return unchanged;
        }
        return { effect: { kind: 'none' }, state: { ...state, shift }, suppressClick: false };
      }
      const next = rotationTarget(state, event.client, shift);
      const nextState: RotateActive = {
        centerClient: state.centerClient,
        current: next,
        kind: 'rotating',
        lastClient: event.client,
        pointerId: state.pointerId,
        shift,
        startAngle: state.startAngle,
        startClient: state.startClient,
        startRotation: state.startRotation,
      };
      const effect: RotateEffect =
        next === state.startRotation ? { kind: 'none' } : { kind: 'preview', rotation: next };
      return { effect, state: nextState, suppressClick: false };
    }

    const next = rotationTarget(state, event.client, shift);
    const nextState: RotateActive = {
      ...state,
      current: next,
      lastClient: event.client,
      shift,
    };
    if (next === state.current) {
      return { effect: { kind: 'none' }, state: nextState, suppressClick: false };
    }
    return { effect: { kind: 'preview', rotation: next }, state: nextState, suppressClick: false };
  }

  if (state.kind === 'pending') {
    return { effect: { kind: 'none' }, state: IDLE_ROTATE, suppressClick: true };
  }

  const final = rotationTarget(state, event.client, shift);
  if (final === state.startRotation) {
    return { effect: { kind: 'restore' }, state: IDLE_ROTATE, suppressClick: true };
  }
  return { effect: { kind: 'commit', rotation: final }, state: IDLE_ROTATE, suppressClick: true };
}

export interface GroupRotateIdle {
  kind: 'idle';
}

export interface GroupRotatePending {
  baseRotation: number;
  centerClient: Point;
  centerDoc: Point;
  kind: 'pending';
  pointerId: number;
  shift: boolean;
  startAngle: number;
  startClient: Point;
  startItems: readonly SnapshotTransform[];
}

export interface GroupRotateActive {
  baseRotation: number;
  centerClient: Point;
  centerDoc: Point;
  current: readonly SnapshotTransform[];
  displayRotation: number;
  kind: 'rotating';
  lastClient: Point;
  pointerId: number;
  shift: boolean;
  startAngle: number;
  startClient: Point;
  startItems: readonly SnapshotTransform[];
}

export type GroupRotateState = GroupRotateActive | GroupRotateIdle | GroupRotatePending;

export type GroupRotateEvent =
  | {
      aggregateBounds: LayerRect;
      baseRotation: number;
      bounds: LayerRect;
      client: Point;
      items: readonly SnapshotTransform[];
      kind: 'down';
      pointerId: number;
      shift?: boolean;
      view?: View;
    }
  | { client: Point; kind: 'move'; pointerId: number; shift?: boolean }
  | { client: Point; kind: 'up'; pointerId: number; shift?: boolean }
  | { kind: 'cancel'; pointerId?: number }
  | { kind: 'modifiers'; shift: boolean };

export type GroupRotateEffect =
  | { kind: 'commit'; transforms: readonly SnapshotTransform[] }
  | { kind: 'none' }
  | { kind: 'preview'; rotation: number; transforms: readonly SnapshotTransform[] }
  | { kind: 'restore' };

export interface GroupRotateTransition {
  effect: GroupRotateEffect;
  state: GroupRotateState;
  suppressClick: boolean;
}

export const IDLE_GROUP_ROTATE: GroupRotateIdle = { kind: 'idle' };

/** Returns the shared angle when every element has the same rotation, or 0 for mixed angles. */
export function commonRotation(elements: readonly { rotation?: number | null }[]): number {
  if (elements.length === 0) {
    return 0;
  }
  const first = normalizeRotation(elements[0].rotation ?? 0);
  const allMatch = elements.every((element) => normalizeRotation(element.rotation ?? 0) === first);
  return allMatch ? first : 0;
}

function normalizeZero(value: number): number {
  return value === 0 ? 0 : value;
}

function clampAxis(value: number, size: number): number {
  const min = -DOCUMENT_LIMIT;
  const max = DOCUMENT_LIMIT - size;
  let clamped = Math.min(Math.max(value, min), max);
  if (clamped + size > DOCUMENT_LIMIT) {
    clamped -= Number.EPSILON * DOCUMENT_LIMIT;
  }
  return normalizeZero(clamped);
}

/** Rotates every member's center and orientation about the aggregate center while keeping bounds valid. */
export function rotatedSelection(
  items: readonly SnapshotTransform[],
  center: Point,
  deltaDegrees: number,
): SnapshotTransform[] {
  const empty = items.length === 0;
  const noDelta = !Number.isFinite(deltaDegrees) || deltaDegrees === 0;
  if (empty || noDelta) {
    return [...items];
  }
  return items.map((item) => {
    const memberCenter = rectCenter(item);
    const nextCenter = rotatePoint(memberCenter, center, deltaDegrees);
    const nextRotation = normalizeRotation(item.rotation + deltaDegrees);
    return {
      elementId: item.elementId,
      height: item.height,
      rotation: nextRotation,
      width: item.width,
      x: clampAxis(nextCenter.x - item.width / 2, item.width),
      y: clampAxis(nextCenter.y - item.height / 2, item.height),
    };
  });
}

function groupRotationDelta(state: GroupRotateActive | GroupRotatePending, client: Point, shift: boolean): number {
  const dx = client.x - state.centerClient.x;
  const dy = client.y - state.centerClient.y;
  const atCenter = dx === 0 && dy === 0;
  if (atCenter) {
    return 0;
  }
  const angle = Math.atan2(dy, dx);
  const rawDelta = ((angle - state.startAngle) * 180) / Math.PI;
  const targetDisplay = normalizeRotation(state.baseRotation + rawDelta);
  const finalDisplay = shift ? snapRotation(targetDisplay) : normalizeRotation(Math.round(targetDisplay * 100) / 100);
  return normalizeRotation(finalDisplay - state.baseRotation);
}

/** Pure pointer-rotation reducer for multi-element aggregate rotation handles. */
export function reduceGroupRotate(state: GroupRotateState, event: GroupRotateEvent): GroupRotateTransition {
  const unchanged: GroupRotateTransition = { effect: { kind: 'none' }, state, suppressClick: false };

  if (event.kind === 'down') {
    const busy = state.kind !== 'idle';
    const empty = event.items.length === 0;
    if (busy || empty) {
      return unchanged;
    }
    const view = event.view ?? IDENTITY_VIEW;
    const centerDoc = rectCenter(event.aggregateBounds);
    const centerClient = clientPoint(centerDoc, event.bounds, view);
    const startAngle = Math.atan2(event.client.y - centerClient.y, event.client.x - centerClient.x);
    const nextState: GroupRotatePending = {
      baseRotation: normalizeRotation(event.baseRotation),
      centerClient,
      centerDoc,
      kind: 'pending',
      pointerId: event.pointerId,
      shift: Boolean(event.shift),
      startAngle,
      startClient: event.client,
      startItems: event.items,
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
      return { effect: { kind: 'none' }, state: IDLE_GROUP_ROTATE, suppressClick: true };
    }
    return { effect: { kind: 'restore' }, state: IDLE_GROUP_ROTATE, suppressClick: true };
  }

  if (event.kind === 'modifiers') {
    const unchangedShift = state.kind === 'idle' || state.shift === event.shift;
    if (unchangedShift) {
      return unchanged;
    }
    if (state.kind === 'pending') {
      return { effect: { kind: 'none' }, state: { ...state, shift: event.shift }, suppressClick: false };
    }
    const delta = groupRotationDelta(state, state.lastClient, event.shift);
    const displayRotation = normalizeRotation(state.baseRotation + delta);
    const transforms = rotatedSelection(state.startItems, state.centerDoc, delta);
    const nextState: GroupRotateActive = {
      ...state,
      current: transforms,
      displayRotation,
      shift: event.shift,
    };
    const sameResult = displayRotation === state.displayRotation && sameTransforms(transforms, state.current);
    const effect: GroupRotateEffect = sameResult
      ? { kind: 'none' }
      : { kind: 'preview', rotation: displayRotation, transforms };
    return { effect, state: nextState, suppressClick: false };
  }

  const inactive = state.kind === 'idle' || state.pointerId !== event.pointerId;
  if (inactive) {
    return unchanged;
  }

  const shift = event.shift ?? state.shift;

  if (event.kind === 'move') {
    if (state.kind === 'pending') {
      const distance = Math.hypot(event.client.x - state.startClient.x, event.client.y - state.startClient.y);
      if (distance < ROTATION_THRESHOLD_PX) {
        if (shift === state.shift) {
          return unchanged;
        }
        return { effect: { kind: 'none' }, state: { ...state, shift }, suppressClick: false };
      }
      const delta = groupRotationDelta(state, event.client, shift);
      const displayRotation = normalizeRotation(state.baseRotation + delta);
      const transforms = rotatedSelection(state.startItems, state.centerDoc, delta);
      const nextState: GroupRotateActive = {
        baseRotation: state.baseRotation,
        centerClient: state.centerClient,
        centerDoc: state.centerDoc,
        current: transforms,
        displayRotation,
        kind: 'rotating',
        lastClient: event.client,
        pointerId: state.pointerId,
        shift,
        startAngle: state.startAngle,
        startClient: state.startClient,
        startItems: state.startItems,
      };
      const effect: GroupRotateEffect = sameTransforms(transforms, state.startItems)
        ? { kind: 'none' }
        : { kind: 'preview', rotation: displayRotation, transforms };
      return { effect, state: nextState, suppressClick: false };
    }

    const delta = groupRotationDelta(state, event.client, shift);
    const displayRotation = normalizeRotation(state.baseRotation + delta);
    const transforms = rotatedSelection(state.startItems, state.centerDoc, delta);
    const nextState: GroupRotateActive = {
      ...state,
      current: transforms,
      displayRotation,
      lastClient: event.client,
      shift,
    };
    const sameDisplay = displayRotation === state.displayRotation;
    if (sameDisplay && sameTransforms(transforms, state.current)) {
      return { effect: { kind: 'none' }, state: nextState, suppressClick: false };
    }
    return {
      effect: { kind: 'preview', rotation: displayRotation, transforms },
      state: nextState,
      suppressClick: false,
    };
  }

  if (state.kind === 'pending') {
    return { effect: { kind: 'none' }, state: IDLE_GROUP_ROTATE, suppressClick: true };
  }

  const delta = groupRotationDelta(state, event.client, shift);
  const final = rotatedSelection(state.startItems, state.centerDoc, delta);
  if (sameTransforms(final, state.startItems)) {
    return { effect: { kind: 'restore' }, state: IDLE_GROUP_ROTATE, suppressClick: true };
  }
  return { effect: { kind: 'commit', transforms: final }, state: IDLE_GROUP_ROTATE, suppressClick: true };
}
