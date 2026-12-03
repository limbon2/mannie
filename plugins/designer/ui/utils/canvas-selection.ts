import type { LayerRect } from '@mannie/plugin-sdk/surface';

import type { DocumentElement, GraphicsRect } from '../generated/bindings.js';

export interface Point {
  x: number;
  y: number;
}

export interface View {
  origin: Point;
  zoom: number;
}

export const IDENTITY_VIEW: View = { origin: { x: 0, y: 0 }, zoom: 1 };

export type SelectionInput = { bounds: LayerRect; client: Point; kind: 'point' } | { kind: 'clear' | 'select' };

/** The native scene's forward transform maps document units to CSS client pixels (ADR-0087). */
export function clientPoint(doc: Point, bounds: LayerRect, view: View = IDENTITY_VIEW): Point {
  return {
    x: bounds.x + (doc.x - view.origin.x) * view.zoom,
    y: bounds.y + (doc.y - view.origin.y) * view.zoom,
  };
}

/** The native scene's inverse transform uses CSS pixels relative to the full viewport (ADR-0087). */
export function documentPoint(client: Point, bounds: LayerRect, view: View = IDENTITY_VIEW): Point {
  return {
    x: view.origin.x + (client.x - bounds.x) / view.zoom,
    y: view.origin.y + (client.y - bounds.y) / view.zoom,
  };
}

/** Generated floats permit null on the wire. Only finite geometry can be drawn or hit. */
export function hasGeometry<T extends GraphicsRect>(rect: T): rect is LayerRect & T {
  return [rect.x, rect.y, rect.width, rect.height].every(Number.isFinite);
}

export function containsPoint(rect: LayerRect, point: Point): boolean {
  const withinWidth = point.x >= rect.x && point.x < rect.x + rect.width;
  const withinHeight = point.y >= rect.y && point.y < rect.y + rect.height;
  return withinWidth && withinHeight;
}

export type RotatableGraphicsRect = GraphicsRect & { rotation?: number | null };

export function rectCenter(rect: LayerRect): Point {
  return {
    x: rect.x + rect.width / 2,
    y: rect.y + rect.height / 2,
  };
}

export function rotateVector(dx: number, dy: number, degrees: number): Point {
  if (degrees === 0) {
    return { x: dx, y: dy };
  }
  const radians = (degrees * Math.PI) / 180;
  const sin = Math.sin(radians);
  const cos = Math.cos(radians);
  return {
    x: dx * cos - dy * sin,
    y: dx * sin + dy * cos,
  };
}

export function rotatePoint(point: Point, center: Point, degrees: number): Point {
  if (degrees === 0) {
    return point;
  }
  const offset = rotateVector(point.x - center.x, point.y - center.y, degrees);
  return {
    x: center.x + offset.x,
    y: center.y + offset.y,
  };
}

export function hitsElement(
  client: Point,
  bounds: LayerRect,
  element: RotatableGraphicsRect,
  clip: GraphicsRect,
  view: View = IDENTITY_VIEW,
): boolean {
  if (!hasGeometry(element) || !hasGeometry(clip) || !containsPoint(clip, client)) {
    return false;
  }
  const docPoint = documentPoint(client, bounds, view);
  const rotation = element.rotation ?? 0;
  const hasRotation = Number.isFinite(rotation) && rotation !== 0;
  const localPoint = hasRotation ? rotatePoint(docPoint, rectCenter(element), -rotation) : docPoint;
  return containsPoint(element, localPoint);
}

/** Returns the topmost element (paint order: end of list is frontmost) under the pointer. */
export function hitTopElement(
  client: Point,
  bounds: LayerRect,
  elements: readonly DocumentElement[],
  clip: GraphicsRect,
  view: View = IDENTITY_VIEW,
): DocumentElement | null {
  if (!hasGeometry(clip) || !containsPoint(clip, client)) {
    return null;
  }
  for (let index = elements.length - 1; index >= 0; index -= 1) {
    const candidate = elements[index];
    if (hitsElement(client, bounds, candidate, clip, view)) {
      return candidate;
    }
  }
  return null;
}

export function nextSelection(
  current: string | null,
  input: SelectionInput,
  elements: readonly DocumentElement[],
  clip: GraphicsRect,
  view: View = IDENTITY_VIEW,
): string | null {
  if (input.kind === 'clear') {
    return null;
  }
  if (input.kind === 'point') {
    if (!hasGeometry(clip) || !containsPoint(clip, input.client)) {
      return current;
    }
    return hitTopElement(input.client, input.bounds, elements, clip, view)?.id ?? null;
  }
  if (current !== null) {
    const stillExists = elements.some((element) => {
      const matches = element.id === current;
      return matches && hasGeometry(element);
    });
    if (stillExists) {
      return current;
    }
  }
  for (let index = elements.length - 1; index >= 0; index -= 1) {
    const candidate = elements[index];
    if (hasGeometry(candidate)) {
      return candidate.id;
    }
  }
  return null;
}
