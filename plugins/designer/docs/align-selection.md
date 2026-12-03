# Align a selection

|              |                                                                                                                           |
| ------------ | ------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                  |
| Last updated | 2026-12-03                                                                                                                |
| Part of      | [Designer](README.md)                                                                                                     |
| Related      | [Canvas controls](canvas-controls.md), [Multiple selection](multiple-selection.md), [Move a selection](move-selection.md) |

## Intent

Toolbar actions and keyboard shortcuts align two or more selected elements to the left, horizontal center, right, top, vertical center or bottom of their aggregate bounding box in one atomic step that can be undone while leaving unselected elements untouched.

## Behavior

- Six toolbar controls align the selected set to its aggregate left (`Alt+A`), horizontal center (`Alt+H`), right (`Alt+D`), top (`Alt+W`), vertical center (`Alt+V`) and bottom (`Alt+S`).
- Each member's rotated bounding box aligns against the aggregate selection bounding box while keeping its own width, height and rotation unchanged.
- Unselected elements keep their exact coordinates.
- When fewer than two elements are selected, every align button is disabled and its accessible name and tooltip explain that at least two elements must be selected.
- Aligning elements that are already aligned writes nothing and adds no history entry.
- Every alignment commits atomically through `commit_viewport_transforms` and records one history entry so one undo restores all moved elements together.

## Fit

Designer reuses the multi-element transform commit command (`commit_viewport_transforms`) and the `transforms` history entry from [Move a selection](move-selection.md), adding pure alignment math, toolbar buttons and keyboard shortcuts in the plugin UI.

## Design

- `plugins/designer/ui/utils/canvas-align.ts` implements `alignElements` and `alignShortcutOf` as pure functions over `SnapshotTransform` arrays and `rotatedElementBounds`.
- `plugins/designer/ui/state/viewport.svelte.ts` exposes `canAlign` and `alignSelected(kind)`, queuing one atomic `transforms` commit on `ViewportSession`.
- `plugins/designer/ui/components/DesignerViewport.svelte` adds six `size="icon-sm"` toolbar buttons (`data-designer-align`) with Lucide alignment icons and dispatches `Alt+A`, `Alt+H`, `Alt+D`, `Alt+W`, `Alt+V` and `Alt+S` outside text inputs.

## Acceptance

- Pure Node tests in `plugins/designer/tests/ui/canvas-align.test.ts` verify all six alignment axes, rotated elements, fewer-than-two rejection, already-aligned no-ops and keyboard shortcut matching.
- Viewport state tests in `plugins/designer/tests/ui/state/viewport.test.ts` verify aligning a subset of elements leaves unselected elements in place, skips no-op writes and restores all previous positions on one undo.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies aligning two selected rectangles while leaving a third unselected rectangle unchanged and restoring both with one undo.
