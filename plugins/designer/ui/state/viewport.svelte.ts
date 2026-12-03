import {
  batchChannel,
  call,
  type ChannelMessage,
  type PluginCallFailure,
  type SubscriptionId,
  unsubscribe,
} from '@mannie/plugin-sdk/ipc';
import { hostRefusalMessage, ipcFailureMessage } from '@mannie/plugin-sdk/messages';
import type { LayerRect } from '@mannie/plugin-sdk/surface';

import {
  channels,
  commands,
  type DocumentElement,
  type DocumentSnapshot,
  type GraphicsEvent,
  type GraphicsPlacement,
  type ViewportError,
} from '../generated/bindings.js';
import { m } from '../generated/messages.js';
import { alignElements, type AlignKind, type DistributeAxis, distributeElements } from '../utils/canvas-align.js';
import { DEFAULT_FILL, parseHexFill } from '../utils/canvas-color.js';
import {
  type CanvasTool,
  type DrawState,
  type DrawTransition,
  IDLE_DRAW,
  reduceDrawRectangle,
} from '../utils/canvas-draw.js';
import {
  DEFAULT_RECT_FILL,
  duplicatedElement,
  type NewElementSpec,
  nextAddedElement,
} from '../utils/canvas-elements.js';
import {
  formatGeometryValue,
  type GeometryEdit,
  type GeometryField,
  geometryOf,
  sameGeometry,
} from '../utils/canvas-geometry.js';
import type { HistoryDirection, SnapshotElement, SnapshotTransform } from '../utils/canvas-history.js';
import { canReorder as canReorderIds, type LayerOrderAction, reorderedIds } from '../utils/canvas-layers.js';
import {
  IDLE_MARQUEE,
  marqueeSelectedIds,
  type MarqueeState,
  type MarqueeTransition,
  reduceMarquee,
} from '../utils/canvas-marquee.js';
import {
  type DragState,
  type DragTransition,
  type GroupDragState,
  type GroupDragTransition,
  type GroupNudgeState,
  IDLE_DRAG,
  IDLE_GROUP_DRAG,
  IDLE_GROUP_NUDGE,
  IDLE_NUDGE,
  movedRectangle,
  movedSelection,
  type NudgeDirection,
  type NudgeState,
  reduceDrag,
  reduceGroupDrag,
  reduceGroupNudge,
  reduceNudge,
  sameTransforms,
} from '../utils/canvas-move.js';
import {
  type GroupResizeState,
  type GroupResizeTransition,
  handleCursor,
  hitResizeHandle,
  IDLE_GROUP_RESIZE,
  IDLE_RESIZE,
  NO_MODIFIERS,
  reduceGroupResize,
  reduceResize,
  type ResizeCursor,
  resizedRectangle,
  resizedSelection,
  type ResizeHandle,
  type ResizeModifiers,
  type ResizeState,
  type ResizeTransition,
} from '../utils/canvas-resize.js';
import {
  commonRotation,
  type GroupRotateState,
  type GroupRotateTransition,
  hitRotationHandle,
  IDLE_GROUP_ROTATE,
  IDLE_ROTATE,
  normalizeRotation,
  rectCenter,
  reduceGroupRotate,
  reduceRotate,
  rotatedSelection,
  type RotateState,
  type RotateTransition,
} from '../utils/canvas-rotate.js';
import {
  containsPoint,
  hasGeometry,
  hitTopElement,
  IDENTITY_VIEW,
  nextMultiSelection,
  type Point,
  sameSelection,
  selectionBounds,
  type SelectionInput,
  toggleSelectionId,
  type View,
} from '../utils/canvas-selection.js';
import {
  collectSnapTargets,
  type GuideLine,
  sameGuides,
  snapMove,
  snapResize,
  type SnapTarget,
} from '../utils/canvas-snap.js';
import {
  fitElementsView,
  formatZoomPercent,
  IDLE_PAN,
  MAX_ZOOM,
  MIN_ZOOM,
  nextZoomStop,
  panByDirection,
  type PanState,
  type PanTransition,
  reducePan,
  sameView,
  wheelZoomTarget,
  zoomAtPoint,
  zoomAtViewportCenter,
} from '../utils/canvas-view.js';

import { projectHistory } from './canvas-history.svelte.js';
import { projectViews } from './canvas-view.svelte.js';
import { GeometryFields } from './geometry-fields.svelte.js';

const NUDGE_COMMIT_DELAY_MS = 350;
const NUDGE_HOLD_FALLBACK_MS = 1200;

// The host has one surface per plugin view. An older, slow open must finish (and release a
// late lease) before another project's open can reach the host and replace its surface.
let pendingOpen = Promise.resolve();

async function releaseSubscription(id: SubscriptionId): Promise<void> {
  try {
    await unsubscribe(id);
  } catch {
    // Reload or shutdown can disconnect IPC first. The host also releases this page's subscriptions.
  }
}

interface ViewportFailure {
  message: string;
  retry: boolean;
}

interface ViewportTarget {
  lease: string;
  projectId: string;
}

export interface DragStartInput {
  alt?: boolean;
  bounds: LayerRect;
  client: Point;
  ctrl?: boolean;
  pointerId: number;
  shift?: boolean;
}

type AxisEdit = GeometryEdit & { elementId: string };

interface PositionEdit {
  elementId: string;
  field: 'position';
  x: number;
  y: number;
}

interface RectangleEdit {
  elementId: string;
  field: 'rectangle';
  rect: LayerRect;
}

interface FillEdit {
  elementId: string;
  field: 'fill';
  value: string;
}

interface FillDraft {
  invalid: boolean;
  text: string;
}

interface PresentedFill {
  elementId: string;
  fill: string;
}

interface SnappedRect {
  guides: readonly GuideLine[];
  rect: LayerRect;
}

interface SnappedTransforms {
  guides: readonly GuideLine[];
  transforms: SnapshotTransform[];
}

interface RotationEdit {
  elementId: string;
  field: 'rotation';
  value: number;
}

interface CreateEdit {
  field: 'create';
  specs: NewElementSpec[];
}

interface DeleteEdit {
  elementIds: string[];
  field: 'delete';
}

interface OrderEdit {
  field: 'order';
  order: string[];
}

interface TransformsEdit {
  field: 'transforms';
  transforms: readonly SnapshotTransform[];
}

interface HistoryEdit {
  direction: HistoryDirection;
  field: 'history';
}

type Edit =
  | AxisEdit
  | CreateEdit
  | DeleteEdit
  | FillEdit
  | HistoryEdit
  | OrderEdit
  | PositionEdit
  | RectangleEdit
  | RotationEdit
  | TransformsEdit;

interface FailedEdit {
  edit: Edit;
  revision: number;
}

function isGeometryCommit(edit: Edit): boolean {
  const isGeometryField =
    edit.field === 'x' ||
    edit.field === 'y' ||
    edit.field === 'width' ||
    edit.field === 'height' ||
    edit.field === 'position' ||
    edit.field === 'rectangle';
  return isGeometryField;
}

function snapshotElementOf(element: DocumentElement): SnapshotElement | null {
  const geometry = geometryOf(element);
  if (!geometry) {
    return null;
  }
  return {
    ...geometry,
    fill: element.fill,
    id: element.id,
    rotation: normalizeRotation(element.rotation ?? 0),
  };
}

function snapshotTransformOf(element: DocumentElement): SnapshotTransform | null {
  const geometry = geometryOf(element);
  if (!geometry) {
    return null;
  }
  return {
    ...geometry,
    elementId: element.id,
    rotation: normalizeRotation(element.rotation ?? 0),
  };
}

function graphicsFailure(code: ViewportError['code']): ViewportFailure {
  switch (code) {
    case 'unsupported_platform':
      return { message: m.designer_viewport_unsupported(), retry: false };
    case 'project_missing':
      return { message: m.designer_viewport_project_missing(), retry: false };
    case 'graphics_unavailable':
      return { message: m.designer_viewport_unavailable(), retry: true };
    case 'render_failed':
      return { message: m.designer_viewport_render_failed(), retry: true };
    case 'invalid_placement':
      return { message: m.designer_viewport_placement_failed(), retry: true };
    case 'stale_lease':
      return { message: m.designer_viewport_closed(), retry: true };
    case 'storage_failed':
      return { message: m.designer_document_read_failed(), retry: true };
    case 'stale_revision':
      return { message: m.designer_document_changed(), retry: true };
    case 'element_limit_reached':
      return { message: m.designer_element_limit_reached(), retry: false };
  }
}

function callFailure(failure: PluginCallFailure<ViewportError>): ViewportFailure {
  if (failure.kind === 'ipc') {
    return { message: ipcFailureMessage(), retry: true };
  }
  if (failure.error.origin === 'host') {
    return { message: hostRefusalMessage(failure.error, m.designer_plugin_name()), retry: true };
  }
  return graphicsFailure(failure.error.code);
}

export type CanvasCursor = 'crosshair' | ResizeCursor;

function sameNullableRect(left: LayerRect | null, right: LayerRect | null): boolean {
  if (left === null) {
    return right === null;
  }
  if (right === null) {
    return false;
  }
  return sameGeometry(left, right);
}

/** The lifetime of a project's native surface is the lifetime of its status subscription. */
export class ProjectViewport {
  loading = $state(true);
  failure = $state.raw<ViewportFailure | null>(null);
  documentError = $state<string | null>(null);
  confirmed = $state.raw<DocumentSnapshot | null>(null);
  selectedIds = $state<readonly string[]>([]);
  tool = $state<CanvasTool>('select');
  dragActive = $state(false);
  dragging = $state(false);
  drawing = $state(false);
  marqueeing = $state(false);
  resizing = $state(false);
  rotating = $state(false);
  panning = $state(false);
  spacePanReady = $state(false);
  activeHandle = $state<ResizeHandle | null>(null);
  #generation = 0;
  #subscription: SubscriptionId | null = null;
  #lease: string | null = null;
  #placement: GraphicsPlacement | null = null;
  #appliedPlacement: GraphicsPlacement | null = null;
  #wantedSelection = $state<readonly string[]>([]);
  #visible = $state(false);
  #readRequested = false;
  #commits: Edit[] = [];
  readonly #fields = new GeometryFields();
  #acceptedFill = $state<string | null>(null);
  #fillDraft = $state<FillDraft | null>(null);
  #fillPreview = $state<string | null>(null);
  #presentedFill: PresentedFill | null = null;
  #presentedElementId: string | null = null;
  #presentedGeometry: LayerRect | null = null;
  #presentedRotation: number | null = null;
  #presentedView: View | null = null;
  #presentedDraft: LayerRect | null = null;
  #presentedMarquee: LayerRect | null = null;
  #presentedGuides: readonly GuideLine[] = [];
  #presentedTransforms: readonly SnapshotTransform[] | null = null;
  #gesturePreview = $state.raw<LayerRect | null>(null);
  #draftPreview = $state.raw<LayerRect | null>(null);
  #marqueePreview = $state.raw<LayerRect | null>(null);
  #guidesPreview = $state.raw<readonly GuideLine[]>([]);
  #transformsPreview = $state.raw<readonly SnapshotTransform[] | null>(null);
  #rotationPreview = $state<number | null>(null);
  #snapDisabled = false;
  #hoverHandle = $state<ResizeHandle | null>(null);
  #hoverRotate = $state(false);
  #drag: DragState = IDLE_DRAG;
  #groupDrag: GroupDragState = IDLE_GROUP_DRAG;
  #draw: DrawState = IDLE_DRAW;
  #marquee: MarqueeState = IDLE_MARQUEE;
  #resize: ResizeState = IDLE_RESIZE;
  #groupResize: GroupResizeState = IDLE_GROUP_RESIZE;
  #rotate: RotateState = IDLE_ROTATE;
  #groupRotate: GroupRotateState = IDLE_GROUP_ROTATE;
  #pan: PanState = IDLE_PAN;
  #nudge: NudgeState = IDLE_NUDGE;
  #groupNudge: GroupNudgeState = IDLE_GROUP_NUDGE;
  #nudgePending = $state(false);
  #suppressClick = false;
  #heldNudgeKeys: NudgeDirection[] = [];
  #nudgeTimer: ReturnType<typeof setTimeout> | null = null;
  #retryEdit: FailedEdit | null = null;
  #updating = false;
  #committing = false;
  #updates = Promise.resolve();

  readonly projectId: string;

  constructor(projectId: string) {
    this.projectId = projectId;
  }

  get elements(): readonly DocumentElement[] {
    return this.confirmed?.elements ?? [];
  }

  get hasElements(): boolean {
    return this.elements.length > 0;
  }

  get guideCount(): number {
    return this.#guidesPreview.length;
  }

