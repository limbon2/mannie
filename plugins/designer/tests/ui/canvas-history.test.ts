import { describe, expect, it } from 'vitest';

import {
  canRedo,
  canUndo,
  commitRedo,
  commitUndo,
  emptyHistory,
  historyShortcutOf,
  MAX_HISTORY_ENTRIES,
  peekRedo,
  peekUndo,
  pushHistory,
} from '../../ui/utils/canvas-history.js';

describe('canvas history stack', () => {
  it('pushes, undoes, redoes and clears the redo branch on a new edit', () => {
    let stack = emptyHistory<string>();
    expect(canUndo(stack)).toBe(false);
    expect(canRedo(stack)).toBe(false);
    expect(peekUndo(stack)).toBeNull();
    expect(peekRedo(stack)).toBeNull();

    stack = pushHistory(stack, 'edit-1');
    stack = pushHistory(stack, 'edit-2');
    expect(canUndo(stack)).toBe(true);
    expect(canRedo(stack)).toBe(false);
    expect(peekUndo(stack)).toBe('edit-2');

    stack = commitUndo(stack);
    expect(peekUndo(stack)).toBe('edit-1');
    expect(peekRedo(stack)).toBe('edit-2');
    expect(canRedo(stack)).toBe(true);

    stack = commitRedo(stack);
    expect(peekUndo(stack)).toBe('edit-2');
    expect(canRedo(stack)).toBe(false);

    stack = commitUndo(stack);
    stack = pushHistory(stack, 'edit-3');
    expect(canRedo(stack)).toBe(false);
    expect(peekRedo(stack)).toBeNull();
    expect(stack.past).toEqual(['edit-1', 'edit-3']);
  });

  it('caps history at 100 entries by dropping the oldest entry', () => {
    let stack = emptyHistory<number>();
    for (let index = 1; index <= MAX_HISTORY_ENTRIES + 5; index += 1) {
      stack = pushHistory(stack, index);
    }
    expect(stack.past).toHaveLength(MAX_HISTORY_ENTRIES);
    expect(stack.past[0]).toBe(6);
    expect(stack.past.at(-1)).toBe(MAX_HISTORY_ENTRIES + 5);

    for (let index = 0; index < MAX_HISTORY_ENTRIES; index += 1) {
      stack = commitUndo(stack);
    }
    expect(canUndo(stack)).toBe(false);
    expect(stack.future).toHaveLength(MAX_HISTORY_ENTRIES);
    expect(peekRedo(stack)).toBe(6);
  });

  it('leaves empty stacks unchanged when committing undo or redo', () => {
    const empty = emptyHistory<string>();
    expect(commitUndo(empty)).toBe(empty);
    expect(commitRedo(empty)).toBe(empty);
  });

  it('matches undo and redo keyboard shortcuts across Windows and macOS modifiers', () => {
    const base = {
      altKey: false,
      ctrlKey: false,
      metaKey: false,
      shiftKey: false,
    };
    expect(historyShortcutOf({ ...base, ctrlKey: true, key: 'z' })).toBe('undo');
    expect(historyShortcutOf({ ...base, ctrlKey: true, key: 'Z' })).toBe('undo');
    expect(historyShortcutOf({ ...base, key: 'z', metaKey: true })).toBe('undo');
    expect(
      historyShortcutOf({
        ...base,
        ctrlKey: true,
        key: 'z',
        shiftKey: true,
      }),
    ).toBe('redo');
    expect(
      historyShortcutOf({
        ...base,
        key: 'Z',
        metaKey: true,
        shiftKey: true,
      }),
    ).toBe('redo');
    expect(historyShortcutOf({ ...base, ctrlKey: true, key: 'y' })).toBe('redo');
    expect(historyShortcutOf({ ...base, key: 'y', metaKey: true })).toBeNull();
    expect(
      historyShortcutOf({
        ...base,
        altKey: true,
        ctrlKey: true,
        key: 'z',
      }),
    ).toBeNull();
    expect(
      historyShortcutOf({
        ...base,
        ctrlKey: true,
        isComposing: true,
        key: 'z',
      }),
    ).toBeNull();
    expect(historyShortcutOf({ ...base, key: 'z' })).toBeNull();
  });
});
