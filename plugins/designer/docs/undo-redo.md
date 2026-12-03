# Undo and redo

|              |                                                                                                                                                                 |
| ------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                                        |
| Last updated | 2026-12-03                                                                                                                                                      |
| Part of      | [Designer](README.md)                                                                                                                                           |
| Related      | [Canvas controls](canvas-controls.md), [Move](move.md), [Resize](resize.md), [Geometry fields](geometry-fields.md), [Persisted document](persisted-document.md) |

## Intent

The owner can undo and redo edits to a project's canvas from the keyboard or from buttons beside the canvas. Each completed move, resize, geometry field edit or fill change is one history entry that reverses or reapplies through the saved document commands.

## Behavior

- Every committed edit to an element's geometry or fill adds one entry to the active project's undo stack and clears its redo stack.
- One finished drag, one finished resize, one coalesced arrow-key nudge run, one committed geometry field change or one committed fill change records one entry. A cancelled gesture or an edit that leaves the value unchanged records nothing.
- Undo restores the previous confirmed geometry or fill through the ordinary commit commands and moves the entry to the redo stack. Redo reapplies the entry and returns it to the undo stack.
- Pressing Ctrl+Z (or Cmd+Z on macOS) triggers Undo, and pressing Ctrl+Shift+Z, Ctrl+Y (or Cmd+Shift+Z on macOS) triggers Redo when focus is outside an editable text input. Undo and Redo buttons sit above the canvas and stay disabled when their stack is empty, when an edit is blocked by a document error or while a pointer gesture is active.
- If an undo or redo runs while an arrow-key nudge is pending, the pending nudge commits first and then reverses in order.
- Each project keeps its own history stack in memory for the current window session. Switching projects and returning preserves each project's separate stacks. Reloading the window or restarting the app starts with empty stacks.
- Each project keeps at most 100 undo entries. Adding an entry past the limit drops the oldest entry.
- A failed commit command adds no entry. A failed undo or redo leaves both stacks unchanged, restores the confirmed state on the canvas and offers the document's retry action.

## Fit

Undo and redo live in the Designer UI and apply inverses through the existing `commit_viewport_geometry` and `commit_viewport_color` commands against the current document revision. No store migration, new IPC command or graphics contract change is needed. [Canvas controls](canvas-controls.md), [Designer storage decision](adr/0002-store-each-projects-canvas-elements.md).

## Design

- `ui/utils/canvas-history.ts` defines the pure, bounded `HistoryStack<T>` data structure (`MAX_HISTORY_ENTRIES = 100`) and transition helpers (`pushHistory`, `peekUndo`, `peekRedo`, `commitUndo`, `commitRedo`) plus keyboard shortcut detection (`historyShortcutOf`).
- `ui/state/canvas-history.svelte.ts` holds per-project history stacks in window-session memory so switching projects keeps histories isolated and a page reload clears them.
- `ProjectViewport` records one `CanvasHistoryEntry` after each confirmed commit succeeds, serializes `undo()` and `redo()` through its commit queue, commits stack transitions only after the ordinary command succeeds, and syncs the slider hue, geometry fields and native canvas from the returned snapshot.
- `DesignerViewport.svelte` renders Undo and Redo buttons using `@mannie/plugin-sdk/components/button` with `undo-2` and `redo-2` icons, wires global keyboard shortcuts when focus is outside editable text controls, and adds `designer_undo` and `designer_redo` to `messages/en.json`.

## Acceptance

- Pure Node tests in `tests/ui/canvas-history.test.ts` verify pushing, undoing, redoing, clearing redo after a new edit, capping at 100 entries by dropping the oldest entry, no-op handling on empty stacks and keyboard shortcut matching.
- Viewport state tests in `tests/ui/state/viewport.test.ts` verify ten mixed edits undoing and redoing in exact order, cancelled and no-op gestures adding no entries, per-project isolation across switches, failed edit and failed undo commands leaving history unchanged, retry recovery, and flushing a pending nudge before undo.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies ten mixed geometry and fill edits undoing and redoing on the visible canvas with toolbar buttons and keyboard shortcuts, per-project history isolation, clearing redo on a new edit, and clearing history on page reload.
