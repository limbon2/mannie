# Resize a selection

|              |                                                                                                   |
| ------------ | ------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                          |
| Last updated | 2026-12-03                                                                                        |
| Part of      | [Designer](README.md)                                                                             |
| Related      | [Canvas controls](canvas-controls.md), [Resize](resize.md), [Move a selection](move-selection.md) |

## Intent

Dragging any corner or edge of a multi-selection's aggregate bounding box, or editing the aggregate Width or Height fields, scales every selected element together about the opposite handle while keeping every member above the 1-unit minimum size and inside document bounds.

## Behavior

- Selecting two or more elements draws four corner handles on the enclosing aggregate bounding box in addition to each member's outline and the aggregate outline.
- Hovering an aggregate corner or edge shows the matching resize cursor, and dragging past 3 CSS pixels scales every selected member proportionally to the aggregate box about the opposite handle.
- Holding Shift preserves the aggregate aspect ratio, and holding Alt scales about the aggregate center; both modifiers toggle live mid-drag.
- Editing the Width or Height field while multiple elements are selected routes through the same group scaling function as dragging the East or South aggregate handle.
- Scaling stops before any member drops below 1 by 1 document units or crosses `-32768` or `32768`.
- One completed handle drag or field edit commits all members atomically through `commit_viewport_transforms` and records one undo entry.
- Pressing Escape, losing pointer capture, resizing or hiding the surface cancels the resize and restores every member without writing to SQLite.

## Fit

Designer reuses `set_viewport_transforms` and `commit_viewport_transforms` from [Move a selection](move-selection.md) and extends `push_multi_selection_overlays` in the Rust viewport session to draw the four aggregate corner handles within `MAX_OVERLAYS`.

## Design

- `plugins/designer/crates/mannie-designer/src/viewport/session.rs` appends the four aggregate corner `GraphicsOverlay::Handle` markers in `push_multi_selection_overlays`, reserving their slots within `MAX_OVERLAYS`.
- `plugins/designer/ui/utils/canvas-resize.ts` adds `resizedSelection` and `reduceGroupResize` supporting all eight aggregate handles, Shift/Alt modifiers, rotated members and minimum-size / document-limit clamping.
- `plugins/designer/ui/state/viewport.svelte.ts` and `DesignerViewport.svelte` enable aggregate handle hover, cursor feedback, handle drags and aggregate Width/Height fields for multi-selection.

## Acceptance

- Rust unit and plugin tests verify multi-selection scenes include the four aggregate corner handles at exact aggregate corners while respecting `MAX_OVERLAYS`.
- Pure Node and viewport state tests verify every corner and edge handle scales all members about the opposite anchor, enforces the 1-unit minimum size on every member, matches aggregate Width/Height field edits and undoes all members in one step.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies resizing a multi-selection from an aggregate handle and restoring all members with one undo.
