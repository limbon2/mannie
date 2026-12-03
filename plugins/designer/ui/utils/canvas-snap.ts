import type { LayerRect } from '@mannie/plugin-sdk/surface';

import type { DocumentElement } from '../generated/bindings.js';

import { DOCUMENT_LIMIT } from './canvas-geometry.js';
import { MIN_ELEMENT_SIZE, NO_MODIFIERS, type ResizeHandle, type ResizeModifiers } from './canvas-resize.js';
import { IDENTITY_VIEW, rotatedElementBounds, type View } from './canvas-selection.js';

/** Screen-space snapping radius in CSS pixels. */
export const SNAP_THRESHOLD_CSS = 6;
/** Maximum guide lines returned for one gesture frame (matches Rust MAX_GUIDES). */
export const MAX_GUIDE_LINES = 16;

const MATCH_EPSILON = 1e-4;

export interface GuideLine {
  x1: number;
  x2: number;
  y1: number;
  y2: number;
}

export interface SnapTarget {
  axis: 'x' | 'y';
  spanEnd: number;
  spanStart: number;
  value: number;
}

export interface SnapMoveResult {
  dx: number;
  dy: number;
  guides: readonly GuideLine[];
  snappedX: boolean;
  snappedY: boolean;
}

export interface SnapResizeResult {
  guides: readonly GuideLine[];
  rect: LayerRect;
  snappedX: boolean;
  snappedY: boolean;
}

function normalizeZero(value: number): number {
  return value === 0 ? 0 : value;
}

function clampCoord(value: number): number {
  if (!Number.isFinite(value)) {
    return 0;
  }
  return normalizeZero(Math.min(Math.max(value, -DOCUMENT_LIMIT), DOCUMENT_LIMIT));
}

function sameGuide(left: GuideLine, right: GuideLine): boolean {
  const sameStart = left.x1 === right.x1 && left.y1 === right.y1;
  const sameEnd = left.x2 === right.x2 && left.y2 === right.y2;
  return sameStart && sameEnd;
}

export function sameGuides(left: readonly GuideLine[], right: readonly GuideLine[]): boolean {
  if (left.length !== right.length) {
    return false;
  }
  return left.every((line, index) => sameGuide(line, right[index]));
}

/** Collects document-space snap lines for the visible viewport and every unselected element. */
export function collectSnapTargets(
  viewportBounds: LayerRect,
  view: View,
  otherElements: readonly DocumentElement[],
): SnapTarget[] {
  const targets: SnapTarget[] = [];
  const validViewport = viewportBounds.width > 0 && viewportBounds.height > 0 && view.zoom > 0;
  if (validViewport) {
    const left = clampCoord(view.origin.x);
    const top = clampCoord(view.origin.y);
    const right = clampCoord(view.origin.x + viewportBounds.width / view.zoom);
    const bottom = clampCoord(view.origin.y + viewportBounds.height / view.zoom);
    const centerX = normalizeZero((left + right) / 2);
    const centerY = normalizeZero((top + bottom) / 2);

    targets.push(
      { axis: 'x', spanEnd: bottom, spanStart: top, value: left },
      { axis: 'x', spanEnd: bottom, spanStart: top, value: centerX },
      { axis: 'x', spanEnd: bottom, spanStart: top, value: right },
      { axis: 'y', spanEnd: right, spanStart: left, value: top },
      { axis: 'y', spanEnd: right, spanStart: left, value: centerY },
      { axis: 'y', spanEnd: right, spanStart: left, value: bottom },
    );
  }

  for (const element of otherElements) {
    const box = rotatedElementBounds(element);
    if (!box) {
      continue;
    }
    const left = clampCoord(box.x);
    const top = clampCoord(box.y);
    const right = clampCoord(box.x + box.width);
    const bottom = clampCoord(box.y + box.height);
    const centerX = normalizeZero((left + right) / 2);
    const centerY = normalizeZero((top + bottom) / 2);

    targets.push(
      { axis: 'x', spanEnd: bottom, spanStart: top, value: left },
      { axis: 'x', spanEnd: bottom, spanStart: top, value: centerX },
      { axis: 'x', spanEnd: bottom, spanStart: top, value: right },
      { axis: 'y', spanEnd: right, spanStart: left, value: top },
      { axis: 'y', spanEnd: right, spanStart: left, value: centerY },
      { axis: 'y', spanEnd: right, spanStart: left, value: bottom },
    );
  }

  return targets;
}

interface AxisSnap {
  distance: number;
  offset: number;
  value: number;
}

interface AxisSnapPair {
  x: AxisSnap | null;
  y: AxisSnap | null;
}

function pickCloserAxis(x: AxisSnap | null, y: AxisSnap | null): AxisSnapPair {
  if (x === null) {
    return { x, y };
  }
  if (y === null) {
    return { x, y };
  }
  return x.distance <= y.distance ? { x, y: null } : { x: null, y };
}

