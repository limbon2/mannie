# Add a rectangle

|              |                                                                                                                                                                                                                                                                                         |
| ------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                                                                                                                                                                |
| Last updated | 2026-12-03                                                                                                                                                                                                                                                                              |
| Part of      | [Designer](README.md)                                                                                                                                                                                                                                                                   |
| Related      | [Canvas controls](canvas-controls.md), [Designer ADR-0002](adr/0002-store-each-projects-canvas-elements.md), [ADR-0048](../../../docs/adr/0048-erase-what-plugins-delete-from-the-store.md), [ADR-0087](../../../docs/adr/0087-draw-bounded-graphics-scenes-in-document-coordinates.md) |

## Intent

The owner can add a new rectangle to a project's canvas from the toolbar or keyboard. The rectangle receives its own stable ID, renders in stacking order, persists across reloads and restarts, becomes selected immediately and can be removed with one undo.

## Behavior

- Activating "Add rectangle" in the toolbar or pressing Shift+R outside text inputs and dialogs creates a new 240 by 160 rectangle at the top of the stacking order, saves it in one store transaction and selects it.
- When the document already has elements, the new rectangle opens offset by (+24, +24) document units from the selected element (or from the topmost element when nothing is selected), clamped to document bounds. If that position would lie outside the visible viewport, or if the canvas is empty, it opens centered in the visible viewport and clamped to document bounds.
- Each rectangle gets a plugin-generated UUIDv7 ID. Both rectangles render in stacking order and persist across reloads and restarts.
- Undoing an added rectangle erases it from the store with `Durability::Erase` ([ADR-0048](../../../docs/adr/0048-erase-what-plugins-delete-from-the-store.md)) and restores the previous elements. Redoing restores it with the same ID, geometry, fill and stacking position.
- An initialized document (`document_revision > 0`) with zero elements stays empty on reload instead of seeding a new rectangle ([Designer ADR-0002](adr/0002-store-each-projects-canvas-elements.md)).
- Creating past the scene limit of 1,024 elements is refused with an actionable error before reaching the graphics host.

## Fit

This feature moves `DocumentSnapshot` from a single element to an ordered list `elements` (in stacking order) and adds `create_viewport_element` and `delete_viewport_elements` to the Designer plugin's IPC commands. `set_viewport_color` gains `elementId` so color previews target one element at a time. No new database migration or graphics service change is needed.

## Design

- `document.rs` changes `DocumentSnapshot` to `{ revision, elements }` and `store.rs` removes `LIMIT 2` from `SELECT_DOCUMENT`, allows initialized empty documents, adds `create_element` (`Durability::Full`) and adds `delete_elements` (`Durability::Erase`).
- `viewport.rs` and `viewport/session.rs` paint all elements in stacking order, apply previews to the targeted element ID, draw selection chrome for the selected element above all shapes, and enforce `MAX_SHAPES` (`1024`).
- `ui/utils/canvas-elements.ts` computes deterministic visible placement (`nextAddedElement`) and matches `Shift+R` (`addRectangleShortcutOf`).
- `ui/utils/canvas-selection.ts` hit-tests `elements` from topmost to bottommost.
- `ui/state/viewport.svelte.ts` and `ui/components/DesignerViewport.svelte` add `addRectangle`, the toolbar button (`data-designer-add-rectangle`), `Shift+R` handling and undo/redo support for created elements.

## Acceptance

- Rust tests in `store/tests.rs` and `tests/plugin.rs` verify multi-element persistence, distinct IDs, stacking order, initialized empty documents staying empty, `Durability::Erase` deletion and enforcing the 1,024-element limit.
- Node and viewport state tests verify deterministic offset placement, viewport-centered fallback, `Shift+R` shortcut matching, selecting the newly created rectangle and single-step undo and redo.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies adding a rectangle via toolbar and keyboard, distinct persisted IDs, rendering both rectangles after a reload and removing the added rectangle in one undo.
