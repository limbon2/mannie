import type * as Ipc from '@mannie/plugin-sdk/ipc';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type {
  CommitViewportColor,
  CommitViewportTransforms,
  CreateViewportElement,
  CreateViewportElements,
  DeleteViewportElements,
  DocumentElement,
  DocumentSnapshot,
  GraphicsEvent,
  ReorderViewportElements,
  ViewportGeometry,
  ViewportRotation,
} from '../../../ui/generated/bindings.js';
import { projectHistory } from '../../../ui/state/canvas-history.svelte.js';
import { projectViews } from '../../../ui/state/canvas-view.svelte.js';
import { ProjectViewport } from '../../../ui/state/viewport.svelte.js';
import { formatGeometryValue, geometryOf } from '../../../ui/utils/canvas-geometry.js';
import { MAX_HISTORY_ENTRIES } from '../../../ui/utils/canvas-history.js';
import { rotationHandleClientPoint } from '../../../ui/utils/canvas-rotate.js';
import { clientPoint } from '../../../ui/utils/canvas-selection.js';

type Deliver = (items: readonly Ipc.ChannelMessage<GraphicsEvent>[]) => void;
const core = vi.hoisted(() => ({
  deliver: [] as Deliver[],
  commitViewportColor: vi.fn(),
  commitViewportGeometry: vi.fn(),
  commitViewportRotation: vi.fn(),
  commitViewportTransforms: vi.fn(),
  createViewportElement: vi.fn(),
  createViewportElements: vi.fn(),
  deleteViewportElements: vi.fn(),
  followViewport: vi.fn(),
  placeViewport: vi.fn(),
  readViewportDocument: vi.fn(),
  reorderViewportElements: vi.fn(),
  setViewportColor: vi.fn(),
  setViewportDraftRectangle: vi.fn(),
  setViewportGeometry: vi.fn(),
  setViewportGuides: vi.fn(),
  setViewportMarquee: vi.fn(),
  setViewportRotation: vi.fn(),
  setViewportSelection: vi.fn(),
  setViewportTransforms: vi.fn(),
  setViewportView: vi.fn(),
  unsubscribe: vi.fn(),
}));

vi.mock('../../../ui/generated/bindings.js', () => ({
  channels: { followViewport: core.followViewport },
  commands: {
    commitViewportColor: core.commitViewportColor,
    commitViewportGeometry: core.commitViewportGeometry,
    commitViewportRotation: core.commitViewportRotation,
    commitViewportTransforms: core.commitViewportTransforms,
    createViewportElement: core.createViewportElement,
    createViewportElements: core.createViewportElements,
    deleteViewportElements: core.deleteViewportElements,
    placeViewport: core.placeViewport,
    readViewportDocument: core.readViewportDocument,
    reorderViewportElements: core.reorderViewportElements,
    setViewportColor: core.setViewportColor,
    setViewportDraftRectangle: core.setViewportDraftRectangle,
    setViewportGeometry: core.setViewportGeometry,
    setViewportGuides: core.setViewportGuides,
    setViewportMarquee: core.setViewportMarquee,
    setViewportRotation: core.setViewportRotation,
    setViewportSelection: core.setViewportSelection,
    setViewportTransforms: core.setViewportTransforms,
    setViewportView: core.setViewportView,
  },
}));
vi.mock('@mannie/plugin-sdk/ipc', async (original) => ({
  ...(await original<typeof Ipc>()),
  batchChannel: (onItems: Deliver) => {
    core.deliver.push(onItems);
    return {};
  },
  unsubscribe: core.unsubscribe,
}));

const rect = {
  height: 60,
  width: 120,
  x: 10,
  y: 20,
};
const shown = {
  bounds: rect,
  clip: rect,
  scaleFactor: 1.25,
  visible: true,
};
const ok = { data: null, status: 'ok' };

function snapshot(fill = '#ff0000', revision = 1, rotation = 0): DocumentSnapshot {
  return {
    elements: [
      {
        fill,
        height: 160,
        id: 'rectangle',
        rotation,
        width: 240,
        x: 64,
        y: 64,
      },
    ],
    revision,
  };
}

function readResult(fill = '#ff0000', revision = 1) {
  return { data: snapshot(fill, revision), status: 'ok' };
}

function storeFailure(confirmed: DocumentSnapshot | null) {
  return { error: { code: 'storage_failed', confirmed, origin: 'plugin' }, status: 'error' };
}

function ready(lease: string, channel = 0): void {
  core.deliver[channel]?.([{ item: { kind: 'ready', lease }, kind: 'item' }]);
}

async function selectedViewport(): Promise<ProjectViewport> {
  const session = new ProjectViewport('drawing');
  session.place(shown);
  await session.open();
  ready('current');
  await vi.waitFor(() => expect(session.canSelect).toBe(true));
  session.select({ kind: 'select' });
  await vi.waitFor(() => expect(session.canEditGeometry).toBe(true));
  return session;
}

beforeEach(() => {
  core.deliver.length = 0;
  projectHistory.clearAll();
  projectViews.clearAll();
  vi.resetAllMocks();
  core.followViewport.mockResolvedValue({ data: 2, status: 'ok' });
  core.setViewportColor.mockResolvedValue(ok);
  core.setViewportDraftRectangle.mockResolvedValue(ok);
  core.setViewportGeometry.mockResolvedValue(ok);
  core.setViewportGuides.mockResolvedValue(ok);
  core.setViewportMarquee.mockResolvedValue(ok);
  core.setViewportRotation.mockResolvedValue(ok);
  core.setViewportSelection.mockResolvedValue(ok);
  core.setViewportTransforms.mockResolvedValue(ok);
  core.setViewportView.mockResolvedValue(ok);
  core.placeViewport.mockResolvedValue(ok);
  core.readViewportDocument.mockResolvedValue(readResult());
  let elements: DocumentElement[] = [...snapshot().elements];
  let createdCount = 0;
  core.commitViewportColor.mockImplementation((input: CommitViewportColor) => {
    elements = elements.map((el) => (el.id === input.elementId ? { ...el, fill: input.fill } : el));
    return Promise.resolve({ data: { elements: [...elements], revision: input.revision + 1 }, status: 'ok' });
  });
  core.commitViewportGeometry.mockImplementation((input: ViewportGeometry) => {
    const { height, width, x, y } = input;
    elements = elements.map((el) => (el.id === input.elementId ? { ...el, height, width, x, y } : el));
    return Promise.resolve({ data: { elements: [...elements], revision: input.revision + 1 }, status: 'ok' });
  });
  core.commitViewportRotation.mockImplementation((input: ViewportRotation) => {
    elements = elements.map((el) => (el.id === input.elementId ? { ...el, rotation: input.rotation } : el));
    return Promise.resolve({ data: { elements: [...elements], revision: input.revision + 1 }, status: 'ok' });
  });
  core.commitViewportTransforms.mockImplementation((input: CommitViewportTransforms) => {
    const byId = new Map(input.transforms.map((item) => [item.elementId, item]));
    elements = elements.map((el) => {
      const next = byId.get(el.id);
      return next
        ? { ...el, height: next.height, rotation: next.rotation, width: next.width, x: next.x, y: next.y }
        : el;
    });
    return Promise.resolve({ data: { elements: [...elements], revision: input.revision + 1 }, status: 'ok' });
  });
  core.createViewportElement.mockImplementation((input: CreateViewportElement) => {
    createdCount += 1;
    const elementId = input.elementId ?? `created-${String(createdCount)}`;
    const next: DocumentElement = {
      fill: input.fill,
      height: input.height,
      id: elementId,
      rotation: input.rotation,
      width: input.width,
      x: input.x,
      y: input.y,
    };
    const index = input.stackingPosition === null ? elements.length : Math.min(input.stackingPosition, elements.length);
    elements = [...elements.slice(0, index), next, ...elements.slice(index)];
    return Promise.resolve({
      data: { document: { elements: [...elements], revision: input.revision + 1 }, elementId },
      status: 'ok',
    });
  });
  core.createViewportElements.mockImplementation((input: CreateViewportElements) => {
    const indexed: { element: DocumentElement; index: number }[] = [];
    const appended: DocumentElement[] = [];
    const elementIds: string[] = [];
    for (const entry of input.elements) {
      createdCount += 1;
      const elementId = entry.elementId ?? `created-${String(createdCount)}`;
      const next: DocumentElement = {
        fill: entry.fill,
        height: entry.height,
        id: elementId,
        rotation: entry.rotation,
        width: entry.width,
        x: entry.x,
        y: entry.y,
      };
      elementIds.push(elementId);
      if (entry.stackingPosition === null) {
        appended.push(next);
      } else {
        indexed.push({ element: next, index: entry.stackingPosition });
      }
    }
    indexed.sort((left, right) => left.index - right.index);
    const nextList = [...elements];
    for (const item of indexed) {
      nextList.splice(Math.min(item.index, nextList.length), 0, item.element);
    }
    nextList.push(...appended);
    elements = nextList;
    return Promise.resolve({
      data: { document: { elements: [...elements], revision: input.revision + 1 }, elementIds },
      status: 'ok',
    });
  });
  core.deleteViewportElements.mockImplementation((input: DeleteViewportElements) => {
    const targets = new Set(input.elementIds);
    elements = elements.filter((el) => !targets.has(el.id));
    return Promise.resolve({ data: { elements: [...elements], revision: input.revision + 1 }, status: 'ok' });
  });
  core.reorderViewportElements.mockImplementation((input: ReorderViewportElements) => {
    const byId = new Map(elements.map((el) => [el.id, el]));
    elements = input.order.map((id) => byId.get(id)).filter((el): el is DocumentElement => el !== undefined);
    return Promise.resolve({ data: { elements: [...elements], revision: input.revision + 1 }, status: 'ok' });
  });
});

describe('the selected rectangle geometry fields', () => {
  it('coalesces valid previews, restores confirmed geometry for invalid text and keeps its error editable', async () => {
    const session = await selectedViewport();
    const pending = Promise.withResolvers<typeof ok>();
    core.setViewportGeometry.mockReturnValueOnce(pending.promise);
    session.changeGeometry('width', '10');
    session.changeGeometry('width', '100');
    session.changeGeometry('width', '100.5');
    expect(session.geometryText('width')).toBe('100.5');
    expect(core.setViewportGeometry).toHaveBeenCalledTimes(1);
    pending.resolve(ok);
    await vi.waitFor(() => expect(core.setViewportGeometry).toHaveBeenCalledTimes(2));
    expect(core.setViewportGeometry).toHaveBeenLastCalledWith({
      projectId: 'drawing',
      lease: 'current',
      elementId: 'rectangle',
      revision: 1,
      x: 64,
      y: 64,
      width: 100.5,
      height: 160,
    });
    session.changeGeometry('width', '-');
    await vi.waitFor(() =>
      expect(core.setViewportGeometry).toHaveBeenLastCalledWith(expect.objectContaining({ width: 240 })),
    );
    expect(session.geometryInvalid('width')).toBe(false);
    session.commitGeometry('width');
    expect(session.geometryInvalid('width')).toBe(true);
    session.place({ ...shown, bounds: { ...rect, height: 50 } });
    expect(session.geometryText('width')).toBe('-');
    expect(session.geometryInvalid('width')).toBe(true);
    session.changeGeometry('width', '1');
    expect(session.geometryInvalid('width')).toBe(false);
    session.cancelGeometry('width');
    expect(session.geometryText('width')).toBe('240');
    expect(session.confirmed).toEqual(snapshot());
    expect(session.selectedId).toBe('rectangle');
    expect(core.commitViewportGeometry).not.toHaveBeenCalled();
  });

  it('keeps fast field and color commits ordered against each successive snapshot', async () => {
    const session = await selectedViewport();
    const pending = Promise.withResolvers<typeof ok>();
    core.setViewportGeometry.mockReturnValueOnce(pending.promise);
    session.changeGeometry('x', '-22.5');
    session.commitGeometry('x');
    session.commitGeometry('x');
    session.commitFillColor('#80ff00');
    session.changeGeometry('y', '80');
    session.commitGeometry('y');
    pending.resolve(ok);
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(4));
    expect(core.commitViewportGeometry).toHaveBeenCalledTimes(2);
    expect(core.commitViewportGeometry).toHaveBeenNthCalledWith(
      1,
      expect.objectContaining({ x: -22.5, y: 64, revision: 1 }),
    );
    expect(core.commitViewportColor).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ fill: '#80ff00', revision: 2 }),
    );
    expect(core.commitViewportGeometry).toHaveBeenNthCalledWith(
      2,
      expect.objectContaining({ x: -22.5, y: 80, revision: 3 }),
    );
    session.changeGeometry('y', '+80');
    session.commitGeometry('y');
    expect(core.commitViewportGeometry).toHaveBeenCalledTimes(2);
    expect(session.geometryText('x')).toBe(formatGeometryValue(-22.5));
    expect(session.geometryText('y')).toBe('80');
    expect(session.confirmed?.elements[0]?.fill).toBe('#80ff00');
  });

  it('hits the acknowledged preview, and a hide cancels the draft before a late blur can save it', async () => {
    const session = await selectedViewport();
    const pending = Promise.withResolvers<typeof ok>();
    core.setViewportGeometry.mockReturnValueOnce(pending.promise);
    session.changeGeometry('y', '10');
    session.changeGeometry('y', '0');
    pending.resolve(ok);
    await vi.waitFor(() => expect(core.setViewportGeometry).toHaveBeenCalledTimes(2));
    session.select({ kind: 'point', bounds: rect, client: { x: 90, y: 30 } });
    expect(core.setViewportSelection).toHaveBeenCalledTimes(1);
    session.place({ ...shown, visible: false });
    session.commitGeometry('y');
    expect(session.geometryText('y')).toBe('64');
    expect(core.commitViewportGeometry).not.toHaveBeenCalled();
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenCalledWith(
        expect.objectContaining({ placement: { ...shown, visible: false } }),
      ),
    );
    session.place(shown);
    await vi.waitFor(() => expect(session.canEditGeometry).toBe(true));
    session.select({ kind: 'point', bounds: rect, client: { x: 90, y: 30 } });
    await vi.waitFor(() => expect(session.selectedId).toBeNull());
    expect(session.geometryText('x')).toBe('');
  });

  it('rolls back a refused geometry commit and retries only the original revision and rectangle', async () => {
    const session = await selectedViewport();
    core.commitViewportGeometry.mockResolvedValueOnce(storeFailure(snapshot()));
    session.changeGeometry('height', '12.5');
    session.commitGeometry('height');
    await vi.waitFor(() => expect(session.documentError).not.toBeNull());
    expect(session.geometryText('height')).toBe('160');
    expect(session.canEditGeometry).toBe(false);
    session.retryDocument();
    await vi.waitFor(() => expect(session.geometryText('height')).toBe(formatGeometryValue(12.5)));
    expect(session.confirmed?.revision).toBe(2);
    expect(core.commitViewportGeometry).toHaveBeenCalledTimes(2);

    const expired = Promise.withResolvers<typeof ok>();
    core.setViewportGeometry.mockReturnValueOnce(expired.promise);
    session.changeGeometry('x', '4');
    session.dispose();
    const next = new ProjectViewport('other');
    next.place(shown);
    await next.open();
    ready('replacement', 1);
    await vi.waitFor(() => expect(next.canSelect).toBe(true));
    expired.resolve(ok);
    expect(next.selectedId).toBeNull();
    expect(next.confirmed).toEqual(snapshot());
    expect(core.commitViewportGeometry).toHaveBeenCalledTimes(2);
  });
});

