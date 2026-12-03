# Rotate a selection

|              |                                                                                                       |
| ------------ | ----------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                              |
| Last updated | 2026-12-03                                                                                            |
| Part of      | [Designer](README.md)                                                                                 |
| Related      | [Canvas controls](canvas-controls.md), [Rotate](rotate.md), [Resize a selection](resize-selection.md) |

## Intent

Dragging the aggregate rotation handle above a multi-selection's bounding box, or entering an angle in the Angle field, rotates every selected element about the aggregate center while keeping their relative positions and rotating hit testing to match.

## Behavior

- Selecting two or more elements draws a rotation stem and circular rotation handle 24 CSS pixels above the top center of the aggregate bounding box, alongside each member's outline, the aggregate outline and the four corner handles.
- Hovering the aggregate rotation handle shows a `grab` cursor, and dragging past 3 CSS pixels shows `grabbing` and rotates every member's center about the aggregate center while adding the same delta angle to each member's rotation.
- Holding Shift snaps the angle to 15-degree increments and toggles live mid-drag.
- Editing the Angle field while multiple elements are selected rotates the group about its aggregate center using the same `rotatedSelection` calculation as the handle. When all selected members share the same angle, the field displays that shared angle; when members hold mixed angles, the field starts at `0` and applies the entered angle as a group rotation delta.
- Hit testing after rotation follows every member's rotated rectangle.
- One completed rotation commits all members atomically through `commit_viewport_transforms` and records one undo entry.
- Pressing Escape, losing pointer capture, resizing or hiding cancels the rotation and restores every member without writing to SQLite.

## Fit

Designer reuses `set_viewport_transforms` and `commit_viewport_transforms` and extends `push_multi_selection_overlays` in `session.rs` to draw the aggregate rotation stem and circular handle within `MAX_OVERLAYS`.

## Design

- `plugins/designer/crates/mannie-designer/src/viewport/session.rs` reserves seven aggregate overlay slots in `push_multi_selection_overlays` and appends the aggregate rotation stem `GraphicsOverlay::Line` and round `GraphicsOverlay::Handle`.
- `plugins/designer/ui/utils/canvas-rotate.ts` adds `rotatedSelection`, `commonRotation` and `reduceGroupRotate` with Shift 15-degree snapping and document-limit clamping.
- `plugins/designer/ui/state/viewport.svelte.ts` and `GeometryFields.svelte` wire aggregate rotation handle hover, dragging, live Shift snapping and multi-selection Angle field editing.

## Acceptance

- Rust unit and plugin tests verify multi-selection scenes include the aggregate rotation stem and round handle at top center with a `-24` CSS pixel offset while respecting `MAX_OVERLAYS`.
- Pure Node and viewport state tests verify member centers and angles rotate about the aggregate center, relative spacing holds, Angle field edits match handle drags, hit testing follows rotated shapes and one undo restores all members.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies rotating a multi-selection via the aggregate rotation handle, checking the Angle field and restoring all members with one undo.
