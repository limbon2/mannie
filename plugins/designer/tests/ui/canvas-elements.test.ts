import { describe, expect, it } from 'vitest';

import {
  ADD_OFFSET,
  addRectangleShortcutOf,
  clampElementPosition,
  DEFAULT_RECT_FILL,
  DEFAULT_RECT_HEIGHT,
  DEFAULT_RECT_WIDTH,
  deleteShortcutOf,
  duplicatedElement,
  duplicateShortcutOf,
  nextAddedElement,
} from '../../ui/utils/canvas-elements.js';
import { DOCUMENT_LIMIT } from '../../ui/utils/canvas-geometry.js';
import { IDENTITY_VIEW } from '../../ui/utils/canvas-selection.js';

const BOUNDS = { height: 400, width: 600, x: 0, y: 0 };

describe('adding new rectangles', () => {
  it('places the next rectangle at a deterministic visible offset from the selected or topmost element', () => {
    const first = {
      fill: '#ff0000',
      height: 160,
      id: 'first',
      rotation: 0,
      width: 240,
      x: 64,
      y: 64,
    };
    const second = {
      fill: '#00ff00',
      height: 120,
      id: 'second',
      rotation: 0,
      width: 180,
      x: 150,
      y: 120,
    };

    // With first selected, offsets from first.
    expect(nextAddedElement([first, second], 'first', BOUNDS, IDENTITY_VIEW)).toEqual({
      fill: DEFAULT_RECT_FILL,
      height: DEFAULT_RECT_HEIGHT,
      rotation: 0,
      width: DEFAULT_RECT_WIDTH,
      x: 64 + ADD_OFFSET,
      y: 64 + ADD_OFFSET,
    });

    // With nothing selected, offsets from the topmost element.
    expect(nextAddedElement([first, second], null, BOUNDS, IDENTITY_VIEW)).toEqual({
      fill: DEFAULT_RECT_FILL,
      height: DEFAULT_RECT_HEIGHT,
      rotation: 0,
      width: DEFAULT_RECT_WIDTH,
      x: 150 + ADD_OFFSET,
      y: 120 + ADD_OFFSET,
    });
  });

  it('centers in the visible viewport when empty or when the reference offset is off screen', () => {
    expect(nextAddedElement([], null, BOUNDS, IDENTITY_VIEW)).toEqual({
      fill: DEFAULT_RECT_FILL,
      height: DEFAULT_RECT_HEIGHT,
      rotation: 0,
      width: DEFAULT_RECT_WIDTH,
      x: 180,
      y: 120,
    });

    const farOff = {
      fill: '#ff0000',
      height: 160,
      id: 'far',
      rotation: 0,
      width: 240,
      x: 5000,
      y: 5000,
    };
    const panned = { origin: { x: 200, y: 100 }, zoom: 2 };
    // Viewport center in doc coordinates: (200 + 600/4, 100 + 400/4) = (350, 200).
    expect(nextAddedElement([farOff], 'far', BOUNDS, panned)).toEqual({
      fill: DEFAULT_RECT_FILL,
      height: DEFAULT_RECT_HEIGHT,
      rotation: 0,
      width: DEFAULT_RECT_WIDTH,
      x: 350 - DEFAULT_RECT_WIDTH / 2,
      y: 200 - DEFAULT_RECT_HEIGHT / 2,
    });
  });

  it('clamps element positions to document bounds and matches Shift+R', () => {
    expect(clampElementPosition(DOCUMENT_LIMIT, DOCUMENT_LIMIT, 240, 160)).toEqual({
      x: DOCUMENT_LIMIT - 240,
      y: DOCUMENT_LIMIT - 160,
    });
    expect(clampElementPosition(-DOCUMENT_LIMIT - 50, -DOCUMENT_LIMIT - 50, 240, 160)).toEqual({
      x: -DOCUMENT_LIMIT,
      y: -DOCUMENT_LIMIT,
    });

    const base = { altKey: false, ctrlKey: false, metaKey: false, shiftKey: false };
    expect(addRectangleShortcutOf({ ...base, key: 'R', shiftKey: true })).toBe(true);
    expect(addRectangleShortcutOf({ ...base, key: 'r', shiftKey: true })).toBe(true);
    expect(addRectangleShortcutOf({ ...base, key: 'r' })).toBe(false);
    expect(addRectangleShortcutOf({ ...base, ctrlKey: true, key: 'R', shiftKey: true })).toBe(false);
    expect(addRectangleShortcutOf({ ...base, altKey: true, key: 'R', shiftKey: true })).toBe(false);

    expect(deleteShortcutOf({ ...base, key: 'Delete' })).toBe(true);
    expect(deleteShortcutOf({ ...base, key: 'Backspace' })).toBe(true);
    expect(deleteShortcutOf({ ...base, ctrlKey: true, key: 'Delete' })).toBe(false);
    expect(deleteShortcutOf({ ...base, key: 'Delete', shiftKey: true })).toBe(false);
    expect(deleteShortcutOf({ ...base, isComposing: true, key: 'Backspace' })).toBe(false);

    expect(
      duplicatedElement({
        fill: '#00ff6a',
        height: 90,
        id: 'orig',
        rotation: 30,
        width: 150,
        x: 100,
        y: 80,
      }),
    ).toEqual({
      fill: '#00ff6a',
      height: 90,
      rotation: 30,
      width: 150,
      x: 100 + ADD_OFFSET,
      y: 80 + ADD_OFFSET,
    });
    expect(
      duplicatedElement({
        fill: '#ff2a00',
        height: 100,
        id: 'edge',
        rotation: 0,
        width: 100,
        x: DOCUMENT_LIMIT - 100,
        y: DOCUMENT_LIMIT - 100,
      }),
    ).toMatchObject({ x: DOCUMENT_LIMIT - 100, y: DOCUMENT_LIMIT - 100 });

    expect(duplicateShortcutOf({ ...base, ctrlKey: true, key: 'd' })).toBe(true);
    expect(duplicateShortcutOf({ ...base, key: 'D', metaKey: true })).toBe(true);
    expect(duplicateShortcutOf({ ...base, key: 'd' })).toBe(false);
    expect(duplicateShortcutOf({ ...base, ctrlKey: true, key: 'd', shiftKey: true })).toBe(false);
  });
});
