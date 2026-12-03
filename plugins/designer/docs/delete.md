# Delete

|              |                                                                                                                                                                                                                                                                 |
| ------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                                                                                                                                        |
| Last updated | 2026-12-03                                                                                                                                                                                                                                                      |
| Part of      | [Designer](README.md)                                                                                                                                                                                                                                           |
| Related      | [Canvas controls](canvas-controls.md), [Add a rectangle](add-rectangle.md), [Layers list](layers-list.md), [Designer ADR-0002](adr/0002-store-each-projects-canvas-elements.md), [ADR-0048](../../../docs/adr/0048-erase-what-plugins-delete-from-the-store.md) |

## Intent

The owner can remove the selected element from the toolbar, canvas or Layers list using Delete, Backspace or the Delete button, undo the removal back to the element's original stacking position and continue working cleanly when the last element is removed.

## Behavior

- Pressing Delete or Backspace outside text inputs and dialogs, or activating the toolbar "Delete" button, removes the selected element in one erasing store transaction (`Durability::Erase`) and records one undo history entry.
- The toolbar "Delete" button is disabled when nothing is selected or while a pointer gesture is active.
- Undoing a deletion restores the element with its original ID, geometry, rotation, fill and exact stacking position and selects it again. Redoing erases it again.
- Deleting the last element leaves a usable empty document (`elements: []`, `revision > 0`): the native canvas clears, the Layers list shows its empty state, Fit explains that the canvas is empty and Add rectangle / Rectangle tool stay ready to create new elements.
- Reopening or reloading a saved empty document keeps it empty instead of seeding a new rectangle ([Designer ADR-0002](adr/0002-store-each-projects-canvas-elements.md)).
- Focus stays on the canvas when deleting from the canvas, or moves cleanly to the canvas or the "Add rectangle" button when the focused Delete button becomes disabled or the focused Layers row is removed.

## Fit

Deletion uses the existing `delete_viewport_elements` (`Durability::Erase`) and `create_viewport_element` (with explicit `elementId` and `stackingPosition`) commands from [Add a rectangle](add-rectangle.md). No store migration or graphics contract change is needed.

## Design

- `ui/utils/canvas-elements.ts` adds `deleteShortcutOf` matching Delete and Backspace without modifiers.
- `ui/utils/canvas-history.ts` adds `{ deleted: IndexedElement; kind: 'delete' }` to `CanvasHistoryEntry`.
- `ProjectViewport` adds `canDelete`, `deleteSelected()` and undo/redo handling for `kind: 'delete'` entries.
- `DesignerViewport.svelte` adds the Delete toolbar button (`data-designer-delete`), wires Delete / Backspace in `handleWindowKeyDown`, keeps or restores keyboard focus after deletion and announces empty-canvas status in the selection live region.
- `LayersList.svelte` handles Delete / Backspace on focused layer rows and hands focus cleanly to the next remaining row or to "Add rectangle" when the last layer is deleted.

## Acceptance

- Pure Node tests verify `deleteShortcutOf` matching and modifier rejection.
- Viewport state tests verify deleting a middle element of three, undoing restores it at index 1 with its exact ID and geometry, redoing removes it again, and deleting the last element leaves an empty document with `hasElements === false`.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies deleting via Backspace / Delete / toolbar button, restoring original stacking position on undo, deleting the last element with valid focus and reloading a saved empty project so it opens empty.
