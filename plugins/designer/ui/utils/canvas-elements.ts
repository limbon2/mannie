import type { LayerRect } from '@mannie/plugin-sdk/surface';

import type { DocumentElement } from '../generated/bindings.js';

import { DEFAULT_FILL } from './canvas-color.js';
import { DOCUMENT_LIMIT } from './canvas-geometry.js';
import type { ShortcutKeyInput } from './canvas-history.js';
import { normalizeRotation } from './canvas-rotate.js';
import { hasGeometry, IDENTITY_VIEW, type Point, type View } from './canvas-selection.js';

/** Offset in document units applied when adding a rectangle beside an existing one. */
export const ADD_OFFSET = 24;
/** Default width of a newly added rectangle in document units. */
export const DEFAULT_RECT_WIDTH = 240;
/** Default height of a newly added rectangle in document units. */
export const DEFAULT_RECT_HEIGHT = 160;
/** Default fill color of a newly added rectangle. */
export const DEFAULT_RECT_FILL = DEFAULT_FILL;

export interface NewElementSpec {
  fill: string;
  height: number;
  rotation: number;
  width: number;
  x: number;
  y: number;
}

function normalizeZero(value: number): number {
  return value === 0 ? 0 : value;
}

export function clampElementPosition(x: number, y: number, width: number, height: number): Point {
  const maxX = DOCUMENT_LIMIT - width;
  const maxY = DOCUMENT_LIMIT - height;
  const clampedX = Math.min(Math.max(x, -DOCUMENT_LIMIT), maxX);
  const clampedY = Math.min(Math.max(y, -DOCUMENT_LIMIT), maxY);
  return {
    x: normalizeZero(clampedX),
    y: normalizeZero(clampedY),
  };
}

function intersectsVisibleView(rect: LayerRect, bounds: LayerRect, view: View): boolean {
  const validViewport = bounds.width > 0 && bounds.height > 0 && view.zoom > 0;
  if (!validViewport) {
    return true;
  }
  const visibleLeft = view.origin.x;
  const visibleTop = view.origin.y;
  const visibleRight = visibleLeft + bounds.width / view.zoom;
  const visibleBottom = visibleTop + bounds.height / view.zoom;
  const overlapsX = rect.x + rect.width > visibleLeft && rect.x < visibleRight;
  const overlapsY = rect.y + rect.height > visibleTop && rect.y < visibleBottom;
  return overlapsX && overlapsY;
}

function referenceElement(
  elements: readonly DocumentElement[],
  selectedId: string | null,
): (DocumentElement & LayerRect) | null {
  if (selectedId !== null) {
    const selected = elements.find((element) => element.id === selectedId);
    if (selected && hasGeometry(selected)) {
      return selected;
    }
  }
  for (let index = elements.length - 1; index >= 0; index -= 1) {
    const candidate = elements[index];
    if (hasGeometry(candidate)) {
      return candidate;
    }
  }
  return null;
}

/** Computes a deterministic, visible position for a newly added rectangle. */
export function nextAddedElement(
  elements: readonly DocumentElement[],
  selectedId: string | null,
  bounds: LayerRect,
  view: View = IDENTITY_VIEW,
): NewElementSpec {
  const reference = referenceElement(elements, selectedId);
  if (reference !== null) {
    const position = clampElementPosition(
      reference.x + ADD_OFFSET,
      reference.y + ADD_OFFSET,
      DEFAULT_RECT_WIDTH,
      DEFAULT_RECT_HEIGHT,
    );
    const candidate: LayerRect = {
      height: DEFAULT_RECT_HEIGHT,
      width: DEFAULT_RECT_WIDTH,
      x: position.x,
      y: position.y,
    };
    if (intersectsVisibleView(candidate, bounds, view)) {
      return {
        ...candidate,
        fill: DEFAULT_RECT_FILL,
        rotation: 0,
      };
    }
  }

  const centerX = view.origin.x + bounds.width / (2 * view.zoom);
  const centerY = view.origin.y + bounds.height / (2 * view.zoom);
  const centered = clampElementPosition(
    Math.round(centerX - DEFAULT_RECT_WIDTH / 2),
    Math.round(centerY - DEFAULT_RECT_HEIGHT / 2),
    DEFAULT_RECT_WIDTH,
    DEFAULT_RECT_HEIGHT,
  );
  return {
    fill: DEFAULT_RECT_FILL,
    height: DEFAULT_RECT_HEIGHT,
    rotation: 0,
    width: DEFAULT_RECT_WIDTH,
    x: centered.x,
    y: centered.y,
  };
}

/** Matches Shift+R outside text inputs to add a rectangle immediately. */
export function addRectangleShortcutOf(input: ShortcutKeyInput): boolean {
  const noOtherModifiers = !input.ctrlKey && !input.metaKey && !input.altKey;
  const isShiftR = input.shiftKey && input.key.toLowerCase() === 'r';
  return !input.isComposing && noOtherModifiers && isShiftR;
}

/** Matches Delete or Backspace outside text inputs to remove the selected element. */
export function deleteShortcutOf(input: ShortcutKeyInput): boolean {
  const noModifiers = !input.ctrlKey && !input.metaKey && !input.altKey && !input.shiftKey;
  const isDeleteKey = input.key === 'Delete' || input.key === 'Backspace';
  return !input.isComposing && noModifiers && isDeleteKey;
}

/** Builds a visibly offset duplicate of an existing element, preserving size, rotation and fill. */
export function duplicatedElement(source: DocumentElement): NewElementSpec | null {
  if (!hasGeometry(source)) {
    return null;
  }
  const position = clampElementPosition(source.x + ADD_OFFSET, source.y + ADD_OFFSET, source.width, source.height);
  return {
    fill: source.fill,
    height: source.height,
    rotation: normalizeRotation(source.rotation ?? 0),
    width: source.width,
    x: position.x,
    y: position.y,
  };
}

/** Matches Ctrl/Cmd+D outside text inputs to duplicate the selected element. */
export function duplicateShortcutOf(input: ShortcutKeyInput): boolean {
  const hasPrimary = input.ctrlKey || input.metaKey;
  const noOtherModifiers = !input.altKey && !input.shiftKey;
  const isKeyD = input.key.toLowerCase() === 'd';
  return !input.isComposing && hasPrimary && noOtherModifiers && isKeyD;
}
