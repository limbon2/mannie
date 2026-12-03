# Marquee

|              |                                                                                                                                                                                |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Status       | Building                                                                                                                                                                       |
| Last updated | 2026-12-03                                                                                                                                                                     |
| Part of      | [Designer](README.md)                                                                                                                                                          |
| Related      | [Canvas controls](canvas-controls.md), [Multiple selection](multiple-selection.md), [ADR-0087](../../../docs/adr/0087-draw-bounded-graphics-scenes-in-document-coordinates.md) |

## Intent

Dragging from empty canvas in the Select tool draws a native translucent marquee rectangle and selects every element it touches, while keeping Shift additive, empty clicks clearing, Escape restoring the starting selection and drags on elements moving them.

## Behavior

- In the Select tool, pressing on empty canvas and dragging past 3 CSS pixels draws a tinted blue marquee overlay on the native surface and live-updates the selection to all elements intersecting the marquee box.
- Holding Shift while marquee-selecting (or toggling Shift mid-drag) adds the touched elements to the starting selection without dropping already selected members.
- Partial intersections select an element using exact rotated-rectangle overlap rather than only its axis-aligned bounding box.
- Clicking empty canvas without crossing the 3 CSS pixel threshold draws no marquee and clears the selection (or leaves it intact when Shift is held).
- Pressing Escape, losing pointer capture, opening an overlay, resizing or switching projects cancels the marquee, clears its overlay and restores the starting selection without writing to SQLite.
- Dragging directly on an element still moves it rather than opening a marquee.

## Fit

Following ADR-0087 decision 2, the `graphics` major 2 SDK adds `GraphicsOverlay::Marquee(GraphicsMarquee)` for a translucent filled and two-device-pixel-stroked document rectangle. Designer exposes `set_viewport_marquee` to present or clear the active marquee overlay without mutating the stored document.

## Design

- `crates/mannie-plugin-sdk/src/services/graphics.rs` defines `GraphicsMarquee` and `GraphicsOverlay::Marquee` with finite document-bound validation.
- `apps/desktop/core/src/graphics/windows/renderer.rs` draws `GraphicsOverlay::Marquee` with an alpha-blended interior tint and a two-device-pixel border stroke.
- `plugins/designer/crates/mannie-designer/src/viewport.rs` and `session.rs` add `set_viewport_marquee`, paint the marquee above selection overlays and clear it on hide, read or document edits.
- `plugins/designer/ui/utils/canvas-marquee.ts` implements exact Separating Axis Theorem intersection (`rectIntersectsRotatedElement`) and the pure marquee state reducer (`reduceMarquee`).
- `plugins/designer/ui/state/viewport.svelte.ts` and `DesignerViewport.svelte` route empty-canvas pointer drags in Select mode through `reduceMarquee` with pointer capture and live Shift toggling.

## Acceptance

- SDK and desktop-core Rust tests verify `GraphicsMarquee` validation and Skia drawing of translucent fill plus border stroke.
- Designer Rust tests verify `set_viewport_marquee` renders above shapes and overlays, clears cleanly and rejects invalid bounds.
- Pure Node and viewport state tests verify 4-quadrant marquee drags, rotated partial overlaps, Shift additive selection, empty-click clearing, Escape rollback and zero document writes.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies marquee selection, Escape restore and Shift additive marquee on the native surface.
