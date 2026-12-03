<script lang="ts">
  import * as Alert from '@mannie/plugin-sdk/components/alert';
  import { Button } from '@mannie/plugin-sdk/components/button';
  import { formatCount } from '@mannie/plugin-sdk/format';
  import AlignCenterHorizontalIcon from '@mannie/plugin-sdk/icons/align-center-horizontal';
  import AlignCenterVerticalIcon from '@mannie/plugin-sdk/icons/align-center-vertical';
  import AlignEndHorizontalIcon from '@mannie/plugin-sdk/icons/align-end-horizontal';
  import AlignEndVerticalIcon from '@mannie/plugin-sdk/icons/align-end-vertical';
  import AlignHorizontalSpaceBetweenIcon from '@mannie/plugin-sdk/icons/align-horizontal-space-between';
  import AlignStartHorizontalIcon from '@mannie/plugin-sdk/icons/align-start-horizontal';
  import AlignStartVerticalIcon from '@mannie/plugin-sdk/icons/align-start-vertical';
  import AlignVerticalSpaceBetweenIcon from '@mannie/plugin-sdk/icons/align-vertical-space-between';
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
  import { alignShortcutOf, distributeShortcutOf } from '../utils/canvas-align.js';
  import { toolShortcutOf } from '../utils/canvas-draw.js';
  import { addRectangleShortcutOf, deleteShortcutOf, duplicateShortcutOf } from '../utils/canvas-elements.js';
  import { formatGeometryValue } from '../utils/canvas-geometry.js';
  import { historyShortcutOf } from '../utils/canvas-history.js';
  import { layerOrderShortcutOf } from '../utils/canvas-layers.js';
  import { nudgeDirectionOf } from '../utils/canvas-move.js';
  import { hasGeometry } from '../utils/canvas-selection.js';
  import { fitShortcutOf, zoomShortcutOf } from '../utils/canvas-view.js';
  import { watchViewport } from '../utils/viewport-placement.js';

  import FillControl from './FillControl.svelte';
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

  const sceneReady = $derived(viewport.confirmed !== null && viewport.failure === null);
  const selectionText = $derived.by(() => {
    if (!viewport.hasElements) {
      return m.designer_canvas_empty();
    }
    const count = viewport.selectedIds.length;
    if (count === 0) {
      return m.designer_selection_empty();
    }
    if (count > 1) {
      const bounds = viewport.aggregateSelectionBounds;
      if (!bounds) {
        return m.designer_selection_empty();
      }
      return m.designer_selection_multiple({
        count: formatCount(count),
        height: formatGeometryValue(bounds.height),
        width: formatGeometryValue(bounds.width),
        x: formatGeometryValue(bounds.x),
        y: formatGeometryValue(bounds.y),
      });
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
    // Initial placement can read reactive state while sending IPC. Edits must keep this observer.
    return untrack(() => watchViewport(element, (placement) => viewport.place(placement)));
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
    const deletingLast = viewport.elements.length <= viewport.selectedIds.length;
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

  const GESTURE_MODIFIER_KEYS = ['Shift', 'Alt', 'Control', 'Meta'];

  function isAdjustingGesture(): boolean {
    if (viewport.activeHandle !== null) {
      return true;
    }
    if (viewport.cursor === 'grabbing') {
      return true;
    }
    return viewport.dragging || viewport.drawing || viewport.marqueeing;
  }

  function isGestureModifierKey(key: string): boolean {
    return GESTURE_MODIFIER_KEYS.includes(key);
  }

  function handleWindowKeyDown(event: KeyboardEvent): void {
    const outsideTextInput = !isTextInputTarget(event.target) && !hasOpenDialog();
    if (event.key === 'Escape') {
      const cancelledGesture = viewport.dragActive;
      const nonSelectTool = viewport.tool !== 'select';
      const hasSelection = viewport.selectedIds.length > 0;
      viewport.cancelPreview();
      if (!cancelledGesture && nonSelectTool) {
        viewport.setTool('select');
      } else if (!cancelledGesture && outsideTextInput && viewport.canSelect && hasSelection) {
        viewport.select({ kind: 'clear' });
      }
      return;
    }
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
    if (isAdjustingGesture() && isGestureModifierKey(event.key)) {
      if (event.key === 'Alt') {
        event.preventDefault();
      }
      viewport.updateResizeModifiers({
        alt: event.altKey,
        ctrl: event.ctrlKey || event.metaKey,
        shift: event.shiftKey,
      });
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
      return;
    }
    const distributeAxis = distributeShortcutOf(event);
    const hasDistributeShortcut = distributeAxis !== null;
    if (hasDistributeShortcut && outsideTextInput && viewport.canDistribute) {
      event.preventDefault();
      viewport.distributeSelected(distributeAxis);
      return;
    }
    const alignKind = alignShortcutOf(event);
    const hasAlignShortcut = alignKind !== null;
    if (hasAlignShortcut && outsideTextInput && viewport.canAlign) {
      event.preventDefault();
      viewport.alignSelected(alignKind);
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
    if (isAdjustingGesture() && isGestureModifierKey(event.key)) {
      if (event.key === 'Alt') {
        event.preventDefault();
      }
      viewport.updateResizeModifiers({
        alt: event.altKey,
        ctrl: event.ctrlKey || event.metaKey,
        shift: event.shiftKey,
      });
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
      ctrl: event.ctrlKey || event.metaKey,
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
      viewport.moveDrag(event.pointerId, client, {
        alt: event.altKey,
        ctrl: event.ctrlKey || event.metaKey,
        shift: event.shiftKey,
      });
      return;
    }
    const canHover = viewport.canEditGeometry || viewport.canEditMultiSelection;
    if (!canHover) {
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
      { alt: event.altKey, ctrl: event.ctrlKey || event.metaKey, shift: event.shiftKey },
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
      viewport.select({
        bounds,
        client: { x: event.clientX, y: event.clientY },
        kind: 'point',
        shift: event.shiftKey,
      });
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
    const noSelection = viewport.selectedIds.length === 0;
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

<div class="flex min-h-0 min-w-0 flex-1 flex-col gap-3 p-4" data-designer-project={project.id}>
  <div class="flex shrink-0 flex-wrap items-center justify-between gap-2">
    <h2 class="min-w-0 truncate text-base font-medium" data-content="">{project.name}</h2>
    <div class="flex flex-wrap items-center gap-1" data-designer-toolbar="">
      <Button
        aria-label={m.designer_tool_select()}
        aria-pressed={viewport.tool === 'select'}
        data-designer-tool="select"
        disabled={!viewport.canSelect}
        size="icon-sm"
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
        size="icon-sm"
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
        size="icon-sm"
        title={m.designer_add_rectangle()}
        variant="outline"
        bind:ref={addButtonRef}
        onclick={() => viewport.addRectangle()}
      >
        <SquarePlusIcon class="size-4" />
      </Button>

      <Button
        aria-label={m.designer_duplicate()}
        data-designer-duplicate=""
        disabled={!viewport.canDuplicate}
        size="icon-sm"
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
        size="icon-sm"
        title={m.designer_delete()}
        variant="outline"
        bind:ref={deleteButtonRef}
        onclick={deleteSelectionAndKeepFocus}
      >
        <TrashIcon class="size-4" />
      </Button>

      <Button
        aria-label={viewport.canAlign ? m.designer_align_left() : m.designer_align_left_disabled()}
        data-designer-align="left"
        disabled={!viewport.canAlign}
        size="icon-sm"
        title={viewport.canAlign ? m.designer_align_left() : m.designer_align_left_disabled()}
        variant="outline"
        onclick={() => viewport.alignSelected('left')}
      >
        <AlignStartVerticalIcon class="size-4" />
      </Button>

      <Button
        aria-label={viewport.canAlign ? m.designer_align_center_x() : m.designer_align_center_x_disabled()}
        data-designer-align="center-x"
        disabled={!viewport.canAlign}
        size="icon-sm"
        title={viewport.canAlign ? m.designer_align_center_x() : m.designer_align_center_x_disabled()}
        variant="outline"
        onclick={() => viewport.alignSelected('center-x')}
      >
        <AlignCenterVerticalIcon class="size-4" />
      </Button>

      <Button
        aria-label={viewport.canAlign ? m.designer_align_right() : m.designer_align_right_disabled()}
        data-designer-align="right"
        disabled={!viewport.canAlign}
        size="icon-sm"
        title={viewport.canAlign ? m.designer_align_right() : m.designer_align_right_disabled()}
        variant="outline"
        onclick={() => viewport.alignSelected('right')}
      >
        <AlignEndVerticalIcon class="size-4" />
      </Button>

      <Button
        aria-label={viewport.canAlign ? m.designer_align_top() : m.designer_align_top_disabled()}
        data-designer-align="top"
        disabled={!viewport.canAlign}
        size="icon-sm"
        title={viewport.canAlign ? m.designer_align_top() : m.designer_align_top_disabled()}
        variant="outline"
        onclick={() => viewport.alignSelected('top')}
      >
        <AlignStartHorizontalIcon class="size-4" />
      </Button>

      <Button
        aria-label={viewport.canAlign ? m.designer_align_center_y() : m.designer_align_center_y_disabled()}
        data-designer-align="center-y"
        disabled={!viewport.canAlign}
        size="icon-sm"
        title={viewport.canAlign ? m.designer_align_center_y() : m.designer_align_center_y_disabled()}
        variant="outline"
        onclick={() => viewport.alignSelected('center-y')}
      >
        <AlignCenterHorizontalIcon class="size-4" />
      </Button>

      <Button
        aria-label={viewport.canAlign ? m.designer_align_bottom() : m.designer_align_bottom_disabled()}
        data-designer-align="bottom"
        disabled={!viewport.canAlign}
        size="icon-sm"
        title={viewport.canAlign ? m.designer_align_bottom() : m.designer_align_bottom_disabled()}
        variant="outline"
        onclick={() => viewport.alignSelected('bottom')}
      >
        <AlignEndHorizontalIcon class="size-4" />
      </Button>

      <Button
        aria-label={viewport.canDistribute
          ? m.designer_distribute_horizontal()
          : m.designer_distribute_horizontal_disabled()}
        data-designer-distribute="horizontal"
        disabled={!viewport.canDistribute}
        size="icon-sm"
        title={viewport.canDistribute
          ? m.designer_distribute_horizontal()
          : m.designer_distribute_horizontal_disabled()}
        variant="outline"
        onclick={() => viewport.distributeSelected('horizontal')}
      >
        <AlignHorizontalSpaceBetweenIcon class="size-4" />
      </Button>

      <Button
        aria-label={viewport.canDistribute
          ? m.designer_distribute_vertical()
          : m.designer_distribute_vertical_disabled()}
        data-designer-distribute="vertical"
        disabled={!viewport.canDistribute}
        size="icon-sm"
        title={viewport.canDistribute ? m.designer_distribute_vertical() : m.designer_distribute_vertical_disabled()}
        variant="outline"
        onclick={() => viewport.distributeSelected('vertical')}
      >
        <AlignVerticalSpaceBetweenIcon class="size-4" />
      </Button>

      <Button
        aria-label={m.designer_undo()}
        data-designer-undo=""
        disabled={!viewport.canUndo}
        size="icon-sm"
        title={m.designer_undo()}
        variant="outline"
        onclick={() => viewport.undo()}
      >
        <Undo2Icon class="size-4" />
      </Button>

      <Button
        aria-label={m.designer_redo()}
        data-designer-redo=""
        disabled={!viewport.canRedo}
        size="icon-sm"
        title={m.designer_redo()}
        variant="outline"
        onclick={() => viewport.redo()}
      >
        <Redo2Icon class="size-4" />
      </Button>

      <Button
        aria-label={m.designer_zoom_out()}
        data-designer-zoom-out=""
        disabled={!viewport.canZoomOut}
        size="icon-sm"
        title={m.designer_zoom_out()}
        variant="outline"
        onclick={() => viewport.zoomOut()}
      >
        <ZoomOutIcon class="size-4" />
      </Button>

      <Button
        class="h-8 min-w-12 px-2 text-xs tabular-nums"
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
        size="icon-sm"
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
        size="icon-sm"
        title={viewport.hasElements ? m.designer_zoom_fit() : m.designer_zoom_fit_empty()}
        variant="outline"
        onclick={() => viewport.fitDrawing()}
      >
        <Maximize2Icon class="size-4" />
      </Button>
    </div>
  </div>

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
        data-designer-guides={viewport.guideCount > 0 ? String(viewport.guideCount) : undefined}
        data-designer-handle={viewport.activeHandle ?? undefined}
        data-designer-marqueeing={viewport.marqueeing ? '' : undefined}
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
    <div class="flex min-w-0 shrink-0 flex-wrap items-start gap-x-4 gap-y-1">
      <GeometryFields {viewport} />
      <FillControl {viewport} />
    </div>
  {/if}

  <div class="sr-only">
    <p id={`${labelId}-instructions`}>
      {m.designer_canvas_instructions()}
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
</style>