describe('moving the rectangle by pointer drag and arrow keys', () => {
  const fullCanvas = {
    height: 320,
    width: 400,
    x: 10,
    y: 20,
  };
  const fullShown = {
    bounds: fullCanvas,
    clip: fullCanvas,
    scaleFactor: 1,
    visible: true,
  };

  async function readyFullViewport(): Promise<ProjectViewport> {
    const session = new ProjectViewport('move');
    session.place(fullShown);
    await session.open();
    ready('current');
    await vi.waitFor(() => expect(session.canSelect).toBe(true));
    return session;
  }

  it('ignores 2 CSS pixel drags, selects on drag start, coalesces previews and commits once on release', async () => {
    const session = await readyFullViewport();

    // Pressing and releasing on empty background without dragging starts neither a move nor a marquee.
    expect(session.beginDrag({ bounds: fullCanvas, client: { x: 15, y: 25 }, pointerId: 1 })).toBe(true);
    session.endDrag(1, { x: 15, y: 25 });
    expect(session.dragging).toBe(false);
    expect(session.marqueeing).toBe(false);
    expect(core.setViewportMarquee).not.toHaveBeenCalled();

    // Pressing inside the unselected rectangle selects it; moving 2 CSS pixels moves nothing.
    expect(session.beginDrag({ bounds: fullCanvas, client: { x: 100, y: 100 }, pointerId: 1 })).toBe(true);
    session.moveDrag(1, { x: 102, y: 100 });
    session.moveDrag(1, { x: 102, y: 102 });
    session.endDrag(1, { x: 102, y: 102 });
    await vi.waitFor(() => expect(session.selectedId).toBe('rectangle'));
    expect(core.setViewportGeometry).not.toHaveBeenCalled();
    expect(core.commitViewportGeometry).not.toHaveBeenCalled();
    expect(session.consumeSuppressedClick()).toBe(false);

    // Dragging past 3 CSS pixels coalesces pending previews and commits once on release.
    const pending = Promise.withResolvers<typeof ok>();
    core.setViewportGeometry.mockReturnValueOnce(pending.promise);
    expect(session.beginDrag({ bounds: fullCanvas, client: { x: 100, y: 100 }, pointerId: 2 })).toBe(true);
    session.moveDrag(2, { x: 110, y: 105 });
    session.moveDrag(2, { x: 130, y: 115 });
    session.moveDrag(2, { x: 144, y: 124 });
    expect(session.dragging).toBe(true);
    expect(session.geometryText('x')).toBe('108');
    expect(session.geometryText('y')).toBe('88');
    expect(core.setViewportGeometry).toHaveBeenCalledTimes(1);
    pending.resolve(ok);
    await vi.waitFor(() => expect(core.setViewportGeometry).toHaveBeenCalledTimes(2));
    expect(core.setViewportGeometry).toHaveBeenLastCalledWith(expect.objectContaining({ x: 108, y: 88 }));

    // Releasing far outside the viewport commits once and suppresses the trailing click.
    session.endDrag(2, { x: 500, y: 400 });
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(2));
    expect(core.commitViewportGeometry).toHaveBeenCalledExactlyOnceWith({
      projectId: 'move',
      lease: 'current',
      elementId: 'rectangle',
      revision: 1,
      x: 464,
      y: 364,
      width: 240,
      height: 160,
    });
    expect(session.dragging).toBe(false);
    expect(session.selectedId).toBe('rectangle');
    expect(session.consumeSuppressedClick()).toBe(true);
    expect(session.consumeSuppressedClick()).toBe(false);
  });

  it('clamps drags past document bounds and restores the start on Escape, lost capture, overlay, resize and project switch', async () => {
    const session = await readyFullViewport();
    session.select({ kind: 'select' });
    await vi.waitFor(() => expect(session.canEditGeometry).toBe(true));

    // Escape cancels the active drag and restores the confirmed position without writing.
    expect(session.beginDrag({ bounds: fullCanvas, client: { x: 100, y: 100 }, pointerId: 1 })).toBe(true);
    session.moveDrag(1, { x: 140, y: 130 });
    await vi.waitFor(() =>
      expect(core.setViewportGeometry).toHaveBeenLastCalledWith(expect.objectContaining({ x: 104 })),
    );
    expect(session.cancelDrag()).toBe(true);
    await vi.waitFor(() =>
      expect(core.setViewportGeometry).toHaveBeenLastCalledWith(expect.objectContaining({ x: 64, y: 64 })),
    );
    expect(session.geometryText('x')).toBe('64');
    expect(session.selectedId).toBe('rectangle');
    expect(session.consumeSuppressedClick()).toBe(true);
    expect(core.commitViewportGeometry).not.toHaveBeenCalled();

    // Lost pointer capture before release cancels and restores the start.
    expect(session.beginDrag({ bounds: fullCanvas, client: { x: 100, y: 100 }, pointerId: 2 })).toBe(true);
    session.moveDrag(2, { x: 150, y: 100 });
    await vi.waitFor(() =>
      expect(core.setViewportGeometry).toHaveBeenLastCalledWith(expect.objectContaining({ x: 114 })),
    );
    expect(session.cancelDrag(2)).toBe(true);
    session.endDrag(2, { x: 150, y: 100 });
    await vi.waitFor(() =>
      expect(core.setViewportGeometry).toHaveBeenLastCalledWith(expect.objectContaining({ x: 64 })),
    );
    expect(core.commitViewportGeometry).not.toHaveBeenCalled();

    // Covering overlay cancels the drag and restores confirmed geometry.
    expect(session.beginDrag({ bounds: fullCanvas, client: { x: 100, y: 100 }, pointerId: 3 })).toBe(true);
    session.moveDrag(3, { x: 160, y: 100 });
    const hidden = { ...fullShown, visible: false };
    session.place(hidden);
    expect(session.dragActive).toBe(false);
    expect(session.geometryText('x')).toBe('64');
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenCalledWith(expect.objectContaining({ placement: hidden })),
    );
    session.place(fullShown);
    await vi.waitFor(() => expect(session.canEditGeometry).toBe(true));

    // Resizing cancels an active drag.
    expect(session.beginDrag({ bounds: fullCanvas, client: { x: 100, y: 100 }, pointerId: 4 })).toBe(true);
    session.moveDrag(4, { x: 160, y: 100 });
    const resized = { ...fullCanvas, width: 420 };
    session.place({ ...fullShown, bounds: resized, clip: resized });
    await vi.waitFor(() =>
      expect(core.setViewportGeometry).toHaveBeenLastCalledWith(expect.objectContaining({ x: 64 })),
    );
    expect(session.dragActive).toBe(false);
    expect(core.commitViewportGeometry).not.toHaveBeenCalled();

    // Clamping past document bounds keeps both edges inside [-32768, 32768].
    expect(session.beginDrag({ bounds: resized, client: { x: 100, y: 100 }, pointerId: 5 })).toBe(true);
    session.moveDrag(5, { x: 100 + 40_000, y: 100 - 40_000 });
    session.endDrag(5, { x: 100 + 40_000, y: 100 - 40_000 });
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(2));
    expect(core.commitViewportGeometry).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ x: 32_768 - 240, y: -32_768 }),
    );

    // Switching projects mid-drag discards the draft without writing or leaking into the next project.
    const late = Promise.withResolvers<typeof ok>();
    const other = new ProjectViewport('other');
    other.place(fullShown);
    await other.open();
    ready('replacement', 1);
    await vi.waitFor(() => expect(other.canSelect).toBe(true));
    other.select({ kind: 'select' });
    await vi.waitFor(() => expect(other.canEditGeometry).toBe(true));
    core.setViewportGeometry.mockReturnValueOnce(late.promise);
    expect(other.beginDrag({ bounds: fullCanvas, client: { x: 100, y: 100 }, pointerId: 6 })).toBe(true);
    other.moveDrag(6, { x: 140, y: 120 });
    other.dispose();
    const third = new ProjectViewport('third');
    third.place(fullShown);
    await third.open();
    ready('third-lease', 2);
    await vi.waitFor(() => expect(third.canSelect).toBe(true));
    late.resolve(ok);
    expect(third.confirmed).toEqual(snapshot());
    expect(core.commitViewportGeometry).toHaveBeenCalledTimes(1);
  });

  it('coalesces a run of arrow keys into one write and rolls back and retries a failed move commit', async () => {
    vi.useFakeTimers();
    try {
      const session = await readyFullViewport();
      session.select({ kind: 'select' });
      await vi.waitFor(() => expect(session.canEditGeometry).toBe(true));

      // Holding an arrow key previews live without committing until after release + idle delay.
      session.nudgeKeyDown('right', false);
      session.nudgeKeyDown('right', false);
      await vi.advanceTimersByTimeAsync(500);
      expect(core.commitViewportGeometry).not.toHaveBeenCalled();
      session.nudgeKeyUp('right');

      // Continuing the run with Shift+ArrowDown resets the debounce timer.
      await vi.advanceTimersByTimeAsync(200);
      session.nudgeKeyDown('down', true);
      session.nudgeKeyUp('down');
      session.nudgeKeyDown('left', false);
      session.nudgeKeyUp('left');
      expect(session.geometryText('x')).toBe('65');
      expect(session.geometryText('y')).toBe('74');
      expect(core.commitViewportGeometry).not.toHaveBeenCalled();

      await vi.advanceTimersByTimeAsync(350);
      await vi.waitFor(() => expect(session.confirmed?.revision).toBe(2));
      expect(core.commitViewportGeometry).toHaveBeenCalledExactlyOnceWith(
        expect.objectContaining({
          revision: 1,
          x: 65,
          y: 74,
          width: 240,
          height: 160,
        }),
      );

      // A failed move commit restores confirmed coordinates and retries the exact move on Retry.
      core.commitViewportGeometry.mockResolvedValueOnce(storeFailure(session.confirmed));
      session.nudge('up', true);
      session.flushNudge();
      await vi.waitFor(() => expect(session.documentError).not.toBeNull());
      expect(session.geometryText('y')).toBe('74');
      core.readViewportDocument.mockResolvedValueOnce({ data: session.confirmed, status: 'ok' });
      session.retryDocument();
      await vi.waitFor(() => expect(session.confirmed?.revision).toBe(3));
      expect(session.confirmed?.elements[0]).toMatchObject({ x: 65, y: 64 });
      expect(core.commitViewportGeometry).toHaveBeenCalledTimes(3);

      // Switching projects flushes a completed nudge run before releasing the old lease.
      session.nudge('right', true);
      session.dispose();
      await vi.waitFor(() => expect(core.commitViewportGeometry).toHaveBeenCalledTimes(4));
      expect(core.commitViewportGeometry).toHaveBeenLastCalledWith(
        expect.objectContaining({ revision: 3, x: 75, y: 64 }),
      );
      expect(core.unsubscribe).toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('resizing the rectangle with corner and edge handles', () => {
  const fullCanvas = {
    height: 400,
    width: 500,
    x: 10,
    y: 20,
  };
  const fullShown = {
    bounds: fullCanvas,
    clip: fullCanvas,
    scaleFactor: 1,
    visible: true,
  };

  async function selectedFullViewport(): Promise<ProjectViewport> {
    const session = new ProjectViewport('resize');
    session.place(fullShown);
    await session.open();
    ready('current');
    await vi.waitFor(() => expect(session.canSelect).toBe(true));
    session.select({ kind: 'select' });
    await vi.waitFor(() => expect(session.canEditGeometry).toBe(true));
    return session;
  }

  it('tracks hover cursors, ignores 2 CSS pixel handle jitter, coalesces corner previews and commits once', async () => {
    const session = await selectedFullViewport();
    // Seed rectangle is (64, 64, 240, 160), so corners in client coords are (74, 84) and (314, 244).
    const nw = { x: 74, y: 84 };
    const se = { x: 314, y: 244 };
    const eastMid = { x: 314, y: 164 };

    session.hoverCanvas(fullCanvas, nw);
    expect(session.cursor).toBe('nwse-resize');
    session.hoverCanvas(fullCanvas, eastMid);
    expect(session.cursor).toBe('ew-resize');
    session.leaveCanvas();
    expect(session.cursor).toBe('default');

    // Clicking the outer corner of a handle without moving 3 CSS px keeps the selection and writes nothing.
    const outerNw = { x: nw.x - 3, y: nw.y - 3 };
    expect(session.beginDrag({ bounds: fullCanvas, client: outerNw, pointerId: 1 })).toBe(true);
    expect(session.activeHandle).toBe('nw');
    session.moveDrag(1, { x: outerNw.x - 2, y: outerNw.y });
    session.endDrag(1, { x: outerNw.x - 2, y: outerNw.y });
    expect(session.consumeSuppressedClick()).toBe(true);
    expect(session.selectedId).toBe('rectangle');
    expect(core.setViewportGeometry).not.toHaveBeenCalled();
    expect(core.commitViewportGeometry).not.toHaveBeenCalled();

    // Dragging the SE corner coalesces pending previews, updates geometry fields live and commits once.
    const pending = Promise.withResolvers<typeof ok>();
    core.setViewportGeometry.mockReturnValueOnce(pending.promise);
    expect(session.beginDrag({ bounds: fullCanvas, client: se, pointerId: 2 })).toBe(true);
    expect(session.activeHandle).toBe('se');
    session.moveDrag(2, { x: se.x + 10, y: se.y + 5 });
    session.moveDrag(2, { x: se.x + 30, y: se.y + 15 });
    session.moveDrag(2, { x: se.x + 60, y: se.y + 40 });
    expect(session.resizing).toBe(true);
    expect(session.dragging).toBe(false);
    expect(session.geometryText('width')).toBe('300');
    expect(session.geometryText('height')).toBe('200');
    expect(core.setViewportGeometry).toHaveBeenCalledTimes(1);
    pending.resolve(ok);
    await vi.waitFor(() => expect(core.setViewportGeometry).toHaveBeenCalledTimes(2));
    expect(core.setViewportGeometry).toHaveBeenLastCalledWith(
      expect.objectContaining({
        height: 200,
        width: 300,
        x: 64,
        y: 64,
      }),
    );

    session.endDrag(2, { x: se.x + 60, y: se.y + 40 });
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(2));
    expect(core.commitViewportGeometry).toHaveBeenCalledExactlyOnceWith({
      elementId: 'rectangle',
      height: 200,
      lease: 'current',
      projectId: 'resize',
      revision: 1,
      width: 300,
      x: 64,
      y: 64,
    });
    expect(session.activeHandle).toBeNull();
    expect(session.resizing).toBe(false);
    expect(session.selectedId).toBe('rectangle');
  });

  it('supports edge resizing, live Shift and Alt modifier toggles and combined Shift+Alt commits', async () => {
    const session = await selectedFullViewport();
    const eastMid = { x: 314, y: 164 };

    // East edge resizes width alone and leaves Y and height untouched.
    expect(session.beginDrag({ bounds: fullCanvas, client: eastMid, pointerId: 1 })).toBe(true);
    expect(session.activeHandle).toBe('e');
    session.moveDrag(1, { x: eastMid.x + 40, y: eastMid.y + 80 });
    expect(session.geometryText('x')).toBe('64');
    expect(session.geometryText('y')).toBe('64');
    expect(session.geometryText('width')).toBe('280');
    expect(session.geometryText('height')).toBe('160');
    session.endDrag(1, { x: eastMid.x + 40, y: eastMid.y + 80 });
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(2));
    expect(core.commitViewportGeometry).toHaveBeenLastCalledWith(
      expect.objectContaining({
        height: 160,
        revision: 1,
        width: 280,
        x: 64,
        y: 64,
      }),
    );

    // Toggling Shift and Alt mid-drag updates the live preview without moving the pointer.
    const se = { x: 10 + 64 + 280, y: 20 + 64 + 160 };
    expect(session.beginDrag({ bounds: fullCanvas, client: se, pointerId: 2 })).toBe(true);
    session.moveDrag(2, { x: se.x + 70, y: se.y + 10 }, { alt: false, shift: false });
    expect(session.geometryText('width')).toBe('350');
    expect(session.geometryText('height')).toBe('170');

    // Shift keeps 280:160 (7:4) ratio -> width 350, height 200.
    session.updateResizeModifiers({ alt: false, shift: true });
    expect(session.geometryText('x')).toBe('64');
    expect(session.geometryText('y')).toBe('64');
    expect(session.geometryText('width')).toBe('350');
    expect(session.geometryText('height')).toBe('200');

    // Shift + Alt centers around (204, 144) -> width 420, height 240, origin (-6, 24).
    session.updateResizeModifiers({ alt: true, shift: true });
    expect(session.geometryText('x')).toBe('-6');
    expect(session.geometryText('y')).toBe('24');
    expect(session.geometryText('width')).toBe('420');
    expect(session.geometryText('height')).toBe('240');

    session.endDrag(2, { x: se.x + 70, y: se.y + 10 }, { alt: true, shift: true });
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(3));
    expect(core.commitViewportGeometry).toHaveBeenLastCalledWith(
      expect.objectContaining({
        height: 240,
        revision: 2,
        width: 420,
        x: -6,
        y: 24,
      }),
    );
  });

  it('cancels active resizes cleanly and rolls back and retries a refused resize commit', async () => {
    const session = await selectedFullViewport();
    const nw = { x: 74, y: 84 };

    // Escape cancels resize and restores confirmed geometry without writing.
    expect(session.beginDrag({ bounds: fullCanvas, client: nw, pointerId: 1 })).toBe(true);
    session.moveDrag(1, { x: nw.x - 20, y: nw.y - 20 });
    await vi.waitFor(() =>
      expect(core.setViewportGeometry).toHaveBeenLastCalledWith(expect.objectContaining({ width: 260, x: 44 })),
    );
    expect(session.cancelDrag()).toBe(true);
    await vi.waitFor(() =>
      expect(core.setViewportGeometry).toHaveBeenLastCalledWith(expect.objectContaining({ width: 240, x: 64 })),
    );
    expect(session.geometryText('width')).toBe('240');
    expect(session.activeHandle).toBeNull();
    expect(core.commitViewportGeometry).not.toHaveBeenCalled();

    // Lost pointer capture cancels resize and restores confirmed geometry.
    expect(session.beginDrag({ bounds: fullCanvas, client: nw, pointerId: 2 })).toBe(true);
    session.moveDrag(2, { x: nw.x - 16, y: nw.y - 16 });
    expect(session.cancelDrag(2)).toBe(true);
    session.endDrag(2, { x: nw.x - 16, y: nw.y - 16 });
    await vi.waitFor(() =>
      expect(core.setViewportGeometry).toHaveBeenLastCalledWith(expect.objectContaining({ width: 240, x: 64 })),
    );
    expect(core.commitViewportGeometry).not.toHaveBeenCalled();

    // Covering overlay cancels resize cleanly.
    expect(session.beginDrag({ bounds: fullCanvas, client: nw, pointerId: 3 })).toBe(true);
    session.moveDrag(3, { x: nw.x - 16, y: nw.y - 16 });
    const hidden = { ...fullShown, visible: false };
    session.place(hidden);
    expect(session.resizing).toBe(false);
    expect(session.activeHandle).toBeNull();
    expect(session.geometryText('width')).toBe('240');
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenCalledWith(expect.objectContaining({ placement: hidden })),
    );
    session.place(fullShown);
    await vi.waitFor(() => expect(session.canEditGeometry).toBe(true));

    // A failed resize commit rolls back and retries the full rectangle edit on retryDocument().
    core.commitViewportGeometry.mockResolvedValueOnce(storeFailure(session.confirmed));
    expect(session.beginDrag({ bounds: fullCanvas, client: nw, pointerId: 4 })).toBe(true);
    session.moveDrag(4, { x: nw.x - 14, y: nw.y - 10 });
    session.endDrag(4, { x: nw.x - 14, y: nw.y - 10 });
    await vi.waitFor(() => expect(session.documentError).not.toBeNull());
    expect(session.geometryText('x')).toBe('64');
    expect(session.geometryText('width')).toBe('240');

    session.retryDocument();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(2));
    expect(session.confirmed?.elements[0]).toMatchObject({
      height: 170,
      width: 254,
      x: 50,
      y: 54,
    });
    expect(core.commitViewportGeometry).toHaveBeenCalledTimes(2);
  });
});

