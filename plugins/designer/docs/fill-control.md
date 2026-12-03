# Fill control

|              |                                                                                                                                                                                                                                                |
| ------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status       | Building                                                                                                                                                                                                                                       |
| Last updated | 2026-12-03                                                                                                                                                                                                                                     |
| Part of      | [Designer](README.md)                                                                                                                                                                                                                          |
| Related      | [Canvas controls](canvas-controls.md), [Geometry fields](geometry-fields.md), [Designer ADR-0002](adr/0002-store-each-projects-canvas-elements.md), [ADR-0087](../../../docs/adr/0087-draw-bounded-graphics-scenes-in-document-coordinates.md) |

## Intent

A per-element fill control replaces the single-rectangle hue slider so every element keeps its own sRGB hex color across reloads and restarts, using the same validated preview and commit path as geometry edits, and removing the old slider and its catalog text.

## Behavior

- The hue slider (`[data-designer-hue]`), its track CSS and its catalog keys (`designer_rectangle_color`, `designer_hue_degrees`, `designer_viewport_scene`) are removed.
- A Fill control beside the geometry fields shows the selected element's canonical 6-digit hex color with a native color picker, a validated hex text input and preset swatches.
- Typing a valid 3- or 6-digit hex color or dragging the color picker previews the fill live on the selected element without writing to SQLite. Incomplete text stays editable; invalid text refuses to commit on Enter or blur with an actionable message and leaves the stored color unchanged.
- Pressing Enter, leaving the hex field with a valid change, picking a color or activating a swatch commits once against the confirmed revision, records one undo history entry and persists the element's color independently of other elements.
- Each row in the Layers list displays a swatch of that element's fill color.
- When nothing is selected, the Fill controls are disabled. Existing projects upgraded from earlier migrations keep their original RGB colors by mapping their saved `hue` to a 6-digit hex color when `fill` is `NULL`.

## Fit

Store Migration 4 adds a nullable `fill` column (lowercase 6-digit hex with a SQLite `CHECK` constraint) to `designer_elements`, preserving backward compatibility with upgraded rows. `DocumentElement`, `set_viewport_color`, `commit_viewport_color`, `create_viewport_element` and `set_viewport_draft_rectangle` carry validated 6-digit hex color strings instead of integer hues.

## Design

- `store.rs` adds Migration 4 (`fill TEXT`), reads `fill` with a `hue_to_fill` fallback for upgraded rows, writes lowercase hex on insert and updates `fill` via `SET_FILL`.
- `document.rs` replaces `hue: u16` with `fill: String`, validates lowercase 6-digit hex (`valid_fill`), parses sRGB channels (`parse_fill_rgb`) and converts legacy hues (`hue_to_fill`).
- `viewport.rs` and `viewport/session.rs` validate `fill` on all color, creation and draft commands and paint exact sRGB colors.
- `ui/utils/canvas-color.ts` parses and normalizes 3- and 6-digit hex inputs (`parseHexFill`) and provides preset swatches (`FILL_SWATCHES`).
- `ui/components/FillControl.svelte` renders the picker, hex input, swatches and inline validation error, and `LayersList.svelte` displays each layer's fill swatch.

## Acceptance

- Rust tests verify Migration 4 upgrades legacy `hue` rows cleanly, persists distinct 6-digit hex colors per element across reopen and rejects malformed hex strings before reaching the graphics host.
- Pure Node and viewport state tests verify hex parsing/shorthand expansion, invalid hex refusal, live preview, per-element independent fills, undo/redo and removal of the old hue state.
- The Windows [viewport test](../tests/e2e/viewport.test.ts) verifies the old hue slider is absent, two elements keep different colors across a reload, invalid hex is refused and storage failures roll back and retry cleanly.