function bestAxisSnap(
  anchors: readonly number[],
  targets: readonly SnapTarget[],
  axis: 'x' | 'y',
  tolerance: number,
): AxisSnap | null {
  let best: AxisSnap | null = null;
  for (const target of targets) {
    if (target.axis !== axis) {
      continue;
    }
    for (const anchor of anchors) {
      const offset = target.value - anchor;
      const distance = Math.abs(offset);
      const withinTolerance = distance <= tolerance;
      const closer = best === null || distance < best.distance;
      if (withinTolerance && closer) {
        best = { distance, offset, value: target.value };
      }
    }
  }
  return best;
}

function buildGuidesForAxis(
  axis: 'x' | 'y',
  snappedValue: number,
  movingBox: LayerRect,
  targets: readonly SnapTarget[],
): GuideLine[] {
  let spanStart = axis === 'x' ? movingBox.y : movingBox.x;
  let spanEnd = axis === 'x' ? movingBox.y + movingBox.height : movingBox.x + movingBox.width;
  let matched = false;

  for (const target of targets) {
    const sameAxis = target.axis === axis;
    const sameCoord = Math.abs(target.value - snappedValue) <= MATCH_EPSILON;
    if (sameAxis && sameCoord) {
      matched = true;
      spanStart = Math.min(spanStart, target.spanStart);
      spanEnd = Math.max(spanEnd, target.spanEnd);
    }
  }

  if (!matched) {
    return [];
  }

  const coord = clampCoord(snappedValue);
  const start = clampCoord(spanStart);
  const end = clampCoord(spanEnd);
  if (axis === 'x') {
    return [{ x1: coord, x2: coord, y1: start, y2: end }];
  }
  return [{ x1: start, x2: end, y1: coord, y2: coord }];
}

/** Snaps a move delta (dx, dy) against canvas and other elements' edges and centers. */
export function snapMove(
  movingBounds: LayerRect,
  rawDx: number,
  rawDy: number,
  targets: readonly SnapTarget[],
  view: View = IDENTITY_VIEW,
  disabled = false,
): SnapMoveResult {
  const noSnap = disabled || targets.length === 0 || view.zoom <= 0;
  if (noSnap) {
    return { dx: rawDx, dy: rawDy, guides: [], snappedX: false, snappedY: false };
  }

  const tolerance = SNAP_THRESHOLD_CSS / view.zoom;
  const rawX = movingBounds.x + rawDx;
  const rawY = movingBounds.y + rawDy;
  const xAnchors = [rawX, rawX + movingBounds.width / 2, rawX + movingBounds.width];
  const yAnchors = [rawY, rawY + movingBounds.height / 2, rawY + movingBounds.height];

  const snapX = bestAxisSnap(xAnchors, targets, 'x', tolerance);
  const snapY = bestAxisSnap(yAnchors, targets, 'y', tolerance);

  const dx = snapX ? rawDx + snapX.offset : rawDx;
  const dy = snapY ? rawDy + snapY.offset : rawDy;
  const snappedBox: LayerRect = {
    height: movingBounds.height,
    width: movingBounds.width,
    x: movingBounds.x + dx,
    y: movingBounds.y + dy,
  };

  const guides: GuideLine[] = [];
  if (snapX) {
    guides.push(...buildGuidesForAxis('x', snapX.value, snappedBox, targets));
  }
  if (snapY) {
    guides.push(...buildGuidesForAxis('y', snapY.value, snappedBox, targets));
  }

  return {
    dx: normalizeZero(dx),
    dy: normalizeZero(dy),
    guides: guides.slice(0, MAX_GUIDE_LINES),
    snappedX: snapX !== null,
    snappedY: snapY !== null,
  };
}

const WEST_HANDLES: readonly ResizeHandle[] = ['nw', 'sw', 'w'];
const EAST_HANDLES: readonly ResizeHandle[] = ['e', 'ne', 'se'];
const NORTH_HANDLES: readonly ResizeHandle[] = ['n', 'ne', 'nw'];
const SOUTH_HANDLES: readonly ResizeHandle[] = ['s', 'se', 'sw'];

function handleAffectsWest(handle: ResizeHandle): boolean {
  return WEST_HANDLES.includes(handle);
}

function handleAffectsEast(handle: ResizeHandle): boolean {
  return EAST_HANDLES.includes(handle);
}

function handleAffectsNorth(handle: ResizeHandle): boolean {
  return NORTH_HANDLES.includes(handle);
}

function handleAffectsSouth(handle: ResizeHandle): boolean {
  return SOUTH_HANDLES.includes(handle);
}

function activeAnchorX(rect: LayerRect, west: boolean, east: boolean): number | null {
  if (west) {
    return rect.x;
  }
  if (east) {
    return rect.x + rect.width;
  }
  return null;
}

function activeAnchorY(rect: LayerRect, north: boolean, south: boolean): number | null {
  if (north) {
    return rect.y;
  }
  if (south) {
    return rect.y + rect.height;
  }
  return null;
}

