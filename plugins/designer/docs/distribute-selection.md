# Distribute a selection

|              |                                                                                                                             |
| ------------ | --------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                    |
| Last updated | 2026-12-03                                                                                                                  |
| Part of      | [Designer](README.md)                                                                                                       |
| Related      | [Canvas controls](canvas-controls.md), [Align a selection](align-selection.md), [Multiple selection](multiple-selection.md) |

## Intent

Toolbar actions and keyboard shortcuts place three or more selected elements with equal gaps along the horizontal or vertical axis while keeping the outermost elements anchored and restoring all previous positions on one undo.

## Behavior

- Two toolbar controls distribute three or more selected elements horizontally (`Alt+Shift+H`) and vertically (`Alt+Shift+V`).
- Members are ordered by their visual bounding-box start edge along the chosen axis. The first and last elements stay anchored while interior elements move so consecutive bounding-box gaps are equal, including for unequal element widths or heights and rotated shapes.
- Unselected elements keep their exact coordinates.
- When fewer than three elements are selected, both distribute buttons stay disabled and their accessible names and tooltips explain that at least three elements must be selected.
- Distributing elements that already have equal gaps writes nothing and adds no history entry.
- Every distribution commits atomically through `commit_viewport_transforms` and records one history entry so one undo restores all previous positions together.

## Fit

Designer reuses `commit_viewport_transforms` and the `transforms` history entry alongside [Align a selection](align-selection.md), keeping all distribution math pure in TypeScript and reusing the toolbar and keyboard shortcut path.

## Design

- `plugins/designer/ui/utils/canvas-align.ts` adds `DistributeAxis`, `distributeElements` and `distributeShortcutOf` alongside `alignElements`.
- `plugins/designer/ui/state/viewport.svelte.ts` exposes `canDistribute` and `distributeSelected(axis)`, queuing one atomic `transforms` commit on `ViewportSession`.
- `plugins/designer/ui/components/DesignerViewport.svelte` adds two `size="icon-sm"` toolbar buttons (`data-designer-distribute`) with Lucide space-between icons and dispatches `Alt+Shift+H` and `Alt+Shift+V` outside text inputs.

## Acceptance

- Pure Node tests in `plugins/designer/tests/ui/canvas-align.test.ts` verify equal horizontal and vertical gaps for unequal element sizes, rotated elements, fewer-than-three rejection, already-equal no-ops and `Alt+Shift+H`/`V` shortcut matching.
- Viewport state tests in `plugins/designer/tests/ui/state/viewport.test.ts` verify `canDistribute` requires three elements, unequal elements receive equal gaps while a fourth unselected element stays untouched, no-op skips writes and one undo restores all moved positions.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies the disabled tooltip with two selected elements, distributes three unequal-width rectangles with equal horizontal gaps and restores all positions with one undo.
