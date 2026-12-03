# Snapping and guides

|              |                                                                                                                    |
| ------------ | ------------------------------------------------------------------------------------------------------------------ |
| Status       | Building                                                                                                           |
| Last updated | 2026-12-03                                                                                                         |
| Part of      | [Designer](README.md)                                                                                              |
| Related      | [Canvas controls](canvas-controls.md), [Move](move.md), [Resize](resize.md), [Move a selection](move-selection.md) |

## Intent

Dragging or resizing elements snaps within a small screen-space tolerance to the viewport edges and centers and to other elements' edges and centers, draws native guide lines explaining every active snap, commits the exact snapped coordinates, clears all guides on release and lets Ctrl or Cmd bypass snapping live.

## Behavior

- While moving a single element or a multi-selection by pointer drag, its outer edges and center snap to the visible canvas edges and center and to every unselected element's rotated bounding-box edges and center within 6 CSS pixels (`6 / zoom` document units).
- While resizing an axis-aligned element or a multi-selection aggregate box from any corner or edge handle, the moving edge(s) snap to the same canvas and unselected-element edges and centers while preserving minimum size, Shift aspect lock and Alt centered scaling.
- Each active snap draws a rose-red native guide line across the aligned elements or viewport span above selection overlays.
- Near misses outside the 6 CSS pixel tolerance do not snap and draw no guide.
- Holding Ctrl (Windows and Linux) or Cmd (macOS) bypasses snapping and hides guides for the gesture, toggling live mid-drag.
- Releasing the pointer commits the exact snapped geometry and clears all guides from the native scene; pressing Escape, losing capture, hiding or switching projects also clears every guide without writing.

## Fit

Designer reuses `GraphicsOverlay::Line` from ADR-0087 and adds `set_viewport_guides` to present or clear transient alignment guide lines on the active viewport lease without modifying stored documents.

## Design

- `plugins/designer/crates/mannie-designer/src/viewport.rs` and `session.rs` add `GuideLine`, `SetViewportGuides`, `set_viewport_guides` and rose-colored `GraphicsOverlay::Line` guide painting cleared on commit, read, hide or release.
- `plugins/designer/ui/utils/canvas-snap.ts` implements `collectSnapTargets`, `snapMove`, `snapResize` and `sameGuides` as pure functions.
- `plugins/designer/ui/state/viewport.svelte.ts` and `DesignerViewport.svelte` apply snapping during single and multi-selection move and resize gestures, commit the exact snapped result, live-toggle bypass on Ctrl or Cmd and clear guides on every gesture exit.

## Acceptance

- Rust unit and plugin tests verify `set_viewport_guides` paints guide lines above selection overlays, clears cleanly and rejects out-of-bounds lines before the graphics host.
- Pure Node and viewport state tests verify canvas edges, canvas centers, other elements' edges and centers, rotated targets, near misses, zoom-adjusted tolerance, live Ctrl/Cmd bypass, exact snapped commits and complete guide cleanup after release.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies snapping a dragged element to another element's edge, committing the snapped position, clearing guides on release and bypassing snapping with Ctrl.
