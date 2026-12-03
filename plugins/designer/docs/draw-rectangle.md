# Draw a rectangle

|              |                                                                                                                                                                        |
| ------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                                               |
| Last updated | 2026-12-03                                                                                                                                                             |
| Part of      | [Designer](README.md)                                                                                                                                                  |
| Related      | [Canvas controls](canvas-controls.md), [Add a rectangle](add-rectangle.md), [ADR-0087](../../../docs/adr/0087-draw-bounded-graphics-scenes-in-document-coordinates.md) |

## Intent

The owner can switch to the rectangle tool and drag on the canvas to preview and create a rectangle at the exact dragged bounds, at the top of the stacking order, and return automatically to the select tool once the rectangle is placed.

## Behavior

- Toolbar buttons and keyboard shortcuts switch between the Select tool (`V`) and the Rectangle tool (`R`) outside text inputs and dialogs. The active tool button reports `aria-pressed="true"`, and the canvas shows a crosshair cursor while the Rectangle tool is active.
- With the Rectangle tool active, dragging at least 3 CSS pixels previews a live rectangle on the native canvas above all existing shapes and updates as the pointer moves in any direction. Holding Shift constrains the preview to a square.
- Releasing the pointer commits one rectangle at the dragged document coordinates (clamped to document bounds and minimum 1 by 1 size), selects it, records one undo history entry and returns the tool to Select.
- Clicking without dragging past 3 CSS pixels creates no element and writes nothing to the store.
- Pressing Escape, losing pointer capture, resizing or hiding the surface during a draw cancels the draft, removes its preview and creates no element. Pressing Escape while idle in the Rectangle tool returns to the Select tool.

## Fit

Drawing reuses `create_viewport_element` from [Add a rectangle](add-rectangle.md) for the final commit and adds one transient preview command `set_viewport_draft_rectangle` so the native canvas renders the live rectangle before release without writing to SQLite.

## Design

- `viewport.rs` and `viewport/session.rs` add `set_viewport_draft_rectangle` (`draft: Option<DraftRectangle>`), painting the draft rectangle and its outline above existing elements and clearing it automatically on hide, read, commit or cancel.
- `ui/utils/canvas-draw.ts` implements the pure `reduceDrawRectangle` state machine (3 CSS pixel threshold, four-quadrant normalization, Shift square constraint, document bounds clamping, cancel rollback) and `toolShortcutOf` (`V` and `R`).
- `ui/state/viewport.svelte.ts` adds `tool`, `drawing`, `setTool`, draft-rectangle preview synchronization and draw-gesture handling in `beginDrag` / `moveDrag` / `endDrag` / `cancelDrag`.
- `ui/components/DesignerViewport.svelte` adds Select (`data-designer-tool="select"`) and Rectangle (`data-designer-tool="rectangle"`) toolbar buttons, `V`/`R` shortcuts and crosshair cursor styling.

## Acceptance

- Rust tests verify `set_viewport_draft_rectangle` renders the draft above existing shapes, clears on hide or `null` draft and rejects invalid dimensions before reaching the host.
- Pure Node tests in `tests/ui/canvas-draw.test.ts` verify four-quadrant drags, < 3 CSS pixel click ignoring, Shift square constraint, clamping, Escape cancel and `V`/`R` shortcut matching.
- Viewport state tests and the Windows [viewport test](../tests/e2e/viewport.test.ts) verify a click creates nothing, Escape mid-drag creates nothing, a drag creates one selected persisted rectangle at the dragged bounds and the tool returns to Select.
