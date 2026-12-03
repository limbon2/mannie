# Duplicate

|              |                                                                                                                                |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------ |
| Status       | Building                                                                                                                       |
| Last updated | 2026-12-03                                                                                                                     |
| Part of      | [Designer](README.md)                                                                                                          |
| Related      | [Canvas controls](canvas-controls.md), [Add a rectangle](add-rectangle.md), [Delete](delete.md), [Undo and redo](undo-redo.md) |

## Intent

The owner can duplicate the selected element from the toolbar or with Ctrl+D (Cmd+D on macOS), creating an independent selected copy with a visible offset, its own stable ID, the source element's size, angle and fill, and single-step undo.

## Behavior

- Activating the toolbar "Duplicate" button or pressing Ctrl+D (Cmd+D on macOS) outside text inputs and dialogs creates a copy of the selected element offset by (+24, +24) document units, clamped to document bounds.
- The copy receives a new plugin-generated UUIDv7 ID, keeps the source element's width, height, rotation angle and fill, lands at the top of the stacking order and becomes the active selection.
- Editing the copy's position, size, angle or fill leaves the source element unchanged.
- One undo erases the copy and one redo restores it with the same ID and properties.
- The toolbar "Duplicate" button is disabled when nothing is selected or while a pointer gesture is active. Both the toolbar button and Ctrl+D call the same `duplicateSelected` action and prevent the browser bookmark shortcut.

## Fit

Duplication reuses `create_viewport_element` and the `create` history path from [Add a rectangle](add-rectangle.md). No new IPC command or store migration is needed.

## Design

- `ui/utils/canvas-elements.ts` adds `duplicatedElement(source)` (offset by `ADD_OFFSET`, clamped to document bounds, keeping width, height, normalized rotation and hue) and `duplicateShortcutOf` (`Ctrl/Cmd+D`).
- `ProjectViewport` adds `canDuplicate` and `duplicateSelected()`.
- `DesignerViewport.svelte` adds the Duplicate toolbar button (`data-designer-duplicate`) with `copy` icon, wires `Ctrl/Cmd+D` in `handleWindowKeyDown` (calling `event.preventDefault()`) and adds `designer_duplicate` to `messages/en.json`.

## Acceptance

- Pure Node tests in `tests/ui/canvas-elements.test.ts` verify offset placement, bounds clamping, geometry/rotation/fill preservation and `Ctrl/Cmd+D` shortcut matching.
- Viewport state tests verify duplicating creates a distinct ID, editing the copy leaves the original intact and one undo erases the copy.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies both the toolbar Duplicate button and Ctrl+D produce matching copies, editing the copy leaves the original unchanged and one undo removes the copy.
