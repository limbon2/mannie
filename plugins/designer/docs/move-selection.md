# Move a selection

|              |                                                                                                     |
| ------------ | --------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                            |
| Last updated | 2026-12-03                                                                                          |
| Part of      | [Designer](README.md)                                                                               |
| Related      | [Canvas controls](canvas-controls.md), [Move](move.md), [Multiple selection](multiple-selection.md) |

## Intent

Dragging or nudging any member of a multi-selection moves all selected elements together as one rigid group, keeping their relative spacing at document boundaries and persisting every member's new position in one atomic transaction with one history entry.

## Behavior

- Pressing and dragging any already-selected member of a multi-selection moves every selected element together live on the native surface along with their outlines and enclosing aggregate box.
- Clicking an already-selected member without dragging past 3 CSS pixels still narrows the selection to that single element on click.
- Pressing Arrow or Shift+Arrow keys nudges the entire selection by 1 or 10 document units per step and coalesces the run into one atomic commit.
- Editing the X or Y geometry field while multiple elements are selected shifts every member by the same delta from the aggregate bounding box's origin.
- Clamping against the document limits (`-32768` to `32768`) applies the intersection of all members' allowed deltas so no member is dropped or squeezed closer to another.
- Pressing Escape, losing pointer capture, opening an overlay, resizing, switching projects or losing the viewport lease cancels the entire multi-element move and restores all members without writing to SQLite.
- One undo or redo restores or reapplies every moved member atomically.

## Fit

Designer adds `set_viewport_transforms` and `commit_viewport_transforms` over validated `ElementTransform` lists so multi-element edits preview in one frame and commit in one `Durability::Full` SQLite batch with one revision bump and one `transforms` history entry.

## Design

- `plugins/designer/crates/mannie-designer/src/document.rs` defines `ElementTransform` with UUID, geometry and rotation validation.
- `plugins/designer/crates/mannie-designer/src/store.rs` adds `SET_TRANSFORM` and `edit_transforms` to update multiple elements in one revision-checked transaction.
- `plugins/designer/crates/mannie-designer/src/viewport.rs` and `session.rs` add `set_viewport_transforms` and `commit_viewport_transforms` and paint multi-element transform previews across all shapes, outlines and aggregate bounds.
- `plugins/designer/ui/utils/canvas-move.ts` adds rigid-body `clampSelectionDelta`, `movedSelection`, `reduceGroupDrag` and `reduceGroupNudge`.
- `plugins/designer/ui/utils/canvas-history.ts` adds the `transforms` history entry for single-step multi-element undo and redo.
- `plugins/designer/ui/state/viewport.svelte.ts` and `GeometryFields.svelte` wire multi-selection pointer drag, keyboard nudge and X/Y aggregate position editing.

## Acceptance

- Rust store and plugin tests verify three elements move atomically in one revision, out-of-bounds transforms are rejected before the graphics host, stale leases or revisions cancel cleanly and failed writes roll back all members.
- Pure Node and viewport state tests verify three elements keep exact relative spacing at `-32768` and `32768`, one undo restores all three, Escape and lost leases cancel cleanly and clicking a selected member without dragging narrows selection.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies dragging and nudging a multi-selection on the native surface and restoring all members with one undo.
