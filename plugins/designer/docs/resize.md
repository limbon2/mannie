# Resize

|              |                                                                                                                                                                              |
| ------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                                                     |
| Last updated | 2026-12-03                                                                                                                                                                   |
| Part of      | [Designer](README.md)                                                                                                                                                        |
| Related      | [Canvas controls](canvas-controls.md), [Move](move.md), [Canvas selection](selection.md), [Geometry fields](geometry-fields.md), [Persisted document](persisted-document.md) |

## Intent

The owner can pull any corner or edge of the selected rectangle on the native canvas to resize it directly. Holding Shift keeps the starting aspect ratio, and holding Alt resizes around the center, both separately and together.

## Behavior

- Selecting the rectangle draws four square corner handles above the selection outline on the native canvas. Each handle keeps its CSS-pixel size across zoom changes and scales with the display scale factor.
- Hovering a corner or edge of the selected rectangle switches the pointer cursor to the matching diagonal, vertical or horizontal resize cursor. When a handle overlaps another element, the handle wins over the element.
- Dragging a corner handle resizes the rectangle around the opposite corner. Dragging an edge handle resizes one axis around the opposite edge and keeps the other axis unchanged.
- Movement below 3 CSS pixels starts no resize and writes nothing, while keeping the rectangle selected when a handle is clicked without dragging.
- The rectangle cannot invert or shrink below 1 document unit on either axis, and every edge stays within -32,768 through 32,768.
- Holding Shift during any corner or edge resize keeps the rectangle's starting aspect ratio, including when the pointer crosses an axis or reaches a document boundary. The minimum dimension stays at least 1 document unit on both axes.
- Holding Alt during any corner or edge resize keeps the rectangle's center fixed. Alt combines with Shift to resize around the center while preserving the aspect ratio and document bounds. Toggling Shift or Alt mid-drag updates the live preview immediately without moving the pointer.
- Pointer capture keeps a resize coherent outside the rectangle and viewport. Releasing saves all changed geometry fields once, and releasing at the starting geometry writes nothing.
- Pressing Escape, losing pointer capture, opening a covering overlay, resizing the viewport, blurring the window or switching projects during a resize cancels the gesture, restores the starting geometry, keeps the selection when the viewport stays open and writes nothing.
- The X, Y, Width and Height fields reflect the live dimensions during a resize and remain the keyboard path for resizing. A failed save restores the confirmed rectangle and offers the document retry action against the same revision.

## Fit

Resize reuses the existing document geometry limits, revision check and geometry preview and commit commands. The SDK `graphics` major 2 service gains an additive `Handle` overlay variant (`GraphicsHandle`) so the desktop host draws fixed-screen-size corner handles in the same scene snapshot above the selection outline ([ADR-0087](../../../docs/adr/0087-draw-bounded-graphics-scenes-in-document-coordinates.md), decision 2; [Designer storage decision](adr/0002-store-each-projects-canvas-elements.md)). The plugin validates every geometry command before drawing, so invalid dimensions are refused by the plugin before reaching the host.

## Design

- `crates/mannie-plugin-sdk/src/services/graphics.rs` adds `GraphicsHandle` and `GraphicsOverlay::Handle`, validated against `[-32768, 32768]` and CSS size bounds `[1, 64]`.
- `apps/desktop/core/src/graphics/windows/geometry.rs` and `renderer.rs` project handle centers with the scene view transform and size each handle in CSS pixels scaled only by display scale, painted with a solid fill and two-device-pixel stroke above `RectangleOutline`.
- `plugins/designer/crates/mannie-designer/src/viewport/session.rs` appends the four corner handles to `scene.overlays` whenever the rectangle is selected.
- `ui/utils/canvas-resize.ts` holds pure hit testing (`hitResizeHandle`, `hitCanvasTarget`), cursor mapping (`handleCursor`), geometry calculations (`resizedRectangle`) and the resize reducer (`reduceResize`) over plain pointer and modifier events.
- `ProjectViewport` drives handle hover cursors, live previews through `set_viewport_geometry`, live Shift and Alt modifier updates and single atomic commits through `commit_viewport_geometry`.
- `DesignerViewport.svelte` adapts DOM pointer and window modifier key events, exposes `data-designer-cursor`, `data-designer-handle` and `data-designer-resizing` for cursor styling and inspection, and updates `designer_canvas_instructions` in `messages/en.json`.

## Acceptance

- SDK and desktop-core Rust tests verify `GraphicsHandle` protocol round-tripping, coordinate and size validation, projection across 0.5, 1 and 4 zoom and raster pixel checks showing fixed screen size above the outline.
- Designer Rust tests verify the four corner handles track selection and preview geometry, stay valid at full document limits and that invalid resizes are refused by the plugin before reaching the graphics host.
- Pure Vitest tests cover corner and edge hit testing at 0.5, 1 and 4 zoom, handle priority over overlapping elements, corner anchors, single-axis edge resizing, minimum size without inversion, Shift aspect-ratio preservation across axis crossings and bounds, Alt centered resizing, Shift+Alt combined resizing and reducer threshold, modifier and cancel paths.
- Viewport state tests cover hover cursors, preview coalescing, single-write commits, mid-drag Shift and Alt toggles, Escape, lost capture, overlay and resize cancellation and failed-commit rollback and retry.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies native corner handle pixels, corner and edge resizes, minimum-size clamping without inversion, Shift constrained resize, Alt centered resize, Shift+Alt combined resize, Escape and lost-capture rollback, single-revision commits and persistence across reload.
