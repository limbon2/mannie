# Zoom

|              |                                                                                                                                                                                                               |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                                                                                      |
| Last updated | 2026-12-03                                                                                                                                                                                                    |
| Part of      | [Designer](README.md)                                                                                                                                                                                         |
| Related      | [Canvas controls](canvas-controls.md), [Canvas selection](selection.md), [Resize](resize.md), [Rotate](rotate.md), [ADR-0087](../../../docs/adr/0087-draw-bounded-graphics-scenes-in-document-coordinates.md) |

## Intent

The owner can zoom in and out around the pointer with the mouse wheel or use toolbar controls and keyboard shortcuts to step zoom levels, see the current percentage and return to 100 percent while keeping native drawing, selection, handles and hit testing aligned.

## Behavior

- Scrolling the mouse wheel over the canvas zooms smoothly around the pointer so the document point under the cursor stays fixed on screen.
- Zoom magnification clamps to `[0.05, 64]` (5 percent through 6,400 percent), and view origins clamp to `[-32768, 32768]` on each axis.
- Toolbar buttons zoom out, show the localized zoom percentage (clicking returns to 100 percent around the viewport center) and zoom in through standard zoom stops (`5%` through `6,400%`). Ctrl+`=` / Ctrl+`+`, Ctrl+`-` and Ctrl+`0` (or Cmd on macOS) perform the same actions from the keyboard outside text inputs.
- Native selection outlines stay 2 device pixels wide and corner and rotation handles keep their CSS-pixel on-screen size across every supported zoom level.
- Pointer selection, drag moves, corner and edge resizing and rotation handle dragging all use the active camera view so hit testing agrees with the native pixels at every zoom level.
- Changing zoom does not modify stored elements or add undo history entries. Each project keeps its camera view in memory for the current window session and resets to 100 percent at origin `(0, 0)` after a reload.

## Decisions

| Date       | Decision                                                                                                                                                         |
| ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 2026-12-03 | Keep each project's camera view for the current window session instead of persisting it in SQLite, avoiding store writes during navigation and matching history. |

## Fit

Zoom uses the `view` transform already built into the SDK `graphics` major 2 scene contract and Skia renderer ([ADR-0087](../../../docs/adr/0087-draw-bounded-graphics-scenes-in-document-coordinates.md), decision 3). Designer adds one validated command, `set_viewport_view`, that stores the active lease's view transform and redraws the scene without touching the document store.

## Design

- `plugins/designer/crates/mannie-designer/src/viewport.rs` and `session.rs` add `set_viewport_view`, validating origins in `[-32768, 32768]` and zoom in `[0.05, 64]` before drawing with `scene.view`.
- `ui/utils/canvas-view.ts` holds pure camera math (`zoomAtPoint`, `zoomAtViewportCenter`, `nextZoomStop`, `wheelZoomTarget`, `formatZoomPercent`, `zoomShortcutOf`) and view clamping.
- `ui/state/canvas-view.svelte.ts` keeps per-project session views in window memory.
- `ProjectViewport` synchronizes `set_viewport_view` through its coalescing send loop and passes `this.view` to all hit testing and gesture reducers (`hitsElement`, `nextSelection`, `hitResizeHandle`, `hitRotationHandle`, `reduceDrag`, `reduceResize`, `reduceRotate`).
- `DesignerViewport.svelte` handles `onwheel` over the canvas, adds Zoom out, Zoom percentage / reset and Zoom in buttons to the toolbar, wires keyboard zoom shortcuts and adds `designer_zoom_in`, `designer_zoom_out` and `designer_zoom_reset` to `messages/en.json`.

## Acceptance

- Designer Rust tests verify `set_viewport_view` updates `scene.view`, keeps selection overlays intact and refuses out-of-range origins and zooms before reaching the host.
- Pure Node tests in `tests/ui/canvas-view.test.ts` verify zoom-at-point invariance, clamping at `0.05` and `64` and origin bounds, zoom stop stepping, wheel scaling and keyboard shortcuts.
- Viewport state tests verify wheel zooming, toolbar zoom controls, coalescing rapid wheel events, per-project session view isolation, hit testing and dragging at 200 percent zoom and zero store writes on zoom.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies zooming to 200 percent, sampling the native framebuffer at twice the rectangle's CSS size, clicking and dragging accurately at 200 percent, clamping at 5 percent and 6,400 percent, and returning to 100 percent.
