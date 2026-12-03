# Changelog of the designer plugin

Each change to the plugin adds one line under Unreleased, below its kind of change, such as `### Added`, `### Changed` or `### Fixed` of [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/). `task release:prepare` moves the lines into the release's section of [Mannie's changelog](../../CHANGELOG.md), under the plugin's name, and leaves this section empty.

## Unreleased

### Added

- Adds the optional Designer activity, with a sidebar for creating and selecting projects that persist across restarts.
- Draws a rectangle in a native Windows OpenGL viewport and changes its color as the owner moves a slider.
- Saves each project's rectangle geometry and fill across reloads and restarts and restores the confirmed color when a save fails.
- Selects a rectangle with a click or the keyboard, draws its outline on the native canvas and announces its position and size.
- Adds X, Y, Width and Height fields that preview changes to the selected rectangle while typing and save on Enter or leaving the field.
- Moves the selected rectangle by dragging on the canvas with pointer capture or nudging with arrow keys, clamping to document bounds and writing once per gesture.
- Draws corner handles on the selected rectangle and resizes from corners or edges, with Shift to preserve aspect ratio and Alt to resize from the center.
- Adds per-project session undo and redo for completed geometry and fill edits with toolbar buttons and Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y shortcuts.
- Rotates the selected rectangle about its center with a native rotation handle and an Angle field, snaps to 15-degree increments with Shift, follows the rotated shape in hit testing and persists the angle across restarts.
- Zooms the canvas at the pointer with the mouse wheel and adds zoom in, zoom out and 100% reset controls with keyboard shortcuts from 5% to 6,400%.
- Pans the canvas view with Space-drag, middle-button drag and keyboard arrow shortcuts without changing stored element coordinates.
- Adds Fit the drawing via toolbar button and Shift+1 / Ctrl+1 shortcuts to frame all elements with a margin or restore the starting view when empty.
- Adds the Add rectangle action and Shift+R shortcut to create, persist and select additional rectangles at a deterministic visible offset with single-step undo.
- Adds Select (V) and Rectangle (R) tools to preview and draw a rectangle directly on the canvas, committing at the top of the stacking order and returning to Select.
- Adds a scrollable Layers list in the Designer sidebar showing elements in paint order with two-way selection sync, keyboard navigation and loading, empty and error states.
- Resolves clicks and drags on overlapping elements to the topmost painted hit in agreement with the renderer and the Layers list while preserving handle priority and empty-click clearing.
- Adds Delete, Backspace and a toolbar Delete action that erases selected elements with single-step undo to their original stacking position and keeps saved empty documents empty.
- Adds Duplicate via toolbar button and Ctrl+D to create an independent selected copy at a visible offset with a new ID and single-step undo.
- Adds Bring forward, Send backward, Bring to front and Send to back layer-order controls and Ctrl+]/[ / Ctrl+Shift+]/[ shortcuts that update rendering, hit testing and the Layers list with single-step undo.
- Replaces the hue slider and its catalog text with a per-element sRGB hex Fill control (color picker, validated hex input and swatches) persisted via Migration 4.
- Adds Shift-click multiple selection across the canvas and Layers list with native per-member and aggregate bounding-box outlines, count announcements and atomic multi-element delete, duplicate and layer order.
- Adds empty-canvas marquee drag selection with a native translucent overlay, rotated partial-overlap intersection, Shift additive selection and Escape restore.
- Moves multi-element selections together via pointer drag, arrow nudging and aggregate X/Y fields with rigid-body boundary clamping, one atomic transaction and single-step undo.
- Draws aggregate corner handles for multi-element selections and scales all selected elements about the opposite handle or via aggregate Width and Height fields with single-step undo.
- Draws an aggregate rotation handle for multi-element selections and rotates all selected elements about their center via the handle or Angle field with Shift 15-degree snapping and single-step undo.
- Snaps move and resize gestures to canvas and other elements' edges and centers with native alignment guide lines and live Ctrl/Cmd bypass.
- Adds toolbar buttons and Alt+A/H/D/W/V/S shortcuts to align two or more selected elements to their aggregate left, horizontal center, right, top, vertical center or bottom with single-step undo.
- Adds toolbar buttons and Alt+Shift+H/V shortcuts to distribute three or more selected elements with equal horizontal or vertical gaps for unequal sizes, explaining disabled state and undoing in one step.