describe('the Designer viewport', () => {
  it('coalesces pending selection draws and leaves the document revision untouched', async () => {
    const pending = Promise.withResolvers<typeof ok>();
    core.setViewportSelection.mockReturnValueOnce(pending.promise);
    const session = new ProjectViewport('drawing');
    session.place(shown);
    await session.open();
    ready('current');
    await vi.waitFor(() => expect(session.canSelect).toBe(true));

    session.select({ kind: 'select' });
    session.select({ kind: 'clear' });
    session.select({ kind: 'select' });
    session.select({ kind: 'clear' });
    expect(core.setViewportSelection).toHaveBeenCalledExactlyOnceWith({
      projectId: 'drawing',
      lease: 'current',
      elementIds: ['rectangle'],
    });
    expect(session.selectedId).toBeNull();
    pending.resolve(ok);
    await vi.waitFor(() => expect(core.setViewportSelection).toHaveBeenCalledTimes(2));
    expect(core.setViewportSelection).toHaveBeenLastCalledWith({
      projectId: 'drawing',
      lease: 'current',
      elementIds: [],
    });
    expect(session.selectedId).toBeNull();
    expect(session.confirmed).toEqual(snapshot());
    expect(core.commitViewportColor).not.toHaveBeenCalled();
  });

  it('keeps selection across resize, fill changes, and a covered canvas that refuses input', async () => {
    const session = new ProjectViewport('drawing');
    session.place(shown);
    await session.open();
    ready('current');
    await vi.waitFor(() => expect(session.canSelect).toBe(true));
    session.select({ kind: 'select' });
    await vi.waitFor(() => expect(session.selectedId).toBe('rectangle'));

    session.place({ ...shown, visible: false });
    expect(session.canSelect).toBe(false);
    session.select({ kind: 'clear' });
    session.place({ ...shown, bounds: { ...rect, width: 260 } });
    await vi.waitFor(() => expect(session.canSelect).toBe(true));
    session.commitFillColor('#00ff00');
    await vi.waitFor(() => expect(session.confirmed?.elements[0]?.fill).toBe('#00ff00'));
    expect(core.setViewportSelection).toHaveBeenCalledTimes(1);
    expect(session.selectedId).toBe('rectangle');
  });

  it('uses pointer input only at the acknowledged placement while keeping the keyboard available during resize', async () => {
    const pending = Promise.withResolvers<typeof ok>();
    const latest = Promise.withResolvers<typeof ok>();
    const session = new ProjectViewport('drawing');
    const bounds = { ...rect, height: 160 };
    const initial = { ...shown, bounds, clip: bounds };
    session.place(initial);
    await session.open();
    ready('current');
    await vi.waitFor(() => expect(session.canSelect).toBe(true));
    session.select({ kind: 'select' });
    await vi.waitFor(() => expect(session.selectedId).toBe('rectangle'));

    const moved = { ...bounds, x: rect.x + 5 };
    const resized = { ...moved, width: moved.width + 10 };
    const client = { x: 30, y: 30 };
    // The DOM moved before its observer has measured the new bounds.
    session.select({ kind: 'point', client, bounds: moved });
    expect(core.setViewportSelection).toHaveBeenCalledTimes(1);

    core.placeViewport.mockReturnValueOnce(pending.promise).mockReturnValueOnce(latest.promise);
    session.place({ ...initial, bounds: moved, clip: moved });
    session.select({ kind: 'point', client, bounds: moved });
    session.place({ ...initial, bounds: resized, clip: resized });
    pending.resolve(ok);
    await vi.waitFor(() => expect(core.placeViewport).toHaveBeenCalledTimes(3));
    session.select({ kind: 'point', client, bounds: resized });
    expect(session.canSelect).toBe(true);
    session.select({ kind: 'clear' });
    // This pointer hit would restore the rectangle if the stale acknowledgement enabled pointing.
    session.select({ kind: 'point', client: { x: 85, y: 90 }, bounds: resized });
    latest.resolve(ok);
    await vi.waitFor(() => expect(session.selectedId).toBeNull());
    expect(core.setViewportSelection).toHaveBeenCalledTimes(2);
    session.select({ kind: 'select' });
    await vi.waitFor(() => expect(session.selectedId).toBe('rectangle'));
    session.select({ kind: 'point', client, bounds: resized });
    await vi.waitFor(() => expect(session.selectedId).toBeNull());
  });

  it('disables selection on a drawing failure, reopens clear and ignores a late draw from the closed lease', async () => {
    const session = new ProjectViewport('drawing');
    session.place(shown);
    await session.open();
    ready('first');
    await vi.waitFor(() => expect(session.canSelect).toBe(true));
    core.setViewportSelection.mockResolvedValueOnce({
      status: 'error',
      error: { origin: 'plugin', code: 'render_failed' },
    });
    session.select({ kind: 'select' });
    await vi.waitFor(() => expect(session.failure?.retry).toBe(true));
    expect(session.selectedId).toBeNull();
    expect(session.canSelect).toBe(false);

    await session.open();
    ready('second', 1);
    await vi.waitFor(() => expect(session.canSelect).toBe(true));
    const pending = Promise.withResolvers<typeof ok>();
    core.setViewportSelection.mockReturnValueOnce(pending.promise);
    session.select({ kind: 'select' });
    session.close();
    pending.resolve(ok);
    await pending.promise;
    expect(session.selectedId).toBeNull();
    expect(session.canSelect).toBe(false);
  });

  it('restores the project color before showing the native scene and keeps projects separate', async () => {
    core.readViewportDocument.mockResolvedValueOnce(readResult('#123456'));
    const session = new ProjectViewport('color');
    session.place(shown);
    await session.open();
    ready('first');

    await vi.waitFor(() => expect(session.loading).toBe(false));
    expect(session.confirmed?.elements[0]?.fill).toBe('#123456');
    expect(session.fillText()).toBe('');
    session.select({ kind: 'select' });
    await vi.waitFor(() => expect(session.selectedId).toBe('rectangle'));
    expect(session.fillText()).toBe('#123456');
    expect(core.setViewportColor).not.toHaveBeenCalled();
    expect(core.commitViewportColor).not.toHaveBeenCalled();
    expect(core.placeViewport).toHaveBeenCalledWith({ lease: 'first', placement: shown, projectId: 'color' });
    expect(core.readViewportDocument.mock.invocationCallOrder[0]).toBeLessThan(
      core.placeViewport.mock.invocationCallOrder[0],
    );
  });

  it('sends the latest fill during live preview, prioritizes a queued hide and releases on close', async () => {
    const paused = Promise.withResolvers<typeof ok>();
    core.setViewportColor.mockReturnValueOnce(paused.promise);
    const session = new ProjectViewport('drag');
    await session.open();
    session.place(shown);
    ready('dragging');
    await vi.waitFor(() => expect(session.canSelect).toBe(true));
    session.select({ kind: 'select' });
    await vi.waitFor(() => expect(session.canEditGeometry).toBe(true));
    session.previewFillColor('#ffff00');
    session.previewFillColor('#00ff00');
    session.previewFillColor('#0000ff');
    paused.resolve(ok);

    await vi.waitFor(() => expect(core.setViewportColor).toHaveBeenCalledTimes(2));
    expect(core.setViewportColor).toHaveBeenNthCalledWith(2, {
      elementId: 'rectangle',
      fill: '#0000ff',
      lease: 'dragging',
      projectId: 'drag',
    });
    expect(core.commitViewportColor).not.toHaveBeenCalled();
    session.commitFillColor('#0000ff');
    await vi.waitFor(() => expect(session.confirmed?.elements[0]?.fill).toBe('#0000ff'));
    expect(core.commitViewportColor).toHaveBeenCalledTimes(1);
    session.previewFillColor('#80ff00');
    session.place({ ...shown, visible: false });
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenLastCalledWith(
        expect.objectContaining({ placement: { ...shown, visible: false } }),
      ),
    );
    expect(session.fillColor()).toBe('#0000ff');
    expect(core.commitViewportColor).toHaveBeenCalledTimes(1);
    session.close();
    expect(core.unsubscribe).toHaveBeenCalledWith(2);
  });

  it('validates hex text previews and refuses invalid hex without saving', async () => {
    const session = await selectedViewport();
    expect(session.fillText()).toBe('#ff0000');

    // Typing a 3-digit shorthand previews live as canonical #00ff00.
    session.changeFillText('#0f0');
    await vi.waitFor(() =>
      expect(core.setViewportColor).toHaveBeenLastCalledWith(
        expect.objectContaining({ elementId: 'rectangle', fill: '#00ff00' }),
      ),
    );
    expect(session.fillInvalid()).toBe(false);
    expect(core.commitViewportColor).not.toHaveBeenCalled();

    // Typing invalid text restores confirmed pixels, and committing flags the field invalid without writing.
    session.changeFillText('nope');
    await vi.waitFor(() =>
      expect(core.setViewportColor).toHaveBeenLastCalledWith(
        expect.objectContaining({ elementId: 'rectangle', fill: '#ff0000' }),
      ),
    );
    expect(session.fillInvalid()).toBe(false);
    session.commitFillText();
    expect(session.fillInvalid()).toBe(true);
    expect(session.fillText()).toBe('nope');
    expect(core.commitViewportColor).not.toHaveBeenCalled();

    // Escape restores the confirmed text and clears the error.
    session.cancelFillText();
    expect(session.fillInvalid()).toBe(false);
    expect(session.fillText()).toBe('#ff0000');

    // Valid uppercase hex commits normalized lowercase.
    session.changeFillText(' #12AB34 ');
    session.commitFillText();
    await vi.waitFor(() => expect(session.confirmed?.elements[0]?.fill).toBe('#12ab34'));
    expect(session.fillText()).toBe('#12ab34');
  });

  it('releases a late opening before a new project opens and skips views already unmounted', async () => {
    const pending = Promise.withResolvers<{ data: number; status: string }>();
    const released = Promise.withResolvers<undefined>();
    core.followViewport.mockReturnValueOnce(pending.promise);
    core.unsubscribe.mockReturnValueOnce(released.promise);
    const old = new ProjectViewport('old');
    const opening = old.open();
    await vi.waitFor(() => expect(core.followViewport).toHaveBeenCalledTimes(1));
    old.close();
    const skipped = new ProjectViewport('between');
    void skipped.open();
    skipped.close();
    const current = new ProjectViewport('new');
    const nextOpening = current.open();
    ready('expired');
    pending.resolve({ data: 7, status: 'ok' });
    await vi.waitFor(() => expect(core.unsubscribe).toHaveBeenCalledWith(7));
    expect(core.followViewport).toHaveBeenCalledTimes(1);
    released.resolve(undefined);
    await Promise.all([opening, nextOpening]);
    expect(core.followViewport).toHaveBeenCalledTimes(2);
    expect(core.followViewport).toHaveBeenLastCalledWith({ projectId: 'new' }, expect.anything());
    ready('current', 1);
    await vi.waitFor(() => expect(current.loading).toBe(false));
    expect(core.readViewportDocument).toHaveBeenCalledExactlyOnceWith({ lease: 'current', projectId: 'new' });
  });

  it('restores the confirmed color on a failed save and retries it once against the same revision', async () => {
    core.readViewportDocument.mockResolvedValue(readResult('#77ff00', 4));
    core.commitViewportColor.mockResolvedValueOnce(storeFailure(snapshot('#77ff00', 4)));
    const session = new ProjectViewport('retry-save');
    session.place(shown);
    await session.open();
    ready('surface');
    await vi.waitFor(() => expect(session.canSelect).toBe(true));
    session.select({ kind: 'select' });
    await vi.waitFor(() => expect(session.canEditGeometry).toBe(true));
    session.previewFillColor('#0000ff');
    session.commitFillColor('#0000ff');
    await vi.waitFor(() => expect(session.documentError).not.toBeNull());
    expect(session.fillColor()).toBe('#77ff00');
    expect(session.canEdit).toBe(false);
    expect(core.unsubscribe).not.toHaveBeenCalled();
    session.retryDocument();
    await vi.waitFor(() => expect(session.confirmed).toEqual(snapshot('#0000ff', 5)));
    expect(core.readViewportDocument).toHaveBeenCalledTimes(2);
    expect(core.commitViewportColor).toHaveBeenCalledTimes(2);
    expect(session.documentError).toBeNull();
  });

  it('keeps the cached drawing on a failed read and retries without writing', async () => {
    core.readViewportDocument.mockResolvedValueOnce(storeFailure(snapshot('#88ff00', 8)));
    core.readViewportDocument.mockResolvedValueOnce(readResult('#55ff00', 9));
    const session = new ProjectViewport('retry-read');
    await session.open();
    ready('surface');
    await vi.waitFor(() => expect(session.documentError).not.toBeNull());
    expect(session.confirmed?.elements[0]?.fill).toBe('#88ff00');
    session.retryDocument();
    await vi.waitFor(() => expect(session.canEdit).toBe(true));
    expect(session.confirmed?.elements[0]?.fill).toBe('#55ff00');
    expect(core.commitViewportColor).not.toHaveBeenCalled();
  });

  it('offers viewport recovery if graphics fail while a document retry is available', async () => {
    core.readViewportDocument.mockResolvedValueOnce(storeFailure(null));
    const session = new ProjectViewport('unopened');
    await session.open();
    ready('surface');
    await vi.waitFor(() => expect(session.documentError).not.toBeNull());
    expect(session.confirmed).toBeNull();
    core.deliver[0]?.([{ item: { error: { code: 'render_failed' }, kind: 'failed' }, kind: 'item' }]);
    expect(session.documentError).toBeNull();
    expect(session.failure?.retry).toBe(true);
    expect(core.commitViewportColor).not.toHaveBeenCalled();
  });

  it('keeps rapid color commits ordered and discards a failed edit if the document changed before retry', async () => {
    const first = Promise.withResolvers<ReturnType<typeof readResult>>();
    core.commitViewportColor.mockReturnValueOnce(first.promise);
    core.commitViewportColor.mockResolvedValueOnce(storeFailure(snapshot('#010101', 2)));
    const session = new ProjectViewport('keyboard');
    session.place(shown);
    await session.open();
    ready('surface');
    await vi.waitFor(() => expect(session.canSelect).toBe(true));
    session.select({ kind: 'select' });
    await vi.waitFor(() => expect(session.canEditGeometry).toBe(true));
    session.commitFillColor('#010101');
    session.commitFillColor('#020202');
    first.resolve(readResult('#010101', 2));
    await vi.waitFor(() => expect(session.documentError).not.toBeNull());
    expect(core.commitViewportColor).toHaveBeenNthCalledWith(
      1,
      expect.objectContaining({ fill: '#010101', revision: 1 }),
    );
    expect(core.commitViewportColor).toHaveBeenNthCalledWith(
      2,
      expect.objectContaining({ fill: '#020202', revision: 2 }),
    );
    core.readViewportDocument.mockResolvedValueOnce(readResult('#00aaff', 3));
    session.retryDocument();
    await vi.waitFor(() => expect(session.canEdit).toBe(true));
    expect(session.confirmed?.elements[0]?.fill).toBe('#00aaff');
    expect(core.commitViewportColor).toHaveBeenCalledTimes(2);
  });

  it('finishes a committed fill edit before switching projects even when its preview is still in flight', async () => {
    const preview = Promise.withResolvers<typeof ok>();
    core.setViewportColor.mockReturnValueOnce(preview.promise);
    const first = new ProjectViewport('first');
    first.place(shown);
    await first.open();
    ready('old');
    await vi.waitFor(() => expect(first.canSelect).toBe(true));
    first.select({ kind: 'select' });
    await vi.waitFor(() => expect(first.canEditGeometry).toBe(true));
    first.previewFillColor('#ffbf00');
    first.commitFillColor('#ffbf00');
    first.dispose();
    const next = new ProjectViewport('second');
    const opening = next.open();
    expect(core.unsubscribe).not.toHaveBeenCalled();
    preview.resolve(ok);
    await opening;
    expect(core.commitViewportColor).toHaveBeenCalledExactlyOnceWith({
      projectId: 'first',
      elementId: 'rectangle',
      lease: 'old',
      revision: 1,
      fill: '#ffbf00',
    });
    expect(core.commitViewportColor.mock.invocationCallOrder[0]).toBeLessThan(
      core.unsubscribe.mock.invocationCallOrder[0],
    );
    expect(core.followViewport).toHaveBeenLastCalledWith({ projectId: 'second' }, expect.anything());
  });

  it('retries a render failure on a new lease and ignores late events on the previous channel', async () => {
    const session = new ProjectViewport('retry');
    await session.open();
    ready('failed');
    core.deliver[0]?.([{ item: { error: { code: 'render_failed' }, kind: 'failed' }, kind: 'item' }]);
    expect(session.failure?.retry).toBe(true);
    await session.open();
    ready('obsolete');
    ready('new', 1);
    await vi.waitFor(() => expect(session.loading).toBe(false));
    expect(session.failure).toBeNull();
    expect(core.readViewportDocument).toHaveBeenCalledTimes(2);
    expect(core.readViewportDocument).toHaveBeenLastCalledWith({ lease: 'new', projectId: 'retry' });
  });

  it('shows unsupported platforms without retrying an unavailable backend', async () => {
    core.followViewport.mockResolvedValue({
      error: { code: 'unsupported_platform', origin: 'plugin' },
      status: 'error',
    });
    const session = new ProjectViewport('linux');
    await session.open();
    expect(session.failure?.retry).toBe(false);
    expect(session.loading).toBe(false);
    expect(core.placeViewport).not.toHaveBeenCalled();
  });

  it('reports a host failure on retry and can open successfully afterward', async () => {
    const session = new ProjectViewport('recover');
    core.followViewport.mockRejectedValueOnce(new Error('disconnected'));
    await session.open();
    expect(session.failure?.retry).toBe(true);

    core.followViewport.mockResolvedValueOnce({
      error: { code: 'host_service_failed', origin: 'host' },
      status: 'error',
    });
    await session.open();
    expect(session.loading).toBe(false);
    expect(session.failure?.retry).toBe(true);

    await session.open();
    ready('recovered', 2);
    await vi.waitFor(() => expect(session.loading).toBe(false));
    expect(session.failure).toBeNull();
  });
});