  #snapTargetsFor(excludedIds: readonly string[]): SnapTarget[] {
    const bounds = this.#placement?.bounds;
    if (!bounds || !hasGeometry(bounds)) {
      return [];
    }
    const others = this.elements.filter((element) => !excludedIds.includes(element.id));
    return collectSnapTargets(bounds, this.view, others);
  }

  #snapSingleMoveRect(
    startRect: LayerRect,
    candidateRect: LayerRect,
    elementId: string,
    disabled: boolean,
  ): SnappedRect {
    const targets = this.#snapTargetsFor([elementId]);
    const rawDx = candidateRect.x - startRect.x;
    const rawDy = candidateRect.y - startRect.y;
    const snapped = snapMove(startRect, rawDx, rawDy, targets, this.view, disabled);
    return {
      guides: snapped.guides,
      rect: movedRectangle(startRect, snapped.dx, snapped.dy),
    };
  }

  #snapGroupMoveTransforms(
    startItems: readonly SnapshotTransform[],
    candidateItems: readonly SnapshotTransform[],
    disabled: boolean,
  ): SnappedTransforms {
    const startBounds = selectionBounds(startItems);
    const firstStart = startItems[0];
    const firstCand = candidateItems[0];
    const missingStart = !startBounds || !firstStart || !firstCand;
    if (missingStart) {
      return { guides: [], transforms: [...candidateItems] };
    }
    const excluded = startItems.map((item) => item.elementId);
    const targets = this.#snapTargetsFor(excluded);
    const rawDx = firstCand.x - firstStart.x;
    const rawDy = firstCand.y - firstStart.y;
    const snapped = snapMove(startBounds, rawDx, rawDy, targets, this.view, disabled);
    return {
      guides: snapped.guides,
      transforms: movedSelection(startItems, snapped.dx, snapped.dy),
    };
  }

  #snapSingleResizeRect(
    startRect: LayerRect,
    candidateRect: LayerRect,
    handle: ResizeHandle,
    rotation: number,
    modifiers: ResizeModifiers,
    elementId: string,
    disabled: boolean,
  ): SnappedRect {
    if (rotation !== 0) {
      return { guides: [], rect: candidateRect };
    }
    const targets = this.#snapTargetsFor([elementId]);
    const snapped = snapResize(startRect, candidateRect, handle, targets, this.view, modifiers, disabled);
    return { guides: snapped.guides, rect: snapped.rect };
  }

  #snapGroupResizeTransforms(
    startItems: readonly SnapshotTransform[],
    startBounds: LayerRect,
    startClient: Point,
    client: Point,
    handle: ResizeHandle,
    modifiers: ResizeModifiers,
    disabled: boolean,
  ): SnappedTransforms {
    const view = this.view;
    const dxDoc = (client.x - startClient.x) / view.zoom;
    const dyDoc = (client.y - startClient.y) / view.zoom;
    const rawTarget = resizedRectangle(startBounds, handle, dxDoc, dyDoc, modifiers, 0);
    const excluded = startItems.map((item) => item.elementId);
    const targets = this.#snapTargetsFor(excluded);
    const snapped = snapResize(startBounds, rawTarget, handle, targets, view, modifiers, disabled);
    if (!snapped.snappedX && !snapped.snappedY) {
      return {
        guides: [],
        transforms: resizedSelection(startItems, startBounds, handle, dxDoc, dyDoc, modifiers),
      };
    }

    const west = handle === 'nw' || handle === 'sw' || handle === 'w';
    const east = handle === 'e' || handle === 'ne' || handle === 'se';
    const north = handle === 'n' || handle === 'ne' || handle === 'nw';
    const south = handle === 's' || handle === 'se' || handle === 'sw';
    let finalDx = dxDoc;
    let finalDy = dyDoc;
    if (snapped.snappedX) {
      if (modifiers.alt) {
        const halfDelta = (snapped.rect.width - startBounds.width) / 2;
        finalDx = west ? -halfDelta : halfDelta;
      } else if (west) {
        finalDx = snapped.rect.x - startBounds.x;
      } else if (east) {
        finalDx = snapped.rect.x + snapped.rect.width - (startBounds.x + startBounds.width);
      }
    }
    if (snapped.snappedY) {
      if (modifiers.alt) {
        const halfDelta = (snapped.rect.height - startBounds.height) / 2;
        finalDy = north ? -halfDelta : halfDelta;
      } else if (north) {
        finalDy = snapped.rect.y - startBounds.y;
      } else if (south) {
        finalDy = snapped.rect.y + snapped.rect.height - (startBounds.y + startBounds.height);
      }
    }
    return {
      guides: snapped.guides,
      transforms: resizedSelection(startItems, startBounds, handle, finalDx, finalDy, modifiers),
    };
  }

  elementById(id: string | null): DocumentElement | null {
    if (id === null) {
      return null;
    }
    return this.elements.find((element) => element.id === id) ?? null;
  }

  get selectedId(): string | null {
    return this.selectedIds.length === 1 ? (this.selectedIds[0] ?? null) : null;
  }

  get selectedElement(): DocumentElement | null {
    return this.elementById(this.selectedId);
  }

  get selectedElements(): readonly DocumentElement[] {
    if (this.selectedIds.length === 0) {
      return [];
    }
    return this.elements.filter((element) => this.selectedIds.includes(element.id));
  }

  get aggregateSelectionBounds(): LayerRect | null {
    const selected = this.selectedElements;
    if (selected.length === 0) {
      return null;
    }
    return selectionBounds(selected.map((element) => this.#effectiveElement(element)));
  }

  isSelected(id: string): boolean {
    return this.selectedIds.includes(id);
  }

  #wantedSingleId(): string | null {
    return this.#wantedSelection.length === 1 ? (this.#wantedSelection[0] ?? null) : null;
  }

  #activeEditElement(): DocumentElement | null {
    return this.elementById(this.#wantedSingleId());
  }

  #activeEditElements(): DocumentElement[] {
    if (this.#wantedSelection.length === 0) {
      return [];
    }
    return this.elements.filter((element) => this.#wantedSelection.includes(element.id));
  }

  #pruneSelectionIds(ids: readonly string[]): string[] {
    return ids.filter((id) => this.elementById(id) !== null);
  }

  #applySelectionIds(nextIds: readonly string[]): void {
    const pruned = this.#pruneSelectionIds(nextIds);
    if (sameSelection(pruned, this.#wantedSelection)) {
      return;
    }
    this.#wantedSelection = pruned;
    this.#hoverHandle = null;
    this.#hoverRotate = false;
    this.#cancelFill();
    this.#fields.cancelDrafts();
    this.#syncActiveTarget(this.#activeEditElement());
  }

  #selectedTransforms(): SnapshotTransform[] {
    return this.#activeEditElements()
      .map((element) => snapshotTransformOf(element))
      .filter((entry): entry is SnapshotTransform => entry !== null);
  }

  #latestSelectedTransforms(): SnapshotTransform[] {
    for (let index = this.#commits.length - 1; index >= 0; index -= 1) {
      const pending = this.#commits[index];
      if (pending.field === 'transforms') {
        return [...pending.transforms];
      }
    }
    return this.#selectedTransforms();
  }

  #syncActiveTarget(element: DocumentElement | null): void {
    this.#presentedElementId = element?.id ?? null;
    this.#presentedGeometry = element ? geometryOf(element) : null;
    this.#presentedRotation = element ? normalizeRotation(element.rotation ?? 0) : null;
    this.#acceptedFill = element?.fill ?? null;
    this.#fillDraft = null;
    this.#fillPreview = null;
    if (element !== null) {
      this.#fields.reset(this.#presentedGeometry, this.#presentedRotation ?? 0);
    } else if (this.#wantedSelection.length > 1) {
      const targets = this.#activeEditElements();
      const aggregate = selectionBounds(targets);
      this.#fields.reset(aggregate, commonRotation(targets));
    } else {
      this.#fields.reset(null, 0);
    }
  }

  fillText(): string {
    if (this.selectedId === null) {
      return '';
    }
    return this.#fillDraft?.text ?? this.#fillPreview ?? this.#acceptedFill ?? '';
  }

  fillColor(): string {
    if (this.selectedId === null) {
      return DEFAULT_FILL;
    }
    return this.#fillPreview ?? this.#acceptedFill ?? DEFAULT_FILL;
  }

  fillInvalid(): boolean {
    const selected = this.selectedId !== null;
    const draftInvalid = this.#fillDraft?.invalid === true;
    return selected && draftInvalid;
  }

  changeFillText(text: string): void {
    if (!this.canEditGeometry) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    this.#fields.cancelDrafts(true);
    const parsed = parseHexFill(text);
    const invalid = this.fillInvalid() && parsed === null;
    this.#fillDraft = { invalid, text };
    this.#fillPreview = parsed;
    this.#update();
  }

  commitFillText(): void {
    const element = this.selectedElement;
    const draft = this.#fillDraft;
    if (!this.canEditGeometry || !element || !draft) {
      return;
    }
    const parsed = parseHexFill(draft.text);
    if (parsed === null) {
      this.#fillDraft = { invalid: true, text: draft.text };
      this.#fillPreview = null;
      this.#update();
      return;
    }
    this.#fillDraft = null;
    this.#fillPreview = null;
    if (parsed !== this.#acceptedFill) {
      this.#acceptedFill = parsed;
      this.#commits.push({ elementId: element.id, field: 'fill', value: parsed });
    }
    this.#update();
  }

  cancelFillText(): void {
    this.#fillDraft = null;
    this.#fillPreview = null;
    this.#update();
  }

  previewFillColor(value: string): void {
    if (!this.canEditGeometry) {
      return;
    }
    const parsed = parseHexFill(value);
    if (parsed === null) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    this.#fields.cancelDrafts(true);
    this.#fillDraft = null;
    this.#fillPreview = parsed;
    this.#update();
  }

  commitFillColor(value: string): void {
    const element = this.selectedElement;
    if (!this.canEditGeometry || !element) {
      return;
    }
    const parsed = parseHexFill(value);
    if (parsed === null) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    this.#fields.cancelDrafts();
    this.#fillDraft = null;
    this.#fillPreview = null;
    if (parsed !== this.#acceptedFill) {
      this.#acceptedFill = parsed;
      this.#commits.push({ elementId: element.id, field: 'fill', value: parsed });
    }
    this.#update();
  }

  #cancelFill(keepErrors = false): void {
    this.#fillPreview = null;
    if (keepErrors) {
      if (!this.#fillDraft?.invalid) {
        this.#fillDraft = null;
      }
    } else {
      this.#fillDraft = null;
    }
  }

  get canEdit(): boolean {
    const ready = this.confirmed !== null && this.failure === null && this.documentError === null;
    return ready && !this.loading;
  }

  get canSelect(): boolean {
    return this.canEdit && this.#visible;
  }

  get canEditGeometry(): boolean {
    const singleWanted = this.#wantedSingleId();
    const selected = this.selectedId !== null && singleWanted === this.selectedId;
    const hasElement = this.selectedElement !== null;
    return this.canSelect && selected && hasElement;
  }

  get canEditMultiSelection(): boolean {
    const multiple = this.selectedIds.length > 1;
    const synced = sameSelection(this.#wantedSelection, this.selectedIds);
    return this.canSelect && multiple && synced;
  }

  canEditField(_field: GeometryField): boolean {
    return this.canEditGeometry || this.canEditMultiSelection;
  }

  get canEditRotation(): boolean {
    return this.canEditGeometry || this.canEditMultiSelection;
  }

  get canNudge(): boolean {
    const hasSelection = this.#activeEditElements().length > 0;
    return this.canSelect && hasSelection && !this.dragActive;
  }

  get canUndo(): boolean {
    const hasEntry = projectHistory.canUndo(this.projectId) || this.#nudgePending;
    return this.canEdit && !this.dragActive && hasEntry;
  }

  get canRedo(): boolean {
    const hasEntry = projectHistory.canRedo(this.projectId);
    return this.canEdit && !this.dragActive && !this.#nudgePending && hasEntry;
  }

  get canDelete(): boolean {
    const hasTarget = this.#activeEditElements().length > 0;
    return this.canSelect && !this.dragActive && hasTarget;
  }

  get canDuplicate(): boolean {
    return this.canDelete;
  }

  duplicateSelected(): void {
    const targets = this.#activeEditElements();
    const hasTargets = targets.length > 0;
    if (!this.canDuplicate || !hasTargets) {
      return;
    }
    const specs: NewElementSpec[] = [];
    for (const target of targets) {
      const spec = duplicatedElement(target);
      if (spec) {
        specs.push(spec);
      }
    }
    if (specs.length === 0) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    this.#cancelFill();
    this.#fields.cancelDrafts();
    this.#commits.push({ field: 'create', specs });
    this.#update();
  }

  deleteSelected(): void {
    const targets = this.#activeEditElements();
    const hasTargets = targets.length > 0;
    if (!this.canSelect || !hasTargets || this.dragActive) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    this.#cancelFill();
    this.#fields.cancelDrafts();
    this.#commits.push({ elementIds: targets.map((element) => element.id), field: 'delete' });
    this.#update();
  }

  canReorder(action: LayerOrderAction): boolean {
    const targets = this.#activeEditElements();
    const hasTargets = targets.length > 0;
    if (!this.canSelect || this.dragActive || !hasTargets) {
      return false;
    }
    const ids = this.elements.map((element) => element.id);
    const targetIds = targets.map((element) => element.id);
    return canReorderIds(ids, targetIds, action);
  }

  reorderSelected(action: LayerOrderAction): void {
    const targets = this.#activeEditElements();
    const hasTargets = targets.length > 0;
    if (!this.canSelect || this.dragActive || !hasTargets) {
      return;
    }
    const ids = this.elements.map((element) => element.id);
    const targetIds = targets.map((element) => element.id);
    const nextOrder = reorderedIds(ids, targetIds, action);
    if (nextOrder === null) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    this.#cancelFill();
    this.#fields.cancelDrafts();
    this.#commits.push({ field: 'order', order: nextOrder });
    this.#update();
  }

  get canAlign(): boolean {
    const hasAtLeastTwo = this.#activeEditElements().length >= 2;
    return this.canSelect && !this.dragActive && hasAtLeastTwo;
  }

  alignSelected(kind: AlignKind): void {
    if (!this.canAlign) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    this.#cancelFill();
    this.#fields.cancelDrafts();
    const aligned = alignElements(this.#latestSelectedTransforms(), kind);
    if (aligned === null) {
      return;
    }
    this.#commits.push({ field: 'transforms', transforms: aligned });
    this.#update();
  }

  get canDistribute(): boolean {
    const hasAtLeastThree = this.#activeEditElements().length >= 3;
    return this.canSelect && !this.dragActive && hasAtLeastThree;
  }

  distributeSelected(axis: DistributeAxis): void {
    if (!this.canDistribute) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    this.#cancelFill();
    this.#fields.cancelDrafts();
    const distributed = distributeElements(this.#latestSelectedTransforms(), axis);
    if (distributed === null) {
      return;
    }
    this.#commits.push({ field: 'transforms', transforms: distributed });
    this.#update();
  }

  setTool(tool: CanvasTool): void {
    if (this.tool === tool) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    this.tool = tool;
    if (tool === 'rectangle') {
      this.#hoverHandle = null;
      this.#hoverRotate = false;
    }
  }

  addRectangle(): void {
    const bounds = this.#placement?.bounds;
    if (!this.canSelect || !bounds || !hasGeometry(bounds)) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    this.#cancelFill();
    this.#fields.cancelDrafts();
    const referenceId = this.#wantedSelection.at(-1) ?? null;
    const spec = nextAddedElement(this.elements, referenceId, bounds, this.view);
    this.#commits.push({ field: 'create', specs: [spec] });
    this.#update();
  }

  undo(): void {
    if (!this.canUndo) {
      return;
    }
    this.#cancelFill();
    this.#fields.cancelDrafts();
    this.flushNudge();
    this.#commits.push({ direction: 'undo', field: 'history' });
    this.#update();
  }

  redo(): void {
    if (!this.canRedo) {
      return;
    }
    this.#cancelFill();
    this.#fields.cancelDrafts();
    this.#commits.push({ direction: 'redo', field: 'history' });
    this.#update();
  }

  get view(): View {
    return projectViews.get(this.projectId);
  }

  get zoomLabel(): string {
    return formatZoomPercent(this.view.zoom);
  }

  get canZoomIn(): boolean {
    const belowMax = this.view.zoom < MAX_ZOOM;
    return this.canSelect && belowMax;
  }

  get canZoomOut(): boolean {
    const aboveMin = this.view.zoom > MIN_ZOOM;
    return this.canSelect && aboveMin;
  }

  zoomWheel(bounds: LayerRect, client: Point, deltaY: number, deltaMode = 0): void {
    const canZoom = this.canSelect && this.#placement !== null && this.#placementMatches(bounds) && !this.dragActive;
    if (!canZoom) {
      return;
    }
    const target = wheelZoomTarget(this.view.zoom, deltaY, deltaMode);
    const next = zoomAtPoint(this.view, bounds, client, target);
    if (sameView(next, this.view)) {
      return;
    }
    projectViews.set(this.projectId, next);
    this.#update();
  }

  zoomIn(): void {
    const bounds = this.#placement?.bounds;
    if (!this.canZoomIn || !bounds || !hasGeometry(bounds)) {
      return;
    }
    const target = nextZoomStop(this.view.zoom, 'in');
    projectViews.set(this.projectId, zoomAtViewportCenter(this.view, bounds, target));
    this.#update();
  }

  zoomOut(): void {
    const bounds = this.#placement?.bounds;
    if (!this.canZoomOut || !bounds || !hasGeometry(bounds)) {
      return;
    }
    const target = nextZoomStop(this.view.zoom, 'out');
    projectViews.set(this.projectId, zoomAtViewportCenter(this.view, bounds, target));
    this.#update();
  }

  resetZoom(): void {
    const bounds = this.#placement?.bounds;
    if (!this.canSelect || !bounds || !hasGeometry(bounds)) {
      return;
    }
    const next = this.view.zoom === 1 ? IDENTITY_VIEW : zoomAtViewportCenter(this.view, bounds, 1);
    if (sameView(next, this.view)) {
      return;
    }
    projectViews.set(this.projectId, next);
    this.#update();
  }

  fitDrawing(): void {
    const bounds = this.#placement?.bounds;
    if (!this.canSelect || !bounds || !hasGeometry(bounds)) {
      return;
    }
    this.cancelDrag();
    const list = this.elements.map((element) => this.#effectiveElement(element));
    const next = fitElementsView(list, bounds);
    if (sameView(next, this.view)) {
      return;
    }
    projectViews.set(this.projectId, next);
    this.#update();
  }

  setSpacePan(held: boolean): void {
    this.spacePanReady = held;
  }

  beginPan(pointerId: number, client: Point): boolean {
    this.#suppressClick = false;
    if (!this.canSelect || this.dragActive) {
      return false;
    }
    this.flushNudge();
    this.#cancelFill();
    const transition = reducePan(IDLE_PAN, {
      client,
      kind: 'down',
      pointerId,
      view: this.view,
    });
    this.#pan = transition.state;
    this.#syncGestureFlags();
    return this.#pan.kind === 'panning';
  }

  panByKey(direction: NudgeDirection, shift = false): void {
    if (!this.canSelect || this.dragActive) {
      return;
    }
    const next = panByDirection(this.view, direction, shift);
    if (sameView(next, this.view)) {
      return;
    }
    projectViews.set(this.projectId, next);
    this.#update();
  }

  #currentRotation(): number {
    const raw = this.#rotationPreview ?? this.#presentedRotation ?? this.#fields.acceptedRotation;
    return normalizeRotation(raw);
  }

  #effectiveElement(element: DocumentElement): DocumentElement {
    const group = this.#transformsPreview ?? this.#presentedTransforms;
    if (group !== null) {
      const override = group.find((item) => item.elementId === element.id);
      if (override !== undefined) {
        return {
          ...element,
          height: override.height,
          rotation: override.rotation,
          width: override.width,
          x: override.x,
          y: override.y,
        };
      }
    }
    if (element.id !== this.#presentedElementId) {
      return element;
    }
    return {
      ...element,
      ...this.#presentedGeometry,
      rotation: this.#currentRotation(),
    };
  }

  get cursor(): CanvasCursor {
    const rotatingHandle = this.#rotate.kind !== 'idle' || this.#groupRotate.kind !== 'idle';
    if (this.panning || rotatingHandle) {
      return 'grabbing';
    }
    if (this.canSelect && this.spacePanReady) {
      return 'grab';
    }
    const isRectTool = this.tool === 'rectangle';
    if (this.canSelect && isRectTool) {
      return 'crosshair';
    }
    const rotation = this.canEditMultiSelection ? 0 : this.#currentRotation();
    if (this.activeHandle !== null) {
      return handleCursor(this.activeHandle, rotation);
    }
    const canHoverHandle = this.canEditGeometry || this.canEditMultiSelection;
    if (canHoverHandle && this.#hoverRotate) {
      return 'grab';
    }
    const handle = canHoverHandle ? this.#hoverHandle : null;
    return handleCursor(handle, rotation);
  }

  geometryText(field: GeometryField): string {
    if (this.selectedIds.length === 0) {
      return '';
    }
    if (this.selectedIds.length > 1) {
      if (this.#transformsPreview !== null) {
        const bounds = selectionBounds(this.#transformsPreview);
        return bounds ? formatGeometryValue(bounds[field]) : '';
      }
      return this.#fields.text(field);
    }
    if (this.#gesturePreview !== null) {
      return formatGeometryValue(this.#gesturePreview[field]);
    }
    return this.#fields.text(field);
  }

  rotationText(): string {
    if (this.selectedIds.length === 0) {
      return '';
    }
    if (this.#rotationPreview !== null) {
      return formatGeometryValue(this.#rotationPreview);
    }
    return this.#fields.rotationText();
  }

  geometryInvalid(field: GeometryField): boolean {
    const hasSelection = this.selectedIds.length > 0;
    return hasSelection && this.#fields.invalid(field);
  }

  rotationInvalid(): boolean {
    const hasSelection = this.selectedIds.length > 0;
    return hasSelection && this.#fields.rotationInvalid();
  }

  #applyMultiFieldEdit(
    items: readonly SnapshotTransform[],
    beforeBounds: LayerRect,
    field: GeometryField,
    nextValue: number,
  ): SnapshotTransform[] {
    if (field === 'x') {
      return movedSelection(items, nextValue - beforeBounds.x, 0);
    }
    if (field === 'y') {
      return movedSelection(items, 0, nextValue - beforeBounds.y);
    }
    if (field === 'width') {
      return resizedSelection(items, beforeBounds, 'e', nextValue - beforeBounds.width, 0, NO_MODIFIERS);
    }
    return resizedSelection(items, beforeBounds, 's', 0, nextValue - beforeBounds.height, NO_MODIFIERS);
  }

  changeGeometry(field: GeometryField, text: string): void {
    if (!this.canEditField(field)) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    this.#cancelFill();
    this.#fields.change(field, text);
    if (this.canEditMultiSelection) {
      const preview = this.#fields.preview;
      const accepted = this.#fields.accepted;
      const hasPreview = preview !== null && accepted !== null;
      if (hasPreview) {
        this.#transformsPreview = this.#applyMultiFieldEdit(
          this.#latestSelectedTransforms(),
          accepted,
          field,
          preview[field],
        );
      } else {
        this.#transformsPreview = null;
      }
    }
    this.#update();
  }

  changeRotation(text: string): void {
    if (!this.canEditRotation) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    this.#cancelFill();
    this.#fields.changeRotation(text);
    if (this.canEditMultiSelection) {
      const preview = this.#fields.rotationPreview;
      const accepted = this.#fields.accepted;
      const hasPreview = preview !== null && accepted !== null;
      if (hasPreview) {
        const delta = normalizeRotation(preview - this.#fields.acceptedRotation);
        this.#transformsPreview = rotatedSelection(this.#latestSelectedTransforms(), rectCenter(accepted), delta);
      } else {
        this.#transformsPreview = null;
      }
    }
    this.#update();
  }

  commitGeometry(field: GeometryField): void {
    if (!this.canEditField(field)) {
      return;
    }
    if (this.canEditMultiSelection) {
      const beforeBounds = this.#fields.accepted;
      const edit = this.#fields.commit(field);
      this.#transformsPreview = null;
      if (edit && beforeBounds) {
        const items = this.#latestSelectedTransforms();
        const next = this.#applyMultiFieldEdit(items, beforeBounds, edit.field, edit.value);
        if (!sameTransforms(next, items)) {
          this.#fields.accept(selectionBounds(next));
          this.#commits.push({ field: 'transforms', transforms: next });
        }
      }
      this.#update();
      return;
    }
    const element = this.selectedElement;
    if (!element) {
      return;
    }
    const edit = this.#fields.commit(field);
    if (edit) {
      this.#commits.push({ ...edit, elementId: element.id });
    }
    this.#update();
  }

  commitRotation(): void {
    if (!this.canEditRotation) {
      return;
    }
    if (this.canEditMultiSelection) {
      const beforeRotation = this.#fields.acceptedRotation;
      const beforeBounds = this.#fields.accepted;
      const next = this.#fields.commitRotation();
      this.#transformsPreview = null;
      const hasCommit = next !== null && beforeBounds !== null;
      if (hasCommit) {
        const delta = normalizeRotation(next - beforeRotation);
        const items = this.#latestSelectedTransforms();
        const rotated = rotatedSelection(items, rectCenter(beforeBounds), delta);
        if (!sameTransforms(rotated, items)) {
          this.#fields.accept(selectionBounds(rotated));
          this.#fields.acceptRotation(commonRotation(rotated));
          this.#commits.push({ field: 'transforms', transforms: rotated });
        }
      }
      this.#update();
      return;
    }
    const element = this.selectedElement;
    if (!element) {
      return;
    }
    const next = this.#fields.commitRotation();
    if (next !== null) {
      this.#commits.push({ elementId: element.id, field: 'rotation', value: next });
    }
    this.#update();
  }

  cancelGeometry(field: GeometryField): void {
    this.#fields.cancel(field);
    if (this.selectedIds.length > 1) {
      this.#transformsPreview = null;
    }
    this.#update();
  }

  cancelRotation(): void {
    this.#fields.cancelRotation();
    if (this.selectedIds.length > 1) {
      this.#transformsPreview = null;
    }
    this.#update();
  }

  #placementMatches(bounds: LayerRect): boolean {
    if (!this.#placement) {
      return false;
    }
    const target = this.#placement.bounds;
    const sameOrigin = bounds.x === target.x && bounds.y === target.y;
    const sameSize = bounds.width === target.width && bounds.height === target.height;
    const current = this.#appliedPlacement === this.#placement;
    return current && sameOrigin && sameSize;
  }

  clearSuppressedClick(): void {
    this.#suppressClick = false;
  }

  consumeSuppressedClick(): boolean {
    if (!this.#suppressClick) {
      return false;
    }
    this.#suppressClick = false;
    return true;
  }

  hoverCanvas(bounds: LayerRect, client: Point): void {
    const placement = this.#placement;
    if (!placement || !this.#placementMatches(bounds) || this.dragActive) {
      this.#hoverHandle = null;
      this.#hoverRotate = false;
      return;
    }
    const view = this.view;
    if (this.canEditMultiSelection) {
      const aggregate = this.aggregateSelectionBounds;
      if (!aggregate) {
        this.#hoverHandle = null;
        this.#hoverRotate = false;
        return;
      }
      if (hitRotationHandle(client, bounds, { ...aggregate, rotation: 0 }, placement.clip, view)) {
        this.#hoverRotate = true;
        this.#hoverHandle = null;
        return;
      }
      this.#hoverRotate = false;
      this.#hoverHandle = hitResizeHandle(client, bounds, aggregate, placement.clip, view);
      return;
    }
    const selected = this.selectedElement;
    if (!selected || !this.canEditGeometry) {
      this.#hoverHandle = null;
      this.#hoverRotate = false;
      return;
    }
    const current =
      selected.id === this.#presentedElementId
        ? (this.#presentedGeometry ?? this.#fields.accepted ?? geometryOf(selected))
        : geometryOf(selected);
    if (!current) {
      this.#hoverHandle = null;
      this.#hoverRotate = false;
      return;
    }
    const rotation =
      selected.id === this.#presentedElementId ? this.#currentRotation() : normalizeRotation(selected.rotation ?? 0);
    const rotatable = { ...current, rotation };
    if (hitRotationHandle(client, bounds, rotatable, placement.clip, view)) {
      this.#hoverRotate = true;
      this.#hoverHandle = null;
      return;
    }
    this.#hoverRotate = false;
    this.#hoverHandle = hitResizeHandle(client, bounds, rotatable, placement.clip, view);
  }

  leaveCanvas(): void {
    this.#hoverHandle = null;
    this.#hoverRotate = false;
  }

  beginDrag(input: DragStartInput): boolean {
    this.#suppressClick = false;
    if (!this.canSelect || !this.confirmed || !this.#placement || !this.#placementMatches(input.bounds)) {
      return false;
    }
    this.#snapDisabled = Boolean(input.ctrl);
    if (this.spacePanReady) {
      return this.beginPan(input.pointerId, input.client);
    }
    this.flushNudge();
    const view = this.view;
    if (this.tool === 'rectangle') {
      this.#cancelFill();
      this.#fields.cancelDrafts();
      const transition = reduceDrawRectangle(IDLE_DRAW, {
        bounds: input.bounds,
        client: input.client,
        kind: 'down',
        pointerId: input.pointerId,
        shift: input.shift,
        view,
      });

      this.#draw = transition.state;
      this.#syncGestureFlags();
      return this.#draw.kind !== 'idle';
    }
    const selected = this.selectedElement;
    const isSelectedStable = selected !== null && this.#wantedSingleId() === selected.id;
    if (isSelectedStable) {
      const current =
        selected.id === this.#presentedElementId
          ? (this.#presentedGeometry ?? this.#fields.accepted ?? geometryOf(selected))
          : geometryOf(selected);
      if (current) {
        const rotation =
          selected.id === this.#presentedElementId
            ? this.#currentRotation()
            : normalizeRotation(selected.rotation ?? 0);
        const rotatable = { ...current, rotation };
        if (hitRotationHandle(input.client, input.bounds, rotatable, this.#placement.clip, view)) {
          this.#cancelFill();
          const transition = reduceRotate(IDLE_ROTATE, {
            bounds: input.bounds,
            client: input.client,
            kind: 'down',
            pointerId: input.pointerId,
            rect: current,
            rotation,
            shift: input.shift,
            view,
          });

          this.#rotate = transition.state;
          this.#syncGestureFlags();
          this.#update();
          return true;
        }
        const handle = hitResizeHandle(input.client, input.bounds, rotatable, this.#placement.clip, view);
        if (handle !== null) {
          this.#cancelFill();
          const transition = reduceResize(IDLE_RESIZE, {
            alt: input.alt,
            client: input.client,
            handle,
            kind: 'down',
            pointerId: input.pointerId,
            rect: current,
            rotation,
            shift: input.shift,
            view,
          });

          this.#resize = transition.state;
          this.#syncGestureFlags();
          this.#update();
          return true;
        }
      }
    }

    if (this.canEditMultiSelection) {
      const aggregate = this.aggregateSelectionBounds;
      if (aggregate !== null) {
        if (hitRotationHandle(input.client, input.bounds, { ...aggregate, rotation: 0 }, this.#placement.clip, view)) {
          const items = this.#selectedTransforms();
          if (items.length >= 2) {
            this.#cancelFill();
            const transition = reduceGroupRotate(IDLE_GROUP_ROTATE, {
              aggregateBounds: aggregate,
              baseRotation: this.#fields.acceptedRotation,
              bounds: input.bounds,
              client: input.client,
              items,
              kind: 'down',
              pointerId: input.pointerId,
              shift: input.shift,
              view,
            });

            this.#groupRotate = transition.state;
            this.#syncGestureFlags();
            this.#update();
            return true;
          }
        }
        const handle = hitResizeHandle(input.client, input.bounds, aggregate, this.#placement.clip, view);
        if (handle !== null) {
          const items = this.#selectedTransforms();
          if (items.length >= 2) {
            this.#cancelFill();
            const transition = reduceGroupResize(IDLE_GROUP_RESIZE, {
              alt: input.alt,
              bounds: aggregate,
              client: input.client,
              handle,
              items,
              kind: 'down',
              pointerId: input.pointerId,
              shift: input.shift,
              view,
            });

            this.#groupResize = transition.state;
            this.#syncGestureFlags();
            this.#update();
            return true;
          }
        }
      }
    }

    const effectiveElements = this.elements.map((element) => this.#effectiveElement(element));
    const hit = hitTopElement(input.client, input.bounds, effectiveElements, this.#placement.clip, view);
    if (!hit) {
      const clip = this.#placement.clip;
      if (!hasGeometry(clip) || !containsPoint(clip, input.client)) {
        return false;
      }
      const transition = reduceMarquee(IDLE_MARQUEE, {
        baseSelection: this.#wantedSelection,
        bounds: input.bounds,
        client: input.client,
        kind: 'down',
        pointerId: input.pointerId,
        shift: input.shift,
        view,
      });

      this.#marquee = transition.state;
      this.#syncGestureFlags();
      return this.#marquee.kind !== 'idle';
    }
    if (input.shift) {
      return false;
    }
    const hitInMulti = this.#wantedSelection.length > 1 && this.#wantedSelection.includes(hit.id);
    if (hitInMulti) {
      const items = this.#selectedTransforms();
      if (items.length < 2) {
        return false;
      }
      this.#cancelFill();
      const transition = reduceGroupDrag(IDLE_GROUP_DRAG, {
        client: input.client,
        items,
        kind: 'down',
        pointerId: input.pointerId,
        view,
      });

      this.#groupDrag = transition.state;
      this.#syncGestureFlags();
      this.#update();
      return true;
    }
    const rect = geometryOf(hit);
    if (!rect) {
      return false;
    }
    this.#cancelFill();
    if (!sameSelection(this.#wantedSelection, [hit.id])) {
      this.#wantedSelection = [hit.id];
      const confirmedHit = this.elementById(hit.id);
      this.#syncActiveTarget(confirmedHit);
    }
    const transition = reduceDrag(IDLE_DRAG, {
      client: input.client,
      kind: 'down',
      pointerId: input.pointerId,
      rect,
      view,
    });

    this.#drag = transition.state;
    this.#syncGestureFlags();
    this.#update();
    return true;
  }

  moveDrag(pointerId: number, client: Point, modifiers?: ResizeModifiers): void {
    if (modifiers?.ctrl !== undefined) {
      this.#snapDisabled = modifiers.ctrl;
    }
    if (this.#pan.kind !== 'idle') {
      const transition = reducePan(this.#pan, { client, kind: 'move', pointerId });

      this.#pan = transition.state;
      if (transition.effect.kind === 'view') {
        projectViews.set(this.projectId, transition.effect.view);
        this.#update();
      }
      return;
    }
    if (this.#draw.kind !== 'idle') {
      const transition = reduceDrawRectangle(this.#draw, {
        client,
        kind: 'move',
        pointerId,
        shift: modifiers?.shift,
      });

      this.#draw = transition.state;
      this.#syncGestureFlags();
      if (transition.effect.kind === 'preview') {
        this.#draftPreview = transition.effect.rect;
        this.#update();
      }
      return;
    }
    if (this.#marquee.kind !== 'idle') {
      const wasPending = this.#marquee.kind === 'pending';
      const transition = reduceMarquee(this.#marquee, {
        client,
        kind: 'move',
        pointerId,
        shift: modifiers?.shift,
      });

      this.#marquee = transition.state;
      this.#syncGestureFlags();
      if (wasPending && this.marqueeing) {
        this.#cancelFill();
        this.#fields.cancelDrafts();
      }
      if (transition.effect.kind === 'preview') {
        this.#marqueePreview = transition.effect.overlayRect;
        const base = this.#marquee.kind === 'marqueeing' ? this.#marquee.baseSelection : [];
        const nextIds = marqueeSelectedIds(transition.effect.hitRect, this.elements, base, transition.effect.shift);
        this.#applySelectionIds(nextIds);
        this.#update();
      }
      return;
    }
    if (this.#rotate.kind !== 'idle') {
      const wasPending = this.#rotate.kind === 'pending';
      const transition = reduceRotate(this.#rotate, {
        client,
        kind: 'move',
        pointerId,
        shift: modifiers?.shift,
      });

      this.#rotate = transition.state;
      this.#syncGestureFlags();
      if (wasPending && this.rotating) {
        this.#fields.cancelDrafts();
      }
      if (transition.effect.kind === 'preview') {
        this.#rotationPreview = transition.effect.rotation;
        this.#update();
      }
      return;
    }
    if (this.#groupRotate.kind !== 'idle') {
      const wasPending = this.#groupRotate.kind === 'pending';
      const transition = reduceGroupRotate(this.#groupRotate, {
        client,
        kind: 'move',
        pointerId,
        shift: modifiers?.shift,
      });

      this.#groupRotate = transition.state;
      this.#syncGestureFlags();
      if (wasPending && this.rotating) {
        this.#fields.cancelDrafts();
      }
      if (transition.effect.kind === 'preview') {
        this.#rotationPreview = transition.effect.rotation;
        this.#transformsPreview = transition.effect.transforms;
        this.#update();
      }
      return;
    }
    if (this.#resize.kind !== 'idle') {
      const wasPending = this.#resize.kind === 'pending';
      const transition = reduceResize(this.#resize, {
        alt: modifiers?.alt,
        client,
        kind: 'move',
        pointerId,
        shift: modifiers?.shift,
      });

      this.#resize = transition.state;
      this.#syncGestureFlags();
      if (wasPending && this.resizing) {
        this.#fields.cancelDrafts();
      }
      if (transition.effect.kind === 'preview') {
        if (this.#resize.kind === 'resizing') {
          const activeId = this.#wantedSingleId();
          const snapped = activeId
            ? this.#snapSingleResizeRect(
                this.#resize.startRect,
                transition.effect.rect,
                this.#resize.handle,
                this.#resize.rotation,
                this.#resize.modifiers,
                activeId,
                this.#snapDisabled,
              )
            : { guides: [], rect: transition.effect.rect };
          this.#gesturePreview = snapped.rect;
          this.#guidesPreview = snapped.guides;
          this.#update();
        }
      }
      return;
    }
    if (this.#groupResize.kind !== 'idle') {
      const wasPending = this.#groupResize.kind === 'pending';
      const transition = reduceGroupResize(this.#groupResize, {
        alt: modifiers?.alt,
        client,
        kind: 'move',
        pointerId,
        shift: modifiers?.shift,
      });

      this.#groupResize = transition.state;
      this.#syncGestureFlags();
      if (wasPending && this.resizing) {
        this.#fields.cancelDrafts();
      }
      if (transition.effect.kind === 'preview') {
        if (this.#groupResize.kind === 'resizing') {
          const snapped = this.#snapGroupResizeTransforms(
            this.#groupResize.startItems,
            this.#groupResize.startBounds,
            this.#groupResize.startClient,
            client,
            this.#groupResize.handle,
            this.#groupResize.modifiers,
            this.#snapDisabled,
          );
          this.#transformsPreview = snapped.transforms;
          this.#guidesPreview = snapped.guides;
          this.#update();
        }
      }
      return;
    }
    if (this.#groupDrag.kind !== 'idle') {
      const wasPending = this.#groupDrag.kind === 'pending';
      const transition = reduceGroupDrag(this.#groupDrag, { client, kind: 'move', pointerId });

      this.#groupDrag = transition.state;
      this.#syncGestureFlags();
      if (wasPending && this.dragging) {
        this.#fields.cancelDrafts();
      }
      if (transition.effect.kind === 'preview') {
        if (this.#groupDrag.kind === 'dragging') {
          const snapped = this.#snapGroupMoveTransforms(
            this.#groupDrag.startItems,
            transition.effect.transforms,
            this.#snapDisabled,
          );
          this.#transformsPreview = snapped.transforms;
          this.#guidesPreview = snapped.guides;
          this.#update();
        }
      }
      return;
    }
    if (this.#drag.kind === 'idle') {
      return;
    }
    const wasPending = this.#drag.kind === 'pending';
    const transition = reduceDrag(this.#drag, { client, kind: 'move', pointerId });

    this.#drag = transition.state;
    this.#syncGestureFlags();
    if (wasPending && this.dragging) {
      this.#fields.cancelDrafts();
    }
    if (transition.effect.kind === 'preview') {
      if (this.#drag.kind === 'dragging') {
        const activeId = this.#wantedSingleId();
        const snapped = activeId
          ? this.#snapSingleMoveRect(this.#drag.startRect, transition.effect.rect, activeId, this.#snapDisabled)
          : { guides: [], rect: transition.effect.rect };
        this.#gesturePreview = snapped.rect;
        this.#guidesPreview = snapped.guides;
        this.#update();
      }
    }
  }

  updateResizeModifiers(modifiers: ResizeModifiers): void {
    const nextSnapDisabled = modifiers.ctrl ?? this.#snapDisabled;
    const snapChanged = nextSnapDisabled !== this.#snapDisabled;
    this.#snapDisabled = nextSnapDisabled;
    if (this.#draw.kind !== 'idle') {
      const transition = reduceDrawRectangle(this.#draw, {
        kind: 'modifiers',
        shift: modifiers.shift,
      });

      this.#draw = transition.state;
      if (transition.effect.kind === 'preview') {
        this.#draftPreview = transition.effect.rect;
        this.#update();
      }
      return;
    }
    if (this.#marquee.kind !== 'idle') {
      const transition = reduceMarquee(this.#marquee, {
        kind: 'modifiers',
        shift: modifiers.shift,
      });

      this.#marquee = transition.state;
      if (transition.effect.kind === 'preview') {
        this.#marqueePreview = transition.effect.overlayRect;
        const base = this.#marquee.kind === 'marqueeing' ? this.#marquee.baseSelection : [];
        const nextIds = marqueeSelectedIds(transition.effect.hitRect, this.elements, base, transition.effect.shift);
        this.#applySelectionIds(nextIds);
        this.#update();
      }
      return;
    }
    if (this.#rotate.kind !== 'idle') {
      const transition = reduceRotate(this.#rotate, {
        kind: 'modifiers',
        shift: modifiers.shift,
      });

      this.#rotate = transition.state;
      if (transition.effect.kind === 'preview') {
        this.#rotationPreview = transition.effect.rotation;
        this.#update();
      }
      return;
    }
    if (this.#groupRotate.kind !== 'idle') {
      const transition = reduceGroupRotate(this.#groupRotate, {
        kind: 'modifiers',
        shift: modifiers.shift,
      });

      this.#groupRotate = transition.state;
      if (transition.effect.kind === 'preview') {
        this.#rotationPreview = transition.effect.rotation;
        this.#transformsPreview = transition.effect.transforms;
        this.#update();
      }
      return;
    }
    if (this.#groupResize.kind !== 'idle') {
      const transition = reduceGroupResize(this.#groupResize, {
        alt: modifiers.alt,
        kind: 'modifiers',
        shift: modifiers.shift,
      });

      this.#groupResize = transition.state;
      const shouldUpdate = transition.effect.kind === 'preview' || snapChanged;
      if (shouldUpdate) {
        if (this.#groupResize.kind === 'resizing') {
          const snapped = this.#snapGroupResizeTransforms(
            this.#groupResize.startItems,
            this.#groupResize.startBounds,
            this.#groupResize.startClient,
            this.#groupResize.lastClient,
            this.#groupResize.handle,
            this.#groupResize.modifiers,
            this.#snapDisabled,
          );
          this.#transformsPreview = snapped.transforms;
          this.#guidesPreview = snapped.guides;
          this.#update();
        }
      }
      return;
    }
    if (this.#groupDrag.kind === 'dragging') {
      if (snapChanged) {
        const snapped = this.#snapGroupMoveTransforms(
          this.#groupDrag.startItems,
          this.#groupDrag.current,
          this.#snapDisabled,
        );
        this.#transformsPreview = snapped.transforms;
        this.#guidesPreview = snapped.guides;
        this.#update();
      }
      return;
    }
    if (this.#drag.kind === 'dragging') {
      if (snapChanged) {
        const activeId = this.#wantedSingleId();
        const snapped = activeId
          ? this.#snapSingleMoveRect(this.#drag.startRect, this.#drag.current, activeId, this.#snapDisabled)
          : { guides: [], rect: this.#drag.current };
        this.#gesturePreview = snapped.rect;
        this.#guidesPreview = snapped.guides;
        this.#update();
      }
      return;
    }
    if (this.#resize.kind === 'idle') {
      return;
    }
    const transition = reduceResize(this.#resize, {
      alt: modifiers.alt,
      kind: 'modifiers',
      shift: modifiers.shift,
    });

    this.#resize = transition.state;
    const shouldUpdate = transition.effect.kind === 'preview' || snapChanged;
    if (shouldUpdate) {
      if (this.#resize.kind === 'resizing') {
        const activeId = this.#wantedSingleId();
        const snapped = activeId
          ? this.#snapSingleResizeRect(
              this.#resize.startRect,
              this.#resize.current,
              this.#resize.handle,
              this.#resize.rotation,
              this.#resize.modifiers,
              activeId,
              this.#snapDisabled,
            )
          : { guides: [], rect: this.#resize.current };
        this.#gesturePreview = snapped.rect;
        this.#guidesPreview = snapped.guides;
        this.#update();
      }
    }
  }

  endDrag(pointerId: number, client: Point, modifiers?: ResizeModifiers): void {
    if (this.#pan.kind !== 'idle') {
      const transition = reducePan(this.#pan, { client, kind: 'up', pointerId });
      this.#applyPanEnd(transition);
      return;
    }
    if (this.#draw.kind !== 'idle') {
      const transition = reduceDrawRectangle(this.#draw, {
        client,
        kind: 'up',
        pointerId,
        shift: modifiers?.shift,
      });
      this.#applyDrawEnd(transition);
      return;
    }
    if (this.#marquee.kind !== 'idle') {
      const base = this.#marquee.baseSelection;
      const transition = reduceMarquee(this.#marquee, {
        client,
        kind: 'up',
        pointerId,
        shift: modifiers?.shift,
      });
      this.#applyMarqueeEnd(transition, base);
      return;
    }
    if (this.#rotate.kind !== 'idle') {
      const transition = reduceRotate(this.#rotate, {
        client,
        kind: 'up',
        pointerId,
        shift: modifiers?.shift,
      });
      this.#applyRotateEnd(transition);
      return;
    }
    if (this.#groupRotate.kind !== 'idle') {
      const transition = reduceGroupRotate(this.#groupRotate, {
        client,
        kind: 'up',
        pointerId,
        shift: modifiers?.shift,
      });
      this.#applyGroupRotateEnd(transition);
      return;
    }
    if (this.#resize.kind !== 'idle') {
      const disabled = modifiers?.ctrl ?? this.#snapDisabled;
      const before = this.#resize;
      const transition = reduceResize(this.#resize, {
        alt: modifiers?.alt,
        client,
        kind: 'up',
        pointerId,
        shift: modifiers?.shift,
      });
      if (transition.effect.kind === 'commit') {
        if (before.kind === 'resizing') {
          const activeId = this.#wantedSingleId();
          const usedModifiers: ResizeModifiers = {
            alt: modifiers?.alt ?? before.modifiers.alt,
            shift: modifiers?.shift ?? before.modifiers.shift,
          };
          const snapped = activeId
            ? this.#snapSingleResizeRect(
                before.startRect,
                transition.effect.rect,
                before.handle,
                before.rotation,
                usedModifiers,
                activeId,
                disabled,
              )
            : { guides: [], rect: transition.effect.rect };
          const finalEffect = sameGeometry(snapped.rect, before.startRect)
            ? ({ kind: 'restore' } as const)
            : ({ kind: 'commit', rect: snapped.rect } as const);
          this.#applyResizeEnd({ ...transition, effect: finalEffect });
          return;
        }
      }
      this.#applyResizeEnd(transition);
      return;
    }
    if (this.#groupResize.kind !== 'idle') {
      const disabled = modifiers?.ctrl ?? this.#snapDisabled;
      const before = this.#groupResize;
      const transition = reduceGroupResize(this.#groupResize, {
        alt: modifiers?.alt,
        client,
        kind: 'up',
        pointerId,
        shift: modifiers?.shift,
      });
      if (transition.effect.kind === 'commit') {
        if (before.kind === 'resizing') {
          const usedModifiers: ResizeModifiers = {
            alt: modifiers?.alt ?? before.modifiers.alt,
            shift: modifiers?.shift ?? before.modifiers.shift,
          };
          const snapped = this.#snapGroupResizeTransforms(
            before.startItems,
            before.startBounds,
            before.startClient,
            client,
            before.handle,
            usedModifiers,
            disabled,
          );
          const finalEffect = sameTransforms(snapped.transforms, before.startItems)
            ? ({ kind: 'restore' } as const)
            : ({ kind: 'commit', transforms: snapped.transforms } as const);
          this.#applyGroupResizeEnd({ ...transition, effect: finalEffect });
          return;
        }
      }
      this.#applyGroupResizeEnd(transition);
      return;
    }
    if (this.#groupDrag.kind !== 'idle') {
      const disabled = modifiers?.ctrl ?? this.#snapDisabled;
      const before = this.#groupDrag;
      const transition = reduceGroupDrag(this.#groupDrag, { client, kind: 'up', pointerId });
      if (transition.effect.kind === 'commit') {
        if (before.kind === 'dragging') {
          const snapped = this.#snapGroupMoveTransforms(before.startItems, transition.effect.transforms, disabled);
          const finalEffect = sameTransforms(snapped.transforms, before.startItems)
            ? ({ kind: 'restore' } as const)
            : ({ kind: 'commit', transforms: snapped.transforms } as const);
          this.#applyGroupDragEnd({ ...transition, effect: finalEffect });
          return;
        }
      }
      this.#applyGroupDragEnd(transition);
      return;
    }
    if (this.#drag.kind === 'idle') {
      return;
    }
    const disabled = modifiers?.ctrl ?? this.#snapDisabled;
    const before = this.#drag;
    const transition = reduceDrag(this.#drag, { client, kind: 'up', pointerId });
    if (transition.effect.kind === 'commit') {
      if (before.kind === 'dragging') {
        const activeId = this.#wantedSingleId();
        const snapped = activeId
          ? this.#snapSingleMoveRect(before.startRect, transition.effect.rect, activeId, disabled)
          : { guides: [], rect: transition.effect.rect };
        const finalEffect = sameGeometry(snapped.rect, before.startRect)
          ? ({ kind: 'restore' } as const)
          : ({ kind: 'commit', rect: snapped.rect } as const);
        this.#applyDragEnd({ ...transition, effect: finalEffect });
        return;
      }
    }
    this.#applyDragEnd(transition);
  }

  cancelDrag(pointerId?: number): boolean {
    if (this.#pan.kind !== 'idle') {
      const wrongPointer = pointerId !== undefined && this.#pan.pointerId !== pointerId;
      if (wrongPointer) {
        return false;
      }
      const transition = reducePan(this.#pan, { kind: 'cancel', pointerId });
      this.#applyPanEnd(transition);
      return true;
    }
    if (this.#draw.kind !== 'idle') {
      const wrongPointer = pointerId !== undefined && this.#draw.pointerId !== pointerId;
      if (wrongPointer) {
        return false;
      }
      const transition = reduceDrawRectangle(this.#draw, { kind: 'cancel', pointerId });
      this.#applyDrawEnd(transition);
      return true;
    }
    if (this.#marquee.kind !== 'idle') {
      const wrongPointer = pointerId !== undefined && this.#marquee.pointerId !== pointerId;
      if (wrongPointer) {
        return false;
      }
      const base = this.#marquee.baseSelection;
      const transition = reduceMarquee(this.#marquee, { kind: 'cancel', pointerId });
      this.#applyMarqueeEnd(transition, base);
      return true;
    }
    if (this.#rotate.kind !== 'idle') {
      const wrongPointer = pointerId !== undefined && this.#rotate.pointerId !== pointerId;
      if (wrongPointer) {
        return false;
      }
      const transition = reduceRotate(this.#rotate, { kind: 'cancel', pointerId });
      this.#applyRotateEnd(transition);
      return true;
    }
    if (this.#groupRotate.kind !== 'idle') {
      const wrongPointer = pointerId !== undefined && this.#groupRotate.pointerId !== pointerId;
      if (wrongPointer) {
        return false;
      }
      const transition = reduceGroupRotate(this.#groupRotate, { kind: 'cancel', pointerId });
      this.#applyGroupRotateEnd(transition);
      return true;
    }
    if (this.#resize.kind !== 'idle') {
      const wrongPointer = pointerId !== undefined && this.#resize.pointerId !== pointerId;
      if (wrongPointer) {
        return false;
      }
      const transition = reduceResize(this.#resize, { kind: 'cancel', pointerId });
      this.#applyResizeEnd(transition);
      return true;
    }
    if (this.#groupResize.kind !== 'idle') {
      const wrongPointer = pointerId !== undefined && this.#groupResize.pointerId !== pointerId;
      if (wrongPointer) {
        return false;
      }
      const transition = reduceGroupResize(this.#groupResize, { kind: 'cancel', pointerId });
      this.#applyGroupResizeEnd(transition);
      return true;
    }
    if (this.#groupDrag.kind !== 'idle') {
      const wrongPointer = pointerId !== undefined && this.#groupDrag.pointerId !== pointerId;
      if (wrongPointer) {
        return false;
      }
      const transition = reduceGroupDrag(this.#groupDrag, { kind: 'cancel', pointerId });
      this.#applyGroupDragEnd(transition);
      return true;
    }
    if (this.#drag.kind === 'idle') {
      return false;
    }
    const wrongPointer = pointerId !== undefined && this.#drag.pointerId !== pointerId;
    if (wrongPointer) {
      return false;
    }
    const transition = reduceDrag(this.#drag, { kind: 'cancel', pointerId });
    this.#applyDragEnd(transition);
    return true;
  }

  #syncGestureFlags(): void {
    const dragging = this.#drag.kind !== 'idle' || this.#groupDrag.kind !== 'idle';
    const drawing = this.#draw.kind !== 'idle';
    const marqueeing = this.#marquee.kind !== 'idle';
    const resizing = this.#resize.kind !== 'idle' || this.#groupResize.kind !== 'idle';
    const rotating = this.#rotate.kind !== 'idle' || this.#groupRotate.kind !== 'idle';
    const panning = this.#pan.kind !== 'idle';

    let handle: ResizeHandle | null = null;
    if (this.#resize.kind !== 'idle') {
      handle = this.#resize.handle;
    } else if (this.#groupResize.kind !== 'idle') {
      handle = this.#groupResize.handle;
    }
    this.activeHandle = handle;
    this.dragActive = dragging || drawing || marqueeing || resizing || rotating || panning;
    this.dragging = this.#drag.kind === 'dragging' || this.#groupDrag.kind === 'dragging';
    this.drawing = this.#draw.kind === 'drawing';
    this.marqueeing = this.#marquee.kind === 'marqueeing';
    this.resizing = this.#resize.kind === 'resizing' || this.#groupResize.kind === 'resizing';
    this.rotating = this.#rotate.kind === 'rotating' || this.#groupRotate.kind === 'rotating';
    this.panning = panning;
  }

  #applyGroupRotateEnd(transition: GroupRotateTransition): void {
    this.#groupRotate = transition.state;
    this.#syncGestureFlags();
    if (transition.suppressClick) {
      this.#suppressClick = true;
    }
    if (transition.effect.kind === 'commit') {
      const { transforms } = transition.effect;

      this.#rotationPreview = null;
      this.#transformsPreview = null;
      this.#fields.accept(selectionBounds(transforms));
      this.#fields.acceptRotation(commonRotation(transforms));
      this.#commits.push({ field: 'transforms', transforms });
      this.#update();
    } else if (transition.effect.kind === 'restore') {
      this.#rotationPreview = null;
      this.#transformsPreview = null;
      this.#update();
    }
  }

  #applyGroupResizeEnd(transition: GroupResizeTransition): void {
    this.#groupResize = transition.state;
    this.#guidesPreview = [];
    this.#syncGestureFlags();
    if (transition.suppressClick) {
      this.#suppressClick = true;
    }
    if (transition.effect.kind === 'commit') {
      const { transforms } = transition.effect;

      this.#transformsPreview = null;
      this.#fields.accept(selectionBounds(transforms));
      this.#commits.push({ field: 'transforms', transforms });
      this.#update();
    } else if (transition.effect.kind === 'restore') {
      this.#transformsPreview = null;
      this.#update();
    }
  }

  #applyGroupDragEnd(transition: GroupDragTransition): void {
    this.#groupDrag = transition.state;
    this.#guidesPreview = [];
    this.#syncGestureFlags();
    if (transition.suppressClick) {
      this.#suppressClick = true;
    }
    if (transition.effect.kind === 'commit') {
      const { transforms } = transition.effect;

      this.#transformsPreview = null;
      this.#fields.accept(selectionBounds(transforms));
      this.#commits.push({ field: 'transforms', transforms });
      this.#update();
    } else if (transition.effect.kind === 'restore') {
      this.#transformsPreview = null;
      this.#update();
    }
  }

  #applyMarqueeEnd(transition: MarqueeTransition, baseSelection: readonly string[]): void {
    this.#marquee = transition.state;
    this.#syncGestureFlags();
    if (transition.suppressClick) {
      this.#suppressClick = true;
    }
    if (transition.effect.kind === 'commit') {
      this.#marqueePreview = null;
      const nextIds = marqueeSelectedIds(
        transition.effect.hitRect,
        this.elements,
        baseSelection,
        transition.effect.shift,
      );
      this.#applySelectionIds(nextIds);
      this.#update();
    } else if (transition.effect.kind === 'cancel') {
      this.#marqueePreview = null;
      this.#applySelectionIds(transition.effect.baseSelection);
      this.#update();
    }
  }

  #applyDrawEnd(transition: DrawTransition): void {
    this.#draw = transition.state;
    this.#syncGestureFlags();
    if (transition.suppressClick) {
      this.#suppressClick = true;
    }
    if (transition.effect.kind === 'commit') {
      const { rect } = transition.effect;

      this.#draftPreview = null;
      this.tool = 'select';
      this.#commits.push({
        field: 'create',
        specs: [
          {
            ...rect,
            fill: DEFAULT_RECT_FILL,
            rotation: 0,
          },
        ],
      });
      this.#update();
    } else if (transition.effect.kind === 'clear') {
      this.#draftPreview = null;
      this.#update();
    }
  }

  #applyPanEnd(transition: PanTransition): void {
    this.#pan = transition.state;
    this.#syncGestureFlags();
    if (transition.suppressClick) {
      this.#suppressClick = true;
    }
    if (transition.effect.kind === 'view') {
      projectViews.set(this.projectId, transition.effect.view);
      this.#update();
    }
  }

  #applyRotateEnd(transition: RotateTransition): void {
    this.#rotate = transition.state;
    this.#syncGestureFlags();
    if (transition.suppressClick) {
      this.#suppressClick = true;
    }
    const element = this.#activeEditElement();
    if (transition.effect.kind === 'commit') {
      if (element) {
        const { rotation } = transition.effect;

        this.#rotationPreview = null;
        this.#fields.acceptRotation(rotation);
        this.#commits.push({ elementId: element.id, field: 'rotation', value: rotation });
        this.#update();
      }
    } else if (transition.effect.kind === 'restore') {
      this.#rotationPreview = null;
      this.#update();
    }
  }

  #applyResizeEnd(transition: ResizeTransition): void {
    this.#resize = transition.state;
    this.#guidesPreview = [];
    this.#syncGestureFlags();
    if (transition.suppressClick) {
      this.#suppressClick = true;
    }
    const element = this.#activeEditElement();
    if (transition.effect.kind === 'commit') {
      if (element) {
        const { rect } = transition.effect;

        this.#gesturePreview = null;
        this.#fields.accept(rect);
        this.#commits.push({ elementId: element.id, field: 'rectangle', rect });
        this.#update();
      }
    } else if (transition.effect.kind === 'restore') {
      this.#gesturePreview = null;
      this.#update();
    }
  }

  #applyDragEnd(transition: DragTransition): void {
    this.#drag = transition.state;
    this.#guidesPreview = [];
    this.#syncGestureFlags();
    if (transition.suppressClick) {
      this.#suppressClick = true;
    }
    const element = this.#activeEditElement();
    if (transition.effect.kind === 'commit') {
      if (element) {
        const { rect } = transition.effect;

        this.#gesturePreview = null;
        this.#fields.accept(rect);
        this.#commits.push({ elementId: element.id, field: 'position', x: rect.x, y: rect.y });
        this.#update();
      }
    } else if (transition.effect.kind === 'restore') {
      this.#gesturePreview = null;
      this.#update();
    }
  }

  nudge(direction: NudgeDirection, shift = false): void {
    this.#stepNudge(direction, shift);
    const noneHeld = this.#heldNudgeKeys.length === 0;
    const active = this.#nudge.kind === 'nudging' || this.#groupNudge.kind === 'nudging';
    if (noneHeld && active) {
      this.#scheduleNudgeFlush(NUDGE_COMMIT_DELAY_MS);
    }
  }

  nudgeKeyDown(direction: NudgeDirection, shift: boolean): void {
    if (!this.canNudge) {
      return;
    }
    if (!this.#heldNudgeKeys.includes(direction)) {
      this.#heldNudgeKeys.push(direction);
    }
    this.#stepNudge(direction, shift);
    const active = this.#nudge.kind === 'nudging' || this.#groupNudge.kind === 'nudging';
    if (active) {
      this.#scheduleNudgeFlush(NUDGE_HOLD_FALLBACK_MS);
    }
  }

  nudgeKeyUp(direction: NudgeDirection): void {
    this.#heldNudgeKeys = this.#heldNudgeKeys.filter((held) => held !== direction);
    const noneHeld = this.#heldNudgeKeys.length === 0;
    const active = this.#nudge.kind === 'nudging' || this.#groupNudge.kind === 'nudging';
    if (noneHeld && active) {
      this.#scheduleNudgeFlush(NUDGE_COMMIT_DELAY_MS);
    }
  }

  #stepNudge(direction: NudgeDirection, shift: boolean): void {
    if (!this.canNudge) {
      return;
    }
    const targets = this.#activeEditElements();
    if (targets.length > 1) {
      const items = this.#selectedTransforms();
      if (items.length < 2) {
        return;
      }
      this.#cancelFill();
      this.#fields.cancelDrafts();
      const transition = reduceGroupNudge(this.#groupNudge, {
        direction,
        items,
        kind: 'step',
        shift,
      });

      this.#groupNudge = transition.state;
      this.#nudgePending = this.#groupNudge.kind === 'nudging';
      if (transition.effect.kind === 'preview') {
        this.#transformsPreview = transition.effect.transforms;
        this.#update();
      }
      return;
    }
    const element = this.#activeEditElement();
    if (!element) {
      return;
    }
    const base =
      element.id === this.#presentedElementId ? (this.#fields.accepted ?? geometryOf(element)) : geometryOf(element);
    if (!base) {
      return;
    }
    this.#cancelFill();
    this.#fields.cancelDrafts();
    const transition = reduceNudge(this.#nudge, {
      direction,
      kind: 'step',
      rect: base,
      shift,
    });

    this.#nudge = transition.state;
    this.#nudgePending = this.#nudge.kind === 'nudging';
    if (transition.effect.kind === 'preview') {
      this.#gesturePreview = transition.effect.rect;
      this.#update();
    }
  }

  flushNudge(): void {
    this.#clearNudgeTimer();
    this.#heldNudgeKeys = [];
    if (this.#groupNudge.kind !== 'idle') {
      const transition = reduceGroupNudge(this.#groupNudge, { kind: 'flush' });

      this.#groupNudge = transition.state;
      this.#nudgePending = this.#nudge.kind === 'nudging';
      if (transition.effect.kind === 'commit') {
        const { transforms } = transition.effect;

        this.#transformsPreview = null;
        this.#fields.accept(selectionBounds(transforms));
        this.#commits.push({ field: 'transforms', transforms });
        this.#update();
      } else if (transition.effect.kind === 'restore') {
        this.#transformsPreview = null;
        this.#update();
      }
      return;
    }
    if (this.#nudge.kind === 'idle') {
      return;
    }
    const transition = reduceNudge(this.#nudge, { kind: 'flush' });

    this.#nudge = transition.state;
    this.#nudgePending = false;
    const element = this.#activeEditElement();
    if (transition.effect.kind === 'commit') {
      if (element) {
        const { rect } = transition.effect;

        this.#gesturePreview = null;
        this.#fields.accept(rect);
        this.#commits.push({ elementId: element.id, field: 'position', x: rect.x, y: rect.y });
        this.#update();
      }
    } else if (transition.effect.kind === 'restore') {
      this.#gesturePreview = null;
      this.#update();
    }
  }

  #scheduleNudgeFlush(delayMs: number): void {
    this.#clearNudgeTimer();
    this.#nudgeTimer = setTimeout(() => {
      this.#nudgeTimer = null;
      this.flushNudge();
    }, delayMs);
  }

  #clearNudgeTimer(): void {
    if (this.#nudgeTimer !== null) {
      clearTimeout(this.#nudgeTimer);
      this.#nudgeTimer = null;
    }
  }

  #clearMove(): void {
    this.#clearNudgeTimer();
    this.#heldNudgeKeys = [];
    this.#drag = IDLE_DRAG;
    this.#groupDrag = IDLE_GROUP_DRAG;
    this.#draw = IDLE_DRAW;
    this.#marquee = IDLE_MARQUEE;
    this.#resize = IDLE_RESIZE;
    this.#groupResize = IDLE_GROUP_RESIZE;
    this.#rotate = IDLE_ROTATE;
    this.#groupRotate = IDLE_GROUP_ROTATE;
    this.#pan = IDLE_PAN;
    this.#nudge = IDLE_NUDGE;
    this.#groupNudge = IDLE_GROUP_NUDGE;
    this.#nudgePending = false;
    this.activeHandle = null;
    this.#hoverHandle = null;
    this.#hoverRotate = false;
    this.dragActive = false;
    this.dragging = false;
    this.drawing = false;
    this.marqueeing = false;
    this.resizing = false;
    this.rotating = false;
    this.panning = false;
    this.spacePanReady = false;
    this.#gesturePreview = null;
    this.#draftPreview = null;
    this.#marqueePreview = null;
    this.#guidesPreview = [];
    this.#transformsPreview = null;
    this.#rotationPreview = null;
    this.#snapDisabled = false;
    this.#suppressClick = false;
  }

  selectById(elementId: string | null, options?: { toggle?: boolean }): void {
    if (!this.canSelect || !this.confirmed) {
      return;
    }
    const missingTarget = elementId !== null && this.elementById(elementId) === null;
    if (missingTarget) {
      return;
    }
    this.flushNudge();
    this.cancelDrag();
    let nextIds: string[];
    if (elementId === null) {
      nextIds = [];
    } else if (options?.toggle) {
      nextIds = toggleSelectionId(this.#wantedSelection, elementId);
    } else {
      nextIds = [elementId];
    }
    const changed = !sameSelection(nextIds, this.#wantedSelection);
    this.#wantedSelection = nextIds;
    if (changed) {
      this.#hoverHandle = null;
      this.#hoverRotate = false;
      this.#cancelFill();
      this.#fields.cancelDrafts();
      this.#syncActiveTarget(this.#activeEditElement());
    }
    this.#update();
  }

  select(input: SelectionInput): void {
    if (!this.canSelect || !this.confirmed || !this.#placement) {
      return;
    }
    const stalePointer = input.kind === 'point' && !this.#placementMatches(input.bounds);
    if (stalePointer) {
      return;
    }
    this.flushNudge();
    const view = this.view;
    const active = this.#activeEditElement();
    const effectiveActive = active ? this.#effectiveElement(active) : null;
    const isPlainPoint = input.kind === 'point' && !input.shift;
    const isSelectedPoint = isPlainPoint && effectiveActive !== null;
    const hitRotate =
      isSelectedPoint && hitRotationHandle(input.client, input.bounds, effectiveActive, this.#placement.clip, view);
    const hitResize =
      isSelectedPoint &&
      hitResizeHandle(input.client, input.bounds, effectiveActive, this.#placement.clip, view) !== null;
    const multiAggregate = this.canEditMultiSelection ? this.aggregateSelectionBounds : null;
    const hitAggregateRotate =
      input.kind === 'point' &&
      !input.shift &&
      multiAggregate !== null &&
      hitRotationHandle(input.client, input.bounds, { ...multiAggregate, rotation: 0 }, this.#placement.clip, view);
    const hitAggregateResize =
      input.kind === 'point' &&
      !input.shift &&
      multiAggregate !== null &&
      hitResizeHandle(input.client, input.bounds, multiAggregate, this.#placement.clip, view) !== null;
    const selectedHandle = hitRotate || hitResize || hitAggregateRotate || hitAggregateResize;

    let nextIds = [...this.#wantedSelection];
    if (!selectedHandle) {
      const effectiveElements = this.elements.map((element) => this.#effectiveElement(element));
      nextIds = nextMultiSelection(this.#wantedSelection, input, effectiveElements, this.#placement.clip, view);
    }

    const selectionChanged = !sameSelection(nextIds, this.#wantedSelection);
    this.#wantedSelection = nextIds;
    if (selectionChanged) {
      this.#hoverHandle = null;
      this.#hoverRotate = false;
      this.#cancelFill();
      this.#fields.cancelDrafts();
      this.#syncActiveTarget(this.#activeEditElement());
    }
    this.#update();
  }

  cancelPreview(): void {
    this.#cancelFill();
    this.#fields.cancelDrafts();
    this.#transformsPreview = null;
    this.cancelDrag();
    this.flushNudge();
    this.#update();
  }

  place(placement: GraphicsPlacement): void {
    const previous = this.#placement;

    this.#placement = placement;
    if (!placement.visible) {
      this.#visible = false;
    }
    const resized =
      previous?.bounds.width !== placement.bounds.width || previous.bounds.height !== placement.bounds.height;
    if (!placement.visible || resized) {
      this.#cancelFill(placement.visible);
      this.#fields.cancelDrafts(placement.visible);
      this.#transformsPreview = null;
      this.cancelDrag();
      this.flushNudge();
    }
    this.#update();
  }

  retryDocument(): void {
    if (!this.documentError || !this.#lease) {
      return;
    }
    this.documentError = null;
    this.loading = true;
    this.#readRequested = true;
    this.#update();
  }

  /** A project switch cancels drafts and finishes completed edits before releasing their lease. */
  dispose(): void {
    this.cancelDrag();
    this.flushNudge();
    const editsPending = this.#committing || this.#commits.length > 0;
    if (!editsPending) {
      this.close();
      return;
    }
    if (this.#placement !== null) {
      this.place({ ...this.#placement, visible: false });
    }
    const generation = this.#generation;
    const finished = this.#updates.then(() => {
      if (generation === this.#generation) {
        return this.#release();
      }
    });

    pendingOpen = Promise.all([pendingOpen, finished]).then(() => undefined);
  }

  /** Ends a pending open too. Its late subscription is released as soon as it arrives. */
  close(): void {
    const released = this.#release();

    pendingOpen = Promise.all([pendingOpen, released]).then(() => undefined);
  }

  #release(): Promise<void> {
    this.#generation += 1;
    this.#lease = null;
    this.#updating = false;
    this.#committing = false;
    this.#appliedPlacement = null;
    this.#acceptedFill = null;
    this.#fillDraft = null;
    this.#fillPreview = null;
    this.#presentedFill = null;
    this.#presentedElementId = null;
    this.#presentedGeometry = null;
    this.#presentedRotation = null;
    this.#presentedView = null;
    this.#presentedDraft = null;
    this.#presentedMarquee = null;
    this.#presentedGuides = [];
    this.#presentedTransforms = null;
    this.tool = 'select';
    this.#clearMove();
    this.#fields.reset(null, 0);
    this.#wantedSelection = [];
    this.selectedIds = [];
    this.#visible = false;
    this.#readRequested = false;
    this.#commits = [];
    this.#retryEdit = null;
    const subscription = this.#subscription;

    this.#subscription = null;
    return subscription === null ? Promise.resolve() : releaseSubscription(subscription);
  }

  open(): Promise<void> {
    this.close();
    this.loading = true;
    this.failure = null;
    this.documentError = null;
    this.confirmed = null;
    const generation = this.#generation;

    pendingOpen = pendingOpen
      .then(() => this.#subscribe(generation))
      .catch(() => {
        if (this.#generation === generation) {
          this.#fail({ message: ipcFailureMessage(), retry: true });
        }
      });
    return pendingOpen;
  }

  async #subscribe(generation: number): Promise<void> {
    if (this.#generation !== generation) {
      return;
    }
    const channel = batchChannel<ChannelMessage<GraphicsEvent>>(
      (items) => {
        for (const message of items) {
          if (this.#generation !== generation) {
            return;
          }
          this.#receive(message);
        }
      },
      () => {
        if (this.#generation === generation) {
          void this.open();
        }
      },
    );
    const outcome = await call(() => channels.followViewport({ projectId: this.projectId }, channel));
    if (this.#generation !== generation) {
      if (outcome.ok) {
        // Unsubscribe before letting the next project open. A disconnected window also loses its leases.
        await releaseSubscription(outcome.data);
      }
      return;
    }
    if (outcome.ok) {
      this.#subscription = outcome.data;
    } else {
      this.#fail(callFailure(outcome.failure));
    }
  }

  #receive(message: ChannelMessage<GraphicsEvent>): void {
    if (message.kind === 'ended') {
      if (message.reason === 'lagged') {
        void this.open();
      } else {
        this.#fail(graphicsFailure('stale_lease'));
      }
      return;
    }
    if (message.item.kind === 'failed') {
      this.#fail(graphicsFailure(message.item.error.code));
      return;
    }
    this.#lease = message.item.lease;
    this.#readRequested = true;
    this.#update();
  }

  #fail(failure: ViewportFailure): void {
    this.close();
    this.loading = false;
    this.documentError = null;
    this.failure = failure;
  }

  #documentFailed(failure: PluginCallFailure<ViewportError>, edit: FailedEdit | null): void {
    const error = failure.kind === 'core' ? failure.error : null;
    if (error?.code === 'storage_failed') {
      this.confirmed = error.confirmed;
      this.documentError = edit === null ? m.designer_document_read_failed() : m.designer_document_save_failed();
      this.#retryEdit = edit ?? this.#retryEdit;
    } else if (error?.code === 'stale_revision') {
      this.documentError = m.designer_document_changed();
      this.#retryEdit = null;
    } else if (error?.code === 'element_limit_reached') {
      this.documentError = m.designer_element_limit_reached();
      this.#retryEdit = null;
    } else {
      this.#fail(callFailure(failure));
      return;
    }
    this.#commits = [];
    this.#clearMove();
    this.#presentedFill = null;
    this.selectedIds = this.#pruneSelectionIds(this.selectedIds);
    this.#wantedSelection = this.#pruneSelectionIds(this.#wantedSelection);
    this.#syncActiveTarget(this.#activeEditElement());
    this.loading = false;
  }

  async #read(target: ViewportTarget): Promise<void> {
    this.#readRequested = false;
    const outcome = await call(() => commands.readViewportDocument(target));
    if (this.#lease !== target.lease) {
      return;
    }
    if (!outcome.ok) {
      this.#documentFailed(outcome.failure, null);
      return;
    }
    this.confirmed = outcome.data;
    this.selectedIds = this.#pruneSelectionIds(this.selectedIds);
    this.#wantedSelection = this.#pruneSelectionIds(this.#wantedSelection);
    this.#presentedView = this.#presentedView ?? IDENTITY_VIEW;
    this.#presentedDraft = null;
    this.#presentedMarquee = null;
    this.#presentedGuides = [];
    this.#presentedTransforms = null;
    this.#presentedFill = null;
    this.#syncActiveTarget(this.#activeEditElement());

    const retry = this.#retryEdit;

    this.#retryEdit = null;
    const sameRevision = retry !== null && retry.revision === outcome.data.revision;
    if (sameRevision) {
      const edit = retry.edit;
      if (this.#retryTargetValid(edit, outcome.data.elements)) {
        this.#commits.push(edit);
        const retryingActiveFill = edit.field === 'fill' && edit.elementId === this.#wantedSingleId();
        if (retryingActiveFill) {
          this.#acceptedFill = edit.value;
        }
      }
    }
  }

  #retryTargetValid(edit: Edit, elements: readonly DocumentElement[]): boolean {
    switch (edit.field) {
      case 'create':
      case 'history':
      case 'order':
        return true;
      case 'delete':
        return edit.elementIds.every((id) => elements.some((element) => element.id === id));
      case 'transforms':
        return edit.transforms.every((item) => elements.some((element) => element.id === item.elementId));
      case 'fill':
      case 'height':
      case 'position':
      case 'rectangle':
      case 'rotation':
      case 'width':
      case 'x':
      case 'y':
        return elements.some((element) => element.id === edit.elementId);
    }
  }

  async #commitCreate(target: ViewportTarget, document: DocumentSnapshot, edit: CreateEdit): Promise<void> {
    const { revision } = document;
    if (edit.specs.length === 0) {
      return;
    }
    let saved: DocumentSnapshot;
    let newIds: string[];
    if (edit.specs.length === 1) {
      const [spec] = edit.specs;
      const outcome = await call(() =>
        commands.createViewportElement({
          ...target,
          elementId: null,
          fill: spec.fill,
          height: spec.height,
          revision,
          rotation: spec.rotation,
          stackingPosition: null,
          width: spec.width,
          x: spec.x,
          y: spec.y,
        }),
      );
      if (this.#lease !== target.lease) {
        return;
      }
      if (!outcome.ok) {
        this.#documentFailed(outcome.failure, { edit, revision });
        return;
      }
      saved = outcome.data.document;
      newIds = [outcome.data.elementId];
    } else {
      const outcome = await call(() =>
        commands.createViewportElements({
          ...target,
          elements: edit.specs.map((spec) => ({
            elementId: null,
            fill: spec.fill,
            height: spec.height,
            rotation: spec.rotation,
            stackingPosition: null,
            width: spec.width,
            x: spec.x,
            y: spec.y,
          })),
          revision,
        }),
      );
      if (this.#lease !== target.lease) {
        return;
      }
      if (!outcome.ok) {
        this.#documentFailed(outcome.failure, { edit, revision });
        return;
      }
      saved = outcome.data.document;
      newIds = outcome.data.elementIds;
    }

    this.confirmed = saved;
    this.#presentedDraft = null;
    this.#presentedMarquee = null;
    this.#presentedFill = null;
    const records = newIds
      .map((id) => {
        const index = saved.elements.findIndex((element) => element.id === id);
        const element = index >= 0 ? saved.elements[index] : null;
        const snapshot = element ? snapshotElementOf(element) : null;
        return snapshot ? { element: snapshot, index } : null;
      })
      .filter((entry): entry is NonNullable<typeof entry> => entry !== null);
    if (records.length > 0) {
      projectHistory.push(this.projectId, {
        created: records,
        kind: 'create',
      });
    }
    this.#wantedSelection = newIds;
    this.#syncActiveTarget(this.#activeEditElement());
  }

  async #commitDelete(target: ViewportTarget, document: DocumentSnapshot, edit: DeleteEdit): Promise<void> {
    const { revision } = document;
    const records = document.elements
      .map((element, index) => {
        if (!edit.elementIds.includes(element.id)) {
          return null;
        }
        const snapshot = snapshotElementOf(element);
        return snapshot ? { element: snapshot, index } : null;
      })
      .filter((entry): entry is NonNullable<typeof entry> => entry !== null);
    if (records.length === 0) {
      return;
    }
    const elementIds = records.map((entry) => entry.element.id);
    const outcome = await call(() =>
      commands.deleteViewportElements({
        ...target,
        elementIds,
        revision,
      }),
    );
    if (this.#lease !== target.lease) {
      return;
    }
    if (!outcome.ok) {
      this.#documentFailed(outcome.failure, { edit, revision });
      return;
    }
    this.confirmed = outcome.data;
    this.#presentedDraft = null;
    this.#presentedMarquee = null;
    this.#presentedFill = null;
    projectHistory.push(this.projectId, {
      deleted: records,
      kind: 'delete',
    });
    this.selectedIds = this.selectedIds.filter((id) => !elementIds.includes(id));
    this.#wantedSelection = this.#wantedSelection.filter((id) => !elementIds.includes(id));
    this.#syncActiveTarget(this.#activeEditElement());
  }

  async #commitOrder(target: ViewportTarget, document: DocumentSnapshot, edit: OrderEdit): Promise<void> {
    const { revision } = document;
    const before = document.elements.map((element) => element.id);
    const outcome = await call(() =>
      commands.reorderViewportElements({
        ...target,
        order: edit.order,
        revision,
      }),
    );
    if (this.#lease !== target.lease) {
      return;
    }
    if (!outcome.ok) {
      this.#documentFailed(outcome.failure, { edit, revision });
      return;
    }
    this.confirmed = outcome.data;
    this.#presentedDraft = null;
    this.#presentedMarquee = null;
    this.#presentedGuides = [];
    this.#presentedTransforms = null;
    this.#presentedFill = null;
    const after = outcome.data.elements.map((element) => element.id);
    if (outcome.data.revision !== revision) {
      projectHistory.push(this.projectId, {
        after,
        before,
        kind: 'order',
      });
    }
    this.#syncActiveTarget(this.#activeEditElement());
  }

  async #commitTransforms(target: ViewportTarget, document: DocumentSnapshot, edit: TransformsEdit): Promise<void> {
    const { revision } = document;
    const before = edit.transforms
      .map((item) => {
        const element = document.elements.find((candidate) => candidate.id === item.elementId);
        return element ? snapshotTransformOf(element) : null;
      })
      .filter((entry): entry is SnapshotTransform => entry !== null);
    const missingTarget = before.length !== edit.transforms.length;
    if (missingTarget || sameTransforms(before, edit.transforms)) {
      return;
    }
    const outcome = await call(() =>
      commands.commitViewportTransforms({
        ...target,
        revision,
        transforms: [...edit.transforms],
      }),
    );
    if (this.#lease !== target.lease) {
      return;
    }
    if (!outcome.ok) {
      this.#documentFailed(outcome.failure, { edit, revision });
      return;
    }
    this.confirmed = outcome.data;
    this.#presentedDraft = null;
    this.#presentedMarquee = null;
    this.#presentedGuides = [];
    this.#presentedTransforms = null;
    this.#presentedFill = null;
    const after = edit.transforms
      .map((item) => {
        const element = outcome.data.elements.find((candidate) => candidate.id === item.elementId);
        return element ? snapshotTransformOf(element) : null;
      })
      .filter((entry): entry is SnapshotTransform => entry !== null);
    const allSaved = after.length === before.length;
    if (allSaved && !sameTransforms(before, after)) {
      projectHistory.push(this.projectId, {
        after,
        before,
        kind: 'transforms',
      });
    }
    const hasPendingTransforms = this.#commits.some((pending) => pending.field === 'transforms');
    if (!hasPendingTransforms) {
      this.#syncActiveTarget(this.#activeEditElement());
    }
  }

  async #commitHistory(target: ViewportTarget, document: DocumentSnapshot, edit: HistoryEdit): Promise<void> {
    const { revision } = document;
    const entry =
      edit.direction === 'undo' ? projectHistory.peekUndo(this.projectId) : projectHistory.peekRedo(this.projectId);
    if (!entry) {
      return;
    }

    const isCreateOrDelete = entry.kind === 'create' || entry.kind === 'delete';
    if (isCreateOrDelete) {
      const targetRecords = entry.kind === 'create' ? entry.created : entry.deleted;
      const undoCreate = entry.kind === 'create' && edit.direction === 'undo';
      const redoDelete = entry.kind === 'delete' && edit.direction === 'redo';
      const shouldErase = undoCreate || redoDelete;
      if (shouldErase) {
        const elementIds = targetRecords
          .map((record) => record.element.id)
          .filter((id) => document.elements.some((element) => element.id === id));
        if (elementIds.length === 0) {
          return;
        }
        const outcome = await call(() =>
          commands.deleteViewportElements({
            ...target,
            elementIds,
            revision,
          }),
        );
        if (this.#lease !== target.lease) {
          return;
        }
        if (!outcome.ok) {
          this.#documentFailed(outcome.failure, { edit, revision });
          return;
        }
        if (edit.direction === 'undo') {
          projectHistory.commitUndo(this.projectId);
        } else {
          projectHistory.commitRedo(this.projectId);
        }
        this.confirmed = outcome.data;
        this.#presentedFill = null;
        this.selectedIds = this.selectedIds.filter((id) => !elementIds.includes(id));
        this.#wantedSelection = this.#wantedSelection.filter((id) => !elementIds.includes(id));
        this.#syncActiveTarget(this.#activeEditElement());
        return;
      }

      let restoredDoc: DocumentSnapshot;
      let restoredIds: string[];
      if (targetRecords.length === 1) {
        const [{ element, index }] = targetRecords;
        const outcome = await call(() =>
          commands.createViewportElement({
            ...target,
            elementId: element.id,
            fill: element.fill,
            height: element.height,
            revision,
            rotation: element.rotation,
            stackingPosition: index,
            width: element.width,
            x: element.x,
            y: element.y,
          }),
        );
        if (this.#lease !== target.lease) {
          return;
        }
        if (!outcome.ok) {
          this.#documentFailed(outcome.failure, { edit, revision });
          return;
        }
        restoredDoc = outcome.data.document;
        restoredIds = [outcome.data.elementId];
      } else {
        const outcome = await call(() =>
          commands.createViewportElements({
            ...target,
            elements: targetRecords.map(({ element, index }) => ({
              elementId: element.id,
              fill: element.fill,
              height: element.height,
              rotation: element.rotation,
              stackingPosition: index,
              width: element.width,
              x: element.x,
              y: element.y,
            })),
            revision,
          }),
        );
        if (this.#lease !== target.lease) {
          return;
        }
        if (!outcome.ok) {
          this.#documentFailed(outcome.failure, { edit, revision });
          return;
        }
        restoredDoc = outcome.data.document;
        restoredIds = outcome.data.elementIds;
      }
      if (edit.direction === 'undo') {
        projectHistory.commitUndo(this.projectId);
      } else {
        projectHistory.commitRedo(this.projectId);
      }
      this.confirmed = restoredDoc;
      this.#presentedFill = null;
      this.#wantedSelection = restoredIds;
      this.#syncActiveTarget(this.#activeEditElement());
      return;
    }

    if (entry.kind === 'order') {
      const order = [...(edit.direction === 'undo' ? entry.before : entry.after)];
      const outcome = await call(() =>
        commands.reorderViewportElements({
          ...target,
          order,
          revision,
        }),
      );
      if (this.#lease !== target.lease) {
        return;
      }
      if (!outcome.ok) {
        this.#documentFailed(outcome.failure, { edit, revision });
        return;
      }
      if (edit.direction === 'undo') {
        projectHistory.commitUndo(this.projectId);
      } else {
        projectHistory.commitRedo(this.projectId);
      }
      this.confirmed = outcome.data;
      this.#presentedTransforms = null;
      this.#presentedFill = null;
      this.#syncActiveTarget(this.#activeEditElement());
      return;
    }

    if (entry.kind === 'transforms') {
      const transforms = [...(edit.direction === 'undo' ? entry.before : entry.after)];
      const outcome = await call(() =>
        commands.commitViewportTransforms({
          ...target,
          revision,
          transforms,
        }),
      );
      if (this.#lease !== target.lease) {
        return;
      }
      if (!outcome.ok) {
        this.#documentFailed(outcome.failure, { edit, revision });
        return;
      }
      if (edit.direction === 'undo') {
        projectHistory.commitUndo(this.projectId);
      } else {
        projectHistory.commitRedo(this.projectId);
      }
      this.confirmed = outcome.data;
      this.#presentedTransforms = null;
      this.#presentedFill = null;
      this.#syncActiveTarget(this.#activeEditElement());
      return;
    }

    const element = document.elements.find((candidate) => candidate.id === entry.elementId);
    if (!element) {
      return;
    }
    const scope = { ...target, elementId: element.id, revision };
    const outcome = await call(() => {
      if (entry.kind === 'fill') {
        const fill = edit.direction === 'undo' ? entry.before : entry.after;
        return commands.commitViewportColor({ ...scope, fill });
      }
      if (entry.kind === 'rotation') {
        const rotation = edit.direction === 'undo' ? entry.before : entry.after;
        return commands.commitViewportRotation({ ...scope, rotation });
      }
      const rect = edit.direction === 'undo' ? entry.before : entry.after;
      return commands.commitViewportGeometry({ ...scope, ...rect });
    });
    if (this.#lease !== target.lease) {
      return;
    }
    if (!outcome.ok) {
      this.#documentFailed(outcome.failure, { edit, revision });
      return;
    }
    if (edit.direction === 'undo') {
      projectHistory.commitUndo(this.projectId);
    } else {
      projectHistory.commitRedo(this.projectId);
    }
    this.confirmed = outcome.data;
    this.#presentedFill = null;

    const active = this.#activeEditElement();
    this.#presentedElementId = active?.id ?? null;
    this.#presentedGeometry = active ? geometryOf(active) : null;
    this.#presentedRotation = active ? normalizeRotation(active.rotation ?? 0) : null;
    const hasPendingGeometry = this.#commits.some(isGeometryCommit);
    if (!hasPendingGeometry) {
      this.#fields.accept(this.#presentedGeometry);
    }
    if (!this.#commits.some((pending) => pending.field === 'rotation')) {
      this.#fields.acceptRotation(this.#presentedRotation ?? 0);
    }
    if (!this.#commits.some((pending) => pending.field === 'fill')) {
      this.#acceptedFill = active?.fill ?? null;
    }
  }

  async #commit(target: ViewportTarget, document: DocumentSnapshot, edit: Edit): Promise<void> {
    if (edit.field === 'create') {
      await this.#commitCreate(target, document, edit);
      return;
    }
    if (edit.field === 'delete') {
      await this.#commitDelete(target, document, edit);
      return;
    }
    if (edit.field === 'order') {
      await this.#commitOrder(target, document, edit);
      return;
    }
    if (edit.field === 'transforms') {
      await this.#commitTransforms(target, document, edit);
      return;
    }
    if (edit.field === 'history') {
      await this.#commitHistory(target, document, edit);
      return;
    }
    const { revision } = document;
    const element = document.elements.find((candidate) => candidate.id === edit.elementId);
    if (!element) {
      return;
    }
    const previousGeometry = geometryOf(element);
    const previousFill = element.fill;
    const previousRotation = normalizeRotation(element.rotation ?? 0);
    const scope = { ...target, elementId: element.id, revision };
    let targetGeometry: LayerRect | null = null;
    if (edit.field === 'rectangle') {
      if (!previousGeometry || sameGeometry(edit.rect, previousGeometry)) {
        return;
      }
      targetGeometry = edit.rect;
    } else if (edit.field === 'position') {
      if (!previousGeometry) {
        return;
      }
      targetGeometry = movedRectangle({ ...previousGeometry, x: edit.x, y: edit.y }, 0, 0);
      if (sameGeometry(targetGeometry, previousGeometry)) {
        return;
      }
    } else if (edit.field === 'rotation') {
      if (edit.value === previousRotation) {
        return;
      }
    } else if (edit.value === element[edit.field]) {
      return;
    }
    const outcome = await call(() => {
      if (edit.field === 'fill') {
        return commands.commitViewportColor({ ...scope, fill: edit.value });
      }
      if (edit.field === 'rotation') {
        return commands.commitViewportRotation({ ...scope, rotation: edit.value });
      }
      if (edit.field === 'rectangle') {
        return commands.commitViewportGeometry({ ...scope, ...edit.rect });
      }
      if (edit.field === 'position') {
        const next = targetGeometry ?? {
          height: element.height,
          width: element.width,
          x: edit.x,
          y: edit.y,
        };
        return commands.commitViewportGeometry({ ...scope, ...next });
      }
      // Apply the edited axis to the last successful commit, including edits queued by a fast Tab.
      const { height, width, x, y } = element;
      return commands.commitViewportGeometry({
        ...scope,
        height,
        width,
        x,
        y,
        [edit.field]: edit.value,
      });
    });
    if (this.#lease !== target.lease) {
      return;
    }
    if (!outcome.ok) {
      this.#documentFailed(outcome.failure, { edit, revision });
      return;
    }
    this.confirmed = outcome.data;
    this.#presentedGuides = [];
    this.#presentedFill = null;
    const savedElement = outcome.data.elements.find((candidate) => candidate.id === element.id);
    const savedGeometry = savedElement ? geometryOf(savedElement) : null;
    const savedRotation = savedElement ? normalizeRotation(savedElement.rotation ?? 0) : 0;
    const savedFill = savedElement?.fill ?? previousFill;

    const active = this.#activeEditElement();
    this.#presentedElementId = active?.id ?? null;
    this.#presentedGeometry = active ? geometryOf(active) : null;
    this.#presentedRotation = active ? normalizeRotation(active.rotation ?? 0) : null;

    if (edit.field === 'fill') {
      if (savedFill !== previousFill) {
        projectHistory.push(this.projectId, {
          after: savedFill,
          before: previousFill,
          elementId: element.id,
          kind: 'fill',
        });
      }
    } else if (edit.field === 'rotation') {
      if (savedRotation !== previousRotation) {
        projectHistory.push(this.projectId, {
          after: savedRotation,
          before: previousRotation,
          elementId: element.id,
          kind: 'rotation',
        });
      }
    } else if (previousGeometry && savedGeometry && !sameGeometry(previousGeometry, savedGeometry)) {
      projectHistory.push(this.projectId, {
        after: savedGeometry,
        before: previousGeometry,
        elementId: element.id,
        kind: 'geometry',
      });
    }
    const hasPendingGeometry = this.#commits.some(isGeometryCommit);
    if (!hasPendingGeometry) {
      this.#fields.accept(this.#presentedGeometry);
    }
    if (!this.#commits.some((pending) => pending.field === 'rotation')) {
      this.#fields.acceptRotation(this.#presentedRotation ?? 0);
    }
    if (!this.#commits.some((pending) => pending.field === 'fill')) {
      this.#acceptedFill = active?.fill ?? null;
    }
  }

  /** Read before showing the surface. Keep completed edits in order, coalescing only previews and placement. */
  #update(): void {
    const lease = this.#lease;
    const inactive = lease === null;
    if (inactive || this.#updating) {
      return;
    }
    this.#updating = true;
    this.#updates = this.#send({ lease, projectId: this.projectId });
  }

  #nextFillPreview(writable: boolean, active: DocumentElement | null): PresentedFill | null {
    if (!writable) {
      return null;
    }
    const presented = this.#presentedFill;
    const sameElement = presented !== null && active !== null && active.id === presented.elementId;
    const hasFillPreview = this.#fillPreview !== null;
    const previewingSame = sameElement && hasFillPreview;
    if (presented !== null) {
      if (!previewingSame) {
        const original = this.elementById(presented.elementId);
        const stalePreview = original !== null && original.fill !== presented.fill;
        if (stalePreview) {
          return { elementId: original.id, fill: original.fill };
        }
        this.#presentedFill = null;
      }
    }
    if (active === null) {
      return null;
    }
    const preview = this.#fillPreview;
    if (preview === null) {
      return null;
    }
    const currentPresented = presented?.elementId === active.id ? presented.fill : active.fill;
    if (preview !== currentPresented) {
      return { elementId: active.id, fill: preview };
    }
    return null;
  }

  async #send(target: ViewportTarget): Promise<void> {
    const { lease } = target;
    while (this.#lease === lease) {
      const placement = this.#placement;
      const needPlacement = placement !== this.#appliedPlacement;
      const hideFirst = needPlacement && placement?.visible === false;
      if (this.#readRequested && !hideFirst) {
        await this.#read(target);
        continue;
      }
      const nextCommit = hideFirst ? undefined : this.#commits.shift();
      const hasCommit = nextCommit !== undefined;
      if (hasCommit && this.confirmed) {
        this.#committing = true;

        await this.#commit(target, this.confirmed, nextCommit);
        if (this.#lease === lease) {
          this.#committing = false;
        }
        continue;
      }
      const document = this.confirmed;
      const writable = document !== null && this.documentError === null;
      const active = writable ? this.#activeEditElement() : null;
      const pendingFill = this.#nextFillPreview(writable, active);
      const needFill = pendingFill !== null;
      const activeTracked = active !== null && active.id === this.#presentedElementId;
      const saved = activeTracked ? geometryOf(active) : null;
      const savedRotation = activeTracked ? normalizeRotation(active.rotation ?? 0) : null;
      const geometry = this.#gesturePreview ?? this.#fields.preview ?? saved;
      const rotation = this.#rotationPreview ?? this.#fields.rotationPreview ?? savedRotation;
      const hasDocument = document !== null;
      const activeScope =
        hasDocument && activeTracked ? { ...target, elementId: active.id, revision: document.revision } : null;
      const needGeometry =
        activeScope !== null &&
        geometry !== null &&
        this.#presentedGeometry !== null &&
        !sameGeometry(geometry, this.#presentedGeometry);
      const needRotation =
        activeScope !== null &&
        rotation !== null &&
        this.#presentedRotation !== null &&
        rotation !== this.#presentedRotation;
      const view = this.view;
      const needView = writable && this.#presentedView !== null && !sameView(view, this.#presentedView);
      const draft = writable ? this.#draftPreview : null;
      const needDraft = writable && !sameNullableRect(draft, this.#presentedDraft);
      const marquee = writable ? this.#marqueePreview : null;
      const needMarquee = writable && !sameNullableRect(marquee, this.#presentedMarquee);
      const guides = writable ? this.#guidesPreview : [];
      const needGuides = writable && !sameGuides(guides, this.#presentedGuides);
      const transforms = writable ? this.#transformsPreview : null;
      const samePresentedTransforms =
        transforms === null
          ? this.#presentedTransforms === null
          : this.#presentedTransforms !== null && sameTransforms(transforms, this.#presentedTransforms);
      const needTransforms = writable && !samePresentedTransforms;
      const selection = this.#wantedSelection;
      const needSelection = this.canSelect && !sameSelection(selection, this.selectedIds);
      const previewsSettled =
        !needFill &&
        !needGeometry &&
        !needRotation &&
        !needView &&
        !needDraft &&
        !needMarquee &&
        !needGuides &&
        !needTransforms;
      const place = placement && needPlacement && (!placement.visible || previewsSettled);
      let update: () => ReturnType<typeof commands.placeViewport>;
      if (place) {
        update = () => commands.placeViewport({ ...target, placement });
      } else if (needView) {
        update = () =>
          commands.setViewportView({
            ...target,
            originX: view.origin.x,
            originY: view.origin.y,
            zoom: view.zoom,
          });
      } else if (needDraft) {
        update = () =>
          commands.setViewportDraftRectangle({
            ...target,
            draft: draft === null ? null : { ...draft, fill: DEFAULT_RECT_FILL },
          });
      } else if (needMarquee) {
        update = () => commands.setViewportMarquee({ ...target, marquee });
      } else if (needFill) {
        update = () =>
          commands.setViewportColor({ ...target, elementId: pendingFill.elementId, fill: pendingFill.fill });
      } else if (needSelection) {
        update = () => commands.setViewportSelection({ ...target, elementIds: [...selection] });
      } else if (needTransforms) {
        update = () =>
          commands.setViewportTransforms({
            ...target,
            revision: document.revision,
            transforms: transforms === null ? [] : [...transforms],
          });
      } else if (needGeometry) {
        update = () => commands.setViewportGeometry({ ...activeScope, ...geometry });
      } else if (needRotation) {
        update = () => commands.setViewportRotation({ ...activeScope, rotation });
      } else if (needGuides) {
        update = () => commands.setViewportGuides({ ...target, guides: [...guides] });
      } else {
        this.loading = false;
        this.#updating = false;
        return;
      }
      const outcome = await call(update);
      if (this.#lease !== lease) {
        return;
      }
      if (!outcome.ok) {
        const error = outcome.failure.kind === 'core' ? outcome.failure.error : null;
        if (error?.code === 'stale_revision') {
          this.#documentFailed(outcome.failure, null);
          continue;
        }
        this.#fail(callFailure(outcome.failure));
        return;
      }
      if (place) {
        this.#appliedPlacement = placement;
        if (placement === this.#placement) {
          this.#visible = placement.visible;
        }
        if (!placement.visible) {
          this.#presentedGeometry = saved;
          this.#presentedRotation = savedRotation;
          this.#presentedDraft = null;
          this.#presentedMarquee = null;
          this.#presentedGuides = [];
          this.#presentedTransforms = null;
          this.#presentedFill = null;
        }
      } else if (needView) {
        this.#presentedView = view;
      } else if (needDraft) {
        this.#presentedDraft = draft;
      } else if (needMarquee) {
        this.#presentedMarquee = marquee;
      } else if (needFill) {
        const original = this.elementById(pendingFill.elementId);
        const restored = original !== null && original.fill === pendingFill.fill;
        this.#presentedFill = restored ? null : pendingFill;
        this.#presentedGeometry = saved;
        this.#presentedRotation = savedRotation;
      } else if (needSelection) {
        this.selectedIds = [...selection];
        this.#presentedTransforms = null;
        if (selection.length !== 1) {
          this.#presentedGeometry = saved;
          this.#presentedRotation = savedRotation;
        }
      } else if (needTransforms) {
        this.#presentedTransforms = transforms;
        this.#presentedGeometry = saved;
        this.#presentedRotation = savedRotation;
        this.#presentedFill = null;
      } else if (needGeometry) {
        this.#presentedGeometry = geometry;
        this.#presentedRotation = savedRotation;
        this.#presentedFill = null;
      } else if (needRotation) {
        this.#presentedRotation = rotation;
        this.#presentedGeometry = saved;
        this.#presentedFill = null;
      } else if (needGuides) {
        this.#presentedGuides = guides;
      }
    }
  }
}
