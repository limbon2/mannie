# Rotate

|              |                                                                                                                                                                               |
| ------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                                                      |
| Last updated | 2026-12-03                                                                                                                                                                    |
| Part of      | [Designer](README.md)                                                                                                                                                         |
| Related      | [Canvas controls](canvas-controls.md), [Resize](resize.md), [Undo and redo](undo-redo.md), [Geometry fields](geometry-fields.md), [Persisted document](persisted-document.md) |

## Intent

The owner can rotate the selected rectangle about its center by dragging a rotation handle above its top edge or by typing an angle in degrees. Holding Shift during pointer rotation snaps to 15-degree increments, and pointer hit testing follows the rotated shape.

## Behavior

- Selecting a rectangle draws a circular rotation handle 24 CSS pixels above its rotated top edge, joined by a stem line, at a fixed screen size across zoom levels.
- Dragging the rotation handle rotates the rectangle live about its center and commits once on release, adding one undo history entry. Movement below 3 CSS pixels starts no rotation and keeps the rectangle selected.
- Holding Shift during a rotation drag snaps the angle to 15-degree increments. Toggling Shift mid-drag updates the live preview immediately.
- Pressing Escape, losing pointer capture, opening a covering overlay, resizing the viewport, blurring the window or switching projects cancels an active rotation, restores the starting angle and writes nothing.
- An Angle field beside X, Y, Width and Height previews valid entries live and saves on Enter or leaving the field. Values from -360 through 360 normalize into `[0, 360)`; invalid text shows an error message and leaves the saved angle unchanged.
- Pointer hit testing for clicking, dragging and corner or edge resizing follows the rotated rectangle rather than its original axis-aligned bounds.
- Rotation persists per element in the project's store across reloads and restarts, and undo and redo reverse and reapply rotation commits.

## Fit

The SDK `graphics` major 2 service gains additive fields on `GraphicsRectangle` (`rotation`) and `GraphicsHandle` (`offsetX`, `offsetY`, `rotation`, `round`) plus an additive `GraphicsOverlay::Line` variant for the rotation handle stem, keeping existing JSON payloads compatible ([ADR-0087](../../../docs/adr/0087-draw-bounded-graphics-scenes-in-document-coordinates.md)). Designer adds store migration 3 with a checked `rotation` column in `[0, 360)` and two rotation IPC commands validated by the plugin before reaching the host.

## Design

- `crates/mannie-plugin-sdk/src/services/graphics.rs` adds `rotation` on `GraphicsRectangle`, screen-space offset, rotation and `round` on `GraphicsHandle`, and `GraphicsLine` / `GraphicsOverlay::Line`, all validated with bounded coordinates, offsets and angles.
- `apps/desktop/core/src/graphics/windows/geometry.rs` and `renderer.rs` project anchored offsets, draw lines and circular handles, and rotate filled rectangles, outlines and square handles around their centers with Skia.
- `plugins/designer/crates/mannie-designer/src/store.rs` adds migration 3 (`rotation REAL NOT NULL DEFAULT 0 CHECK (rotation >= 0 AND rotation < 360)`) and `SET_ROTATION`.
- `plugins/designer/crates/mannie-designer/src/viewport.rs` and `session.rs` add `set_viewport_rotation` and `commit_viewport_rotation`, emit the rotated outline, stem line, four rotated corner handles and circular rotation handle when selected, and refuse out-of-range angles before drawing.
- `ui/utils/canvas-rotate.ts` implements angle normalization, input parsing, rotated geometry transforms, rotation handle hit testing and the pure `reduceRotate` reducer.
- `ui/utils/canvas-selection.ts` and `canvas-resize.ts` inverse-rotate pointer coordinates into the element's local frame so clicking, dragging, edge/corner hit testing and resizing follow the rotated shape.
- `GeometryFields.svelte`, `DesignerViewport.svelte`, `ProjectViewport` and `messages/en.json` add the Angle field, rotation handle interaction, live Shift snap updates, rotation history entries and accessible announcements.

## Acceptance

- SDK and desktop-core Rust tests verify protocol round-tripping, validation bounds and Skia raster pixels for rotated rectangles, stem lines and circular offset handles.
- Designer Rust tests verify migration 3, rotation persistence across reopen, preview and single-revision commit, no-op commits and refusal of invalid angles before the host.
- Pure Node tests in `tests/ui/canvas-rotate.test.ts`, `canvas-selection.test.ts` and `canvas-resize.test.ts` verify angle normalization, 15-degree Shift snapping, handle hit testing, rotated body hit testing, rotated resize geometry and reducer cancel/commit paths.
- Viewport state tests in `tests/ui/state/viewport.test.ts` verify handle rotation, Angle field preview/commit/validation, mid-drag Shift toggle, cancel rollback and undo/redo of rotation.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies rotating through the handle and Angle field, Shift snapping, hit testing at rotated pixels rather than old bounds, undo/redo and persistence across reload.
