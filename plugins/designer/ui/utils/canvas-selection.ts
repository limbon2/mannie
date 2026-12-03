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
export function hasGeometry(rect: GraphicsRect): rect is LayerRect {
  return [rect.x, rect.y, rect.width, rect.height].every(Number.isFinite);
}

export function containsPoint(rect: LayerRect, point: Point): boolean {
  const withinWidth = point.x >= rect.x && point.x < rect.x + rect.width;
  const withinHeight = point.y >= rect.y && point.y < rect.y + rect.height;
  return withinWidth && withinHeight;
}

export function hitsElement(
  client: Point,
  bounds: LayerRect,
  element: GraphicsRect,
  clip: GraphicsRect,
  view: View = IDENTITY_VIEW,
): boolean {
  if (!hasGeometry(element) || !hasGeometry(clip) || !containsPoint(clip, client)) {
    return false;
  }
  return containsPoint(element, documentPoint(client, bounds, view));
}

export function nextSelection(
  current: string | null,
  input: SelectionInput,
  element: DocumentElement,
  clip: GraphicsRect,
): string | null {
  const clear = input.kind === 'clear';
  if (clear || !hasGeometry(element)) {
    return null;
  }
  if (input.kind === 'point') {
    if (!hasGeometry(clip) || !containsPoint(clip, input.client)) {
      return current;
    }
    return containsPoint(element, documentPoint(input.client, input.bounds)) ? element.id : null;
  }
  return element.id;
}
