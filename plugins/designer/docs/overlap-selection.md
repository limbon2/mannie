# Overlap selection

|              |                                                                                                                                              |
| ------------ | -------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                     |
| Last updated | 2026-12-03                                                                                                                                   |
| Part of      | [Designer](README.md)                                                                                                                        |
| Related      | [Canvas controls](canvas-controls.md), [Canvas selection](selection.md), [Layers list](layers-list.md), [Rotate](rotate.md), [Zoom](zoom.md) |

## Intent

When several elements overlap on the canvas, clicking or dragging selects the topmost painted element under the pointer, agreeing with both the native renderer's stacking order and the sidebar's Layers list while preserving handle priority and empty-canvas clearing.

## Behavior

- Canvas hit testing inspects elements from the top of the stacking order (`elements.length - 1`) downward to the bottom (`0`), matching the reverse of the renderer's paint order and the top-to-bottom order of the Layers list.
- Each hit test transforms the pointer through the inverse camera view and each element's own rotation, so an area uncovered by rotating a topmost rectangle falls through to the element beneath it.
- In any overlap of three or more elements, clicking selects the topmost hit and updates the Layers list and geometry fields to match.
- Handles belonging to the currently selected element take priority over overlapping element bodies, so resizing or rotating an underlying selected rectangle stays reachable.
- Clicking empty canvas outside every element and active handle clears the selection on both the canvas and the Layers list.

## Fit

Overlap selection uses the stacking order of `DocumentSnapshot.elements`, `hitTopElement` in `ui/utils/canvas-selection.ts` and the `LayersList` order in `ui/utils/canvas-layers.ts`. No new IPC command or store migration is needed.

## Design

- `ui/utils/canvas-selection.ts` resolves pointer hits through `hitTopElement`, iterating `elements` in reverse paint order with camera and rotation inverse transforms.
- `ProjectViewport` checks active selection handles first in `beginDrag` and `select`, then delegates body hit testing to `hitTopElement` / `nextSelection`, synchronizing the active element, geometry fields and Layers list.

## Acceptance

- Pure Node tests in `tests/ui/canvas-selection.test.ts` verify every pairwise and triple overlap of three elements, rotated fall-through to a lower element, zoomed and panned hit testing and empty-canvas clearing.
- Viewport state tests in `tests/ui/state/viewport.test.ts` verify three overlapping elements select and drag the topmost hit, active resize handles win over an overlapping upper body and empty clicks clear selection.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies three overlapping rectangles select the topmost element in every overlap region, agree with the Layers list and clear on empty canvas.
