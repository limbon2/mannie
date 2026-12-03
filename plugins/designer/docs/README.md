# Designer

|              |                                                                                                                                                                                                                                                                                                                                 |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                                                                                                                                                                                                        |
| Plugin       | `designer`                                                                                                                                                                                                                                                                                                                      |
| Last updated | 2026-12-03                                                                                                                                                                                                                                                                                                                      |
| Related      | [Designer ADR-0001](adr/0001-keep-the-projects-of-the-designer-plugin-in-its-own-table.md), [ADR-0035](../../../docs/adr/0035-find-plugins-at-build-time-in-folders-of-their-own.md), [ADR-0045](../../../docs/adr/0045-switch-the-sidebar-between-views-with-an-activity-bar.md), [Plugins](../../../docs/features/plugins.md) |

## Intent

The owner wants a design surface in Mannie, in the manner of Figma or of Claude's designer, that works differently from both and is built up step by step. This document describes the current behavior. Proposed additions are linked under Parts.

The owner creates named projects in the sidebar and switches between them. On Windows the selected project opens a native graphics viewport. Its rectangle keeps its position, size and fill across restarts.

## Behavior

- Designer is a plugin on the Plugins page with a switch, off by default, like every plugin.
- While Designer is on, the activity bar has a Designer entry with the pen tool icon, after Notebooks and before the Databases of Workers. Selecting it shows the sidebar with the entry's name and its group "Projects", and the main area shows the Designer view.
- The sidebar's group has the heading "Projects" and the plus at its end, as the groups of Notebooks, of the Databases view and of the chat's Projects do.
- The plus opens a dialog that asks for the project's name, with "Create project" and "Cancel". The plugin trims leading and trailing whitespace, accepts up to 100 Unicode code points in the trimmed name and rejects control characters. "Create project" stays disabled while the name is blank.
- Names are unique under SQLite's ASCII case-insensitive comparison. If creation fails, the dialog stays open and explains the error so the owner can correct it or retry.
- A project that the owner creates appears at the top of the group and becomes the active project. Each project has a row with a folder and its name. Selecting another row changes the active project and moves the active mark to that row.
- The main area opens the active project's viewport or shows the empty state when there are no projects. The view's heading in the window is "Designer".
- Projects survive a window reload and an application restart. The newest project is active when the owner has made no selection in the current window.
- Turning Designer off removes its activity, sidebar, view and dialogs. The shell returns to Chat when Designer was active. Turning it on again restores its project list.
- Designer adds no tool, settings section, side panel or mention, and contributes nothing to conversations or the model. It has no way to rename or remove a project yet.

## Fit

Designer registers its activity, view, sidebar and dialogs through the SDK's `navigation`, `views`, `sidebarPanels` and `overlays` slots. Its commands and channels use generated IPC bindings. The plugin keeps projects and their canvas documents through the SDK's `store` service. [ADR-0034](../../../docs/adr/0034-build-plugins-on-a-plugin-sdk.md), [ADR-0045](../../../docs/adr/0045-switch-the-sidebar-between-views-with-an-activity-bar.md).

The project list follows the shape of the Notebooks plugin: a command that changes the table and a channel that sends full snapshots of the projects. Designer follows the project list while the plugin is on and leases a graphics surface while the selected project's view is mounted. [ADR-0030](../../../docs/adr/0030-split-mannie-into-a-core-and-plugins.md), [Designer ADR-0001](adr/0001-keep-the-projects-of-the-designer-plugin-in-its-own-table.md).

## Parts

