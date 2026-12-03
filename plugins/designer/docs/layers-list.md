# Layers list

|              |                                                                                                                                                     |
| ------------ | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                            |
| Last updated | 2026-12-03                                                                                                                                          |
| Part of      | [Designer](README.md)                                                                                                                               |
| Related      | [Canvas controls](canvas-controls.md), [Canvas selection](selection.md), [Add a rectangle](add-rectangle.md), [Draw a rectangle](draw-rectangle.md) |

## Intent

The Designer sidebar shows the active project's canvas elements as an accessible layers list in paint order, stays synchronized with selection on the canvas in both directions, and works from the keyboard without affecting canvas rendering performance.

## Behavior

- A "Layers" group appears in the Designer sidebar below "Projects" whenever a project viewport is open.
- Elements appear in paint order from topmost at the top to bottommost at the bottom, labeled with their layer number and dimensions.
- Selecting an element on the canvas highlights its row in the Layers list; activating a row in the Layers list selects that element on the native canvas and updates the geometry fields.
- Rows work from the keyboard: Tab focuses the list, ArrowUp and ArrowDown move focus and selection between adjacent layers, Enter or Space selects the focused layer and Escape clears selection.
- The list lives inside its own scrollable container, so scrolling a long list never resizes the viewport or sends canvas IPC.
- Loading, empty and error states appear inside the Layers group, with a retry action when the viewport or document can be retried.

## Fit

The Layers list is purely UI over the confirmed document and selection state already owned by `ProjectViewport`. A reactive bridge `ui/state/active-canvas.svelte.ts` connects the mounted `DesignerViewport` to `DesignerPanel` without adding new IPC commands or store tables.

## Design

- `ui/utils/canvas-layers.ts` builds topmost-first `layerRows(elements)` and computes `adjacentLayerId` for ArrowUp / ArrowDown navigation.
- `ui/state/active-canvas.svelte.ts` tracks the currently mounted `ProjectViewport` instance (`attach` / `detach`).
- `ProjectViewport` adds `selectById(elementId)` so sidebar clicks and keyboard navigation route through the same validated `set_viewport_selection` path as canvas clicks.
- `ui/components/LayersList.svelte` renders the scrollable `Sidebar.Group` with loading, empty and error states and mounts inside `ui/components/DesignerPanel.svelte`.

## Acceptance

- Pure Node tests in `tests/ui/canvas-layers.test.ts` verify topmost-first ordering, layer numbering and ArrowUp / ArrowDown navigation across empty, single and multi-element lists.
- Viewport state tests verify `selectById` updates `selectedId`, sends `set_viewport_selection`, syncs geometry fields and ignores unknown IDs.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies the Layers list order matches paint order after adding and drawing rectangles, follows canvas clicks, selects elements when clicking or pressing arrow keys in the sidebar and updates the native selection outline.
