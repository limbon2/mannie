<script lang="ts">
  import * as Alert from '@mannie/plugin-sdk/components/alert';
  import { Button } from '@mannie/plugin-sdk/components/button';
  import * as Field from '@mannie/plugin-sdk/components/field';
  import { Slider } from '@mannie/plugin-sdk/components/slider';
  import { formatCount } from '@mannie/plugin-sdk/format';
  import CopyIcon from '@mannie/plugin-sdk/icons/copy';
  import Maximize2Icon from '@mannie/plugin-sdk/icons/maximize-2';
  import MousePointer2Icon from '@mannie/plugin-sdk/icons/mouse-pointer-2';
  import Redo2Icon from '@mannie/plugin-sdk/icons/redo-2';
  import SquareIcon from '@mannie/plugin-sdk/icons/square';
  import SquarePlusIcon from '@mannie/plugin-sdk/icons/square-plus';
  import TrashIcon from '@mannie/plugin-sdk/icons/trash';
  import Undo2Icon from '@mannie/plugin-sdk/icons/undo-2';
  import ZoomInIcon from '@mannie/plugin-sdk/icons/zoom-in';
  import ZoomOutIcon from '@mannie/plugin-sdk/icons/zoom-out';
  import { onMount, untrack } from 'svelte';

  import type { ProjectView } from '../generated/bindings.js';
  import { m } from '../generated/messages.js';
  import { activeCanvas } from '../state/active-canvas.svelte.js';
  import { ProjectViewport } from '../state/viewport.svelte.js';
  import { toolShortcutOf } from '../utils/canvas-draw.js';
  import { addRectangleShortcutOf, deleteShortcutOf, duplicateShortcutOf } from '../utils/canvas-elements.js';
  import { formatGeometryValue } from '../utils/canvas-geometry.js';
  import { historyShortcutOf } from '../utils/canvas-history.js';
  import { layerOrderShortcutOf } from '../utils/canvas-layers.js';
  import { nudgeDirectionOf } from '../utils/canvas-move.js';
  import { hasGeometry } from '../utils/canvas-selection.js';
  import { fitShortcutOf, zoomShortcutOf } from '../utils/canvas-view.js';
  import { watchViewport } from '../utils/viewport-placement.js';

  import GeometryFields from './GeometryFields.svelte';

  interface Props {
    project: ProjectView;
  }

  type CanvasClick = MouseEvent & { currentTarget: HTMLElement };
  type CanvasPointerEvent = PointerEvent & { currentTarget: HTMLElement };
  type CanvasWheelEvent = WheelEvent & { currentTarget: HTMLElement };

  let { project }: Props = $props();

  // DesignerView keys this component by project ID. A refreshed project snapshot keeps the lease.
  const viewport = new ProjectViewport(untrack(() => project.id));
  const labelId = $props.id();

  let canvasRef = $state<HTMLButtonElement | null>(null);
  let addButtonRef = $state<HTMLButtonElement | null>(null);
  let deleteButtonRef = $state<HTMLButtonElement | null>(null);

  let capturedPointerId: number | null = null;
  let spaceUsedForPan = false;

  const formattedHue = $derived(m.designer_hue_degrees({ value: formatCount(viewport.hue) }));
  const sceneReady = $derived(viewport.confirmed !== null && viewport.failure === null);
  const selectionText = $derived.by(() => {
    if (!viewport.hasElements) {
      return m.designer_canvas_empty();
    }
    const element = viewport.selectedElement;
    if (!element || !hasGeometry(element)) {
      return m.designer_selection_empty();
    }
    const rotation = element.rotation ?? 0;
    const fields = {
      height: formatGeometryValue(element.height),
      width: formatGeometryValue(element.width),
      x: formatGeometryValue(element.x),
      y: formatGeometryValue(element.y),
    };
    if (rotation !== 0) {
      return m.designer_selection_rectangle_rotated({
        ...fields,
        rotation: formatGeometryValue(rotation),
      });
    }
    return m.designer_selection_rectangle(fields);
  });

  function followBounds(element: HTMLElement): () => void {
    // Initial placement can read the selected hue while sending IPC. A hue edit must keep this observer.
    return untrack(() => watchViewport(element, (placement) => viewport.place(placement)));
  }

  // The registry slider forwards props to its group. Its thumb owns keyboard focus and ARIA values.
  function labelThumb(element: HTMLElement): void {
    const thumb = element.querySelector('[role="slider"]');
    if (thumb === null) {
      return;
    }
    thumb.setAttribute('aria-labelledby', labelId);
    $effect(() => {
      thumb.ariaValueText = formattedHue;
    });
  }

  function changeHue(hue: number): void {
    viewport.changeHue(hue);
  }

  function commitHue(hue: number): void {
    viewport.commitHue(hue);
  }

  const nonTextInputTypes = new Set(['button', 'checkbox', 'radio']);

  function isTextInputTarget(target: EventTarget | null): boolean {
    if (target instanceof HTMLTextAreaElement) {
      return true;
    }
    if (target instanceof HTMLInputElement) {
      return !nonTextInputTypes.has(target.type);
    }
    if (target instanceof HTMLElement) {
      return target.isContentEditable;
    }
    return false;
  }

  function hasOpenDialog(): boolean {
    return document.querySelector('[role="dialog"], [role="alertdialog"]') !== null;
  }

  function deleteSelectionAndKeepFocus(): void {
    const deletingLast = viewport.elements.length <= 1;
    const active = document.activeElement;
    const focusedOnDelete = active === deleteButtonRef;
    const isElement = active instanceof Element;
    const focusedOnLayer = isElement && active.closest('[data-designer-layer]') !== null;
    const shouldMoveFocus = focusedOnDelete || focusedOnLayer;
    viewport.deleteSelected();
    if (deletingLast && shouldMoveFocus) {
      addButtonRef?.focus();
    } else if (shouldMoveFocus) {
      canvasRef?.focus();
    }
  }

  function handleWindowKeyDown(event: KeyboardEvent): void {
    if (event.key === 'Escape') {
      const cancelledGesture = viewport.dragActive;
      const nonSelectTool = viewport.tool !== 'select';
      viewport.cancelPreview();
      if (!cancelledGesture && nonSelectTool) {
        viewport.setTool('select');
      }
      return;
    }
    const outsideTextInput = !isTextInputTarget(event.target) && !hasOpenDialog();
    const isSpaceKey = event.code === 'Space' || event.key === ' ';
    if (isSpaceKey && outsideTextInput) {
      if (!event.repeat) {
        spaceUsedForPan = false;
      }
      viewport.setSpacePan(true);
      if (event.target !== canvasRef) {
        event.preventDefault();
      }
      return;
    }
    const adjusting = viewport.activeHandle !== null || viewport.cursor === 'grabbing' || viewport.drawing;
    const isGestureModifier = event.key === 'Shift' || event.key === 'Alt';
    if (adjusting && isGestureModifier) {
      if (event.key === 'Alt') {
        event.preventDefault();
      }
      viewport.updateResizeModifiers({ alt: event.altKey, shift: event.shiftKey });
      return;
    }
    const shortcut = historyShortcutOf(event);
    const hasHistoryShortcut = shortcut !== null;
    if (hasHistoryShortcut && outsideTextInput) {
      event.preventDefault();
      if (shortcut === 'undo') {
        viewport.undo();
      } else {
        viewport.redo();
      }
      return;
    }
    const zoomShortcut = zoomShortcutOf(event);
    const hasZoomShortcut = zoomShortcut !== null;
    if (hasZoomShortcut && outsideTextInput) {
      event.preventDefault();
      if (zoomShortcut === 'in') {
        viewport.zoomIn();
      } else if (zoomShortcut === 'out') {
        viewport.zoomOut();
      } else {
        viewport.resetZoom();
      }
      return;
    }
    if (fitShortcutOf(event) && outsideTextInput) {
      event.preventDefault();
      viewport.fitDrawing();
      return;
    }
    if (addRectangleShortcutOf(event) && outsideTextInput) {
      event.preventDefault();
      viewport.addRectangle();
      return;
    }
    const nextTool = toolShortcutOf(event);
    const hasToolShortcut = nextTool !== null;
    if (hasToolShortcut && outsideTextInput) {
      event.preventDefault();
      viewport.setTool(nextTool);
      return;
    }
    if (deleteShortcutOf(event) && outsideTextInput && viewport.canDelete) {
      event.preventDefault();
      deleteSelectionAndKeepFocus();
      return;
    }
    if (duplicateShortcutOf(event) && outsideTextInput) {
      event.preventDefault();
      viewport.duplicateSelected();
      return;
    }
    const orderAction = layerOrderShortcutOf(event);
    const hasOrderShortcut = orderAction !== null;
    if (hasOrderShortcut && outsideTextInput) {
      event.preventDefault();
      viewport.reorderSelected(orderAction);
    }
  }

  function handleWindowKeyUp(event: KeyboardEvent): void {
    const isSpaceKey = event.code === 'Space' || event.key === ' ';
    if (isSpaceKey) {
      viewport.setSpacePan(false);
      if (spaceUsedForPan) {
        event.preventDefault();
        spaceUsedForPan = false;
      }
      return;
    }
    const adjusting = viewport.activeHandle !== null || viewport.cursor === 'grabbing' || viewport.drawing;
    const isGestureModifier = event.key === 'Shift' || event.key === 'Alt';
    if (adjusting && isGestureModifier) {
      if (event.key === 'Alt') {
        event.preventDefault();
      }
      viewport.updateResizeModifiers({ alt: event.altKey, shift: event.shiftKey });
    }
  }

  function handleWindowBlur(): void {
    spaceUsedForPan = false;
    viewport.setSpacePan(false);
    viewport.cancelPreview();
  }

  function capturePointer(target: HTMLElement, pointerId: number): void {
    capturedPointerId = pointerId;
    if (typeof target.setPointerCapture !== 'function') {
      return;
    }
    // Synthetic pointer events in tests may not map to an active browser pointer.
    try {
      target.setPointerCapture(pointerId);
    } catch {
      capturedPointerId = null;
    }
  }

  function releaseCapture(target: HTMLElement | null, pointerId: number | null): void {
    if (pointerId === null) {
      return;
    }
    if (capturedPointerId === pointerId) {
      capturedPointerId = null;
    }
    const canRelease = target !== null && typeof target.hasPointerCapture === 'function';
    if (canRelease && target.hasPointerCapture(pointerId)) {
      target.releasePointerCapture(pointerId);
    }
  }

  function startPointerMove(event: CanvasPointerEvent): void {
    viewport.clearSuppressedClick();
    const isMiddle = event.button === 1 && event.isPrimary;
    if (isMiddle) {
      event.preventDefault();
      const startedPan = viewport.beginPan(event.pointerId, { x: event.clientX, y: event.clientY });
      if (startedPan) {
        capturePointer(event.currentTarget, event.pointerId);
      }
      return;
    }
    const primary = event.button === 0 && event.isPrimary;
    const placeholder = event.currentTarget.parentElement;
    if (!primary || !placeholder) {
      return;
    }
    const bounds = placeholder.getBoundingClientRect();
    const started = viewport.beginDrag({
      alt: event.altKey,
      bounds,
      client: { x: event.clientX, y: event.clientY },
      pointerId: event.pointerId,
      shift: event.shiftKey,
    });
    if (started) {
      if (viewport.panning) {
        spaceUsedForPan = true;
      }
      capturePointer(event.currentTarget, event.pointerId);
    }
  }

  function updatePointerMove(event: CanvasPointerEvent): void {
    const client = { x: event.clientX, y: event.clientY };
    if (viewport.dragActive) {
      viewport.moveDrag(event.pointerId, client, { alt: event.altKey, shift: event.shiftKey });
      return;
    }
    if (!viewport.canEditGeometry) {
      viewport.leaveCanvas();
      return;
    }
    const placeholder = event.currentTarget.parentElement;
    if (placeholder) {
      viewport.hoverCanvas(placeholder.getBoundingClientRect(), client);
    }
  }

  function finishPointerMove(event: CanvasPointerEvent): void {
    viewport.endDrag(
      event.pointerId,
      { x: event.clientX, y: event.clientY },
      { alt: event.altKey, shift: event.shiftKey },
    );
    releaseCapture(event.currentTarget, event.pointerId);
  }

  function abortPointerMove(event: CanvasPointerEvent): void {
    viewport.cancelDrag(event.pointerId);
    if (capturedPointerId === event.pointerId) {
      capturedPointerId = null;
    }
  }

  function handlePointerLeave(): void {
    if (!viewport.dragActive) {
      viewport.leaveCanvas();
    }
  }

  function handleCanvasWheel(event: CanvasWheelEvent): void {
    const placeholder = event.currentTarget.parentElement;
    if (!placeholder || !viewport.canSelect) {
      return;
    }
    event.preventDefault();
    viewport.zoomWheel(
      placeholder.getBoundingClientRect(),
      { x: event.clientX, y: event.clientY },
      event.deltaY,
      event.deltaMode,
    );
  }

  function activateCanvas(event: CanvasClick): void {
    // Enter, Space and assistive technology activate a native button without pointer coordinates.
    if (event.detail === 0) {
      viewport.clearSuppressedClick();
      viewport.select({ kind: 'select' });
      return;
    }
    if (viewport.consumeSuppressedClick()) {
      return;
    }
    const primary = event.button === 0;
    const placeholder = event.currentTarget.parentElement;
    if (primary && placeholder) {
      const bounds = placeholder.getBoundingClientRect();
      viewport.select({ kind: 'point', client: { x: event.clientX, y: event.clientY }, bounds });
    }
  }

  function handleCanvasKeyDown(event: KeyboardEvent): void {
    if (event.key === 'Escape') {
      if (viewport.cancelDrag()) {
        event.preventDefault();
        event.stopPropagation();
        releaseCapture(canvasRef, capturedPointerId);
        return;
      }
      if (viewport.tool !== 'select') {
        event.preventDefault();
        event.stopPropagation();
        viewport.setTool('select');
        return;
      }
      if (viewport.canSelect) {
        event.preventDefault();
        event.stopPropagation();
        viewport.select({ kind: 'clear' });
      }
      return;
    }

    const direction = nudgeDirectionOf(event.key);
    const hasDirection = direction !== null;
    const noCtrlMeta = !event.ctrlKey && !event.metaKey;
    if (hasDirection && noCtrlMeta && event.altKey && viewport.canSelect) {
      event.preventDefault();
      event.stopPropagation();
      viewport.panByKey(direction, event.shiftKey);
      return;
    }
    const unmodified = !event.altKey && noCtrlMeta;
    if (hasDirection && unmodified && viewport.canNudge) {
      event.preventDefault();
      event.stopPropagation();
      viewport.nudgeKeyDown(direction, event.shiftKey);
      return;
    }
    const noSelection = viewport.selectedId === null;
    if (hasDirection && unmodified && viewport.canSelect && noSelection) {
      event.preventDefault();
      event.stopPropagation();
      viewport.panByKey(direction, event.shiftKey);
    }
  }

  function handleCanvasAuxClick(event: MouseEvent): void {
    if (event.button === 1) {
      event.preventDefault();
    }
  }

  function handleCanvasKeyUp(event: KeyboardEvent): void {
    const direction = nudgeDirectionOf(event.key);
    if (direction !== null) {
      viewport.nudgeKeyUp(direction);
    }
  }

  function handleCanvasBlur(): void {
    viewport.flushNudge();
  }

  $effect(() => {
    const captureStale = !viewport.dragActive && capturedPointerId !== null;
    if (captureStale) {
      releaseCapture(canvasRef, capturedPointerId);
    }
  });

  onMount(() => {
    activeCanvas.attach(viewport);
    void viewport.open();

    return () => {
      activeCanvas.detach(viewport);
      viewport.dispose();
    };
  });