describe('undo and redo history', () => {
  it('undoes and redoes ten mixed geometry and fill edits in exact order and clears redo after a new edit', async () => {
    const session = await selectedViewport();
    expect(session.canUndo).toBe(false);
    expect(session.canRedo).toBe(false);

    interface RecordedState {
      fill: string;
      height: number;
      width: number;
      x: number;
      y: number;
    }

    const states: RecordedState[] = [
      {
        fill: '#ff0000',
        height: 160,
        width: 240,
        x: 64,
        y: 64,
      },
    ];
    const capture = (): RecordedState => {
      const el = session.confirmed?.elements[0];
      const geometry = el ? geometryOf(el) : null;
      if (!el || !geometry) {
        throw new Error('missing element');
      }
      return { ...geometry, fill: el.fill };
    };

    const waitForRev = async (rev: number) => {
      await vi.waitFor(() => expect(session.confirmed?.revision).toBe(rev));
      states.push(capture());
    };

    // 1. Fill commit
    session.commitFillColor('#ff8000');
    await waitForRev(2);

    // 2. Geometry field X
    session.changeGeometry('x', '80');
    session.commitGeometry('x');
    await waitForRev(3);

    // 3. Drag move (single entry)
    const wideRect = {
      height: 400,
      width: 600,
      x: 0,
      y: 0,
    };
    session.place({
      bounds: wideRect,
      clip: wideRect,
      scaleFactor: 1,
      visible: true,
    });
    await vi.waitFor(() =>
      expect(session.beginDrag({ bounds: wideRect, client: { x: 100, y: 100 }, pointerId: 1 })).toBe(true),
    );
    session.moveDrag(1, { x: 120, y: 115 });
    session.endDrag(1, { x: 120, y: 115 });
    await waitForRev(4);

    // 4. Fill commit
    session.commitFillColor('#00ff00');
    await waitForRev(5);

    // 5. Corner resize SE (single entry)
    const beforeResize = capture();
    const se = { x: beforeResize.x + beforeResize.width, y: beforeResize.y + beforeResize.height };
    session.beginDrag({ bounds: wideRect, client: se, pointerId: 2 });
    session.moveDrag(2, { x: se.x + 20, y: se.y + 10 });
    session.endDrag(2, { x: se.x + 20, y: se.y + 10 });
    await waitForRev(6);

    // 6. Arrow-key nudge run coalesced into one entry
    session.nudgeKeyDown('right', false);
    session.nudgeKeyDown('right', true);
    session.flushNudge();
    await waitForRev(7);

    // 7. Geometry field Y
    session.changeGeometry('y', '95');
    session.commitGeometry('y');
    await waitForRev(8);

    // 8. Geometry field width
    session.changeGeometry('width', '210');
    session.commitGeometry('width');
    await waitForRev(9);

    // 9. Fill commit
    session.commitFillColor('#0000ff');
    await waitForRev(10);

    // 10. Geometry field height
    session.changeGeometry('height', '145');
    session.commitGeometry('height');
    await waitForRev(11);

    expect(states).toHaveLength(11);

    // Undo all 10 edits one by one and verify each matches its exact recorded snapshot.
    for (let index = 9; index >= 0; index -= 1) {
      expect(session.canUndo).toBe(true);
      const beforeRev = session.confirmed?.revision ?? 0;
      session.undo();
      await vi.waitFor(() => expect(session.confirmed?.revision).toBe(beforeRev + 1));
      expect(capture()).toEqual(states[index]);
      expect(session.fillColor()).toBe(states[index].fill);
    }
    expect(session.canUndo).toBe(false);
    expect(session.canRedo).toBe(true);

    // Redo all 10 edits one by one and verify each matches.
    for (let index = 1; index <= 10; index += 1) {
      expect(session.canRedo).toBe(true);
      const beforeRev = session.confirmed?.revision ?? 0;
      session.redo();
      await vi.waitFor(() => expect(session.confirmed?.revision).toBe(beforeRev + 1));
      expect(capture()).toEqual(states[index]);
      expect(session.fillColor()).toBe(states[index].fill);
    }
    expect(session.canRedo).toBe(false);

    // Undo twice, then make a new edit: redo stack clears.
    const revBeforeBranch = session.confirmed?.revision ?? 0;
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeBranch + 1));
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeBranch + 2));
    expect(session.canRedo).toBe(true);
    session.commitFillColor('#ff00ff');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeBranch + 3));
    expect(session.canRedo).toBe(false);
    expect(session.fillColor()).toBe('#ff00ff');
  });

  it('keeps history separate per project across switches and adds no entry on cancelled or failed commands', async () => {
    const first = new ProjectViewport('project-a');
    await first.open();
    ready('lease-a', 0);
    await vi.waitFor(() => expect(first.canEdit).toBe(true));

    // Cancelled drag adds no entry.
    const wideRect = {
      height: 400,
      width: 600,
      x: 0,
      y: 0,
    };
    first.place({
      bounds: wideRect,
      clip: wideRect,
      scaleFactor: 1,
      visible: true,
    });
    await vi.waitFor(() => expect(first.canSelect).toBe(true));
    first.beginDrag({ bounds: wideRect, client: { x: 100, y: 100 }, pointerId: 1 });
    first.moveDrag(1, { x: 140, y: 140 });
    first.cancelDrag(1);
    expect(first.canUndo).toBe(false);
    await vi.waitFor(() => expect(first.canEditGeometry).toBe(true));

    // Failed commit adds no entry.
    core.commitViewportColor.mockResolvedValueOnce(storeFailure(snapshot('#ff0000', 1)));
    first.commitFillColor('#80ff00');
    await vi.waitFor(() => expect(first.documentError).not.toBeNull());
    expect(projectHistory.canUndo('project-a')).toBe(false);

    // Retry succeeds and adds one entry.
    first.retryDocument();
    await vi.waitFor(() => expect(first.confirmed?.revision).toBe(2));
    expect(first.canUndo).toBe(true);
    first.dispose();

    // Second project has empty history of its own.
    core.readViewportDocument.mockResolvedValueOnce(readResult('#ff2a00', 1));
    const second = new ProjectViewport('project-b');
    second.place({ bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true });
    await second.open();
    ready('lease-b', 1);
    await vi.waitFor(() => expect(second.canSelect).toBe(true));
    second.select({ kind: 'select' });
    await vi.waitFor(() => expect(second.canEditGeometry).toBe(true));
    expect(second.canUndo).toBe(false);
    second.commitFillColor('#ffd500');
    await vi.waitFor(() => expect(second.confirmed?.revision).toBe(2));
    expect(second.canUndo).toBe(true);
    second.dispose();

    // Returning to project A keeps its undo stack intact.
    core.readViewportDocument.mockResolvedValueOnce(readResult('#80ff00', 2));
    const firstAgain = new ProjectViewport('project-a');
    await firstAgain.open();
    ready('lease-a2', 2);
    await vi.waitFor(() => expect(firstAgain.canEdit).toBe(true));
    expect(firstAgain.canUndo).toBe(true);

    // A failed undo leaves the stack intact and retries cleanly.
    core.commitViewportColor.mockResolvedValueOnce(storeFailure(snapshot('#80ff00', 2)));
    firstAgain.undo();
    await vi.waitFor(() => expect(firstAgain.documentError).not.toBeNull());
    expect(projectHistory.canUndo('project-a')).toBe(true);
    expect(projectHistory.canRedo('project-a')).toBe(false);

    core.readViewportDocument.mockResolvedValueOnce(readResult('#80ff00', 2));
    firstAgain.retryDocument();
    await vi.waitFor(() => expect(firstAgain.confirmed?.revision).toBe(3));
    expect(firstAgain.confirmed?.elements[0]?.fill).toBe('#ff0000');
    expect(firstAgain.canUndo).toBe(false);
    expect(firstAgain.canRedo).toBe(true);
    firstAgain.dispose();
  });

  it('flushes a pending nudge before undoing and enforces the 100-entry cap', async () => {
    const session = await selectedViewport();
    session.nudgeKeyDown('right', true);
    expect(session.canUndo).toBe(true);
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(3));
    expect(session.confirmed?.elements[0]?.x).toBe(64);
    expect(session.canUndo).toBe(false);
    expect(session.canRedo).toBe(true);

    const lastHex = `#${(MAX_HISTORY_ENTRIES + 3).toString(16).padStart(6, '0')}`;
    for (let step = 1; step <= MAX_HISTORY_ENTRIES + 3; step += 1) {
      const hex = `#${step.toString(16).padStart(6, '0')}`;
      session.commitFillColor(hex);
    }
    await vi.waitFor(() => expect(session.confirmed?.elements[0]?.fill).toBe(lastHex));
    expect(projectHistory.stack('drawing').past).toHaveLength(MAX_HISTORY_ENTRIES);
  });
});

