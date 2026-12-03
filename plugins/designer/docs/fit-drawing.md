# Fit the drawing

|              |                                                                                                                                                                   |
| ------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                                          |
| Last updated | 2026-12-03                                                                                                                                                        |
| Part of      | [Designer](README.md)                                                                                                                                             |
| Related      | [Canvas controls](canvas-controls.md), [Zoom](zoom.md), [Pan](pan.md), [ADR-0087](../../../docs/adr/0087-draw-bounded-graphics-scenes-in-document-coordinates.md) |

## Intent

The owner can frame the entire drawing inside the viewport with a consistent margin using a toolbar control or keyboard shortcut, and restore the starting view when the canvas is empty.

## Behavior

- Activating "Fit drawing" from the toolbar or pressing Shift+1 or Ctrl+1 (Cmd+1 on macOS) outside text inputs computes the bounding box of all elements (accounting for rotation) and adjusts zoom and origin so every element fits inside the viewport with a 48 CSS pixel margin.
- Zoom remains clamped to `[0.05, 64]` and view origins remain clamped to `[-32768, 32768]`.
- When the document has no elements, Fit restores the starting identity view (`origin (0, 0)` at `100%`) and its label and tooltip explain that the canvas is empty and the action resets the view.
- Both the toolbar button and keyboard shortcuts call the same `fitDrawing` action and reach identical views.
- Fitting never changes stored element coordinates or adds undo history entries.

## Fit

Fit the drawing reuses `set_viewport_view` and the session view store from [Zoom](zoom.md). No new IPC command, store migration or graphics contract change is needed.

## Design

- `ui/utils/canvas-view.ts` adds `FIT_MARGIN_PX = 48`, `fitElementsView(elements, bounds, marginPx)` (using `rotatedBoundingBox` from `canvas-rotate.ts`) and `fitShortcutOf` (`Shift+1` and `Ctrl/Cmd+1`).
- `ProjectViewport` adds `hasElements` and `fitDrawing()`, framing all current elements or restoring `IDENTITY_VIEW` when empty.
- `DesignerViewport.svelte` adds the Fit toolbar button (`data-designer-zoom-fit`) with the `maximize-2` icon, wires the keyboard shortcut in `handleWindowKeyDown`, and adds `designer_zoom_fit` and `designer_zoom_fit_empty` to `messages/en.json`.

## Acceptance

- Pure Node tests in `tests/ui/canvas-view.test.ts` verify framing single, rotated and multiple elements with the 48 CSS pixel margin, zoom and origin clamping, identity restore on an empty list and `Shift+1` / `Ctrl+1` shortcut matching.
- Viewport state tests verify `fitDrawing` centers and scales a far-off rectangle into view without store writes and matches between toolbar and keyboard calls.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies Fit frames a panned and zoomed drawing via both the toolbar button and keyboard shortcut with matching camera state.