</script>

<svelte:window
  onblur={handleWindowBlur}
  onkeydown={handleWindowKeyDown}
  onkeyup={handleWindowKeyUp}
  onpointercancel={() => viewport.cancelPreview()}
/>

<div class="flex min-h-0 flex-1 flex-col gap-4 p-4" data-designer-project={project.id}>
  <div class="flex shrink-0 items-center justify-between gap-2">
    <h2 class="min-w-0 truncate text-base font-medium" data-content="">{project.name}</h2>
    <div class="flex shrink-0 items-center gap-1" data-designer-toolbar="">
      <Button
        aria-label={m.designer_tool_select()}
        aria-pressed={viewport.tool === 'select'}
        data-designer-tool="select"
        disabled={!viewport.canSelect}
        size="sm"
        title={m.designer_tool_select()}
        variant={viewport.tool === 'select' ? 'secondary' : 'outline'}
        onclick={() => viewport.setTool('select')}
      >
        <MousePointer2Icon class="size-4" />
      </Button>

      <Button
        aria-label={m.designer_tool_rectangle()}
        aria-pressed={viewport.tool === 'rectangle'}
        data-designer-tool="rectangle"
        disabled={!viewport.canSelect}
        size="sm"
        title={m.designer_tool_rectangle()}
        variant={viewport.tool === 'rectangle' ? 'secondary' : 'outline'}
        onclick={() => viewport.setTool('rectangle')}
      >
        <SquareIcon class="size-4" />
      </Button>

      <Button
        aria-label={m.designer_add_rectangle()}
        data-designer-add-rectangle=""
        disabled={!viewport.canSelect}
        size="sm"
        title={m.designer_add_rectangle()}
        variant="outline"
        bind:ref={addButtonRef}
        onclick={() => viewport.addRectangle()}
      >
        <SquarePlusIcon class="size-4" />
        <span>{m.designer_add_rectangle()}</span>
      </Button>

      <Button
        aria-label={m.designer_duplicate()}
        data-designer-duplicate=""
        disabled={!viewport.canDuplicate}
        size="sm"
        title={m.designer_duplicate()}
        variant="outline"
        onclick={() => viewport.duplicateSelected()}
      >
        <CopyIcon class="size-4" />
      </Button>

      <Button
        aria-label={m.designer_delete()}
        data-designer-delete=""
        disabled={!viewport.canDelete}
        size="sm"
        title={m.designer_delete()}
        variant="outline"
        bind:ref={deleteButtonRef}
        onclick={deleteSelectionAndKeepFocus}
      >
        <TrashIcon class="size-4" />
      </Button>

      <Button
        aria-label={m.designer_undo()}
        data-designer-undo=""
        disabled={!viewport.canUndo}
        size="sm"
        title={m.designer_undo()}
        variant="outline"
        onclick={() => viewport.undo()}
      >
        <Undo2Icon class="size-4" />
        <span>{m.designer_undo()}</span>
      </Button>

      <Button
        aria-label={m.designer_redo()}
        data-designer-redo=""
        disabled={!viewport.canRedo}
        size="sm"
        title={m.designer_redo()}
        variant="outline"
        onclick={() => viewport.redo()}
      >
        <Redo2Icon class="size-4" />
        <span>{m.designer_redo()}</span>
      </Button>

      <Button
        aria-label={m.designer_zoom_out()}
        data-designer-zoom-out=""
        disabled={!viewport.canZoomOut}
        size="sm"
        title={m.designer_zoom_out()}
        variant="outline"
        onclick={() => viewport.zoomOut()}
      >
        <ZoomOutIcon class="size-4" />
      </Button>

      <Button
        class="min-w-16 tabular-nums"
        aria-label={m.designer_zoom_reset()}
        data-designer-zoom={String(Math.round(viewport.view.zoom * 100))}
        data-designer-zoom-reset=""
        disabled={!viewport.canSelect}
        size="sm"
        title={m.designer_zoom_reset()}
        variant="outline"
        onclick={() => viewport.resetZoom()}
      >
        <span>{viewport.zoomLabel}</span>
      </Button>

      <Button
        aria-label={m.designer_zoom_in()}
        data-designer-zoom-in=""
        disabled={!viewport.canZoomIn}
        size="sm"
        title={m.designer_zoom_in()}
        variant="outline"
        onclick={() => viewport.zoomIn()}
      >
        <ZoomInIcon class="size-4" />
      </Button>

      <Button
        aria-label={viewport.hasElements ? m.designer_zoom_fit() : m.designer_zoom_fit_empty()}
        data-designer-zoom-fit=""
        disabled={!viewport.canSelect}
        size="sm"
        title={viewport.hasElements ? m.designer_zoom_fit() : m.designer_zoom_fit_empty()}
        variant="outline"
        onclick={() => viewport.fitDrawing()}
      >
        <Maximize2Icon class="size-4" />
      </Button>
    </div>
  </div>

  <Field.Field class="max-w-sm shrink-0">
    <div class="flex items-baseline justify-between gap-4">
      <Field.Title id={labelId}>{m.designer_rectangle_color()}</Field.Title>
      <span class="text-sm text-muted-foreground tabular-nums">{formattedHue}</span>
    </div>

    {#key viewport.sliderGeneration}
      <div {@attach labelThumb} data-designer-hue-track="">
        <Slider
          class="min-h-6"
          data-designer-hue=""
          disabled={!viewport.canEditHue}
          max={360}
          min={0}
          step={1}
          type="single"
          value={viewport.hue}
          onValueChange={changeHue}
          onValueCommit={commitHue}
        />
      </div>
    {/key}
  </Field.Field>

  {#if viewport.documentError !== null}
    <Alert.Root class="max-w-md shrink-0" data-designer-document-error="">
      <Alert.Description>
        <p>{viewport.documentError}</p>
        <Button size="sm" variant="outline" onclick={() => viewport.retryDocument()}>{m.designer_try_again()}</Button>
      </Alert.Description>
    </Alert.Root>
  {/if}

  <div
    class="relative flex min-h-0 flex-1 items-center justify-center overflow-hidden border bg-muted"
    data-designer-viewport=""
  >
    <div class="absolute inset-0" {@attach followBounds}>
      <Button
        class="size-full touch-none rounded-none active:translate-y-0"
        aria-describedby={`${labelId}-instructions ${labelId}-selection`}
        aria-label={m.designer_canvas_name()}
        data-designer-canvas=""
        data-designer-cursor={viewport.cursor === 'default' ? undefined : viewport.cursor}
        data-designer-dragging={viewport.dragging ? '' : undefined}
        data-designer-drawing={viewport.drawing ? '' : undefined}
        data-designer-handle={viewport.activeHandle ?? undefined}
        data-designer-panning={viewport.panning ? '' : undefined}
        data-designer-resizing={viewport.resizing ? '' : undefined}
        data-designer-rotating={viewport.rotating ? '' : undefined}
        disabled={!viewport.canSelect}
        variant="ghost"
        bind:ref={canvasRef}
        onauxclick={handleCanvasAuxClick}
        onblur={handleCanvasBlur}
        onclick={activateCanvas}
        onkeydown={handleCanvasKeyDown}
        onkeyup={handleCanvasKeyUp}
        onlostpointercapture={abortPointerMove}
        onpointercancel={abortPointerMove}
        onpointerdown={startPointerMove}
        onpointerleave={handlePointerLeave}
        onpointermove={updatePointerMove}
        onpointerup={finishPointerMove}
        onwheel={handleCanvasWheel}
      />
    </div>

    {#if viewport.failure !== null}
      <Alert.Root class="relative mx-4 max-w-md" data-designer-viewport-error="">
        <Alert.Description>
          <p>{viewport.failure.message}</p>
          {#if viewport.failure.retry}
            <Button size="sm" variant="outline" onclick={() => void viewport.open()}>{m.designer_try_again()}</Button>
          {/if}
        </Alert.Description>
      </Alert.Root>
    {:else if viewport.loading && !sceneReady}
      <p class="relative text-sm text-muted-foreground" role="status">{m.designer_viewport_loading()}</p>
    {/if}
  </div>

  {#if sceneReady}
    <GeometryFields {viewport} />
  {/if}

  <div class="sr-only">
    <p id={`${labelId}-instructions`}>
      {m.designer_canvas_instructions()}
      {m.designer_viewport_scene({ hue: formattedHue })}
    </p>

    <p id={`${labelId}-selection`} data-designer-selection="" role="status">{sceneReady ? selectionText : ''}</p>
  </div>
</div>

<style>
  /* The native child covers the placeholder. Keep keyboard focus visible outside its bounds. */
  [data-designer-viewport]:has(:global([data-designer-canvas]:focus-visible)) {
    outline: 2px solid var(--ring);
    outline-offset: 2px;
  }

  [data-designer-viewport] :global([data-designer-canvas][data-designer-cursor='nwse-resize']) {
    cursor: nwse-resize;
  }

  [data-designer-viewport] :global([data-designer-canvas][data-designer-cursor='nesw-resize']) {
    cursor: nesw-resize;
  }

  [data-designer-viewport] :global([data-designer-canvas][data-designer-cursor='ns-resize']) {
    cursor: ns-resize;
  }

  [data-designer-viewport] :global([data-designer-canvas][data-designer-cursor='ew-resize']) {
    cursor: ew-resize;
  }

  [data-designer-viewport] :global([data-designer-canvas][data-designer-cursor='grab']) {
    cursor: grab;
  }

  [data-designer-viewport] :global([data-designer-canvas][data-designer-cursor='grabbing']) {
    cursor: grabbing;
  }

  [data-designer-viewport] :global([data-designer-canvas][data-designer-cursor='crosshair']) {
    cursor: crosshair;
  }

  [data-designer-hue-track] :global([data-slot='slider-track']) {
    background: linear-gradient(to right, red, yellow, lime, cyan, blue, magenta, red);
  }

  [data-designer-hue-track] :global([data-slot='slider-range']) {
    background: transparent;
  }
</style>