describe('rotating the rectangle with the handle and angle field', () => {
  it('rotates via the handle with live Shift snapping, cancels cleanly and supports the angle field and undo', async () => {
    const session = await selectedViewport();
    const wideRect = {
      height: 400,
      width: 600,
      x: 0,
      y: 0,
    };
    session.place({
      bounds: wideRect,
      clip: wideRect,
      scaleFactor: 1,
      visible: true,
    });

    const rectGeometry = {
      height: 160,
      width: 240,
      x: 64,
      y: 64,
    };
    const handle = rotationHandleClientPoint(rectGeometry, 0, wideRect);
    await vi.waitFor(() => {
      session.hoverCanvas(wideRect, handle);
      expect(session.cursor).toBe('grab');
    });

    // Drag rotation handle 90 degrees clockwise to the right of center (184, 144).
    expect(session.beginDrag({ bounds: wideRect, client: handle, pointerId: 1 })).toBe(true);
    expect(session.cursor).toBe('grabbing');
    // Move to ~20 degrees clockwise, then toggle Shift to snap to 15 degrees.
    const pos20 = {
      x: 184 + 104 * Math.sin((20 * Math.PI) / 180),
      y: 144 - 104 * Math.cos((20 * Math.PI) / 180),
    };
    session.moveDrag(1, pos20, { alt: false, shift: false });
    expect(session.rotating).toBe(true);
    expect(session.rotationText()).toBe('20');
    session.updateResizeModifiers({ alt: false, shift: true });
    expect(session.rotationText()).toBe('15');
    session.endDrag(1, pos20, { alt: false, shift: true });
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(2));
    expect(session.confirmed?.elements[0]?.rotation).toBe(15);

    // Angle field rejects out-of-range values and commits normalized values.
    session.changeRotation('500');
    session.commitRotation();
    expect(session.rotationInvalid()).toBe(true);
    expect(session.confirmed?.revision).toBe(2);

    session.changeRotation('90');
    await vi.waitFor(() =>
      expect(core.setViewportRotation).toHaveBeenLastCalledWith(expect.objectContaining({ rotation: 90 })),
    );
    session.commitRotation();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(3));
    expect(session.confirmed?.elements[0]?.rotation).toBe(90);

    // At 90 degrees, clicking inside the old left arm (x=75, y=144) misses and clears selection.
    session.select({ bounds: wideRect, client: { x: 75, y: 144 }, kind: 'point' });
    await vi.waitFor(() => expect(session.selectedId).toBeNull());
    // Clicking inside the new top arm (x=184, y=35) selects the rotated rectangle.
    session.select({ bounds: wideRect, client: { x: 184, y: 35 }, kind: 'point' });
    await vi.waitFor(() => expect(session.selectedId).toBe('rectangle'));

    // Cancelling a handle drag restores 90 degrees without writing.
    const handle90 = rotationHandleClientPoint(rectGeometry, 90, wideRect);
    expect(session.beginDrag({ bounds: wideRect, client: handle90, pointerId: 2 })).toBe(true);
    session.moveDrag(2, { x: 184, y: 248 }, { alt: false, shift: false });
    expect(session.rotationText()).toBe('180');
    session.cancelDrag(2);
    expect(session.rotationText()).toBe('90');
    expect(session.confirmed?.revision).toBe(3);

    // Undo and redo restore and reapply rotation.
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(4));
    expect(session.confirmed?.elements[0]?.rotation).toBe(15);
    session.redo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(5));
    expect(session.confirmed?.elements[0]?.rotation).toBe(90);
  });
});

describe('zooming the camera view', () => {
  it('zooms around the pointer, steps presets, resets to 100% and keeps hit testing aligned without store writes', async () => {
    const session = await selectedViewport();
    const wideRect = {
      height: 400,
      width: 600,
      x: 0,
      y: 0,
    };
    session.place({
      bounds: wideRect,
      clip: wideRect,
      scaleFactor: 1,
      visible: true,
    });
    await vi.waitFor(() => expect(session.canZoomIn).toBe(true));

    // Wheel zoom around the rectangle's top-left corner (64, 64).
    await vi.waitFor(() => {
      session.zoomWheel(wideRect, { x: 64, y: 64 }, -346.573_59);
      expect(session.view.zoom).toBeCloseTo(2, 2);
    });
    await vi.waitFor(() =>
      expect(core.setViewportView).toHaveBeenLastCalledWith(expect.objectContaining({ zoom: session.view.zoom })),
    );
    // Point (64, 64) stays fixed at client (64, 64), and moving 20 CSS px right moves 10 doc units.
    const topLeftClient = clientPoint({ x: 64, y: 64 }, wideRect, session.view);
    expect(topLeftClient.x).toBeCloseTo(64, 4);
    expect(topLeftClient.y).toBeCloseTo(64, 4);

    // Dragging by 40 CSS pixels at 200% zoom moves the element by 20 document units.
    expect(session.beginDrag({ bounds: wideRect, client: { x: 80, y: 80 }, pointerId: 1 })).toBe(true);
    session.moveDrag(1, { x: 120, y: 80 });
    session.endDrag(1, { x: 120, y: 80 });
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(2));
    expect(session.confirmed?.elements[0]?.x).toBeCloseTo(84, 1);

    // Resetting zoom returns to 100%, and zooming out/in steps presets cleanly without adding commits.
    const commitsBefore = core.commitViewportGeometry.mock.calls.length;
    session.resetZoom();
    expect(session.view.zoom).toBe(1);
    expect(session.zoomLabel).toContain('100');
    session.zoomIn();
    expect(session.view.zoom).toBe(1.25);
    session.zoomOut();
    expect(session.view.zoom).toBe(1);
    await vi.waitFor(() => expect(core.setViewportView).toHaveBeenLastCalledWith(expect.objectContaining({ zoom: 1 })));
    expect(core.commitViewportGeometry).toHaveBeenCalledTimes(commitsBefore);
  });

  it('pans via Space-drag, middle-button drag and keyboard without selecting or modifying elements', async () => {
    const session = new ProjectViewport('pan-project');
    const wideRect = {
      height: 400,
      width: 600,
      x: 0,
      y: 0,
    };
    session.place({
      bounds: wideRect,
      clip: wideRect,
      scaleFactor: 1,
      visible: true,
    });
    await session.open();
    ready('lease-pan');
    await vi.waitFor(() => expect(session.canSelect).toBe(true));

    // Holding Space shows grab cursor and dragging over the rectangle pans without selecting it.
    session.setSpacePan(true);
    expect(session.cursor).toBe('grab');
    expect(session.beginDrag({ bounds: wideRect, client: { x: 100, y: 100 }, pointerId: 1 })).toBe(true);
    expect(session.panning).toBe(true);
    expect(session.cursor).toBe('grabbing');
    session.moveDrag(1, { x: 160, y: 140 });
    session.endDrag(1, { x: 160, y: 140 });
    session.setSpacePan(false);

    expect(session.selectedId).toBeNull();
    expect(session.consumeSuppressedClick()).toBe(true);
    expect(session.view).toEqual({ origin: { x: -60, y: -40 }, zoom: 1 });
    await vi.waitFor(() =>
      expect(core.setViewportView).toHaveBeenLastCalledWith(
        expect.objectContaining({ originX: -60, originY: -40, zoom: 1 }),
      ),
    );

    // After panning (-60, -40), the rectangle (64..304, 64..224) now renders at CSS (124..364, 104..264).
    // Clicking old CSS position (80, 80) misses; clicking new CSS position (340, 240) hits!
    session.select({ bounds: wideRect, client: { x: 80, y: 80 }, kind: 'point' });
    expect(session.selectedId).toBeNull();
    session.select({ bounds: wideRect, client: { x: 340, y: 240 }, kind: 'point' });
    await vi.waitFor(() => expect(session.selectedId).toBe('rectangle'));

    // Middle-button pan and Escape cancel restores the starting view.
    expect(session.beginPan(2, { x: 200, y: 200 })).toBe(true);
    session.moveDrag(2, { x: 250, y: 250 });
    expect(session.view.origin).toEqual({ x: -110, y: -90 });
    session.cancelDrag(2);
    expect(session.view.origin).toEqual({ x: -60, y: -40 });

    // Keyboard pan moves the view without touching stored geometry.
    session.panByKey('right', false);
    expect(session.view.origin).toEqual({ x: -20, y: -40 });
    expect(core.commitViewportGeometry).not.toHaveBeenCalled();

    // Fit frames the rectangle centered in the 600x400 viewport with 48px margin, without store writes.
    expect(session.hasElements).toBe(true);
    session.fitDrawing();
    const expectedZoom = (400 - 96) / 160;
    expect(session.view.zoom).toBeCloseTo(expectedZoom, 6);
    const centered = clientPoint({ x: 184, y: 144 }, wideRect, session.view);
    expect(centered.x).toBeCloseTo(300, 4);
    expect(centered.y).toBeCloseTo(200, 4);
    await vi.waitFor(() =>
      expect(core.setViewportView).toHaveBeenLastCalledWith(expect.objectContaining({ zoom: session.view.zoom })),
    );
    const viewCallsAfterFit = core.setViewportView.mock.calls.length;
    session.fitDrawing();
    expect(core.setViewportView).toHaveBeenCalledTimes(viewCallsAfterFit);
    expect(core.commitViewportGeometry).not.toHaveBeenCalled();
  });
});