function isValidRect(rect: LayerRect): boolean {
  const validSize = rect.width >= MIN_ELEMENT_SIZE && rect.height >= MIN_ELEMENT_SIZE;
  const validMin = rect.x >= -DOCUMENT_LIMIT && rect.y >= -DOCUMENT_LIMIT;
  const validMax = rect.x + rect.width <= DOCUMENT_LIMIT && rect.y + rect.height <= DOCUMENT_LIMIT;
  return validSize && validMin && validMax;
}

/** Snaps active moving edges of an axis-aligned resize rectangle while keeping Shift/Alt constraints intact. */
export function snapResize(
  startBounds: LayerRect,
  candidateRect: LayerRect,
  handle: ResizeHandle,
  targets: readonly SnapTarget[],
  view: View = IDENTITY_VIEW,
  modifiers: ResizeModifiers = NO_MODIFIERS,
  disabled = false,
): SnapResizeResult {
  const noSnap = disabled || targets.length === 0 || view.zoom <= 0;
  if (noSnap) {
    return { guides: [], rect: candidateRect, snappedX: false, snappedY: false };
  }

  const tolerance = SNAP_THRESHOLD_CSS / view.zoom;
  const west = handleAffectsWest(handle);
  const east = handleAffectsEast(handle);
  const north = handleAffectsNorth(handle);
  const south = handleAffectsSouth(handle);

  const xAnchor = activeAnchorX(candidateRect, west, east);
  const yAnchor = activeAnchorY(candidateRect, north, south);

  let snapX = xAnchor === null ? null : bestAxisSnap([xAnchor], targets, 'x', tolerance);
  let snapY = yAnchor === null ? null : bestAxisSnap([yAnchor], targets, 'y', tolerance);

  // Under Shift aspect lock, pick the closer snapped axis so aspect ratio never breaks.
  if (modifiers.shift) {
    const chosen = pickCloserAxis(snapX, snapY);
    snapX = chosen.x;
    snapY = chosen.y;
  }

  const noAxisSnapped = snapX === null && snapY === null;
  if (noAxisSnapped) {
    return { guides: [], rect: candidateRect, snappedX: false, snappedY: false };
  }

  let { height, width, x, y } = candidateRect;
  const centerX = startBounds.x + startBounds.width / 2;
  const centerY = startBounds.y + startBounds.height / 2;
  const ratio = startBounds.width / startBounds.height;

  if (snapX !== null) {
    if (modifiers.alt) {
      const half = Math.abs(snapX.value - centerX);
      width = Math.max(MIN_ELEMENT_SIZE, half * 2);
      x = centerX - width / 2;
    } else if (west) {
      const right = candidateRect.x + candidateRect.width;
      const nextWidth = right - snapX.value;
      if (nextWidth >= MIN_ELEMENT_SIZE) {
        x = snapX.value;
        width = nextWidth;
      } else {
        snapX = null;
      }
    } else if (east) {
      const nextWidth = snapX.value - candidateRect.x;
      if (nextWidth >= MIN_ELEMENT_SIZE) {
        width = nextWidth;
      } else {
        snapX = null;
      }
    }

    const keepRatioX = modifiers.shift && snapX !== null;
    if (keepRatioX) {
      height = width / ratio;
      if (modifiers.alt) {
        y = centerY - height / 2;
      } else if (north) {
        y = startBounds.y + startBounds.height - height;
      } else if (!south) {
        y = centerY - height / 2;
      }
    }
  }

  if (snapY !== null) {
    if (modifiers.alt) {
      const half = Math.abs(snapY.value - centerY);
      height = Math.max(MIN_ELEMENT_SIZE, half * 2);
      y = centerY - height / 2;
    } else if (north) {
      const bottom = candidateRect.y + candidateRect.height;
      const nextHeight = bottom - snapY.value;
      if (nextHeight >= MIN_ELEMENT_SIZE) {
        y = snapY.value;
        height = nextHeight;
      } else {
        snapY = null;
      }
    } else if (south) {
      const nextHeight = snapY.value - candidateRect.y;
      if (nextHeight >= MIN_ELEMENT_SIZE) {
        height = nextHeight;
      } else {
        snapY = null;
      }
    }

    const keepRatioY = modifiers.shift && snapY !== null;
    if (keepRatioY) {
      width = height * ratio;
      if (modifiers.alt) {
        x = centerX - width / 2;
      } else if (west) {
        x = startBounds.x + startBounds.width - width;
      } else if (!east) {
        x = centerX - width / 2;
      }
    }
  }

  const nextRect: LayerRect = {
    height: normalizeZero(height),
    width: normalizeZero(width),
    x: normalizeZero(x),
    y: normalizeZero(y),
  };
  if (!isValidRect(nextRect)) {
    return { guides: [], rect: candidateRect, snappedX: false, snappedY: false };
  }

  const guides: GuideLine[] = [];
  if (snapX !== null) {
    guides.push(...buildGuidesForAxis('x', snapX.value, nextRect, targets));
  }
  if (snapY !== null) {
    guides.push(...buildGuidesForAxis('y', snapY.value, nextRect, targets));
  }

  return {
    guides: guides.slice(0, MAX_GUIDE_LINES),
    rect: nextRect,
    snappedX: snapX !== null,
    snappedY: snapY !== null,
  };
}
