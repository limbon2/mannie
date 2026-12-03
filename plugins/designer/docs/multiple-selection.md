# Multiple selection

|              |                                                                                                                                                                                                    |
| ------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                                                                           |
| Last updated | 2026-12-03                                                                                                                                                                                         |
| Part of      | [Designer](README.md)                                                                                                                                                                              |
| Related      | [Canvas controls](canvas-controls.md), [Canvas selection](selection.md), [Layers list](layers-list.md), [ADR-0087](../../../docs/adr/0087-draw-bounded-graphics-scenes-in-document-coordinates.md) |

## Intent

Shift-clicking on the canvas or in the Layers list builds and edits a selection of several elements, drawing each member's outline and one aggregate bounding box on the native canvas and announcing the selection count and bounds.

## Behavior

- Holding Shift while clicking an element on the canvas or a row in the Layers list adds that element if it is unselected or removes it if it is already selected, leaving other selected elements untouched.
- Shift-clicking empty canvas keeps the current multi-selection intact. Plain clicking empty canvas or pressing Escape clears the selection without changing stored document data.
- When two or more elements are selected, the native scene draws each selected element's rotated outline and one axis-aligned aggregate bounding box enclosing all selected elements.
- Every selected row is marked active in the Layers list.
- The canvas status live region announces the count of selected rectangles and their aggregate bounding box coordinates and dimensions.
- Delete, Duplicate and Layer order operate atomically on the whole multi-selection as one history entry and one document revision bump.

## Fit

`set_viewport_selection` accepts `elementIds: string[]` (validated UUIDs, unique, bounded by `MAX_SHAPES`), so clearing sends an empty list and selecting one or more elements sends their IDs. `create_viewport_elements` creates or restores multiple elements in one transaction for multi-element duplicate and multi-element delete undo.

## Design

- `store.rs` adds `create_elements` to insert or restore multiple elements at exact stacking positions in one `Durability::Full` transaction with one revision bump.
- `viewport.rs` updates `SetViewportSelection` to carry `element_ids: Vec<String>` and adds `create_viewport_elements`.
- `viewport/session.rs` computes rotated bounding boxes (`rotated_bounding_box`, `aggregate_bounds`) and renders each selected member's outline plus one enclosing aggregate bounding-box outline when two or more elements are selected.
- `ui/utils/canvas-selection.ts` adds `rotatedElementBounds`, `selectionBounds`, `toggleSelectionId`, `sameSelection` and `nextMultiSelection`.
- `ui/state/viewport.svelte.ts`, `DesignerViewport.svelte` and `LayersList.svelte` track `selectedIds`, support Shift-click toggling in both surfaces, announce multi-selection counts and aggregate bounds, and route Delete, Duplicate and Layer order over the full selected set.

## Acceptance

- Rust tests verify multi-selection overlays (per-member rotated outlines plus one aggregate bounding box enclosing rotated corners), validation of duplicates and unknown IDs, and atomic batch creation and deletion.
- Pure Node and viewport state tests verify Shift-click adding and removing, empty-click clearing without store writes, aggregate bounds over rotated elements, multi-element delete/duplicate/layer-order undo and live announcements.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies Shift-click in both canvas and Layers list, multi-selection announcement, multi-element delete and undo, and zero document writes on selection changes.