describe('adding multiple rectangles', () => {
  it('adds a rectangle at a deterministic offset, selects it, edits independently, undoes and redoes with its ID', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 400, width: 600, x: 0, y: 0 };
    session.place({ bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true });
    await vi.waitFor(() => expect(session.canSelect).toBe(true));

    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    const added = session.confirmed?.elements[1];
    expect(added).toMatchObject({
      fill: '#ff0000',
      height: 160,
      id: 'created-1',
      rotation: 0,
      width: 240,
      x: 88,
      y: 88,
    });
    await vi.waitFor(() => expect(session.selectedId).toBe('created-1'));
    expect(session.geometryText('x')).toBe('88');
    expect(session.geometryText('y')).toBe('88');

    // Editing the added rectangle leaves the first rectangle intact.
    session.commitFillColor('#00ffff');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(3));
    expect(session.confirmed?.elements[0]?.fill).toBe('#ff0000');
    expect(session.confirmed?.elements[1]?.fill).toBe('#00ffff');

    // Undo fill edit, then undo add rectangle -> erases created-1 and restores single element.
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(4));
    expect(session.confirmed?.elements[1]?.fill).toBe('#ff0000');

    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(5));
    expect(session.confirmed?.elements).toHaveLength(1);
    expect(session.selectedId).toBeNull();
    expect(core.deleteViewportElements).toHaveBeenCalledWith(
      expect.objectContaining({ elementIds: ['created-1'], revision: 4 }),
    );

    // Redo restores created-1 at its original stacking position with the same ID.
    session.redo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(6));
    expect(session.confirmed?.elements).toHaveLength(2);
    expect(session.confirmed?.elements[1]?.id).toBe('created-1');
    await vi.waitFor(() => expect(session.selectedId).toBe('created-1'));
    expect(core.createViewportElement).toHaveBeenLastCalledWith(
      expect.objectContaining({ elementId: 'created-1', stackingPosition: 1 }),
    );

    // Reporting element_limit_reached surfaces an actionable document error without adding history.
    core.createViewportElement.mockResolvedValueOnce({
      error: { code: 'element_limit_reached', origin: 'plugin' },
      status: 'error',
    });
    session.addRectangle();
    await vi.waitFor(() => expect(session.documentError).not.toBeNull());
    expect(session.confirmed?.elements).toHaveLength(2);
  });

  it('draws a rectangle with the rectangle tool, ignores clicks and Escape, selects it and returns to Select', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 400, width: 600, x: 0, y: 0 };
    const widePlacement = { bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true };
    session.place(widePlacement);
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenLastCalledWith(expect.objectContaining({ placement: widePlacement })),
    );
    await vi.waitFor(() => expect(session.canSelect).toBe(true));

    session.setTool('rectangle');
    expect(session.tool).toBe('rectangle');
    expect(session.cursor).toBe('crosshair');

    // Click without dragging creates nothing.
    await vi.waitFor(() =>
      expect(session.beginDrag({ bounds: wideRect, client: { x: 350, y: 100 }, pointerId: 1 })).toBe(true),
    );
    session.endDrag(1, { x: 351, y: 100 });
    expect(session.confirmed?.elements).toHaveLength(1);
    expect(core.createViewportElement).not.toHaveBeenCalled();

    // Drag then cancel clears draft without creating an element.
    expect(session.beginDrag({ bounds: wideRect, client: { x: 350, y: 100 }, pointerId: 2 })).toBe(true);
    session.moveDrag(2, { x: 450, y: 180 });
    expect(session.drawing).toBe(true);
    await vi.waitFor(() =>
      expect(core.setViewportDraftRectangle).toHaveBeenLastCalledWith(
        expect.objectContaining({
          draft: { fill: '#ff0000', height: 80, width: 100, x: 350, y: 100 },
        }),
      ),
    );
    session.cancelDrag(2);
    expect(session.drawing).toBe(false);
    await vi.waitFor(() =>
      expect(core.setViewportDraftRectangle).toHaveBeenLastCalledWith(expect.objectContaining({ draft: null })),
    );
    expect(session.confirmed?.elements).toHaveLength(1);

    // Full drag commits one element on top, selects it and returns to the Select tool.
    expect(session.beginDrag({ bounds: wideRect, client: { x: 350, y: 100 }, pointerId: 3 })).toBe(true);
    session.moveDrag(3, { x: 470, y: 210 });
    session.endDrag(3, { x: 470, y: 210 });
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    expect(session.tool).toBe('select');
    expect(session.confirmed?.elements[1]).toMatchObject({
      height: 110,
      id: 'created-1',
      width: 120,
      x: 350,
      y: 100,
    });
    await vi.waitFor(() => expect(session.selectedId).toBe('created-1'));

    // Selecting by ID from the layers list syncs selection and geometry fields both ways.
    session.selectById('rectangle');
    await vi.waitFor(() => expect(session.selectedId).toBe('rectangle'));
    expect(session.geometryText('x')).toBe('64');
    session.selectById('does-not-exist');
    expect(session.selectedId).toBe('rectangle');
    session.selectById(null);
    await vi.waitFor(() => expect(session.selectedId).toBeNull());
  });

  it('selects the topmost overlapping element of three, lets selected handles win and clears on empty canvas', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 400, width: 600, x: 0, y: 0 };
    const widePlacement = { bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true };
    session.place(widePlacement);
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenLastCalledWith(expect.objectContaining({ placement: widePlacement })),
    );

    // Three overlapping rectangles:
    // #1 ('rectangle'): (64..304, 64..224)
    // #2 ('created-1'): (88..328, 88..248)
    // #3 ('created-2'): (112..352, 112..272)
    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(3));
    await vi.waitFor(() => expect(session.selectedId).toBe('created-2'));

    // Click exposed bottom-only corner (70, 70) -> selects #1.
    session.select({ bounds: wideRect, client: { x: 70, y: 70 }, kind: 'point' });
    await vi.waitFor(() => expect(session.selectedId).toBe('rectangle'));

    // While #1 is selected, its SE resize handle at (304, 224) lies inside #2 and #3,
    // and handle priority wins over the overlapping upper bodies!
    expect(session.beginDrag({ bounds: wideRect, client: { x: 304, y: 224 }, pointerId: 1 })).toBe(true);
    expect(session.activeHandle).toBe('se');
    session.cancelDrag(1);

    // Click pairwise overlap of #1 and #2 at (95, 95) -> selects #2 (middle beats bottom).
    session.select({ bounds: wideRect, client: { x: 95, y: 95 }, kind: 'point' });
    await vi.waitFor(() => expect(session.selectedId).toBe('created-1'));

    // Click triple overlap of #1, #2 and #3 at (150, 150) -> selects #3 (topmost beats all).
    session.select({ bounds: wideRect, client: { x: 150, y: 150 }, kind: 'point' });
    await vi.waitFor(() => expect(session.selectedId).toBe('created-2'));

    // Click empty canvas -> clears selection cleanly.
    session.select({ bounds: wideRect, client: { x: 10, y: 10 }, kind: 'point' });
    await vi.waitFor(() => expect(session.selectedId).toBeNull());
  });

  it('deletes the selected element with undo back to original stacking position and leaves empty documents usable', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 400, width: 600, x: 0, y: 0 };
    const widePlacement = { bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true };
    session.place(widePlacement);
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenLastCalledWith(expect.objectContaining({ placement: widePlacement })),
    );

    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(3));

    // Delete the middle element ('created-1' at index 1).
    session.selectById('created-1');
    await vi.waitFor(() => expect(session.selectedId).toBe('created-1'));
    expect(session.canDelete).toBe(true);
    session.deleteSelected();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    expect(session.confirmed?.elements.map((el) => el.id)).toEqual(['rectangle', 'created-2']);
    expect(session.selectedId).toBeNull();
    expect(session.canDelete).toBe(false);

    // Undo restores 'created-1' at exact original stacking position 1 and selects it.
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(3));
    expect(session.confirmed?.elements.map((el) => el.id)).toEqual(['rectangle', 'created-1', 'created-2']);
    await vi.waitFor(() => expect(session.selectedId).toBe('created-1'));
    expect(core.createViewportElement).toHaveBeenLastCalledWith(
      expect.objectContaining({ elementId: 'created-1', stackingPosition: 1 }),
    );

    // Redo removes it again.
    session.redo();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));

    // Deleting all remaining elements leaves a usable empty document.
    session.selectById('created-2');
    await vi.waitFor(() => expect(session.selectedId).toBe('created-2'));
    session.deleteSelected();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(1));

    session.selectById('rectangle');
    await vi.waitFor(() => expect(session.selectedId).toBe('rectangle'));
    session.deleteSelected();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(0));
    expect(session.hasElements).toBe(false);
    expect(session.canSelect).toBe(true);
    expect(session.canDelete).toBe(false);

    // Fit restores identity view on empty canvas without writing to store.
    session.zoomIn();
    session.fitDrawing();
    expect(session.view.zoom).toBe(1);
    expect(session.view.origin).toEqual({ x: 0, y: 0 });
  });

  it('duplicates the selected element keeping size, rotation and fill, keeps original intact on edit and undoes cleanly', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 400, width: 600, x: 0, y: 0 };
    const widePlacement = { bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true };
    session.place(widePlacement);
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenLastCalledWith(expect.objectContaining({ placement: widePlacement })),
    );

    // Customize original size, rotation and fill before duplicating.
    session.changeGeometry('width', '150');
    session.commitGeometry('width');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(2));
    session.changeRotation('30');
    session.commitRotation();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(3));
    session.commitFillColor('#0080ff');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(4));

    expect(session.canDuplicate).toBe(true);
    session.duplicateSelected();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    expect(session.confirmed?.elements[1]).toEqual({
      fill: '#0080ff',
      height: 160,
      id: 'created-1',
      rotation: 30,
      width: 150,
      x: 88,
      y: 88,
    });
    await vi.waitFor(() => expect(session.selectedId).toBe('created-1'));

    // Editing the copy leaves the original untouched.
    session.changeGeometry('x', '220');
    session.commitGeometry('x');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(6));
    expect(session.confirmed?.elements[0]).toMatchObject({
      fill: '#0080ff',
      id: 'rectangle',
      rotation: 30,
      width: 150,
      x: 64,
    });
    expect(session.confirmed?.elements[1]).toMatchObject({ id: 'created-1', x: 220 });

    // Undoing edit then undoing duplicate removes the copy cleanly.
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(7));
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(1));
    expect(session.confirmed?.elements[0]?.id).toBe('rectangle');
  });

  it('reorders elements across stacking positions, updates overlap hit testing and undoes in one step', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 400, width: 600, x: 0, y: 0 };
    const widePlacement = { bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true };
    session.place(widePlacement);
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenLastCalledWith(expect.objectContaining({ placement: widePlacement })),
    );

    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(3));
    await vi.waitFor(() => expect(session.selectedId).toBe('created-2'));

    // Topmost element cannot move forward/front, can move backward/back.
    expect(session.canReorder('forward')).toBe(false);
    expect(session.canReorder('front')).toBe(false);
    expect(session.canReorder('backward')).toBe(true);
    expect(session.canReorder('back')).toBe(true);

    // Send topmost to back -> ['created-2', 'rectangle', 'created-1'].
    session.reorderSelected('back');
    await vi.waitFor(() =>
      expect(session.confirmed?.elements.map((el) => el.id)).toEqual(['created-2', 'rectangle', 'created-1']),
    );

    // Overlap click at triple-overlap (150, 150) now selects 'created-1' (the new topmost element)!
    session.select({ bounds: wideRect, client: { x: 150, y: 150 }, kind: 'point' });
    await vi.waitFor(() => expect(session.selectedId).toBe('created-1'));

    // Bring bottom element ('created-2') forward once -> ['rectangle', 'created-2', 'created-1'].
    session.selectById('created-2');
    await vi.waitFor(() => expect(session.selectedId).toBe('created-2'));
    session.reorderSelected('forward');
    await vi.waitFor(() =>
      expect(session.confirmed?.elements.map((el) => el.id)).toEqual(['rectangle', 'created-2', 'created-1']),
    );

    // One undo restores ['created-2', 'rectangle', 'created-1']; another restores original order.
    session.undo();
    await vi.waitFor(() =>
      expect(session.confirmed?.elements.map((el) => el.id)).toEqual(['created-2', 'rectangle', 'created-1']),
    );
    session.undo();
    await vi.waitFor(() =>
      expect(session.confirmed?.elements.map((el) => el.id)).toEqual(['rectangle', 'created-1', 'created-2']),
    );
    session.redo();
    await vi.waitFor(() =>
      expect(session.confirmed?.elements.map((el) => el.id)).toEqual(['created-2', 'rectangle', 'created-1']),
    );
  });

  it('supports Shift-click multiple selection, aggregate bounds, atomic batch delete, duplicate and layer order', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 400, width: 600, x: 0, y: 0 };
    const widePlacement = { bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true };
    session.place(widePlacement);
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenLastCalledWith(expect.objectContaining({ placement: widePlacement })),
    );

    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(3));
    const revBeforeSelect = session.confirmed?.revision ?? 0;

    // Select first via canvas click, then Shift-click exposed third corner (340, 260) to build 2-element set.
    session.select({ bounds: wideRect, client: { x: 70, y: 70 }, kind: 'point' });
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle']));
    session.select({ bounds: wideRect, client: { x: 340, y: 260 }, kind: 'point', shift: true });
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle', 'created-2']));
    expect(session.selectedId).toBeNull();
    expect(session.isSelected('rectangle')).toBe(true);
    expect(session.isSelected('created-1')).toBe(false);
    expect(session.isSelected('created-2')).toBe(true);
    expect(session.aggregateSelectionBounds).toEqual({
      height: 208,
      width: 288,
      x: 64,
      y: 64,
    });

    // Shift-toggling via Layers list adds and removes members cleanly without writing to the document.
    session.selectById('created-1', { toggle: true });
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle', 'created-2', 'created-1']));
    session.selectById('created-1', { toggle: true });
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle', 'created-2']));
    expect(session.confirmed?.revision).toBe(revBeforeSelect);

    // Multi-element duplicate creates two copies in one revision bump and selects both copies.
    session.duplicateSelected();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(5));
    expect(session.confirmed?.revision).toBe(revBeforeSelect + 1);
    await vi.waitFor(() => expect(session.selectedIds).toHaveLength(2));
    expect(core.createViewportElements).toHaveBeenCalledTimes(1);

    // One undo erases both copies atomically.
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(3));
    expect(session.confirmed?.revision).toBe(revBeforeSelect + 2);

    // Multi-element delete erases rectangle and created-2 atomically, and one undo restores both to indices 0 and 2!
    session.selectById('rectangle');
    session.selectById('created-2', { toggle: true });
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle', 'created-2']));
    session.deleteSelected();
    await vi.waitFor(() => expect(session.confirmed?.elements.map((el) => el.id)).toEqual(['created-1']));
    expect(session.selectedIds).toEqual([]);

    session.undo();
    await vi.waitFor(() =>
      expect(session.confirmed?.elements.map((el) => el.id)).toEqual(['rectangle', 'created-1', 'created-2']),
    );
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle', 'created-2']));

    // Clearing selection changes no document data.
    const revBeforeClear = session.confirmed?.revision ?? 0;
    session.select({ kind: 'clear' });
    await vi.waitFor(() => expect(session.selectedIds).toEqual([]));
    expect(session.confirmed?.revision).toBe(revBeforeClear);
  });

  it('draws a marquee from empty canvas, updates selection live, supports Shift additive and Escape restore', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 400, width: 600, x: 0, y: 0 };
    const widePlacement = { bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true };
    session.place(widePlacement);
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenLastCalledWith(expect.objectContaining({ placement: widePlacement })),
    );

    // Add a second rectangle at (88, 88) and move it far right to (360, 88) so both are clearly separated.
    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    session.changeGeometry('x', '360');
    session.commitGeometry('x');
    await vi.waitFor(() => expect(session.confirmed?.elements[1]?.x).toBe(360));
    const revBeforeMarquee = session.confirmed?.revision ?? 0;

    // 1. Clicking empty canvas without crossing 3px does not open marquee and lets click clear selection.
    expect(session.beginDrag({ bounds: wideRect, client: { x: 10, y: 10 }, pointerId: 1 })).toBe(true);
    session.moveDrag(1, { x: 11, y: 10 });
    expect(session.marqueeing).toBe(false);
    session.endDrag(1, { x: 11, y: 10 });
    expect(session.consumeSuppressedClick()).toBe(false);
    expect(core.setViewportMarquee).not.toHaveBeenCalled();

    // 2. Dragging a marquee from (10, 10) to (400, 120) selects both rectangles live and clears overlay on release.
    expect(session.beginDrag({ bounds: wideRect, client: { x: 10, y: 10 }, pointerId: 2 })).toBe(true);
    session.moveDrag(2, { x: 400, y: 120 });
    expect(session.marqueeing).toBe(true);
    await vi.waitFor(() =>
      expect(core.setViewportMarquee).toHaveBeenLastCalledWith(
        expect.objectContaining({
          marquee: { height: 110, width: 390, x: 10, y: 10 },
        }),
      ),
    );
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle', 'created-1']));
    session.endDrag(2, { x: 400, y: 120 });
    expect(session.marqueeing).toBe(false);
    expect(session.consumeSuppressedClick()).toBe(true);
    await vi.waitFor(() =>
      expect(core.setViewportMarquee).toHaveBeenLastCalledWith(expect.objectContaining({ marquee: null })),
    );
    expect(session.selectedIds).toEqual(['rectangle', 'created-1']);

    // 3. Starting with only 'rectangle' selected, dragging marquee over 'created-1' with Shift adds it,
    // and Escape cancels the marquee and restores ['rectangle'].
    session.selectById('rectangle');
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle']));

    expect(session.beginDrag({ bounds: wideRect, client: { x: 340, y: 40 }, pointerId: 3, shift: true })).toBe(true);
    session.moveDrag(3, { x: 420, y: 140 }, { alt: false, shift: true });
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle', 'created-1']));

    // Toggling Shift off mid-drag drops 'rectangle' live; Escape restores ['rectangle'] and clears marquee.
    session.updateResizeModifiers({ alt: false, shift: false });
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['created-1']));
    expect(session.cancelDrag()).toBe(true);
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle']));
    await vi.waitFor(() =>
      expect(core.setViewportMarquee).toHaveBeenLastCalledWith(expect.objectContaining({ marquee: null })),
    );

    // 4. Dragging directly on an element still moves it rather than opening a marquee.
    core.setViewportMarquee.mockClear();
    expect(session.beginDrag({ bounds: wideRect, client: { x: 100, y: 100 }, pointerId: 4 })).toBe(true);
    session.moveDrag(4, { x: 120, y: 100 });
    expect(session.dragging).toBe(true);
    expect(session.marqueeing).toBe(false);
    expect(core.setViewportMarquee).not.toHaveBeenCalled();
    session.cancelDrag(4);

    expect(session.confirmed?.revision).toBe(revBeforeMarquee);
  });

  it('moves three selected elements together via drag, nudge and X/Y fields, undoes in one step and cancels on lost lease', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 500, width: 700, x: 0, y: 0 };
    const widePlacement = { bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true };
    session.place(widePlacement);
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenLastCalledWith(expect.objectContaining({ placement: widePlacement })),
    );

    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(3));

    // Select all three elements.
    session.selectById('rectangle');
    session.selectById('created-1', { toggle: true });
    session.selectById('created-2', { toggle: true });
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle', 'created-1', 'created-2']));
    expect(session.canEditField('x')).toBe(true);
    expect(session.canEditField('y')).toBe(true);
    expect(session.canEditField('width')).toBe(true);
    expect(session.canEditField('height')).toBe(true);
    expect(session.geometryText('x')).toBe('64');
    expect(session.geometryText('y')).toBe('64');

    // Dragging any already-selected member moves all three together in one atomic commit.
    const revBeforeDrag = session.confirmed?.revision ?? 0;
    expect(session.beginDrag({ bounds: wideRect, client: { x: 100, y: 100 }, pointerId: 1 })).toBe(true);
    session.moveDrag(1, { x: 140, y: 120 });
    expect(session.dragging).toBe(true);
    expect(session.geometryText('x')).toBe('104');
    expect(session.geometryText('y')).toBe('84');
    await vi.waitFor(() => expect(core.setViewportTransforms).toHaveBeenCalled());
    session.endDrag(1, { x: 140, y: 120 });
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeDrag + 1));
    expect(session.confirmed?.elements.map((el) => [el.x, el.y])).toEqual([
      [104, 84],
      [128, 108],
      [152, 132],
    ]);
    expect(session.selectedIds).toEqual(['rectangle', 'created-1', 'created-2']);

    // One undo restores all three elements to their exact starting coordinates.
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeDrag + 2));
    expect(session.confirmed?.elements.map((el) => [el.x, el.y])).toEqual([
      [64, 64],
      [88, 88],
      [112, 112],
    ]);

    // Nudging with Arrow keys moves all three together and coalesces into one commit.
    session.nudge('right', true);
    session.nudge('down', false);
    session.flushNudge();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeDrag + 3));
    expect(session.confirmed?.elements.map((el) => [el.x, el.y])).toEqual([
      [74, 65],
      [98, 89],
      [122, 113],
    ]);

    // Editing the aggregate X field shifts all three by the exact delta.
    session.changeGeometry('x', '100');
    session.commitGeometry('x');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeDrag + 4));
    expect(session.confirmed?.elements.map((el) => el.x)).toEqual([100, 124, 148]);

    // Clicking an already-selected member without dragging past 3px does not suppress click.
    expect(session.beginDrag({ bounds: wideRect, client: { x: 110, y: 80 }, pointerId: 2 })).toBe(true);
    session.endDrag(2, { x: 111, y: 80 });
    expect(session.consumeSuppressedClick()).toBe(false);

    // Losing the viewport lease mid-drag cancels the entire gesture with zero commits.
    const commitsBeforeLeaseLoss = core.commitViewportTransforms.mock.calls.length;
    expect(session.beginDrag({ bounds: wideRect, client: { x: 110, y: 80 }, pointerId: 3 })).toBe(true);
    session.moveDrag(3, { x: 150, y: 100 });
    expect(session.dragging).toBe(true);
    core.deliver[0]?.([{ item: { error: { code: 'stale_lease' }, kind: 'failed' }, kind: 'item' }]);
    expect(session.dragActive).toBe(false);
    expect(session.dragging).toBe(false);
    expect(core.commitViewportTransforms).toHaveBeenCalledTimes(commitsBeforeLeaseLoss);
  });

  it('resizes a multi-selection from aggregate handles and Width/Height fields identically with single-step undo', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 600, width: 800, x: 0, y: 0 };
    const widePlacement = { bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true };
    session.place(widePlacement);
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenLastCalledWith(expect.objectContaining({ placement: widePlacement })),
    );

    // Create a second rectangle and position two elements cleanly:
    // rectangle: (100, 100, 100x50), created-1: (200, 150, 100x100) -> aggregate (100, 100, 200x150).
    session.changeGeometry('x', '100');
    session.commitGeometry('x');
    session.changeGeometry('y', '100');
    session.commitGeometry('y');
    session.changeGeometry('width', '100');
    session.commitGeometry('width');
    session.changeGeometry('height', '50');
    session.commitGeometry('height');
    await vi.waitFor(() => expect(session.confirmed?.elements[0]?.height).toBe(50));

    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    session.changeGeometry('x', '200');
    session.commitGeometry('x');
    session.changeGeometry('y', '150');
    session.commitGeometry('y');
    session.changeGeometry('width', '100');
    session.commitGeometry('width');
    session.changeGeometry('height', '100');
    session.commitGeometry('height');
    await vi.waitFor(() => expect(session.confirmed?.elements[1]?.height).toBe(100));

    session.selectById('rectangle');
    session.selectById('created-1', { toggle: true });
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle', 'created-1']));
    expect(session.aggregateSelectionBounds).toEqual({ height: 150, width: 200, x: 100, y: 100 });

    // Hovering aggregate SE corner (300, 250) shows nwse-resize cursor.
    session.hoverCanvas(wideRect, { x: 300, y: 250 });
    expect(session.cursor).toBe('nwse-resize');

    // Dragging aggregate East edge (+100 -> width 300) scales both elements horizontally by 1.5x.
    const revBeforeResize = session.confirmed?.revision ?? 0;
    expect(session.beginDrag({ bounds: wideRect, client: { x: 300, y: 175 }, pointerId: 1 })).toBe(true);
    session.moveDrag(1, { x: 400, y: 175 });
    expect(session.resizing).toBe(true);
    expect(session.geometryText('width')).toBe('300');
    session.endDrag(1, { x: 400, y: 175 });
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeResize + 1));
    const afterHandle = session.confirmed?.elements.map((el) => [el.x, el.width]);
    expect(afterHandle).toEqual([
      [100, 150],
      [250, 150],
    ]);

    // One undo restores both members atomically.
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeResize + 2));
    expect(session.confirmed?.elements.map((el) => [el.x, el.width])).toEqual([
      [100, 100],
      [200, 100],
    ]);

    // Typing Width = 300 in the aggregate field produces the exact same member transforms.
    session.changeGeometry('width', '300');
    session.commitGeometry('width');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeResize + 3));
    expect(session.confirmed?.elements.map((el) => [el.x, el.width])).toEqual(afterHandle);
  });

  it('rotates a multi-selection via aggregate handle and Angle field identically, updates hit testing and undoes in one step', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 600, width: 800, x: 0, y: 0 };
    const widePlacement = { bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true };
    session.place(widePlacement);
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenLastCalledWith(expect.objectContaining({ placement: widePlacement })),
    );

    // Position two horizontal 80x40 elements at (60, 100) and (180, 100) -> aggregate center (160, 120).
    session.changeGeometry('x', '60');
    session.commitGeometry('x');
    session.changeGeometry('y', '100');
    session.commitGeometry('y');
    session.changeGeometry('width', '80');
    session.commitGeometry('width');
    session.changeGeometry('height', '40');
    session.commitGeometry('height');
    await vi.waitFor(() => expect(session.confirmed?.elements[0]?.height).toBe(40));

    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    session.changeGeometry('x', '180');
    session.commitGeometry('x');
    session.changeGeometry('y', '100');
    session.commitGeometry('y');
    session.changeGeometry('width', '80');
    session.commitGeometry('width');
    session.changeGeometry('height', '40');
    session.commitGeometry('height');
    await vi.waitFor(() => expect(session.confirmed?.elements[1]?.x).toBe(180));

    session.selectById('rectangle');
    session.selectById('created-1', { toggle: true });
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle', 'created-1']));
    expect(session.canEditRotation).toBe(true);
    expect(session.rotationText()).toBe('0');

    const agg = session.aggregateSelectionBounds;
    expect(agg).not.toBeNull();
    if (!agg) {
      return;
    }
    const handle = rotationHandleClientPoint(agg, 0, wideRect);
    session.hoverCanvas(wideRect, handle);
    expect(session.cursor).toBe('grab');

    // Drag aggregate rotation handle 90 deg CW (to the right of center (160, 120)).
    const revBeforeRotate = session.confirmed?.revision ?? 0;
    expect(session.beginDrag({ bounds: wideRect, client: handle, pointerId: 1 })).toBe(true);
    expect(session.cursor).toBe('grabbing');
    session.moveDrag(1, { x: 240, y: 120 }, { alt: false, shift: true });
    expect(session.rotating).toBe(true);
    expect(session.rotationText()).toBe('90');
    session.endDrag(1, { x: 240, y: 120 }, { alt: false, shift: true });
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeRotate + 1));
    const afterHandle = session.confirmed?.elements.map((el) => [el.x, el.y, el.rotation]);
    expect(session.confirmed?.elements.map((el) => el.rotation)).toEqual([90, 90]);
    expect(session.rotationText()).toBe('90');

    // Hit testing follows the rotated shapes: old left-element spot (70, 120) now misses, new top spot (160, 45) hits 'rectangle'.
    session.select({ bounds: wideRect, client: { x: 70, y: 120 }, kind: 'point' });
    await vi.waitFor(() => expect(session.selectedIds).toEqual([]));
    session.select({ bounds: wideRect, client: { x: 160, y: 45 }, kind: 'point' });
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle']));

    // Re-select both and undo once -> restores both to 0 deg at original positions.
    session.selectById('created-1', { toggle: true });
    await vi.waitFor(() => expect(session.selectedIds).toEqual(['rectangle', 'created-1']));
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeRotate + 2));
    expect(session.confirmed?.elements.map((el) => [el.x, el.y, el.rotation])).toEqual([
      [60, 100, 0],
      [180, 100, 0],
    ]);

    // Typing 90 into the Angle field produces the exact same member positions and rotations as dragging the handle.
    session.changeRotation('90');
    session.commitRotation();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revBeforeRotate + 3));
    expect(session.confirmed?.elements.map((el) => [el.x, el.y, el.rotation])).toEqual(afterHandle);
  });

  it('snaps moves and resizes with live guides, toggles bypass on Ctrl, commits snapped coordinates and clears guides on release', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 600, width: 800, x: 0, y: 0 };
    const widePlacement = { bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true };
    session.place(widePlacement);
    await vi.waitFor(() =>
      expect(core.placeViewport).toHaveBeenLastCalledWith(expect.objectContaining({ placement: widePlacement })),
    );

    // First rectangle at (64, 64, 240x160). Add second rectangle and place at (360, 260, 100x80).
    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    session.changeGeometry('x', '360');
    session.commitGeometry('x');
    session.changeGeometry('y', '260');
    session.commitGeometry('y');
    session.changeGeometry('width', '100');
    session.commitGeometry('width');
    session.changeGeometry('height', '80');
    session.commitGeometry('height');
    await vi.waitFor(() => expect(session.confirmed?.elements[1]?.height).toBe(80));
    const revStart = session.confirmed?.revision ?? 0;

    // Drag second element near first element's right edge (304) within 4px -> snaps to x=304 and shows a guide!
    expect(session.beginDrag({ bounds: wideRect, client: { x: 380, y: 280 }, pointerId: 1 })).toBe(true);
    session.moveDrag(1, { x: 327, y: 280 });
    expect(session.geometryText('x')).toBe('304');
    expect(session.guideCount).toBeGreaterThan(0);
    await vi.waitFor(() => {
      const lastCall = core.setViewportGuides.mock.calls.at(-1)?.[0] as
        { guides?: { x1: number; x2: number }[] } | undefined;
      expect(
        lastCall?.guides?.some((line) => {
          const onEdge = line.x1 === 304 && line.x2 === 304;
          return onEdge;
        }),
      ).toBe(true);
    });

    // Toggling Ctrl mid-drag bypasses snapping (x = 307) and clears guides live over IPC.
    session.updateResizeModifiers({ alt: false, ctrl: true, shift: false });
    expect(session.geometryText('x')).toBe('307');
    expect(session.guideCount).toBe(0);
    await vi.waitFor(() =>
      expect(core.setViewportGuides).toHaveBeenLastCalledWith(expect.objectContaining({ guides: [] })),
    );

    // Releasing Ctrl re-engages snapping, and releasing the pointer commits the exact snapped x=304 and clears guides.
    session.updateResizeModifiers({ alt: false, ctrl: false, shift: false });
    expect(session.geometryText('x')).toBe('304');
    session.endDrag(1, { x: 327, y: 280 }, { alt: false, ctrl: false, shift: false });
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 1));
    expect(session.confirmed?.elements[1]?.x).toBe(304);
    expect(session.guideCount).toBe(0);

    // Canceling a snapped drag via Escape clears live guides back to empty over IPC.
    expect(session.beginDrag({ bounds: wideRect, client: { x: 350, y: 260 }, pointerId: 2 })).toBe(true);
    session.moveDrag(2, { x: 350, y: 227 });
    expect(session.geometryText('y')).toBe('224');
    expect(session.guideCount).toBeGreaterThan(0);
    await vi.waitFor(() => {
      const lastCall = core.setViewportGuides.mock.calls.at(-1)?.[0] as { guides?: unknown[] } | undefined;
      expect((lastCall?.guides?.length ?? 0) > 0).toBe(true);
    });
    expect(session.cancelDrag()).toBe(true);
    expect(session.guideCount).toBe(0);
    await vi.waitFor(() =>
      expect(core.setViewportGuides).toHaveBeenLastCalledWith(expect.objectContaining({ guides: [] })),
    );

    // Resizing the second element's North edge near the first element's bottom edge (224) snaps to y=224!
    expect(session.beginDrag({ bounds: wideRect, client: { x: 350, y: 260 }, pointerId: 3 })).toBe(true);
    session.moveDrag(3, { x: 350, y: 227 });
    expect(session.geometryText('y')).toBe('224');
    expect(session.guideCount).toBeGreaterThan(0);
    session.endDrag(3, { x: 350, y: 227 });
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 2));
    expect(session.confirmed?.elements[1]?.y).toBe(224);
    expect(session.guideCount).toBe(0);
  });

  it('aligns selected elements across all six directions, leaves unselected untouched, skips no-ops and undoes in one step', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 600, width: 800, x: 0, y: 0 };
    session.place({ bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true });

    // Single selection cannot align.
    expect(session.canAlign).toBe(false);

    // Add second and third rectangles so we can align 2 while leaving the 3rd unselected.
    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    session.changeGeometry('x', '220');
    session.commitGeometry('x');
    session.changeGeometry('y', '140');
    session.commitGeometry('y');
    session.changeGeometry('width', '100');
    session.commitGeometry('width');
    session.changeGeometry('height', '80');
    session.commitGeometry('height');
    await vi.waitFor(() => expect(session.confirmed?.elements[1]?.height).toBe(80));

    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(3));
    session.changeGeometry('x', '400');
    session.commitGeometry('x');
    session.changeGeometry('y', '300');
    session.commitGeometry('y');
    await vi.waitFor(() => expect(session.confirmed?.elements[2]?.y).toBe(300));

    const firstId = session.confirmed?.elements[0]?.id ?? '';
    const secondId = session.confirmed?.elements[1]?.id ?? '';
    const thirdId = session.confirmed?.elements[2]?.id ?? '';

    // Select first (64, 64, 240x160) and second (220, 140, 100x80). Third stays unselected at (400, 300).
    session.selectById(firstId);
    session.selectById(secondId, { toggle: true });
    await vi.waitFor(() => expect(session.selectedIds).toEqual([firstId, secondId]));
    expect(session.canAlign).toBe(true);

    const revStart = session.confirmed?.revision ?? 0;
    const commitsBefore = core.commitViewportTransforms.mock.calls.length;

    // Align left: aggregate x is 64 -> second moves to x=64, third untouched.
    session.alignSelected('left');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 1));
    expect(session.elementById(firstId)?.x).toBe(64);
    expect(session.elementById(secondId)?.x).toBe(64);
    expect(session.elementById(thirdId)?.x).toBe(400);
    expect(session.elementById(thirdId)?.y).toBe(300);

    // Repeating align left is a no-op (writes nothing and adds no history entry).
    session.alignSelected('left');
    await new Promise<void>((resolve) => {
      setTimeout(resolve, 20);
    });
    expect(core.commitViewportTransforms.mock.calls.length).toBe(commitsBefore + 1);
    expect(session.confirmed?.revision).toBe(revStart + 1);

    // One undo restores second back to x=220.
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 2));
    expect(session.elementById(secondId)?.x).toBe(220);

    // Align horizontal center: aggregate x=[64, 320], center=192 -> first x=72, second x=142.
    session.alignSelected('center-x');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 3));
    expect(session.elementById(firstId)?.x).toBe(72);
    expect(session.elementById(secondId)?.x).toBe(142);

    // Undo restores both simultaneously.
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 4));
    expect(session.elementById(firstId)?.x).toBe(64);
    expect(session.elementById(secondId)?.x).toBe(220);

    // Align right, top, center-y, bottom all commit cleanly while third stays untouched.
    session.alignSelected('right');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 5));
    expect(session.elementById(firstId)?.x).toBe(80);
    expect(session.elementById(secondId)?.x).toBe(220);

    session.alignSelected('top');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 6));
    expect(session.elementById(firstId)?.y).toBe(64);
    expect(session.elementById(secondId)?.y).toBe(64);

    session.alignSelected('bottom');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 7));
    expect(session.elementById(firstId)?.y).toBe(64);
    expect(session.elementById(secondId)?.y).toBe(144);

    session.alignSelected('center-y');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 8));
    expect(session.elementById(firstId)?.y).toBe(64);
    expect(session.elementById(secondId)?.y).toBe(104);
    expect(session.elementById(thirdId)?.x).toBe(400);
    expect(session.elementById(thirdId)?.y).toBe(300);
  });

  it('distributes three unequal elements with equal gaps, leaves a fourth untouched, skips no-ops and undoes in one step', async () => {
    const session = await selectedViewport();
    const wideRect = { height: 600, width: 800, x: 0, y: 0 };
    session.place({ bounds: wideRect, clip: wideRect, scaleFactor: 1, visible: true });

    // First element: (10, 20, 40x30) -> x=[10, 50], y=[20, 50].
    session.changeGeometry('x', '10');
    session.commitGeometry('x');
    session.changeGeometry('y', '20');
    session.commitGeometry('y');
    session.changeGeometry('width', '40');
    session.commitGeometry('width');
    session.changeGeometry('height', '30');
    session.commitGeometry('height');
    await vi.waitFor(() => expect(session.confirmed?.elements[0]?.height).toBe(30));

    // Second element: (60, 70, 100x50) -> x=[60, 160], y=[70, 120].
    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(2));
    session.changeGeometry('x', '60');
    session.commitGeometry('x');
    session.changeGeometry('y', '70');
    session.commitGeometry('y');
    session.changeGeometry('width', '100');
    session.commitGeometry('width');
    session.changeGeometry('height', '50');
    session.commitGeometry('height');
    await vi.waitFor(() => expect(session.confirmed?.elements[1]?.height).toBe(50));

    // Third element: (260, 240, 60x40) -> x=[260, 320], y=[240, 280].
    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(3));
    session.changeGeometry('x', '260');
    session.commitGeometry('x');
    session.changeGeometry('y', '240');
    session.commitGeometry('y');
    session.changeGeometry('width', '60');
    session.commitGeometry('width');
    session.changeGeometry('height', '40');
    session.commitGeometry('height');
    await vi.waitFor(() => expect(session.confirmed?.elements[2]?.height).toBe(40));

    // Fourth unselected element at (500, 400).
    session.addRectangle();
    await vi.waitFor(() => expect(session.confirmed?.elements).toHaveLength(4));
    session.changeGeometry('x', '500');
    session.commitGeometry('x');
    session.changeGeometry('y', '400');
    session.commitGeometry('y');
    await vi.waitFor(() => expect(session.confirmed?.elements[3]?.y).toBe(400));

    const firstId = session.confirmed?.elements[0]?.id ?? '';
    const secondId = session.confirmed?.elements[1]?.id ?? '';
    const thirdId = session.confirmed?.elements[2]?.id ?? '';
    const fourthId = session.confirmed?.elements[3]?.id ?? '';

    // Two selected elements cannot distribute.
    session.selectById(firstId);
    session.selectById(secondId, { toggle: true });
    await vi.waitFor(() => expect(session.selectedIds).toEqual([firstId, secondId]));
    expect(session.canDistribute).toBe(false);

    // Selecting the third enables distribute.
    session.selectById(thirdId, { toggle: true });
    await vi.waitFor(() => expect(session.selectedIds).toEqual([firstId, secondId, thirdId]));
    expect(session.canDistribute).toBe(true);

    const revStart = session.confirmed?.revision ?? 0;
    const commitsBefore = core.commitViewportTransforms.mock.calls.length;

    // Horizontal distribute: span=[10, 320] (310), total widths=200 => equal gap 55 => second moves to x=105.
    session.distributeSelected('horizontal');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 1));
    expect(session.elementById(firstId)?.x).toBe(10);
    expect(session.elementById(secondId)?.x).toBe(105);
    expect(session.elementById(thirdId)?.x).toBe(260);
    expect(session.elementById(fourthId)?.x).toBe(500);
    expect(session.elementById(fourthId)?.y).toBe(400);

    // Repeating horizontal distribute is a no-op.
    session.distributeSelected('horizontal');
    await new Promise<void>((resolve) => {
      setTimeout(resolve, 20);
    });
    expect(core.commitViewportTransforms.mock.calls.length).toBe(commitsBefore + 1);
    expect(session.confirmed?.revision).toBe(revStart + 1);

    // Vertical distribute: span=[20, 280] (260), total heights=120 => equal gap 70 => second moves to y=120.
    session.distributeSelected('vertical');
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 2));
    expect(session.elementById(firstId)?.y).toBe(20);
    expect(session.elementById(secondId)?.y).toBe(120);
    expect(session.elementById(thirdId)?.y).toBe(240);
    expect(session.elementById(fourthId)?.y).toBe(400);

    // One undo restores vertical position, a second undo restores horizontal position.
    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 3));
    expect(session.elementById(secondId)?.y).toBe(70);
    expect(session.elementById(secondId)?.x).toBe(105);

    session.undo();
    await vi.waitFor(() => expect(session.confirmed?.revision).toBe(revStart + 4));
    expect(session.elementById(secondId)?.x).toBe(60);
  });
});
