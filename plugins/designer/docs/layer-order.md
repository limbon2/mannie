# Layer order

|              |                                                                                                                                                |
| ------------ | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                       |
| Last updated | 2026-12-03                                                                                                                                     |
| Part of      | [Designer](README.md)                                                                                                                          |
| Related      | [Canvas controls](canvas-controls.md), [Layers list](layers-list.md), [Overlap selection](overlap-selection.md), [Undo and redo](undo-redo.md) |

## Intent

The owner can move the selected element forward, backward, to the front or to the back in the stacking order so the painted pixels, overlap hit testing and the Layers list update together, survive restarts and undo in one step.

## Behavior

- Four layer-order actions appear in the Layers sidebar when elements exist: Bring forward (`Ctrl+]`), Send backward (`Ctrl+[`), Bring to front (`Ctrl+Shift+]`) and Send to back (`Ctrl+Shift+[`), with `Cmd` on macOS.
- Each action is disabled when nothing is selected, while a pointer gesture is active or when the element is already at that extreme of the stacking order.
- Reordering writes all updated `stacking_position` values and advances the document revision in one atomic `Durability::Full` store transaction and records one undo history entry.
- The native renderer paints in the new stacking order immediately, overlap hit testing follows the new topmost element and the Layers list reflects the new order.
- One undo restores the exact previous stacking order, and one redo reapplies the new order. The stored order persists across reloads and restarts.

## Fit

Layer order adds one plugin command `reorder_viewport_elements` (`{ projectId, lease, revision, order }`) and one SQL statement `SET_STACKING_POSITION` to the existing `designer_elements` table. No new migration or graphics service change is needed.

## Design

- `store.rs` adds `SET_STACKING_POSITION` and `reorder_elements`, validating that `order` is an exact permutation of the confirmed elements before updating all stacking positions in one transaction.
- `viewport.rs` and `viewport/session.rs` add `reorder_viewport_elements`, presenting the reordered scene before committing to the store and rolling back on storage failure.
- `ui/utils/canvas-layers.ts` adds `reorderedIds`, `canReorder` and `layerOrderShortcutOf`.
- `ui/utils/canvas-history.ts` adds `{ after, before, kind: 'order' }` to `CanvasHistoryEntry`.
- `ProjectViewport`, `LayersList.svelte` and `DesignerViewport.svelte` wire the four buttons, keyboard shortcuts and undo/redo path.

## Acceptance

- Rust tests verify atomic reordering, persistence across reopen, scene paint-order changes and refusal of duplicate, missing or stale IDs.
- Pure Node and viewport state tests verify all four operations, boundary disabling, overlap hit-test updates, keyboard shortcuts and single-step undo and redo.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies reordering two overlapping differently colored rectangles changes the rendered framebuffer pixels, overlap hit testing and Layers list order together, restores on undo and persists across reload.
