# Move

|              |                                                                                                                                                             |
| ------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                                    |
| Last updated | 2026-12-03                                                                                                                                                  |
| Part of      | [Designer](README.md)                                                                                                                                       |
| Related      | [Canvas controls](canvas-controls.md), [Canvas selection](selection.md), [Geometry fields](geometry-fields.md), [Persisted document](persisted-document.md) |

## Intent

The owner can drag the rectangle on the canvas to reposition it and see it move live on the native surface. From the keyboard, arrow keys nudge the selected rectangle by one document unit and Shift with an arrow key nudges it by ten.

## Behavior

- Dragging a visible rectangle moves it live with its outline on the native canvas. Pressing the primary pointer button on an unselected rectangle selects it first and allows a drag in the same motion.
- Movement below 3 CSS pixels starts no drag and makes no change, so a click with minor pointer jitter selects without moving or writing.
- Pointer capture keeps the drag coherent when the pointer leaves the rectangle or the viewport bounds. Releasing the pointer saves the new position once and keeps the rectangle selected. Releasing at the starting position writes nothing.
- Both pointer drags and keyboard nudges clamp each axis independently to keep both edges within the document bounds of -32,768 through 32,768.
- Pressing Escape, losing pointer capture, opening a covering overlay, resizing the viewport, blurring the window, or switching projects during a drag cancels the drag, restores the starting position, keeps the selection when the viewport stays open, and writes nothing.
- While the canvas is focused and the rectangle is selected, the arrow keys move it by 1 document unit and Shift with an arrow key moves it by 10. A consecutive or held run of arrow keys previews live and saves once when the run ends, or immediately when focus leaves the canvas, selection clears, another edit begins, or the project switches.
- The X and Y geometry fields reflect the live position during a drag or nudge and revert if a drag is cancelled. The selection announcement updates once a move saves.
- A failed save restores the confirmed position and offers the document's retry action, which retries the saved move against the same revision.

## Fit

Move reuses the existing document coordinates, bounds, revision check, and geometry preview and commit commands. No new IPC command or graphics contract change is needed. [Designer storage decision](adr/0002-store-each-projects-canvas-elements.md), [graphics scene decision](../../../docs/adr/0087-draw-bounded-graphics-scenes-in-document-coordinates.md).

## Design

- `ui/utils/canvas-move.ts` holds pure reducers for pointer dragging and keyboard nudging over plain events, with threshold checks in CSS pixels, view-scaled deltas, and clamping to `[-32768, 32768 - size]`.
- `ProjectViewport` drives live previews through `set_viewport_geometry`, coalescing updates while a draw is in flight, and writes one combined `(x, y)` edit through `commit_viewport_geometry` when a drag finishes or a nudge run flushes.
- `DesignerViewport.svelte` adapts DOM pointer and keyboard events, captures and releases the active pointer on the canvas button, suppresses the trailing click after a drag so releasing outside a clamped rectangle does not clear the selection, and updates `designer_canvas_instructions` in `messages/en.json` to document arrow-key movement.

## Acceptance

- Pure Node tests cover the 3 CSS pixel threshold (including 2 CSS pixel drags), view-scaled deltas, document bound clamping, rollback to start on Escape or cancel, no-op releases back at the start, arrow-key 1-unit and Shift 10-unit steps, and nudge run coalescing.
- Viewport state tests cover preview coalescing, single-write drag commits, single-write arrow-key runs, Escape, lost capture, covering overlay, resize, project switch cancellation, and failed-commit rollback and retry.
- Rust tests cover combined X and Y moves at exact document bounds and refusal beyond either bound.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies 2 CSS pixel no-op drags, live dragging with pointer capture outside the viewport, clamping at document bounds, Escape, lost capture, covering overlay cancellation, arrow-key and Shift+arrow-key runs writing one revision, and persistence across reload and restart.
