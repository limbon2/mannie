# Pan

|              |                                                                                                                                                                                      |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Status       | Building                                                                                                                                                                             |
| Last updated | 2026-12-03                                                                                                                                                                           |
| Part of      | [Designer](README.md)                                                                                                                                                                |
| Related      | [Canvas controls](canvas-controls.md), [Zoom](zoom.md), [Canvas selection](selection.md), [ADR-0087](../../../docs/adr/0087-draw-bounded-graphics-scenes-in-document-coordinates.md) |

## Intent

The owner can pan the canvas view by holding Space and dragging with the primary button, by dragging with the middle mouse button, or from the keyboard without altering any element's stored coordinates or selection.

## Behavior

- Holding Space outside a text input switches the canvas cursor to a grab hand; dragging with the primary pointer button pans the view live without selecting or moving any element, and releasing Space after a pan does not activate a canvas click.
- Dragging with the middle mouse button pans the view from anywhere on the canvas without selecting or moving elements.
- From the keyboard, pressing Alt with an arrow key (or Shift+Alt with an arrow key for a larger step) pans the view. When nothing is selected and the canvas is focused, plain arrow keys also pan the view.
- View origins clamp to `[-32768, 32768]` on each axis. Panning never changes stored element coordinates, never writes to SQLite and adds no undo history entries.
- Pressing Escape, losing pointer capture, opening a covering overlay, resizing the viewport, blurring the window or switching projects during a pointer pan cancels the gesture and restores the view where the pan started.
- After panning, pointer hit testing for selection, dragging, resizing and rotating agrees with what the native canvas draws at the new camera position.

## Fit

Pan reuses the `set_viewport_view` command and the per-project session view store introduced for [Zoom](zoom.md). No new IPC command, store migration or graphics contract change is needed.

## Design

- `ui/utils/canvas-view.ts` adds `panView`, `panByDirection` (`40` CSS pixels, `120` with Shift) and the pure `reducePan` pointer reducer over `down`, `move`, `up` and `cancel` events.
- `ProjectViewport` tracks Space-pan readiness and active pan gestures, intercepts primary drags while Space is held so they pan without selecting, handles middle-button pans and keyboard panning, and restores the starting view on cancel.
- `DesignerViewport.svelte` tracks Space key state outside text inputs and dialogs, starts pointer-captured middle-button drags without browser autoscroll, maps Alt+Arrow and unselected Arrow keys to keyboard panning, exposes `data-designer-panning` and updates `designer_canvas_instructions` in `messages/en.json`.

## Acceptance

- Pure Node tests in `tests/ui/canvas-view.test.ts` verify `panView` scaling across zooms, origin clamping, keyboard pan directions and `reducePan` move, release and cancel rollback paths.
- Viewport state tests verify Space-drag panning without selecting, middle-button panning, keyboard panning, hit testing after pan, Escape and lost-capture rollback and zero store writes.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies Space-drag and middle-button panning leave stored geometry untouched, do not select the rectangle on Space-drag, move the rendered pixels on the real framebuffer and keep hit testing aligned at the panned position.