- [Native graphics viewport](viewport.md) draws a rectangle whose color the owner changes from the Designer view.
- [Persisted document](persisted-document.md) keeps that rectangle's position, size and fill across restarts.
- [Canvas controls](canvas-controls.md) orders the controls for a project's elements in features that each ship on their own.
- [Canvas selection](selection.md) describes how the owner selects the rectangle with the pointer or keyboard.
- [Geometry fields](geometry-fields.md) move and resize the selected rectangle in document units.
- [Move](move.md) drags the rectangle on the canvas and nudges the selection with arrow keys.
- [Resize](resize.md) resizes the selected rectangle from its corner and edge handles, with Shift for aspect ratio and Alt for centered scaling.
- [Undo and redo](undo-redo.md) reverses and reapplies completed geometry and fill edits per project for the current window session.
- [Rotate](rotate.md) rotates the selected rectangle from a native rotation handle or an Angle field, with Shift snapping to 15-degree increments and rotated hit testing.
- [Zoom](zoom.md) zooms the canvas around the pointer with the wheel or toolbar and keyboard controls from 5% to 6,400%, keeping hit testing and handle sizes aligned.
- [Pan](pan.md) pans the camera with Space-drag, middle-button drag or keyboard arrow shortcuts without changing element coordinates.
- [Fit the drawing](fit-drawing.md) frames all canvas elements with a margin or restores the starting view on an empty canvas via a toolbar control or Shift+1 / Ctrl+1.
- [Add a rectangle](add-rectangle.md) creates, persists and selects a new rectangle at a deterministic visible offset with its own stable ID and single-step undo.
- [Draw a rectangle](draw-rectangle.md) switches to a rectangle tool (`R`) to preview a dragged rectangle natively, commit it at the top of the stacking order and return to the select tool (`V`).
- [Layers list](layers-list.md) shows the active project's elements in paint order inside the Designer sidebar with two-way selection sync, keyboard navigation and loading, empty and error states.
- [Overlap selection](overlap-selection.md) resolves clicks and drags across overlapping elements from topmost to bottommost in agreement with the renderer and the Layers list.
- [Delete](delete.md) erases the selected element via Delete, Backspace or the toolbar with single-step undo back to its original stacking position and usable empty documents.
- [Duplicate](duplicate.md) creates an independent selected copy of the selected element with a visible offset, new ID and single-step undo via toolbar button or Ctrl+D.
- [Layer order](layer-order.md) moves elements forward, backward, to the front or to the back in stacking order, updating rendering, hit testing and the Layers list together with single-step undo.
- [Fill control](fill-control.md) replaces the hue slider with a validated sRGB hex color picker, text input and swatches so every element keeps its own color.
- [Multiple selection](multiple-selection.md) adds Shift-click multi-selection across the canvas and Layers list, native per-member and aggregate outlines, count announcements and atomic multi-element delete, duplicate and layer order.
- [Marquee](marquee.md) adds empty-canvas marquee drag selection with a native translucent overlay, rotated partial-overlap hit testing, Shift additive selection and Escape restore.
- [Move a selection](move-selection.md) moves all selected elements together via pointer drag, arrow nudging or aggregate X/Y fields with rigid-body boundary clamping and single-step undo.
- [Resize a selection](resize-selection.md) draws aggregate corner handles and scales multi-element selections about the opposite handle or via aggregate Width and Height fields with single-step undo.
- [Rotate a selection](rotate-selection.md) draws an aggregate rotation handle and rotates multi-element selections about their center via the handle or Angle field with Shift snapping and single-step undo.
- [Snapping and guides](snapping-and-guides.md) snaps move and resize gestures to viewport and element edges and centers with native guide lines and live Ctrl/Cmd bypass.
- [Align a selection](align-selection.md) aligns two or more selected elements to their left, horizontal center, right, top, vertical center or bottom with keyboard shortcuts and single-step undo.
- [Distribute a selection](distribute-selection.md) spaces three or more selected elements with equal horizontal or vertical gaps for unequal sizes with keyboard shortcuts, disabled explanations and single-step undo.

## Design

The manifest `plugin.toml` names the plugin `designer` on SDK 1, with `order = 85`, after Browser, and its Rust entry `mannie-designer`. It declares the services `store` and `graphics`.

The crate `crates/mannie-designer` includes these modules:

- `commands.rs` holds `create_project`, which takes a name and returns the saved project, and `follow_projects`, which delivers a full list on subscription and after changes while Designer is on. It defines the name length limit and the plugin error codes `name_taken` and `storage_failed`.
- `store.rs` owns the migrations and statements for `designer_projects` and `designer_elements`. It seeds a project's first rectangle and commits changes to fill or geometry with the document's next revision. [Designer ADR-0002](adr/0002-store-each-projects-canvas-elements.md).
- `plugin.rs` reads the projects when Designer starts and fails the start with `storage_failed` when it cannot read them. It updates the snapshots after a project is saved.
- `viewport.rs` defines the viewport channel and commands to place the surface, read its document, select a rectangle and edit its hue or geometry. The host clips the plugin's scene to the viewport. [Native graphics viewport](viewport.md).

The UI registers the navigation entry `designer` with `order = 15`, the view `designer`, the sidebar panel `designer.projects` and the overlay `designer.dialogs`. The sidebar shows loading, empty and error states, with a retry when following projects fails. The UI keeps project selection in memory. The catalog `messages/en.json` supplies the view's labels, status and errors.

## Acceptance

- `cargo nextest run --manifest-path plugins/designer/Cargo.toml --workspace --all-features --locked` checks the manifest, IPC interface, input validation, dispatch through the host, delivery of a created project to subscribers and rejection of an ASCII case variant of an existing name.
- The plugin's Vitest tests cover registration and teardown of the UI, following and retrying the project list, selecting a newly created project and keeping the dialog open when the plugin refuses a duplicate name.
- In the desktop app, turn Designer on and create two projects using the sidebar, including `Landing page`. Check that the newest project is at the top and active. Select each row and check that the active mark follows the selection. Try to create `landing PAGE` and check that the dialog stays open and shows the duplicate-name error.
- Reload the window and restart Mannie. Check that both projects are listed and the newest is active each time. With Designer open, turn it off and check that the shell returns to Chat. Turn it back on and check that both projects are still listed. Check the flow with the keyboard and in both themes.
