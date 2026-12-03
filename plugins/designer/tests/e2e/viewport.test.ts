import { execFile } from 'node:child_process';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';

import { dataDirectory } from '#e2e/app.ts';
import { clickWithText } from '#e2e/chat.ts';
import { chooseTrayItem, graphicsSurfaces, processId, seedConversation } from '#e2e/harness.ts';
import {
  axeViolations,
  leaveSettings,
  openSettings,
  setPluginEnabled,
  waitForApp,
  waitForGone,
  waitForShownText,
} from '#e2e/page.ts';
import { Key } from 'webdriverio';

const ENTRY = '[data-shell-sidebar="bar"] nav a[href*="view=designer"]';
const ADD = '[data-designer-projects-add]';
const FILL_HEX = '[data-designer-fill-hex]';
const FILL_ERROR = '[data-designer-fill-error]';
const PLACEHOLDER = '[data-designer-viewport] > div.absolute';
const CANVAS = '[data-designer-canvas]';
const OUTLINE = [255, 255, 255];
const DOCUMENT_ERROR = '[data-designer-document-error]';
const RED = [255, 0, 0];
const GREEN = [0, 255, 0];
const BLUE = [0, 0, 255];
const ORANGE = [249, 115, 22];
const BACKGROUND = [32, 34, 38];
const SEED = {
  height: 160,
  width: 240,
  x: 64,
  y: 64,
};
const SECOND_RECTANGLE = {
  height: 118,
  width: 190,
  x: 47,
  y: 87,
};
const GEOMETRY_PROJECT = 'Geometry edits';
const GEOMETRY_REFERENCE = 'Geometry reference';
const MOVE_PROJECT = 'Move rectangle';
const RESIZE_PROJECT = 'Resize rectangle';
const HISTORY_PROJECT = 'Undo redo';
const HISTORY_SECOND_PROJECT = 'Undo redo separate';
const ROTATE_PROJECT = 'Rotate rectangle';
const ZOOM_PROJECT = 'Zoom camera';
const MULTI_PROJECT = 'Multiple rectangles';
const GEOMETRY_FIELDS = ['x', 'y', 'width', 'height'] as const;
const visibleTestWindow = process.platform === 'win32' && process.env.MANNIE_E2E_SHOW_WINDOW !== undefined;
const readScreen = fileURLToPath(new URL('./support/screen-pixels.ps1', import.meta.url));

type DesktopAction =
  'Click' | 'Edge' | 'Handle' | 'Minimized' | 'Offscreen' | 'Ready' | 'Restore' | 'RestorePointer' | 'Sample' | 'Show';

async function desktopWindow(action: DesktopAction, bounds: readonly number[] = []): Promise<string> {
  const pid = await processId();
  const args = ['-NoProfile', '-NonInteractive', '-File', readScreen, String(pid), action, ...bounds.map(String)];
  const result = await promisify(execFile)('powershell', args, { windowsHide: true });
  return result.stdout.trim();
}

function openValidationStore(): DatabaseSync {
  return new DatabaseSync(join(dataDirectory(), 'mannie.sqlite'), { timeout: 5_000 });
}

/** Recreate the empty validation store's original Designer schema before the next process opens it. */
function plantLegacyProject(): void {
  const database = openValidationStore();
  try {
    const version = Number(database.prepare('PRAGMA user_version').get()?.user_version);
    expect(database.prepare("SELECT version FROM store_modules WHERE module = 'designer'").get()).toEqual({
      version: 4,
    });
    expect(database.prepare('SELECT count(*) AS count FROM designer_projects').get()).toEqual({ count: 0 });
    database.exec(`
      BEGIN IMMEDIATE;
      DROP TABLE designer_elements;
      ALTER TABLE designer_projects DROP COLUMN document_revision;
      INSERT INTO designer_projects (id, name, created_at)
      VALUES ('0199e0f2-0000-7000-8000-000000000001', 'First rectangle', 1);
      UPDATE store_modules SET version = 1 WHERE module = 'designer';
      PRAGMA user_version = ${String(version - 3)};
      COMMIT;
    `);
  } finally {
    database.close();
  }
}

function storedElements(name: string): Record<string, unknown>[] {
  const database = openValidationStore();
  try {
    const statement = database.prepare(`
      SELECT e.id, e.x, e.y, e.width, e.height, e.fill, e.rotation, e.stacking_position AS stackingPosition, p.document_revision AS revision
      FROM designer_elements e JOIN designer_projects p ON p.id = e.project_id
      WHERE p.name = ?
      ORDER BY e.stacking_position, e.id
    `);
    return statement.all(name);
  } finally {
    database.close();
  }
}

function storedElement(name: string): Record<string, unknown> {
  const database = openValidationStore();
  try {
    const statement = database.prepare(`
      SELECT e.id, e.x, e.y, e.width, e.height, e.fill, e.rotation, p.document_revision AS revision
      FROM designer_elements e JOIN designer_projects p ON p.id = e.project_id WHERE p.name = ?
    `);
    const rows = statement.all(name);
    expect(rows).toHaveLength(1);
    const [element] = rows;
    if (!element) {
      throw new Error(`the project ${name} has no saved element`);
    }
    return element;
  } finally {
    database.close();
  }
}

async function createProject(name: string): Promise<void> {
  await $(ADD).click();
  await $('#designer-name').setValue(name);
  await $('[data-designer-name-confirm]').click();
  await waitForGone('[data-designer-name-dialog]');
}

function geometryField(name: keyof typeof SEED): string {
  return `[data-designer-geometry="${name}"]`;
}

async function replaceFocusedValue(value: string): Promise<void> {
  await browser.keys([Key.Ctrl, 'a']);
  await browser.keys(value);
}

function sameColor(left: readonly number[] | null | undefined, right: readonly number[]): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

async function waitForColor(color: readonly number[], rectangle = SEED): Promise<void> {
  await browser.waitUntil(
    async () => {
      const [surface] = await graphicsSurfaces();
      const visible = surface?.visible === true;
      const layout = await browser.execute((selector) => {
        const canvas = document.querySelector(selector)?.getBoundingClientRect();
        return canvas ? [canvas.width / 2, canvas.height / 2] : null;
      }, PLACEHOLDER);
      if (!layout) {
        return false;
      }
      const [x = 0, y = 0] = layout;
      const horizontal = x >= rectangle.x && x < rectangle.x + rectangle.width;
      const vertical = y >= rectangle.y && y < rectangle.y + rectangle.height;
      const inside = horizontal && vertical;
      return visible && sameColor(surface.center, inside ? color : BACKGROUND) && sameColor(surface.corner, BACKGROUND);
    },
    { timeoutMsg: `the native window did not present the expected color ${color.join(', ')}` },
  );
}

async function checkFill(color: readonly number[], rectangle = SEED): Promise<void> {
  await waitForColor(color, rectangle);
  if (visibleTestWindow) {
    await checkScreenPixels(color, rectangle);
  } else {
    // In these fixtures the point eight units inside the top-left corner of each
    // rectangle lies outside the other rectangle. The GL sample distinguishes them.
    await withFramebufferCenter(rectangle.x + 8, rectangle.y + 8, async () => {
      await browser.waitUntil(
        async () => {
          const [surface] = await graphicsSurfaces();
          return sameColor(surface?.center, color) && sameColor(surface?.corner, BACKGROUND);
        },
        { timeoutMsg: 'the framebuffer did not present the saved rectangle at its document coordinates' },
      );
    });
  }
}

/** The validation host samples the center of its real framebuffer. Resize the
 * placeholder through the normal placement observer to put this point there. */
async function withFramebufferCenter(x: number, y: number, sample: () => Promise<void>): Promise<void> {
  const previous = await browser.execute(
    (selector, width, height) => {
      const canvas = document.querySelector<HTMLElement>(selector);
      if (!canvas) {
        throw new Error('the Designer viewport is missing');
      }
      const style = { width: canvas.style.width, height: canvas.style.height };

      canvas.style.width = `${String(width)}px`;
      canvas.style.height = `${String(height)}px`;
      return style;
    },
    PLACEHOLDER,
    2 * x,
    2 * y,
  );
  try {
    await checkPlacement();
    await sample();
  } finally {
    await browser.execute(
      (selector, style) => {
        const canvas = document.querySelector<HTMLElement>(selector);
        if (canvas) {
          canvas.style.width = style.width;
          canvas.style.height = style.height;
        }
      },
      PLACEHOLDER,
      previous,
    );
    await checkPlacement();
  }
}

async function rectangleScreenBounds(rectangle = SEED): Promise<number[]> {
  return browser.execute(
    (selector, bounds) => {
      const canvas = document.querySelector(selector)?.getBoundingClientRect();
      if (!canvas) {
        throw new Error('the Designer viewport is missing');
      }
      const croppedRight = canvas.width <= bounds.x + bounds.width + 2;
      const croppedBottom = canvas.height <= bounds.y + bounds.height + 2;
      if (croppedRight || croppedBottom) {
        throw new Error('the complete rectangle must be visible for this desktop pixel check');
      }
      return [canvas.x + bounds.x, canvas.y + bounds.y, bounds.width, bounds.height].map((value) =>
        Math.round(value * devicePixelRatio),
      );
    },
    PLACEHOLDER,
    rectangle,
  );
}

async function clickCanvas(x: number, y: number): Promise<void> {
  await browser.waitUntil(
    () =>
      browser.execute(
        (selector, localX, localY) => {
          const canvas = document.querySelector<HTMLButtonElement>(selector);
          if (!canvas || canvas.disabled) {
            return false;
          }
          const bounds = canvas.getBoundingClientRect();
          return canvas === document.elementFromPoint(bounds.x + localX, bounds.y + localY);
        },
        CANVAS,
        x,
        y,
      ),
    { timeoutMsg: 'the canvas did not become the pointer target after the shell overlay closed' },
  );
  const point = await browser.execute(
    (selector, localX, localY) => {
      const canvas = document.querySelector(selector)?.getBoundingClientRect();
      if (!canvas) {
        throw new Error('the Designer viewport is missing');
      }
      return { x: canvas.x + localX, y: canvas.y + localY, scale: devicePixelRatio };
    },
    PLACEHOLDER,
    x,
    y,
  );
  if (visibleTestWindow) {
    const canvas = $(CANVAS);
    await browser.execute((selector) => {
      const element = document.querySelector<HTMLElement>(selector);
      if (!element) {
        throw new Error('the Designer canvas is missing');
      }
      delete element.dataset.testCanvasClick;
      element.addEventListener(
        'click',
        () => {
          element.dataset.testCanvasClick = 'delivered';
        },
        { once: true },
      );
    }, CANVAS);
    const previous = await desktopWindow('Click', [
      Math.round(point.x * point.scale),
      Math.round(point.y * point.scale),
    ]);
    try {
      // Windows queues SendInput. Moving the pointer back sooner can send its button release to another window.
      await expect(canvas).toHaveAttribute('data-test-canvas-click', 'delivered');
    } finally {
      await desktopWindow('RestorePointer', previous.split(',').map(Number));
    }
    return;
  }
  await browser.performActions([
    {
      type: 'pointer',
      id: 'designer-canvas',
      parameters: { pointerType: 'mouse' },
      actions: [
        {
          type: 'pointerMove',
          duration: 0,
          x: Math.round(point.x),
          y: Math.round(point.y),
        },
        { type: 'pointerDown', button: 0 },
        { type: 'pointerUp', button: 0 },
      ],
    },
  ]);
  await browser.releaseActions();
}

async function checkSelectionAnnouncement(expected: string): Promise<void> {
  await browser.waitUntil(
    () =>
      browser.execute(
        (selector, message) => {
          const canvas = document.querySelector(selector);
          const status = document.querySelector('[data-designer-selection][role="status"]');
          if (!canvas || !status) {
            return false;
          }
          const describedBy = canvas.getAttribute('aria-describedby')?.split(/\s+/);
          const announced = status.textContent.trim() === message;
          return describedBy?.includes(status.id) && announced;
        },
        CANVAS,
        expected,
      ),
    { timeoutMsg: `the canvas did not announce "${expected}"` },
  );
}

/** Sample consecutive device pixels across the left edge and verify corner handle visibility. */
async function checkSelectionEdge(selected: boolean, rectangle = SEED): Promise<void> {
  const expected = selected ? [BACKGROUND, OUTLINE, OUTLINE, RED] : [BACKGROUND, BACKGROUND, RED, RED];
  const expectedHandle = selected ? OUTLINE : BACKGROUND;
  await browser.waitUntil(
    async () => {
      const [surface] = await graphicsSurfaces();
      const edgeMatches = JSON.stringify(surface?.outlineEdge) === JSON.stringify(expected);
      const handleMatches = sameColor(surface?.handleCorner, expectedHandle);
      return surface?.visible && edgeMatches && handleMatches;
    },
    { interval: 10, timeoutMsg: 'the native framebuffer did not show the expected selection edge and corner handle' },
  );
  if (visibleTestWindow) {
    const wanted = expected.map(String).join('/');
    const wantedHandles = [expectedHandle, expectedHandle, expectedHandle, expectedHandle].map(String).join('/');
    let sampled = '';
    let sampledHandles = '';
    let bounds: number[] = [];
    try {
      await browser.waitUntil(async () => {
        bounds = await rectangleScreenBounds(rectangle);
        sampled = (await desktopWindow('Edge', bounds)).split(/\r?\n/).join('/');
        sampledHandles = (await desktopWindow('Handle', bounds)).split(/\r?\n/).join('/');
        const edgeMatches = sampled === wanted;
        const handlesMatch = sampledHandles === wantedHandles;
        return edgeMatches && handlesMatch;
      });
    } catch (error) {
      throw new Error(
        `Expected composed edge ${wanted} and handles ${wantedHandles} at ${bounds.join(', ')}. Saw edge ${sampled} and handles ${sampledHandles}.`,
        { cause: error },
      );
    }
  }
}

async function waitForHidden(): Promise<void> {
  await browser.waitUntil(async () => (await graphicsSurfaces()).every((surface) => !surface.visible));
}

async function viewportBounds(): Promise<number[] | null> {
  return browser.execute((selector) => {
    const rect = document.querySelector(selector)?.getBoundingClientRect();
    if (rect === undefined) {
      return null;
    }
    return [rect.x, rect.y, rect.width, rect.height].map((value) => Math.round(value * devicePixelRatio));
  }, PLACEHOLDER);
}

/** The offscreen run checks the GL buffer. The visible Windows run also checks what the compositor displays. */
async function checkScreenPixels(color: readonly number[], rectangle = SEED): Promise<void> {
  if (!visibleTestWindow) {
    return;
  }
  let sampled = '';
  try {
    await browser.waitUntil(async () => {
      const bounds = await rectangleScreenBounds(rectangle);

      sampled = (await desktopWindow('Sample', bounds)).split(/\r?\n/).join(' / ');
      return sampled === [color, color, BACKGROUND, BACKGROUND, BACKGROUND, BACKGROUND].map(String).join(' / ');
    });
  } catch (error) {
    throw new Error(`Expected ${color.join(',')} inside the document edges and charcoal outside. Saw ${sampled}.`, {
      cause: error,
    });
  }
}

async function checkPlacement(): Promise<void> {
  let last = '';
  try {
    await browser.waitUntil(async () => {
      const expected = await viewportBounds();
      const [surface] = await graphicsSurfaces();

      last = JSON.stringify({ expected, surface });
      if (!expected || !surface?.visible) {
        return false;
      }
      const actual = [surface.x, surface.y, surface.width, surface.height];
      return actual.every((value, index) => Math.abs(value - (expected[index] ?? Infinity)) <= 1);
    });
  } catch (error) {
    const minimized = await desktopWindow('Minimized');
    throw new Error(`The native child did not follow the placeholder. Minimized: ${minimized}. ${last}`, {
      cause: error,
    });
  }
}

describe('Designer native viewport', () => {
  let restoreStacking = false;

  async function checkTestWindow(): Promise<void> {
    if (visibleTestWindow) {
      await browser.maximizeWindow();

      restoreStacking = (await desktopWindow('Show')) === 'False';
    } else if (process.platform === 'win32') {
      expect(await desktopWindow('Offscreen')).toBe('True');
    }
  }

  async function restart(): Promise<void> {
    const oldPid = await processId();
    await browser.reloadSession();
    await waitForApp();
    expect(await processId()).not.toBe(oldPid);
    await checkTestWindow();
    await $(ENTRY).click();
  }

  before(async () => {
    await waitForApp();
    await checkTestWindow();
    await setPluginEnabled('designer', true);
    await leaveSettings();
    await $(ENTRY).click();
  });

  beforeEach(async () => {
    if (visibleTestWindow) {
      await desktopWindow('Ready');
    }
  });

  after(async () => {
    if (restoreStacking) {
      await desktopWindow('Restore');
    }
  });

  it('keeps project management available on this platform', async () => {
    await $('[data-designer-projects-empty]').waitForDisplayed();
    if (process.platform === 'win32') {
      const pid = await processId();
      await chooseTrayItem('quit');
      await browser.waitUntil(
        () => {
          try {
            process.kill(pid, 0);
            return false;
          } catch {
            return true;
          }
        },
        { timeoutMsg: 'the validation app must release its SQLite database before the legacy fixture is created' },
      );
      plantLegacyProject();
      await browser.reloadSession();
      await waitForApp();
      await checkTestWindow();
      await $(ENTRY).click();
      await browser.setWindowSize(850, 565);
      await checkFill(RED);
      expect(storedElement('First rectangle')).toMatchObject({ ...SEED, fill: '#ff0000', revision: 1 });
      expect(await $$('[data-designer-hue]').length).toBe(0);
      await expect($(FILL_HEX)).toBeDisabled();
      await expect($(FILL_HEX)).toHaveAttribute('aria-label', 'Fill hex color');
      const originalTheme = await browser.execute(() => document.documentElement.classList.contains('dark'));
      try {
        for (const dark of [false, true]) {
          await browser.execute((enabled) => document.documentElement.classList.toggle('dark', enabled), dark);
          expect(await axeViolations()).toEqual([]);
          await waitForColor(RED);
        }
      } finally {
        await browser.execute((enabled) => document.documentElement.classList.toggle('dark', enabled), originalTheme);
      }
    } else {
      await createProject('First rectangle');
      await waitForShownText('[data-designer-viewport-error]', /available on Windows/u);
      expect(await graphicsSurfaces()).toHaveLength(0);
      await createProject('Second rectangle');
      const selectedName = await $('[data-designer-projects] [aria-current="true"] [data-content]');
      await expect(selectedName).toBeDisplayed();
      expect(await selectedName.getProperty('textContent')).toBe('Second rectangle');
    }
  });

  it('selects and clears the native rectangle with the pointer and keyboard', async function () {
    if (process.platform !== 'win32') {
      this.skip();
    }
    const original = storedElement('First rectangle');
    const selected = 'Rectangle selected. X 64, Y 64, width 240, height 160.';
    const cleared = 'Nothing selected.';
    const canvas = $(CANVAS);
    await expect(canvas).toHaveAttribute('aria-label', 'Project canvas');
    await browser.execute(
      (selector) => document.querySelector<HTMLElement>(selector)?.focus(),
      '[data-designer-zoom-fit]',
    );
    await browser.keys(Key.Tab);
    await expect(canvas).toBeFocused();
    const focusOutline = await browser.execute((selector) => {
      const element = document.querySelector(selector);
      return element && getComputedStyle(element).outlineStyle;
    }, '[data-designer-viewport]');
    expect(focusOutline).toBe('solid');
    await browser.keys(Key.Enter);
    await checkSelectionAnnouncement(selected);
    await checkSelectionEdge(true);
    await browser.keys(Key.Escape);
    await expect(canvas).toBeFocused();
    await checkSelectionAnnouncement(cleared);
    await checkSelectionEdge(false);
    await browser.keys(Key.Space);
    await checkSelectionAnnouncement(selected);
    await clickCanvas(8, 8);
    await checkSelectionAnnouncement(cleared);
    await checkSelectionEdge(false);

    const started = performance.now();
    await clickCanvas(SEED.x + SEED.width / 2, SEED.y + SEED.height / 2);
    await checkSelectionEdge(true);
    console.info(
      `Designer click to observed native outline, including driver round trips: ${(performance.now() - started).toFixed(1)} ms`,
    );
    await expect(canvas).toBeFocused();
    await checkSelectionAnnouncement(selected);
    expect(await axeViolations()).toEqual([]);
    await clickCanvas(8, 8);
    await checkSelectionAnnouncement(cleared);
    await checkSelectionEdge(false);
    expect(storedElement('First rectangle')).toEqual(original);
  });

  it('presents live fill changes, yields to overlays and releases replaced surfaces', async function () {
    if (process.platform !== 'win32') {
      this.skip();
    }
    await checkPlacement();
    // The framebuffer probe needs a full 368 × 288 canvas above the geometry fields.
    await browser.setWindowSize(880, 680);
    await checkPlacement();
    await checkFill(RED);

    const fillHex = $(FILL_HEX);
    const fillError = $(FILL_ERROR);

    await clickCanvas(SEED.x + 8, SEED.y + 8);
    await expect(fillHex).toBeEnabled();
    await expect(fillHex).toHaveValue('#ff0000');

    async function checkLiveHexPreview(): Promise<void> {
      const original = storedElement('First rectangle');
      await fillHex.click();
      await replaceFocusedValue('#00ff00');
      await browser.waitUntil(
        async () => {
          const [surface] = await graphicsSurfaces();
          const visible = surface?.visible === true;
          return visible && sameColor(surface.center, GREEN) && sameColor(surface.corner, BACKGROUND);
        },
        { interval: 10, timeoutMsg: 'the native surface center did not present the live hex fill preview' },
      );
      expect(storedElement('First rectangle')).toEqual(original);
      await browser.keys(Key.Enter);
      await browser.waitUntil(() => storedElement('First rectangle').revision === Number(original.revision) + 1);
      expect(storedElement('First rectangle')).toMatchObject({ fill: '#00ff00' });
    }

    await withFramebufferCenter(SEED.x + SEED.width / 2, SEED.y + SEED.height / 2, checkLiveHexPreview);

    // Invalid hex refuses commit, shows an error message and keeps stored fill unchanged.
    const confirmedGreen = storedElement('First rectangle');
    await fillHex.click();
    await replaceFocusedValue('not-hex');
    await browser.keys(Key.Enter);
    await expect(fillHex).toHaveAttribute('aria-invalid', 'true');
    await expect(fillError).toHaveAttribute('aria-hidden', 'false');
    expect(storedElement('First rectangle')).toEqual(confirmedGreen);
    await browser.keys(Key.Escape);
    await expect(fillHex).toHaveValue('#00ff00');
    await expect(fillHex).toHaveAttribute('aria-invalid', 'false');

    // Preset swatch commits canonical blue.
    await $('[data-designer-fill-swatch="#0000ff"]').click();
    await checkFill(BLUE);
    await browser.waitUntil(() => storedElement('First rectangle').fill === '#0000ff');
    await browser.keys([Key.Ctrl, 'k']);
    await $('[role="dialog"]').waitForDisplayed();
    await waitForHidden();
    await browser.keys(Key.Escape);
    await checkFill(BLUE);

    await $(ADD).click();
    await $('#designer-name').waitForDisplayed();
    await waitForHidden();
    await browser.keys(Key.Escape);
    await checkFill(BLUE);
    await clickCanvas(SEED.x + 8, SEED.y + 8);
    await checkSelectionAnnouncement('Rectangle selected. X 64, Y 64, width 240, height 160.');
    await createProject('Second rectangle');
    await checkFill(RED);
    await checkSelectionAnnouncement('Nothing selected.');
    await clickCanvas(SEED.x + 8, SEED.y + 8);
    await $('[data-designer-fill-swatch="#f97316"]').click();
    await checkFill(ORANGE);
    await clickWithText('[data-designer-projects] button', 'First rectangle');
    await checkFill(BLUE);
    await checkSelectionAnnouncement('Nothing selected.');
    expect(await graphicsSurfaces()).toHaveLength(1);
    await openSettings('plugins.settings');
    await browser.waitUntil(async () => (await graphicsSurfaces()).length === 0);
    await leaveSettings();
    await $(ENTRY).click();
    await checkFill(BLUE);
    const conversation = await seedConversation(1);
    const withPanel = new URL(await browser.getUrl());
    withPanel.searchParams.set('panel', `chat.conversation:${conversation}`);
    await browser.url(withPanel.toString());
    await $('[data-side-panels]').waitForDisplayed();
    await browser.setWindowSize(800, 760);
    await browser.waitUntil(() =>
      browser.execute((selector) => document.querySelector(selector)?.closest('[inert]') != null, PLACEHOLDER),
    );
    await waitForHidden();
    await $('[data-side-panels] [data-conversation-actions]').click();
    await $('[data-dropdown-menu-content]').waitForDisplayed();
    await waitForHidden();
    await browser.keys(Key.Escape);
    await $('[data-side-panel-close]').click();
    await waitForGone('[data-side-panels]');
    // The full navigation that opened the panel selected the newest project again.
    await checkFill(ORANGE);
    await clickWithText('[data-designer-projects] button', 'First rectangle');
    await browser.setWindowSize(1050, 740);
    await checkFill(BLUE);
  });

  it('previews geometry while typing and keeps invalid and cancelled edits out of the store', async function () {
    if (process.platform !== 'win32') {
      this.skip();
    }
    await createProject(GEOMETRY_REFERENCE);
    await $(CANVAS).waitForEnabled();
    await clickCanvas(SEED.x + 8, SEED.y + 8);
    await $('[data-designer-fill-swatch="#00ff00"]').click();
    await checkFill(GREEN);
    await createProject(GEOMETRY_PROJECT);
    await $(CANVAS).waitForEnabled();
    await checkFill(RED);
    const original = storedElement(GEOMETRY_PROJECT);
    for (const name of GEOMETRY_FIELDS) {
      await expect($(geometryField(name))).toBeDisabled();
      await expect($(geometryField(name))).toHaveValue('');
    }
    await expect($(FILL_HEX)).toBeDisabled();
    await expect($(FILL_HEX)).toHaveValue('');
    await clickCanvas(SEED.x + 8, SEED.y + 8);
    await checkSelectionAnnouncement('Rectangle selected. X 64, Y 64, width 240, height 160.');
    await browser.keys(Key.Tab);
    const xField = $(geometryField('x'));
    await expect(xField).toBeFocused();

    const moved = { ...SEED, x: SECOND_RECTANGLE.x };

    async function checkPreview(rectangle: typeof SEED): Promise<void> {
      await waitForColor(RED, rectangle);
      await checkSelectionEdge(true, rectangle);
      await checkScreenPixels(RED, rectangle);
      expect(storedElement(GEOMETRY_PROJECT)).toEqual(original);
    }

    async function editX(): Promise<void> {
      await replaceFocusedValue(String(moved.x));
      await checkPreview(moved);
      await replaceFocusedValue('-');
      await expect(xField).toHaveValue('-');
      await checkPreview(SEED);
      await replaceFocusedValue('32768');
      await expect(xField).toHaveValue('32768');
      await browser.keys(Key.Enter);
      await expect(xField).toHaveAttribute('aria-invalid', 'true');
      await expect(xField).toHaveValue('32768');
      const errorId = await xField.getAttribute('aria-describedby');
      const described = await browser.execute((references) => {
        const ids = references?.split(/\s+/) ?? [];
        return ids.some((id) => Boolean(document.getElementById(id)?.textContent.trim()));
      }, errorId);
      expect(described).toBe(true);
      await checkPreview(SEED);
      await replaceFocusedValue(String(moved.x));
      await checkPreview(moved);
      await browser.keys(Key.Escape);
      await expect(xField).toHaveValue(String(SEED.x));
      await expect(xField).toBeFocused();
      await checkPreview(SEED);
    }

    if (visibleTestWindow) {
      await editX();
    } else {
      // This point changes between background and fill as the left edge moves.
      await withFramebufferCenter(moved.x + 8, SEED.y + 40, editX);
    }
    await xField.click();
    await replaceFocusedValue(String(moved.x));
    await $(ADD).click();
    await $('#designer-name').waitForDisplayed();
    await waitForHidden();
    await browser.keys(Key.Escape);
    await expect(xField).toHaveValue(String(SEED.x));
    expect(storedElement(GEOMETRY_PROJECT)).toEqual(original);

    await xField.click();
    await replaceFocusedValue(String(moved.x));
    await clickWithText('[data-designer-projects] button', GEOMETRY_REFERENCE);
    await checkFill(GREEN);
    expect(storedElement(GEOMETRY_PROJECT)).toEqual(original);
    await clickWithText('[data-designer-projects] button', GEOMETRY_PROJECT);
    await checkFill(RED);
    await checkSelectionAnnouncement('Nothing selected.');
  });

  it('saves each completed geometry field once and restores both projects after reload and restart', async function () {
    if (process.platform !== 'win32') {
      this.skip();
    }
    await clickWithText('[data-designer-projects] button', GEOMETRY_PROJECT);
    await clickCanvas(SEED.x + 8, SEED.y + 8);
    const original = storedElement(GEOMETRY_PROJECT);
    const initialRevision = Number(original.revision);

    async function enterField(name: keyof typeof SEED): Promise<void> {
      await expect($(geometryField(name))).toBeFocused();
      await replaceFocusedValue(String(SECOND_RECTANGLE[name]));
    }

    async function checkRevision(edits: number): Promise<void> {
      await browser.waitUntil(() => storedElement(GEOMETRY_PROJECT).revision === initialRevision + edits);
    }

    const xField = $(geometryField('x'));
    await xField.click();
    await enterField('x');
    const database = openValidationStore();
    try {
      database.exec(
        "CREATE TRIGGER designer_test_refuse_geometry BEFORE UPDATE OF x ON designer_elements BEGIN SELECT RAISE(ABORT, 'test fault'); END",
      );
      try {
        await browser.keys(Key.Enter);
        await $(DOCUMENT_ERROR).waitForDisplayed();
        await expect(xField).toHaveValue(String(SEED.x));
        await checkSelectionEdge(true);
        await checkScreenPixels(RED);
        expect(storedElement(GEOMETRY_PROJECT)).toEqual(original);
      } finally {
        database.exec('DROP TRIGGER designer_test_refuse_geometry');
      }
    } finally {
      database.close();
    }
    await $(`${DOCUMENT_ERROR} button`).click();
    await waitForGone(DOCUMENT_ERROR);
    await checkRevision(1);
    await xField.click();
    await browser.keys(Key.Tab);
    await enterField('y');
    await browser.keys(Key.Tab);
    await checkRevision(2);
    await enterField('width');
    await browser.keys(Key.Enter);
    await checkRevision(3);
    await browser.keys(Key.Tab);
    await enterField('height');
    // This click commits on blur and lands inside the old height, beyond the preview's bottom edge.
    await clickCanvas(SECOND_RECTANGLE.x + 8, SECOND_RECTANGLE.y + SECOND_RECTANGLE.height + 8);
    await checkRevision(4);
    await checkSelectionAnnouncement('Nothing selected.');
    await clickCanvas(SECOND_RECTANGLE.x + 8, SECOND_RECTANGLE.y + 8);
    await checkSelectionAnnouncement('Rectangle selected. X 47, Y 87, width 190, height 118.');
    await checkSelectionEdge(true, SECOND_RECTANGLE);
    const first = storedElement(GEOMETRY_REFERENCE);
    const second = storedElement(GEOMETRY_PROJECT);
    expect(first).toMatchObject({ ...SEED, fill: '#00ff00' });
    expect(second).toMatchObject({ ...original, ...SECOND_RECTANGLE, revision: initialRevision + 4 });
    expect(first.id).not.toBe(second.id);

    async function checkBoth(): Promise<void> {
      await clickWithText('[data-designer-projects] button', GEOMETRY_PROJECT);
      await checkFill(RED, SECOND_RECTANGLE);
      await clickCanvas(SECOND_RECTANGLE.x + 8, SECOND_RECTANGLE.y + 8);
      for (const name of GEOMETRY_FIELDS) {
        await expect($(geometryField(name))).toHaveValue(String(SECOND_RECTANGLE[name]));
      }
      await clickWithText('[data-designer-projects] button', GEOMETRY_REFERENCE);
      await checkFill(GREEN);
      expect(storedElement(GEOMETRY_REFERENCE)).toEqual(first);
      expect(storedElement(GEOMETRY_PROJECT)).toEqual(second);
    }

    await browser.refresh();
    await waitForApp();
    await $(ENTRY).click();
    await checkBoth();
    await restart();
    await checkBoth();
  });

  it('moves the rectangle by dragging and arrow keys with clamping, cancel recovery and single writes', async function () {
    if (process.platform !== 'win32') {
      this.skip();
    }
    await createProject(MOVE_PROJECT);
    await $(CANVAS).waitForEnabled();
    await checkFill(RED);

    async function canvasPoint(
      localX: number,
      localY: number,
    ): Promise<{ left: number; top: number; x: number; y: number }> {
      return browser.execute(
        (selector, dx, dy) => {
          const canvas = document.querySelector(selector)?.getBoundingClientRect();
          if (!canvas) {
            throw new Error('the Designer viewport is missing');
          }
          return {
            left: canvas.x,
            top: canvas.y,
            x: Math.round(canvas.x + dx),
            y: Math.round(canvas.y + dy),
          };
        },
        PLACEHOLDER,
        localX,
        localY,
      );
    }

    async function startPointerDrag(
      startX: number,
      startY: number,
      moveX: number,
      moveY: number,
      bypassSnap = false,
    ): Promise<void> {
      await browser.waitUntil(
        () =>
          browser.execute(
            (selector, x, y) => {
              const target = document.querySelector<HTMLButtonElement>(selector);
              if (!target || target.disabled) {
                return false;
              }
              return target === document.elementFromPoint(x, y);
            },
            CANVAS,
            startX,
            startY,
          ),
        { timeoutMsg: 'the canvas did not become the pointer target before dragging' },
      );
      await browser.performActions([
        ...(bypassSnap
          ? [
              {
                actions: [{ type: 'keyDown' as const, value: Key.Control }],
                id: 'designer-move-key',
                type: 'key' as const,
              },
            ]
          : []),
        {
          type: 'pointer',
          id: 'designer-move',
          parameters: { pointerType: 'mouse' },
          actions: [
            ...(bypassSnap ? [{ duration: 0, type: 'pause' as const }] : []),
            {
              type: 'pointerMove',
              duration: 0,
              x: startX,
              y: startY,
            },
            { type: 'pointerDown', button: 0 },
            {
              type: 'pointerMove',
              duration: 0,
              x: moveX,
              y: moveY,
            },
          ],
        },
      ]);
    }

    const xField = $(geometryField('x'));
    const yField = $(geometryField('y'));
    const widthField = $(geometryField('width'));
    const canvas = $(CANVAS);
    const original = storedElement(MOVE_PROJECT);
    const baseRevision = Number(original.revision);

    // 1. A 2 CSS pixel drag selects the rectangle without moving it or writing to the store.
    const grab = await canvasPoint(SEED.x + 24, SEED.y + 24);
    try {
      await startPointerDrag(grab.x, grab.y, grab.x + 2, grab.y);
      await browser.performActions([
        {
          type: 'pointer',
          id: 'designer-move',
          parameters: { pointerType: 'mouse' },
          actions: [{ type: 'pointerUp', button: 0 }],
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await checkSelectionAnnouncement('Rectangle selected. X 64, Y 64, width 240, height 160.');
    await checkSelectionEdge(true, SEED);
    expect(storedElement(MOVE_PROJECT)).toEqual(original);

    // 2. Escape during a drag restores the starting position without writing.
    const previewOffset = { dx: 36, dy: 12 };
    const escapedPreview = { ...SEED, x: SEED.x + previewOffset.dx, y: SEED.y + previewOffset.dy };
    try {
      await startPointerDrag(grab.x, grab.y, grab.x + previewOffset.dx, grab.y + previewOffset.dy);
      await expect(xField).toHaveValue(String(escapedPreview.x));
      await expect(yField).toHaveValue(String(escapedPreview.y));
      await checkSelectionEdge(true, escapedPreview);
      await checkScreenPixels(RED, escapedPreview);
      expect(storedElement(MOVE_PROJECT)).toEqual(original);
      await browser.keys(Key.Escape);
      await expect(xField).toHaveValue(String(SEED.x));
      await expect(yField).toHaveValue(String(SEED.y));
      await checkSelectionEdge(true, SEED);
    } finally {
      await browser.releaseActions();
    }
    expect(storedElement(MOVE_PROJECT)).toEqual(original);
    await checkSelectionAnnouncement('Rectangle selected. X 64, Y 64, width 240, height 160.');

    // 3. Lost pointer capture before release restores the starting position without writing.
    await browser.execute((selector) => {
      const target = document.querySelector<HTMLElement>(selector);
      if (!target) {
        throw new Error('the Designer canvas is missing');
      }
      target.addEventListener(
        'pointerdown',
        (event) => {
          target.dataset.testPointerId = String(event.pointerId);
        },
        { once: true },
      );
    }, CANVAS);
    try {
      await startPointerDrag(grab.x, grab.y, grab.x + previewOffset.dx, grab.y + previewOffset.dy);
      await expect(xField).toHaveValue(String(escapedPreview.x));
      await checkSelectionEdge(true, escapedPreview);
      await browser.execute((selector) => {
        const target = document.querySelector<HTMLElement>(selector);
        const id = Number(target?.dataset.testPointerId);
        if (!target || !Number.isFinite(id)) {
          throw new Error('the active pointer ID was not recorded');
        }
        target.releasePointerCapture(id);
      }, CANVAS);
      // Chromium processes pending pointer capture release on the next pointer event.
      await browser.performActions([
        {
          type: 'pointer',
          id: 'designer-move',
          parameters: { pointerType: 'mouse' },
          actions: [
            {
              type: 'pointerMove',
              duration: 0,
              x: grab.x + previewOffset.dx + 4,
              y: grab.y + previewOffset.dy,
            },
          ],
        },
      ]);
      await expect(xField).toHaveValue(String(SEED.x));
      await expect(yField).toHaveValue(String(SEED.y));
      await checkSelectionEdge(true, SEED);
    } finally {
      await browser.releaseActions();
    }
    expect(storedElement(MOVE_PROJECT)).toEqual(original);

    // 4. Opening a covering overlay during a drag cancels it without writing.
    try {
      await startPointerDrag(grab.x, grab.y, grab.x + previewOffset.dx, grab.y + previewOffset.dy);
      await expect(xField).toHaveValue(String(escapedPreview.x));
      await browser.keys([Key.Ctrl, 'k']);
      await $('[role="dialog"]').waitForDisplayed();
      await waitForHidden();
      await browser.keys(Key.Escape);
      await waitForGone('[role="dialog"]');
      await expect(xField).toHaveValue(String(SEED.x));
      await checkSelectionEdge(true, SEED);
    } finally {
      await browser.releaseActions();
    }
    expect(storedElement(MOVE_PROJECT)).toEqual(original);

    // 5. Dragging live and releasing commits once and updates the native pixels and announcement.
    const dragged = { ...SEED, x: SEED.x + 28, y: SEED.y + 18 };
    try {
      await startPointerDrag(grab.x, grab.y, grab.x + 28, grab.y + 18, true);
      await expect(xField).toHaveValue(String(dragged.x));
      await expect(yField).toHaveValue(String(dragged.y));
      await checkSelectionEdge(true, dragged);
      await checkScreenPixels(RED, dragged);
      expect(storedElement(MOVE_PROJECT)).toEqual(original);
      await browser.performActions([
        {
          type: 'pointer',
          id: 'designer-move',
          parameters: { pointerType: 'mouse' },
          actions: [{ type: 'pointerUp', button: 0 }],
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => storedElement(MOVE_PROJECT).revision === baseRevision + 1);
    expect(storedElement(MOVE_PROJECT)).toMatchObject({ ...dragged, revision: baseRevision + 1 });
    await checkSelectionAnnouncement('Rectangle selected. X 92, Y 82, width 240, height 160.');
    await checkSelectionEdge(true, dragged);

    // 6. Pointer capture keeps a drag coherent when releasing outside the viewport bounds.
    const secondGrab = await canvasPoint(dragged.x + 24, dragged.y + 24);
    const outsideX = Math.max(8, Math.round(secondGrab.left - 20));
    const outsideDx = outsideX - secondGrab.x;
    const outsideMoved = { ...dragged, x: dragged.x + outsideDx, y: dragged.y + 10 };
    try {
      await startPointerDrag(secondGrab.x, secondGrab.y, outsideX, secondGrab.y + 10, true);
      await expect(xField).toHaveValue(String(outsideMoved.x));
      await expect(yField).toHaveValue(String(outsideMoved.y));
      expect(storedElement(MOVE_PROJECT).revision).toBe(baseRevision + 1);
      await browser.performActions([
        {
          type: 'pointer',
          id: 'designer-move',
          parameters: { pointerType: 'mouse' },
          actions: [{ type: 'pointerUp', button: 0 }],
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => storedElement(MOVE_PROJECT).revision === baseRevision + 2);
    expect(storedElement(MOVE_PROJECT)).toMatchObject({ ...outsideMoved, revision: baseRevision + 2 });
    await checkSelectionAnnouncement(
      `Rectangle selected. X ${String(outsideMoved.x)}, Y ${String(outsideMoved.y)}, width 240, height 160.`,
    );

    // 7. A run of arrow keys (1 unit and Shift 10 units) writes once.
    await browser.execute((selector) => document.querySelector<HTMLElement>(selector)?.focus(), CANVAS);
    await expect(canvas).toBeFocused();
    try {
      await browser.performActions([
        {
          type: 'key',
          id: 'designer-nudge',
          actions: [
            { type: 'keyDown', value: Key.ArrowRight },
            { type: 'keyUp', value: Key.ArrowRight },
            { type: 'keyDown', value: Key.ArrowRight },
            { type: 'keyUp', value: Key.ArrowRight },
            { type: 'keyDown', value: Key.ArrowRight },
            { type: 'keyUp', value: Key.ArrowRight },
            { type: 'keyDown', value: Key.Shift },
            { type: 'keyDown', value: Key.ArrowDown },
            { type: 'keyUp', value: Key.ArrowDown },
            { type: 'keyUp', value: Key.Shift },
            { type: 'keyDown', value: Key.ArrowLeft },
            { type: 'keyUp', value: Key.ArrowLeft },
          ],
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    const nudged = { ...outsideMoved, x: outsideMoved.x + 2, y: outsideMoved.y + 10 };
    await expect(xField).toHaveValue(String(nudged.x));
    await expect(yField).toHaveValue(String(nudged.y));
    await browser.waitUntil(() => storedElement(MOVE_PROJECT).revision === baseRevision + 3);
    expect(storedElement(MOVE_PROJECT)).toMatchObject({ ...nudged, revision: baseRevision + 3 });
    await checkSelectionAnnouncement(
      `Rectangle selected. X ${String(nudged.x)}, Y ${String(nudged.y)}, width 240, height 160.`,
    );

    // 8. Dragging past the left document bound clamps at -32768 and commits once.
    await xField.click();
    await replaceFocusedValue('-32760');
    await browser.keys(Key.Enter);
    await browser.waitUntil(() => storedElement(MOVE_PROJECT).revision === baseRevision + 4);
    await widthField.click();
    await replaceFocusedValue('32900');
    await browser.keys(Key.Enter);
    await browser.waitUntil(() => storedElement(MOVE_PROJECT).revision === baseRevision + 5);

    const clampGrab = await canvasPoint(60, nudged.y + 24);
    try {
      await startPointerDrag(clampGrab.x, clampGrab.y, clampGrab.x - 40, clampGrab.y);
      await expect(xField).toHaveValue('-32768');
      await browser.performActions([
        {
          type: 'pointer',
          id: 'designer-move',
          parameters: { pointerType: 'mouse' },
          actions: [{ type: 'pointerUp', button: 0 }],
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => storedElement(MOVE_PROJECT).revision === baseRevision + 6);
    expect(storedElement(MOVE_PROJECT)).toMatchObject({
      height: 160,
      revision: baseRevision + 6,
      width: 32900,
      x: -32768,
      y: nudged.y,
    });
    await checkSelectionAnnouncement(`Rectangle selected. X -32768, Y ${String(nudged.y)}, width 32900, height 160.`);

    // Reloading restores the saved position.
    await browser.refresh();
    await waitForApp();
    await $(ENTRY).click();
    await clickWithText('[data-designer-projects] button', MOVE_PROJECT);
    await clickCanvas(60, nudged.y + 24);
    await expect(xField).toHaveValue('-32768');
    await expect(yField).toHaveValue(String(nudged.y));
  });

  it('resizes the rectangle from corners and edges with Shift, Alt, minimum clamping and cancel recovery', async function () {
    if (process.platform !== 'win32') {
      this.skip();
    }
    await createProject(RESIZE_PROJECT);
    await $(CANVAS).waitForEnabled();
    await checkFill(RED);

    interface ResizePoint {
      x: number;
      y: number;
    }

    interface ResizeKeyModifiers {
      alt?: boolean;
      ctrl?: boolean;
      shift?: boolean;
    }

    async function canvasPoint(localX: number, localY: number): Promise<ResizePoint> {
      return browser.execute(
        (selector, dx, dy) => {
          const canvas = document.querySelector(selector)?.getBoundingClientRect();
          if (!canvas) {
            throw new Error('the Designer viewport is missing');
          }
          return {
            x: Math.round(canvas.x + dx),
            y: Math.round(canvas.y + dy),
          };
        },
        PLACEHOLDER,
        localX,
        localY,
      );
    }

    async function dragHandle(
      startX: number,
      startY: number,
      moveX: number,
      moveY: number,
      modifiers: ResizeKeyModifiers = {},
    ): Promise<void> {
      const keyDowns = [
        ...(modifiers.ctrl ? [{ type: 'keyDown' as const, value: Key.Control }] : []),
        ...(modifiers.shift ? [{ type: 'keyDown' as const, value: Key.Shift }] : []),
        ...(modifiers.alt ? [{ type: 'keyDown' as const, value: Key.Alt }] : []),
      ];
      const waitForKeys = keyDowns.map(() => ({ duration: 0, type: 'pause' as const }));
      await browser.performActions([
        ...(keyDowns.length > 0 ? [{ actions: keyDowns, id: 'designer-resize-keys', type: 'key' as const }] : []),
        {
          actions: [
            ...waitForKeys,
            {
              duration: 0,
              type: 'pointerMove',
              x: startX,
              y: startY,
            },
            { button: 0, type: 'pointerDown' },
            {
              duration: 0,
              type: 'pointerMove',
              x: moveX,
              y: moveY,
            },
          ],
          id: 'designer-resize',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    }

    async function releaseHandle(): Promise<void> {
      await browser.performActions([
        {
          actions: [{ button: 0, type: 'pointerUp' }],
          id: 'designer-resize',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    }

    const xField = $(geometryField('x'));
    const yField = $(geometryField('y'));
    const widthField = $(geometryField('width'));
    const heightField = $(geometryField('height'));
    const canvas = $(CANVAS);
    const original = storedElement(RESIZE_PROJECT);
    const baseRevision = Number(original.revision);

    // Select the seeded rectangle and confirm handles and hover cursors appear.
    await clickCanvas(SEED.x + 24, SEED.y + 24);
    await checkSelectionEdge(true, SEED);

    const seStart = await canvasPoint(SEED.x + SEED.width, SEED.y + SEED.height);
    const eastStart = await canvasPoint(SEED.x + SEED.width, SEED.y + SEED.height / 2);
    try {
      await browser.performActions([
        {
          actions: [
            {
              duration: 0,
              type: 'pointerMove',
              x: seStart.x,
              y: seStart.y,
            },
          ],
          id: 'designer-hover',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
      await expect(canvas).toHaveAttribute('data-designer-cursor', 'nwse-resize');

      await browser.performActions([
        {
          actions: [
            {
              duration: 0,
              type: 'pointerMove',
              x: eastStart.x,
              y: eastStart.y,
            },
          ],
          id: 'designer-hover',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
      await expect(canvas).toHaveAttribute('data-designer-cursor', 'ew-resize');
    } finally {
      await browser.releaseActions();
    }

    // 1. Clicking the outer half of a corner handle with 2 CSS px jitter keeps selection and writes nothing.
    const nwOuter = await canvasPoint(SEED.x - 3, SEED.y - 3);
    try {
      await dragHandle(nwOuter.x, nwOuter.y, nwOuter.x - 2, nwOuter.y);
      await releaseHandle();
    } finally {
      await browser.releaseActions();
    }
    await checkSelectionEdge(true, SEED);
    expect(storedElement(RESIZE_PROJECT)).toEqual(original);

    // 2. Corner resize from SE keeps NW anchored and commits once (Ctrl bypasses canvas-center snapping).
    const afterSe = {
      height: 180,
      width: 280,
      x: 64,
      y: 64,
    };
    try {
      await dragHandle(seStart.x, seStart.y, seStart.x + 40, seStart.y + 20, { ctrl: true });
      await expect(widthField).toHaveValue(String(afterSe.width));
      await expect(heightField).toHaveValue(String(afterSe.height));
      await checkSelectionEdge(true, afterSe);
      await checkScreenPixels(RED, afterSe);
      expect(storedElement(RESIZE_PROJECT)).toEqual(original);
      await releaseHandle();
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => storedElement(RESIZE_PROJECT).revision === baseRevision + 1);
    expect(storedElement(RESIZE_PROJECT)).toMatchObject({ ...afterSe, revision: baseRevision + 1 });

    // 3. Dragging NW past the SE anchor clamps to 1x1 without inverting, and Escape restores start without writing.
    const nwAfterSe = await canvasPoint(afterSe.x, afterSe.y);
    try {
      await dragHandle(nwAfterSe.x, nwAfterSe.y, nwAfterSe.x + 360, nwAfterSe.y + 260);
      await expect(xField).toHaveValue(String(afterSe.x + afterSe.width - 1));
      await expect(yField).toHaveValue(String(afterSe.y + afterSe.height - 1));
      await expect(widthField).toHaveValue('1');
      await expect(heightField).toHaveValue('1');
      await browser.keys(Key.Escape);
      await expect(xField).toHaveValue(String(afterSe.x));
      await expect(yField).toHaveValue(String(afterSe.y));
      await expect(widthField).toHaveValue(String(afterSe.width));
      await expect(heightField).toHaveValue(String(afterSe.height));
      await checkSelectionEdge(true, afterSe);
    } finally {
      await browser.releaseActions();
    }
    expect(storedElement(RESIZE_PROJECT).revision).toBe(baseRevision + 1);

    // 4. Corner resize from NW keeps SE anchored at (344, 244) and commits once.
    const afterNw = {
      height: 190,
      width: 294,
      x: 50,
      y: 54,
    };
    try {
      await dragHandle(nwAfterSe.x, nwAfterSe.y, nwAfterSe.x - 14, nwAfterSe.y - 10);
      await expect(xField).toHaveValue(String(afterNw.x));
      await expect(yField).toHaveValue(String(afterNw.y));
      await expect(widthField).toHaveValue(String(afterNw.width));
      await expect(heightField).toHaveValue(String(afterNw.height));
      await releaseHandle();
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => storedElement(RESIZE_PROJECT).revision === baseRevision + 2);
    expect(storedElement(RESIZE_PROJECT)).toMatchObject({ ...afterNw, revision: baseRevision + 2 });

    // 5. Edge resize from E resizes width alone (ignoring Y motion) and commits once.
    const eastEdge = await canvasPoint(afterNw.x + afterNw.width, afterNw.y + afterNw.height / 2);
    const afterEast = {
      height: 190,
      width: 240,
      x: 50,
      y: 54,
    };
    try {
      await dragHandle(eastEdge.x, eastEdge.y, eastEdge.x - 54, eastEdge.y + 60);
      await expect(xField).toHaveValue(String(afterEast.x));
      await expect(yField).toHaveValue(String(afterEast.y));
      await expect(widthField).toHaveValue(String(afterEast.width));
      await expect(heightField).toHaveValue(String(afterEast.height));
      await releaseHandle();
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => storedElement(RESIZE_PROJECT).revision === baseRevision + 3);
    expect(storedElement(RESIZE_PROJECT)).toMatchObject({ ...afterEast, revision: baseRevision + 3 });

    // 6. Edge resize from N resizes Y and height alone and commits once.
    const northEdge = await canvasPoint(afterEast.x + afterEast.width / 2, afterEast.y);
    const afterNorth = {
      height: 160,
      width: 240,
      x: 50,
      y: 84,
    };
    try {
      await dragHandle(northEdge.x, northEdge.y, northEdge.x + 40, northEdge.y + 30);
      await expect(xField).toHaveValue(String(afterNorth.x));
      await expect(yField).toHaveValue(String(afterNorth.y));
      await expect(widthField).toHaveValue(String(afterNorth.width));
      await expect(heightField).toHaveValue(String(afterNorth.height));
      await releaseHandle();
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => storedElement(RESIZE_PROJECT).revision === baseRevision + 4);
    expect(storedElement(RESIZE_PROJECT)).toMatchObject({ ...afterNorth, revision: baseRevision + 4 });

    // 7. Shift-constrained resize from SE keeps the 3:2 aspect ratio (240x160 -> 300x200).
    const seConstrained = await canvasPoint(afterNorth.x + afterNorth.width, afterNorth.y + afterNorth.height);
    const afterShift = {
      height: 200,
      width: 300,
      x: 50,
      y: 84,
    };
    try {
      await dragHandle(seConstrained.x, seConstrained.y, seConstrained.x + 60, seConstrained.y + 10, { shift: true });
      await expect(widthField).toHaveValue(String(afterShift.width));
      await expect(heightField).toHaveValue(String(afterShift.height));
      await checkSelectionEdge(true, afterShift);
      await releaseHandle();
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => storedElement(RESIZE_PROJECT).revision === baseRevision + 5);
    expect(storedElement(RESIZE_PROJECT)).toMatchObject({ ...afterShift, revision: baseRevision + 5 });

    // 8. Alt-centered edge resize from E keeps center X=200 and Y/height untouched (300 -> 240, x: 50 -> 80).
    const eastCentered = await canvasPoint(afterShift.x + afterShift.width, afterShift.y + afterShift.height / 2);
    const afterAlt = {
      height: 200,
      width: 240,
      x: 80,
      y: 84,
    };
    try {
      await dragHandle(eastCentered.x, eastCentered.y, eastCentered.x - 30, eastCentered.y, { alt: true });
      await expect(xField).toHaveValue(String(afterAlt.x));
      await expect(widthField).toHaveValue(String(afterAlt.width));
      await expect(yField).toHaveValue(String(afterAlt.y));
      await expect(heightField).toHaveValue(String(afterAlt.height));
      await releaseHandle();
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => storedElement(RESIZE_PROJECT).revision === baseRevision + 6);
    expect(storedElement(RESIZE_PROJECT)).toMatchObject({ ...afterAlt, revision: baseRevision + 6 });

    // 9. Shift+Alt combined corner resize from SE keeps center (200, 184) and 6:5 ratio (240x200 -> 300x250).
    const seBoth = await canvasPoint(afterAlt.x + afterAlt.width, afterAlt.y + afterAlt.height);
    const afterBoth = {
      height: 250,
      width: 300,
      x: 50,
      y: 59,
    };
    try {
      await dragHandle(seBoth.x, seBoth.y, seBoth.x + 30, seBoth.y + 5, { alt: true, shift: true });
      await expect(xField).toHaveValue(String(afterBoth.x));
      await expect(yField).toHaveValue(String(afterBoth.y));
      await expect(widthField).toHaveValue(String(afterBoth.width));
      await expect(heightField).toHaveValue(String(afterBoth.height));
      await checkSelectionEdge(true, afterBoth);
      await checkScreenPixels(RED, afterBoth);
      await releaseHandle();
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => storedElement(RESIZE_PROJECT).revision === baseRevision + 7);
    expect(storedElement(RESIZE_PROJECT)).toMatchObject({ ...afterBoth, revision: baseRevision + 7 });
    await checkSelectionAnnouncement('Rectangle selected. X 50, Y 59, width 300, height 250.');

    // Reloading restores the final resized rectangle.
    await browser.refresh();
    await waitForApp();
    await $(ENTRY).click();
    await clickWithText('[data-designer-projects] button', RESIZE_PROJECT);
    await clickCanvas(afterBoth.x + 24, afterBoth.y + 24);
    await expect(xField).toHaveValue(String(afterBoth.x));
    await expect(yField).toHaveValue(String(afterBoth.y));
    await expect(widthField).toHaveValue(String(afterBoth.width));
    await expect(heightField).toHaveValue(String(afterBoth.height));
    await checkSelectionEdge(true, afterBoth);
  });

  it('undoes and redoes ten mixed edits, keeps projects separate and resets history on reload', async function () {
    if (process.platform !== 'win32') {
      this.skip();
    }
    await createProject(HISTORY_PROJECT);
    await $(CANVAS).waitForEnabled();
    await checkFill(RED);

    const undoButton = $('[data-designer-undo]');
    const redoButton = $('[data-designer-redo]');
    const xField = $(geometryField('x'));
    const yField = $(geometryField('y'));
    const widthField = $(geometryField('width'));
    const heightField = $(geometryField('height'));

    await expect(undoButton).toBeDisabled();
    await expect(redoButton).toBeDisabled();

    await clickCanvas(SEED.x + 24, SEED.y + 24);
    await checkSelectionEdge(true, SEED);

    const baseRevision = Number(storedElement(HISTORY_PROJECT).revision);
    const fillHex = $(FILL_HEX);
    const states = [
      {
        fill: '#ff0000',
        height: SEED.height,
        width: SEED.width,
        x: SEED.x,
        y: SEED.y,
      },
    ];

    const commitField = async (field: keyof typeof SEED, value: string, expectedRev: number) => {
      await $(geometryField(field)).click();
      await replaceFocusedValue(value);
      await browser.keys(Key.Enter);
      await browser.waitUntil(() => storedElement(HISTORY_PROJECT).revision === expectedRev);
      const saved = storedElement(HISTORY_PROJECT);
      states.push({
        fill: String(saved.fill),
        height: Number(saved.height),
        width: Number(saved.width),
        x: Number(saved.x),
        y: Number(saved.y),
      });
    };

    const commitFill = async (hex: string, expectedRev: number) => {
      await $(`[data-designer-fill-swatch="${hex}"]`).click();
      await browser.waitUntil(() => storedElement(HISTORY_PROJECT).revision === expectedRev);
      const saved = storedElement(HISTORY_PROJECT);
      states.push({
        fill: String(saved.fill),
        height: Number(saved.height),
        width: Number(saved.width),
        x: Number(saved.x),
        y: Number(saved.y),
      });
    };

    // Ten mixed edits across geometry fields and fill color.
    await commitField('x', '74', baseRevision + 1);
    await commitFill('#f97316', baseRevision + 2);
    await commitField('y', '84', baseRevision + 3);
    await commitField('width', '260', baseRevision + 4);
    await commitFill('#00ff00', baseRevision + 5);
    await commitField('height', '180', baseRevision + 6);
    await commitField('x', '90', baseRevision + 7);
    await commitField('y', '100', baseRevision + 8);
    await commitFill('#0000ff', baseRevision + 9);
    await commitField('width', '220', baseRevision + 10);

    // Switch to another project and confirm separate history.
    await createProject(HISTORY_SECOND_PROJECT);
    await $(CANVAS).waitForEnabled();
    await expect(undoButton).toBeDisabled();
    await expect(redoButton).toBeDisabled();

    // Return to the first project: undo stack is preserved.
    await clickWithText('[data-designer-projects] button', HISTORY_PROJECT);
    await $(CANVAS).waitForEnabled();
    await expect(undoButton).toBeEnabled();
    await clickCanvas(90 + 24, 100 + 24);

    // Undo all 10 edits (alternating Ctrl+Z and Undo button).
    let expectedRevision = baseRevision + 10;
    for (let index = 9; index >= 0; index -= 1) {
      expectedRevision += 1;
      if (index % 2 === 0) {
        await browser.keys([Key.Ctrl, 'z']);
      } else {
        await undoButton.click();
      }
      await browser.waitUntil(() => storedElement(HISTORY_PROJECT).revision === expectedRevision);
      const expected = states[index];
      if (!expected) {
        throw new Error(`missing recorded state ${String(index)}`);
      }
      expect(storedElement(HISTORY_PROJECT)).toMatchObject(expected);
      await expect(xField).toHaveValue(String(expected.x));
      await expect(yField).toHaveValue(String(expected.y));
      await expect(widthField).toHaveValue(String(expected.width));
      await expect(heightField).toHaveValue(String(expected.height));
      await expect(fillHex).toHaveValue(expected.fill);
    }
    await expect(undoButton).toBeDisabled();
    await expect(redoButton).toBeEnabled();

    // Redo all 10 edits (alternating Ctrl+Y and Redo button).
    for (let index = 1; index <= 10; index += 1) {
      expectedRevision += 1;
      if (index % 2 === 0) {
        await browser.keys([Key.Ctrl, 'y']);
      } else {
        await redoButton.click();
      }
      await browser.waitUntil(() => storedElement(HISTORY_PROJECT).revision === expectedRevision);
      const expected = states[index];
      if (!expected) {
        throw new Error(`missing recorded state ${String(index)}`);
      }
      expect(storedElement(HISTORY_PROJECT)).toMatchObject(expected);
      await expect(xField).toHaveValue(String(expected.x));
      await expect(yField).toHaveValue(String(expected.y));
      await expect(widthField).toHaveValue(String(expected.width));
      await expect(heightField).toHaveValue(String(expected.height));
      await expect(fillHex).toHaveValue(expected.fill);
    }
    await expect(redoButton).toBeDisabled();

    // Undo once, make a new edit, and confirm redo clears.
    expectedRevision += 1;

    await undoButton.click();
    await browser.waitUntil(() => storedElement(HISTORY_PROJECT).revision === expectedRevision);
    await expect(redoButton).toBeEnabled();

    expectedRevision += 1;

    await commitField('height', '150', expectedRevision);
    await expect(redoButton).toBeDisabled();

    // Reloading starts with empty history while keeping the saved document.
    await browser.refresh();
    await waitForApp();
    await $(ENTRY).click();
    await clickWithText('[data-designer-projects] button', HISTORY_PROJECT);
    await $(CANVAS).waitForEnabled();
    await expect(undoButton).toBeDisabled();
    await expect(redoButton).toBeDisabled();
    expect(storedElement(HISTORY_PROJECT)).toMatchObject({ height: 150 });
  });

  it('rotates via the handle and angle field, snaps with Shift, hit-tests the rotated shape and persists', async function () {
    if (process.platform !== 'win32') {
      this.skip();
    }
    await createProject(ROTATE_PROJECT);
    await $(CANVAS).waitForEnabled();
    await checkFill(RED);

    const canvas = $(CANVAS);
    const angleField = $('[data-designer-geometry="rotation"]');
    const undoButton = $('[data-designer-undo]');
    const baseRevision = Number(storedElement(ROTATE_PROJECT).revision);

    // Select seeded rectangle (64, 64, 240x160; center = (184, 144), top-center = (184, 64)).
    await clickCanvas(SEED.x + 24, SEED.y + 24);
    await checkSelectionEdge(true, SEED);
    await expect(angleField).toHaveValue('0');

    const pointOf = async (localX: number, localY: number) =>
      browser.execute(
        (selector, dx, dy) => {
          const rect = document.querySelector(selector)?.getBoundingClientRect();
          if (!rect) {
            throw new Error('the Designer viewport is missing');
          }
          return { x: Math.round(rect.x + dx), y: Math.round(rect.y + dy) };
        },
        PLACEHOLDER,
        localX,
        localY,
      );

    // Drag rotation handle (184, 40) with Shift ~20 degrees clockwise -> snaps to 15 degrees.
    const handleStart = await pointOf(184, 40);
    const dragTo20 = await pointOf(
      184 + 104 * Math.sin((20 * Math.PI) / 180),
      144 - 104 * Math.cos((20 * Math.PI) / 180),
    );
    try {
      await browser.performActions([
        { actions: [{ type: 'keyDown', value: Key.Shift }], id: 'designer-rot-keys', type: 'key' },
        {
          actions: [
            { duration: 0, type: 'pause' },
            {
              duration: 0,
              type: 'pointerMove',
              x: handleStart.x,
              y: handleStart.y,
            },
            { button: 0, type: 'pointerDown' },
            {
              duration: 0,
              type: 'pointerMove',
              x: dragTo20.x,
              y: dragTo20.y,
            },
            { button: 0, type: 'pointerUp' },
          ],
          id: 'designer-rot',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => storedElement(ROTATE_PROJECT).revision === baseRevision + 1);
    expect(storedElement(ROTATE_PROJECT)).toMatchObject({ rotation: 15 });
    await expect(angleField).toHaveValue('15');

    // Type 90 into the Angle field and commit on Enter.
    await angleField.click();
    await replaceFocusedValue('90');
    await browser.keys(Key.Enter);
    await browser.waitUntil(() => storedElement(ROTATE_PROJECT).revision === baseRevision + 2);
    expect(storedElement(ROTATE_PROJECT)).toMatchObject({ rotation: 90 });
    await expect(angleField).toHaveValue('90');

    // At 90 degrees, (64, 64, 240x160) about (184, 144) occupies x in [104, 264], y in [24, 264].
    // The old left arm (75, 144) is now empty background and clears selection.
    await clickCanvas(75, 144);
    await expect(angleField).toBeDisabled();
    // The new top arm (184, 36) lies inside the rotated rectangle and selects it.
    await clickCanvas(184, 36);
    await expect(angleField).toBeEnabled();
    await expect(angleField).toHaveValue('90');
    await expect(canvas).toBeEnabled();

    // Sample the real framebuffer at the rotated top arm (fill) vs old left arm (background).
    await withFramebufferCenter(184, 36, async () => {
      await browser.waitUntil(
        async () => {
          const [surface] = await graphicsSurfaces();
          return sameColor(surface?.center, RED);
        },
        { timeoutMsg: 'rotated rectangle did not paint at its rotated top arm' },
      );
    });
    await withFramebufferCenter(75, 144, async () => {
      await browser.waitUntil(
        async () => {
          const [surface] = await graphicsSurfaces();
          return sameColor(surface?.center, BACKGROUND);
        },
        { timeoutMsg: 'old unrotated left arm was still painted after 90-degree rotation' },
      );
    });

    // Undo restores 15 degrees; redo returns to 90 degrees.
    await undoButton.click();
    await browser.waitUntil(() => storedElement(ROTATE_PROJECT).revision === baseRevision + 3);
    expect(storedElement(ROTATE_PROJECT)).toMatchObject({ rotation: 15 });
    await browser.keys([Key.Ctrl, 'y']);
    await browser.waitUntil(() => storedElement(ROTATE_PROJECT).revision === baseRevision + 4);
    expect(storedElement(ROTATE_PROJECT)).toMatchObject({ rotation: 90 });

    // Reloading preserves the 90-degree angle.
    await browser.refresh();
    await waitForApp();
    await $(ENTRY).click();
    await clickWithText('[data-designer-projects] button', ROTATE_PROJECT);
    await $(CANVAS).waitForEnabled();
    await clickCanvas(184, 36);
    await expect(angleField).toHaveValue('90');
  });

  it('zooms around the pointer, steps zoom controls to 200 percent with double-sized framebuffer pixels and resets to 100 percent', async function () {
    if (process.platform !== 'win32') {
      this.skip();
    }
    await createProject(ZOOM_PROJECT);
    await $(CANVAS).waitForEnabled();
    await checkFill(RED);

    const zoomIn = $('[data-designer-zoom-in]');
    const zoomOut = $('[data-designer-zoom-out]');
    const zoomReset = $('[data-designer-zoom-reset]');
    const xField = $(geometryField('x'));
    const baseRevision = Number(storedElement(ZOOM_PROJECT).revision);

    await expect(zoomReset).toHaveAttribute('data-designer-zoom', '100');
    // Step zoom in three times: 100% -> 125% -> 150% -> 200%.
    await zoomIn.click();
    await expect(zoomReset).toHaveAttribute('data-designer-zoom', '125');
    await zoomIn.click();
    await expect(zoomReset).toHaveAttribute('data-designer-zoom', '150');
    await zoomIn.click();
    await expect(zoomReset).toHaveAttribute('data-designer-zoom', '200');

    // Reset back to 100% via Ctrl+0, then wheel-zoom at the rectangle's top-left corner (64, 64).
    await browser.keys([Key.Ctrl, '0']);
    await expect(zoomReset).toHaveAttribute('data-designer-zoom', '100');
    await zoomOut.click();
    await expect(zoomReset).toHaveAttribute('data-designer-zoom', '75');
    await zoomReset.click();
    await expect(zoomReset).toHaveAttribute('data-designer-zoom', '100');

    // Wheel-zoom cleanly at (64, 64) to reach 200% keeping (64, 64) pinned at local (64, 64).
    await browser.execute((selector) => {
      const button = document.querySelector<HTMLElement>(selector);
      const rect = button?.getBoundingClientRect();
      if (!button || !rect) {
        throw new Error('canvas missing');
      }
      button.dispatchEvent(
        new WheelEvent('wheel', {
          bubbles: true,
          cancelable: true,
          clientX: rect.x + 64,
          clientY: rect.y + 64,
          deltaY: -Math.LN2 / 0.002,
        }),
      );
    }, CANVAS);
    await expect(zoomReset).toHaveAttribute('data-designer-zoom', '200');

    // At 200% anchored at (64, 64), the 240x160 rectangle spans CSS x in [64, 544], y in [64, 384] (twice its size!).
    // Clicking at CSS (400, 200) — well outside the 100% bounds [64..304, 64..224] — hits and selects the zoomed rectangle!
    await clickCanvas(400, 200);
    await expect(xField).toBeEnabled();
    await expect(xField).toHaveValue('64');

    // Sample the real framebuffer at CSS (400, 200) (inside 200% rectangle) -> RED!
    await withFramebufferCenter(400, 200, async () => {
      await browser.waitUntil(
        async () => {
          const [surface] = await graphicsSurfaces();
          return sameColor(surface?.center, RED);
        },
        { timeoutMsg: '200 percent zoomed rectangle did not paint at twice its CSS size' },
      );
    });

    // Zooming changed no stored document data.
    expect(storedElement(ZOOM_PROJECT).revision).toBe(baseRevision);

    // Return to 100% and pan with Space+drag without selecting the rectangle.
    await browser.keys([Key.Ctrl, '0']);
    await clickCanvas(10, 10);
    await expect(xField).toBeDisabled();

    const dragStart = await browser.execute((selector) => {
      const rect = document.querySelector(selector)?.getBoundingClientRect();
      if (!rect) {
        throw new Error('canvas missing');
      }
      return { x: Math.round(rect.x + 120), y: Math.round(rect.y + 120) };
    }, PLACEHOLDER);
    try {
      await browser.performActions([
        { actions: [{ type: 'keyDown', value: ' ' }], id: 'designer-pan-key', type: 'key' },
        {
          actions: [
            { duration: 0, type: 'pause' },
            { duration: 0, type: 'pointerMove', x: dragStart.x, y: dragStart.y },
            { button: 0, type: 'pointerDown' },
            { duration: 0, type: 'pointerMove', x: dragStart.x + 100, y: dragStart.y + 60 },
            { button: 0, type: 'pointerUp' },
          ],
          id: 'designer-pan-ptr',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    // Space-drag panned without selecting the rectangle and left stored geometry intact.
    await expect(xField).toBeDisabled();
    expect(storedElement(ZOOM_PROJECT)).toMatchObject({ ...SEED, revision: baseRevision });

    // Rectangle (64..304, 64..224) shifted right by 100 and down by 60 -> CSS (164..404, 124..284).
    // Clicking CSS (350, 250) selects the panned rectangle and its stored X is still 64!
    await clickCanvas(350, 250);
    await expect(xField).toBeEnabled();
    await expect(xField).toHaveValue('64');

    // Fit via toolbar frames the panned rectangle centered in the viewport without writing the store.
    const zoomFit = $('[data-designer-zoom-fit]');
    await zoomFit.click();
    await browser.waitUntil(async () => (await zoomReset.getAttribute('data-designer-zoom')) !== '100');
    const fittedZoomFromButton = await zoomReset.getAttribute('data-designer-zoom');
    expect(Number(fittedZoomFromButton)).toBeGreaterThan(100);
    expect(storedElement(ZOOM_PROJECT)).toMatchObject({ ...SEED, revision: baseRevision });

    // Clicking the center of the viewport hits the newly fitted rectangle.
    await clickCanvas(10, 10);
    await expect(xField).toBeDisabled();
    const viewportMid = await browser.execute((selector) => {
      const rect = document.querySelector(selector)?.getBoundingClientRect();
      if (!rect) {
        throw new Error('canvas missing');
      }
      return { x: Math.round(rect.width / 2), y: Math.round(rect.height / 2) };
    }, PLACEHOLDER);
    await clickCanvas(viewportMid.x, viewportMid.y);
    await expect(xField).toBeEnabled();
    await expect(xField).toHaveValue('64');

    // Resetting to 100% and pressing Ctrl+1 reaches the exact same fitted view as the toolbar button.
    await zoomReset.click();
    await expect(zoomReset).toHaveAttribute('data-designer-zoom', '100');
    await browser.keys([Key.Ctrl, '1']);
    await expect(zoomReset).toHaveAttribute('data-designer-zoom', String(fittedZoomFromButton));
  });

  it('adds rectangles via toolbar and keyboard with distinct IDs, persists across reload and removes in one undo', async function () {
    if (process.platform !== 'win32') {
      this.skip();
    }
    await createProject(MULTI_PROJECT);
    await $(CANVAS).waitForEnabled();
    await checkFill(RED);

    const addButton = $('[data-designer-add-rectangle]');
    const undoButton = $('[data-designer-undo]');
    const xField = $(geometryField('x'));
    const yField = $(geometryField('y'));

    const before = storedElements(MULTI_PROJECT);
    expect(before).toHaveLength(1);
    const firstId = String(before[0]?.id);

    // Add a second rectangle via toolbar button -> offset (+24, +24) to (88, 88), selected immediately.
    await addButton.click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 2);
    const afterTwo = storedElements(MULTI_PROJECT);
    const secondId = String(afterTwo[1]?.id);
    expect(secondId).not.toBe(firstId);
    expect(afterTwo[1]).toMatchObject({ height: 160, stackingPosition: 1, width: 240, x: 88, y: 88 });
    await expect(xField).toHaveValue('88');
    await expect(yField).toHaveValue('88');

    // Add a third rectangle via Shift+R keyboard shortcut -> offset (+24, +24) to (112, 112).
    await $(CANVAS).click();
    await browser.keys([Key.Shift, 'r']);
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 3);
    const afterThree = storedElements(MULTI_PROJECT);
    const thirdId = String(afterThree[2]?.id);
    expect(thirdId).not.toBe(firstId);
    expect(thirdId).not.toBe(secondId);
    expect(afterThree[2]).toMatchObject({ stackingPosition: 2, x: 112, y: 112 });

    // One undo removes the third rectangle, leaving both first and second intact.
    await undoButton.click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 2);
    expect(storedElements(MULTI_PROJECT).map((row) => row.id)).toEqual([firstId, secondId]);

    // Reloading preserves both rectangles with distinct IDs and both render on the native surface.
    await browser.refresh();
    await waitForApp();
    await $(ENTRY).click();
    await clickWithText('[data-designer-projects] button', MULTI_PROJECT);
    await $(CANVAS).waitForEnabled();
    expect(storedElements(MULTI_PROJECT).map((row) => row.id)).toEqual([firstId, secondId]);
    // Sample inside the second rectangle's exposed bottom-right area (316, 236) -> RED!
    await withFramebufferCenter(316, 236, async () => {
      await browser.waitUntil(
        async () => {
          const [surface] = await graphicsSurfaces();
          return sameColor(surface?.center, RED);
        },
        { timeoutMsg: 'added second rectangle did not render at its offset position after reload' },
      );
    });

    // Row 15: Draw a rectangle with the Rectangle tool (R).
    const selectTool = $('[data-designer-tool="select"]');
    const rectTool = $('[data-designer-tool="rectangle"]');
    await expect(selectTool).toHaveAttribute('aria-pressed', 'true');
    await rectTool.click();
    await expect(rectTool).toHaveAttribute('aria-pressed', 'true');

    const drawOrigin = await browser.execute((selector) => {
      const rect = document.querySelector(selector)?.getBoundingClientRect();
      if (!rect) {
        throw new Error('canvas missing');
      }
      return {
        expectedX: Math.round(rect.x + 360) - rect.x,
        expectedY: Math.round(rect.y + 40) - rect.y,
        x: Math.round(rect.x + 360),
        y: Math.round(rect.y + 40),
      };
    }, PLACEHOLDER);

    // Click without dragging creates no element.
    try {
      await browser.performActions([
        {
          actions: [
            { duration: 0, type: 'pointerMove', x: drawOrigin.x, y: drawOrigin.y },
            { button: 0, type: 'pointerDown' },
            { button: 0, type: 'pointerUp' },
          ],
          id: 'designer-draw-click',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    expect(storedElements(MULTI_PROJECT)).toHaveLength(2);

    // Dragging then pressing Escape creates no element.
    try {
      await browser.performActions([
        {
          actions: [
            { duration: 0, type: 'pointerMove', x: drawOrigin.x, y: drawOrigin.y },
            { button: 0, type: 'pointerDown' },
            { duration: 0, type: 'pointerMove', x: drawOrigin.x + 100, y: drawOrigin.y + 80 },
          ],
          id: 'designer-draw-cancel',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
      await browser.keys(Key.Escape);
    } finally {
      await browser.releaseActions();
    }
    expect(storedElements(MULTI_PROJECT)).toHaveLength(2);

    // Dragging and releasing creates one rectangle at the dragged bounds, selects it and returns to Select.
    try {
      await browser.performActions([
        {
          actions: [
            { duration: 0, type: 'pointerMove', x: drawOrigin.x, y: drawOrigin.y },
            { button: 0, type: 'pointerDown' },
            { duration: 0, type: 'pointerMove', x: drawOrigin.x + 120, y: drawOrigin.y + 90 },
            { button: 0, type: 'pointerUp' },
          ],
          id: 'designer-draw-commit',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 3);
    const drawnRows = storedElements(MULTI_PROJECT);
    expect(drawnRows[2]).toMatchObject({ height: 90, stackingPosition: 2, width: 120 });
    expect(Number(drawnRows[2]?.x)).toBeCloseTo(drawOrigin.expectedX, 2);
    expect(Number(drawnRows[2]?.y)).toBeCloseTo(drawOrigin.expectedY, 2);
    await expect(selectTool).toHaveAttribute('aria-pressed', 'true');
    expect(Number(await xField.getValue())).toBeCloseTo(drawOrigin.expectedX, 1);
    expect(Number(await yField.getValue())).toBeCloseTo(drawOrigin.expectedY, 1);

    // Row 16: Layers list shows all 3 elements frontmost-first, agrees with canvas and works from keyboard.
    const layerOrder = await browser.execute(() =>
      Array.from(document.querySelectorAll<HTMLElement>('[data-designer-layer]'), (el) => el.dataset.designerLayer),
    );
    expect(layerOrder).toEqual([String(drawnRows[2]?.id), secondId, firstId]);
    await expect($(`[data-designer-layer="${String(drawnRows[2]?.id)}"]`)).toHaveAttribute(
      'data-designer-layer-selected',
      '',
    );

    // Clicking the bottom layer in the sidebar selects it on the canvas and updates geometry fields.
    const firstLayer = $(`[data-designer-layer="${firstId}"]`);
    await firstLayer.click();
    await expect(firstLayer).toHaveAttribute('data-designer-layer-selected', '');
    await expect(xField).toHaveValue('64');
    await expect(yField).toHaveValue('64');

    // Pressing ArrowUp in the Layers list moves selection to the middle layer (secondId).
    await browser.keys(Key.ArrowUp);
    await expect($(`[data-designer-layer="${secondId}"]`)).toHaveAttribute('data-designer-layer-selected', '');
    await expect(xField).toHaveValue('88');

    // Row 17: Overlap selection across three overlapping rectangles agrees with the Layers list.
    // Move the 3rd drawn rectangle to (112, 112) so all three overlap at (150, 150):
    // #1 (firstId): (64..304, 64..224), #2 (secondId): (88..328, 88..248), #3 (thirdDrawnId): (112..232, 112..202).
    const thirdDrawnId = String(drawnRows[2]?.id);
    await $(`[data-designer-layer="${thirdDrawnId}"]`).click();
    await xField.click();
    await replaceFocusedValue('112');
    await browser.keys(Key.Enter);
    await yField.click();
    await replaceFocusedValue('112');
    await browser.keys(Key.Enter);
    await browser.waitUntil(() => storedElements(MULTI_PROJECT)[2]?.y === 112);

    // Click exposed bottom-only corner (70, 70) -> firstId selected in fields and Layers list.
    await clickCanvas(70, 70);
    await expect($(`[data-designer-layer="${firstId}"]`)).toHaveAttribute('data-designer-layer-selected', '');
    await expect(xField).toHaveValue('64');

    // Click pairwise overlap of #1 and #2 at (95, 95) -> secondId wins over firstId.
    await clickCanvas(95, 95);
    await expect($(`[data-designer-layer="${secondId}"]`)).toHaveAttribute('data-designer-layer-selected', '');
    await expect(xField).toHaveValue('88');

    // Click triple overlap at (150, 150) -> topmost thirdDrawnId wins over #2 and #1.
    await clickCanvas(150, 150);
    await expect($(`[data-designer-layer="${thirdDrawnId}"]`)).toHaveAttribute('data-designer-layer-selected', '');
    await expect(xField).toHaveValue('112');

    // Click empty canvas -> selection clears in both canvas and Layers list.
    await clickCanvas(10, 10);
    await expect(xField).toBeDisabled();
    await browser.waitUntil(
      async () =>
        (await browser.execute(() => document.querySelectorAll('[data-designer-layer-selected]').length)) === 0,
      { timeoutMsg: 'Layers list did not clear its selected state after clicking empty canvas' },
    );

    // Row 18: Delete removes the middle layer via Delete key, undo restores its exact stacking position,
    // and deleting the last element leaves an empty document that reopens empty after reload.
    const deleteButton = $('[data-designer-delete]');
    await expect(deleteButton).toBeDisabled();
    await $(`[data-designer-layer="${secondId}"]`).click();
    await expect(deleteButton).toBeEnabled();
    await browser.keys(Key.Delete);
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 2);
    expect(storedElements(MULTI_PROJECT).map((row) => row.id)).toEqual([firstId, thirdDrawnId]);

    // Undo restores secondId to index 1 (between firstId and thirdDrawnId).
    await undoButton.click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 3);
    expect(storedElements(MULTI_PROJECT).map((row) => row.id)).toEqual([firstId, secondId, thirdDrawnId]);

    // Delete all three elements (via Backspace and toolbar Delete button) -> empty document stays empty across reload!
    await $(`[data-designer-layer="${thirdDrawnId}"]`).click();
    await browser.keys(Key.Backspace);
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 2);
    await $(`[data-designer-layer="${secondId}"]`).click();
    await deleteButton.click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 1);
    await $(`[data-designer-layer="${firstId}"]`).click();
    await deleteButton.click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 0);
    await $('[data-designer-layers-empty]').waitForDisplayed();

    // Focus moved cleanly to Add rectangle (not lost to body), and reloading keeps the project empty!
    const activeDataAttr = await browser.execute(
      () => document.activeElement?.matches('[data-designer-add-rectangle], [data-designer-canvas]') ?? false,
    );
    expect(activeDataAttr).toBe(true);

    await browser.refresh();
    await waitForApp();
    await $(ENTRY).click();
    await clickWithText('[data-designer-projects] button', MULTI_PROJECT);
    await $('[data-designer-layers-empty]').waitForDisplayed();
    expect(storedElements(MULTI_PROJECT)).toHaveLength(0);

    // Row 19: Duplicate via toolbar button and Ctrl+D produces matching offset copies with distinct IDs,
    // editing the copy leaves the original intact and one undo removes the copy.
    await addButton.click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 1);
    const baseRow = storedElements(MULTI_PROJECT)[0];
    const baseId = String(baseRow?.id);
    const baseX = Number(baseRow?.x);
    const baseY = Number(baseRow?.y);

    const duplicateButton = $('[data-designer-duplicate]');
    await expect(duplicateButton).toBeEnabled();
    await duplicateButton.click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 2);
    const dupViaButton = storedElements(MULTI_PROJECT)[1];
    expect(dupViaButton?.id).not.toBe(baseId);
    expect(dupViaButton).toMatchObject({ height: 160, width: 240, x: baseX + 24, y: baseY + 24 });

    // Editing the copy leaves the original untouched.
    await xField.click();
    await replaceFocusedValue(String(baseX + 80));
    await browser.keys(Key.Enter);
    await browser.waitUntil(() => storedElements(MULTI_PROJECT)[1]?.x === baseX + 80);
    expect(storedElements(MULTI_PROJECT)[0]?.x).toBe(baseX);

    // Undo edit, then undo duplicate removes the copy cleanly.
    await undoButton.click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT)[1]?.x === baseX + 24);
    await undoButton.click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 1);

    // Ctrl+D duplicates identically to the toolbar button.
    await $(`[data-designer-layer="${baseId}"]`).click();
    await browser.keys([Key.Ctrl, 'd']);
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 2);
    expect(storedElements(MULTI_PROJECT)[1]).toMatchObject({ height: 160, width: 240, x: baseX + 24, y: baseY + 24 });

    // Row 20 & Row 21: Per-element fill color, layer order changes painted pixels, overlap hit testing and
    // Layers list together, undoes in one step and both colors survive reload independently.
    const topDupId = String(storedElements(MULTI_PROJECT)[1]?.id);
    await $('[data-designer-fill-swatch="#00ff00"]').click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT)[1]?.fill === '#00ff00');
    expect(storedElements(MULTI_PROJECT)[0]?.fill).toBe('#ff0000');

    // Layers list reflects each element's own fill swatch.
    await expect($(`[data-designer-layer="${topDupId}"] [data-designer-layer-swatch="#00ff00"]`)).toBeExisting();
    await expect($(`[data-designer-layer="${baseId}"] [data-designer-layer-swatch="#ff0000"]`)).toBeExisting();

    // Overlap center of baseRow (baseX..baseX+240, baseY..baseY+160) and topDup (baseX+24..baseX+264, baseY+24..baseY+184)
    // is at (baseX + 80, baseY + 80): currently GREEN (topDupId is on top).
    await withFramebufferCenter(baseX + 80, baseY + 80, async () => {
      await browser.waitUntil(
        async () => {
          const [surface] = await graphicsSurfaces();
          return sameColor(surface?.center, GREEN);
        },
        { timeoutMsg: 'top duplicate did not paint green over the base rectangle' },
      );
    });

    // Send topDupId to back via sidebar layer-order button -> RED (baseId) is now painted on top!
    await $('[data-designer-layer-order="back"]').click();
    await browser.waitUntil(
      () =>
        storedElements(MULTI_PROJECT)
          .map((row) => row.id)
          .join(',') === `${topDupId},${baseId}`,
    );
    await withFramebufferCenter(baseX + 80, baseY + 80, async () => {
      await browser.waitUntil(
        async () => {
          const [surface] = await graphicsSurfaces();
          return sameColor(surface?.center, RED);
        },
        { timeoutMsg: 'base red rectangle did not paint on top after sending green to back' },
      );
    });

    // Overlap click now selects baseId, and Layers list puts baseId first.
    await clickCanvas(baseX + 80, baseY + 80);
    await expect($(`[data-designer-layer="${baseId}"]`)).toHaveAttribute('data-designer-layer-selected', '');
    const reorderedLayers = await browser.execute(() =>
      Array.from(document.querySelectorAll<HTMLElement>('[data-designer-layer]'), (el) => el.dataset.designerLayer),
    );
    expect(reorderedLayers).toEqual([baseId, topDupId]);

    // One undo restores green (topDupId) on top, and Ctrl+[ sends it back again so reload verifies persistence!
    await undoButton.click();
    await browser.waitUntil(
      () =>
        storedElements(MULTI_PROJECT)
          .map((row) => row.id)
          .join(',') === `${baseId},${topDupId}`,
    );
    await $(`[data-designer-layer="${topDupId}"]`).click();
    await browser.keys([Key.Ctrl, '[']);
    await browser.waitUntil(
      () =>
        storedElements(MULTI_PROJECT)
          .map((row) => row.id)
          .join(',') === `${topDupId},${baseId}`,
    );

    // Give baseId its own distinct blue color via hex input and confirm both colors persist across reload.
    await $(`[data-designer-layer="${baseId}"]`).click();
    const fillHex = $(FILL_HEX);
    await fillHex.click();
    await replaceFocusedValue('#0000ff');
    await browser.keys(Key.Enter);
    await browser.waitUntil(() => storedElements(MULTI_PROJECT)[1]?.fill === '#0000ff');

    await browser.refresh();
    await waitForApp();
    await $(ENTRY).click();
    await clickWithText('[data-designer-projects] button', MULTI_PROJECT);
    await $(CANVAS).waitForEnabled();
    const afterReload = storedElements(MULTI_PROJECT);
    expect(afterReload.map((row) => row.id)).toEqual([topDupId, baseId]);
    expect(afterReload.map((row) => row.fill)).toEqual(['#00ff00', '#0000ff']);

    // Row 22: Multiple selection via Shift-click in both Layers list and canvas, live count announcement,
    // clearing without document writes, and atomic multi-element delete + undo.
    const revBeforeMulti = Number(afterReload[0]?.revision);
    await $(`[data-designer-layer="${baseId}"]`).click();
    await expect($(`[data-designer-layer="${baseId}"]`)).toHaveAttribute('data-designer-layer-selected', '');
    try {
      await browser.performActions([
        { actions: [{ type: 'keyDown', value: Key.Shift }], id: 'designer-shift-layer', type: 'key' },
      ]);
      await $(`[data-designer-layer="${topDupId}"]`).click();
    } finally {
      await browser.releaseActions();
    }
    await expect($(`[data-designer-layer="${baseId}"]`)).toHaveAttribute('data-designer-layer-selected', '');
    await expect($(`[data-designer-layer="${topDupId}"]`)).toHaveAttribute('data-designer-layer-selected', '');
    await checkSelectionAnnouncement(
      `2 rectangles selected. Bounds X ${String(baseX)}, Y ${String(baseY)}, width 264, height 184.`,
    );
    expect(Number(storedElements(MULTI_PROJECT)[0]?.revision)).toBe(revBeforeMulti);

    // Shift-clicking the exposed corner of baseId on the canvas removes it from selection cleanly.
    const baseCorner = await browser.execute(
      (selector, localX, localY) => {
        const rect = document.querySelector(selector)?.getBoundingClientRect();
        if (!rect) {
          throw new Error('canvas missing');
        }
        return { x: Math.round(rect.x + localX), y: Math.round(rect.y + localY) };
      },
      PLACEHOLDER,
      baseX + 8,
      baseY + 8,
    );
    try {
      await browser.performActions([
        { actions: [{ type: 'keyDown', value: Key.Shift }], id: 'designer-shift-canvas-key', type: 'key' },
        {
          actions: [
            { duration: 0, type: 'pause' },
            { duration: 0, type: 'pointerMove', x: baseCorner.x, y: baseCorner.y },
            { button: 0, type: 'pointerDown' },
            { button: 0, type: 'pointerUp' },
          ],
          id: 'designer-shift-canvas-ptr',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(
      async () =>
        (await browser.execute(() => document.querySelectorAll('[data-designer-layer-selected]').length)) === 1,
      { timeoutMsg: 'Shift-clicking canvas did not remove the element from multi-selection' },
    );
    await expect($(`[data-designer-layer="${topDupId}"]`)).toHaveAttribute('data-designer-layer-selected', '');

    // Shift-click baseCorner again to re-add it, verify multi-element delete + single undo, then clear without write.
    try {
      await browser.performActions([
        { actions: [{ type: 'keyDown', value: Key.Shift }], id: 'designer-shift-canvas-key', type: 'key' },
        {
          actions: [
            { duration: 0, type: 'pause' },
            { duration: 0, type: 'pointerMove', x: baseCorner.x, y: baseCorner.y },
            { button: 0, type: 'pointerDown' },
            { button: 0, type: 'pointerUp' },
          ],
          id: 'designer-shift-canvas-ptr',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await checkSelectionAnnouncement(
      `2 rectangles selected. Bounds X ${String(baseX)}, Y ${String(baseY)}, width 264, height 184.`,
    );
    await $('[data-designer-delete]').click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 0);
    await undoButton.click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 2);
    expect(storedElements(MULTI_PROJECT).map((row) => row.id)).toEqual([topDupId, baseId]);
    const revBeforeClear = Number(storedElements(MULTI_PROJECT)[0]?.revision);
    await browser.keys(Key.Escape);
    await checkSelectionAnnouncement('Nothing selected.');
    expect(Number(storedElements(MULTI_PROJECT)[0]?.revision)).toBe(revBeforeClear);

    // Row 23 (Marquee): drag from empty canvas across both elements to select both without writing.
    async function multiCanvasPoint(localX: number, localY: number): Promise<{ x: number; y: number }> {
      return browser.execute(
        (selector, offsetX, offsetY) => {
          const rect = document.querySelector(selector)?.getBoundingClientRect();
          if (!rect) {
            throw new Error('canvas missing');
          }
          return { x: Math.round(rect.x + offsetX), y: Math.round(rect.y + offsetY) };
        },
        PLACEHOLDER,
        localX,
        localY,
      );
    }

    const marqueeStart = await multiCanvasPoint(10, 10);
    const marqueeEnd = await multiCanvasPoint(baseX + 40, baseY + 40);
    try {
      await browser.performActions([
        {
          actions: [
            { duration: 0, type: 'pointerMove', x: marqueeStart.x, y: marqueeStart.y },
            { button: 0, type: 'pointerDown' },
            { duration: 0, type: 'pointerMove', x: marqueeEnd.x, y: marqueeEnd.y },
          ],
          id: 'designer-marquee',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
      await expect($(CANVAS)).toHaveAttribute('data-designer-marqueeing', '');
      await checkSelectionAnnouncement(
        `2 rectangles selected. Bounds X ${String(baseX)}, Y ${String(baseY)}, width 264, height 184.`,
      );
      await browser.performActions([
        {
          actions: [{ button: 0, type: 'pointerUp' }],
          id: 'designer-marquee',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(async () => (await $(CANVAS).getAttribute('data-designer-marqueeing')) === null);
    await checkSelectionAnnouncement(
      `2 rectangles selected. Bounds X ${String(baseX)}, Y ${String(baseY)}, width 264, height 184.`,
    );

    // Escape during a marquee restores the starting single selection without writing.
    await clickCanvas(baseX + 8, baseY + 8);
    await checkSelectionAnnouncement(
      `Rectangle selected. X ${String(baseX)}, Y ${String(baseY)}, width 240, height 160.`,
    );
    const escapeEnd = await multiCanvasPoint(baseX + 260, baseY + 180);
    try {
      await browser.performActions([
        {
          actions: [
            { duration: 0, type: 'pointerMove', x: marqueeStart.x, y: marqueeStart.y },
            { button: 0, type: 'pointerDown' },
            { duration: 0, type: 'pointerMove', x: escapeEnd.x, y: escapeEnd.y },
          ],
          id: 'designer-marquee-esc',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
      await expect($(CANVAS)).toHaveAttribute('data-designer-marqueeing', '');
      await browser.keys(Key.Escape);
      await browser.waitUntil(async () => (await $(CANVAS).getAttribute('data-designer-marqueeing')) === null);
    } finally {
      await browser.releaseActions();
    }
    await checkSelectionAnnouncement(
      `Rectangle selected. X ${String(baseX)}, Y ${String(baseY)}, width 240, height 160.`,
    );

    // Shift-marquee adds the touched top rectangle to the existing base selection.
    const topRightStart = await multiCanvasPoint(baseX + 280, baseY + 200);
    const topRightEnd = await multiCanvasPoint(baseX + 250, baseY + 170);
    try {
      await browser.performActions([
        { actions: [{ type: 'keyDown', value: Key.Shift }], id: 'designer-marquee-shift-key', type: 'key' },
        {
          actions: [
            { duration: 0, type: 'pause' },
            { duration: 0, type: 'pointerMove', x: topRightStart.x, y: topRightStart.y },
            { button: 0, type: 'pointerDown' },
            { duration: 0, type: 'pointerMove', x: topRightEnd.x, y: topRightEnd.y },
            { button: 0, type: 'pointerUp' },
          ],
          id: 'designer-marquee-shift-ptr',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await checkSelectionAnnouncement(
      `2 rectangles selected. Bounds X ${String(baseX)}, Y ${String(baseY)}, width 264, height 184.`,
    );
    expect(Number(storedElements(MULTI_PROJECT)[0]?.revision)).toBe(revBeforeClear);

    // Row 24 (Move a selection): drag both selected elements together, verify relative spacing and one undo.
    const dragStart = await multiCanvasPoint(baseX + 60, baseY + 60);
    const dragEnd = await multiCanvasPoint(baseX + 90, baseY + 80);
    try {
      await browser.performActions([
        {
          actions: [
            { duration: 0, type: 'pointerMove', x: dragStart.x, y: dragStart.y },
            { button: 0, type: 'pointerDown' },
            { duration: 0, type: 'pointerMove', x: dragEnd.x, y: dragEnd.y },
            { button: 0, type: 'pointerUp' },
          ],
          id: 'designer-multi-move',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeClear + 1);
    const movedRows = storedElements(MULTI_PROJECT);
    const movedBase = movedRows.find((row) => row.id === baseId);
    const movedTop = movedRows.find((row) => row.id === topDupId);
    expect(movedBase?.x).toBe(baseX + 30);
    expect(movedBase?.y).toBe(baseY + 20);
    expect(movedTop?.x).toBe(baseX + 54);
    expect(movedTop?.y).toBe(baseY + 44);
    await checkSelectionAnnouncement(
      `2 rectangles selected. Bounds X ${String(baseX + 30)}, Y ${String(baseY + 20)}, width 264, height 184.`,
    );

    // One undo restores both elements together.
    await undoButton.click();
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeClear + 2);
    const undoneRows = storedElements(MULTI_PROJECT);
    expect(undoneRows.find((row) => row.id === baseId)?.x).toBe(baseX);
    expect(undoneRows.find((row) => row.id === topDupId)?.x).toBe(baseX + 24);

    // Row 25 (Resize a selection): drag aggregate SE handle by (+66, +46) (1.25x on 264x184) and undo in one step.
    const aggSe = await multiCanvasPoint(baseX + 264, baseY + 184);
    const aggSeAfter = await multiCanvasPoint(baseX + 330, baseY + 230);
    try {
      await browser.performActions([
        {
          actions: [
            { duration: 0, type: 'pointerMove', x: aggSe.x, y: aggSe.y },
            { button: 0, type: 'pointerDown' },
            { duration: 0, type: 'pointerMove', x: aggSeAfter.x, y: aggSeAfter.y },
            { button: 0, type: 'pointerUp' },
          ],
          id: 'designer-multi-resize',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeClear + 3);
    const resizedRows = storedElements(MULTI_PROJECT);
    expect(resizedRows.find((row) => row.id === baseId)?.width).toBeCloseTo(300, 1);
    expect(resizedRows.find((row) => row.id === topDupId)?.width).toBeCloseTo(300, 1);

    await undoButton.click();
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeClear + 4);
    const restoredResizeRows = storedElements(MULTI_PROJECT);
    expect(restoredResizeRows.find((row) => row.id === baseId)?.width).toBeCloseTo(240, 1);
    expect(restoredResizeRows.find((row) => row.id === topDupId)?.width).toBeCloseTo(240, 1);

    // Row 26 (Rotate a selection): rotate both elements 90 deg via the aggregate Angle field and undo in one step.
    const angleField = $('[data-designer-geometry="rotation"]');
    await expect(angleField).toBeEnabled();
    await expect(angleField).toHaveValue('0');
    await angleField.click();
    await browser.keys([Key.Ctrl, 'a']);
    await browser.keys(['9', '0', Key.Enter]);
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeClear + 5);
    const rotatedRows = storedElements(MULTI_PROJECT);
    expect(rotatedRows.find((row) => row.id === baseId)?.rotation).toBe(90);
    expect(rotatedRows.find((row) => row.id === topDupId)?.rotation).toBe(90);
    await expect(angleField).toHaveValue('90');

    await undoButton.click();
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeClear + 6);
    const unrotatedRows = storedElements(MULTI_PROJECT);
    expect(unrotatedRows.find((row) => row.id === baseId)?.rotation).toBe(0);
    expect(unrotatedRows.find((row) => row.id === topDupId)?.rotation).toBe(0);

    // Row 27 (Snapping and guides): grab topDupId in its exposed bottom-right strip (outside baseId on top)
    // and drag its right edge near baseId's left edge (baseX) within 2px -> snaps cleanly to baseX - 240
    // with a guide, commits snapped x, and clears guides after release.
    await $(`[data-designer-layer="${topDupId}"]`).click();
    await browser.waitUntil(
      async () =>
        (await browser.execute(() => document.querySelectorAll('[data-designer-layer-selected]').length)) === 1,
    );
    const snapStart = await multiCanvasPoint(baseX + 250, baseY + 170);
    const snapNearBaseLeft = await multiCanvasPoint(baseX - 12, baseY + 170);
    try {
      await browser.performActions([
        {
          actions: [
            { duration: 0, type: 'pointerMove', x: snapStart.x, y: snapStart.y },
            { button: 0, type: 'pointerDown' },
            { duration: 0, type: 'pointerMove', x: snapNearBaseLeft.x, y: snapNearBaseLeft.y },
          ],
          id: 'designer-snap-move',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
      await expect($(CANVAS)).toHaveAttribute('data-designer-guides');
      await browser.performActions([
        {
          actions: [{ button: 0, type: 'pointerUp' }],
          id: 'designer-snap-move',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeClear + 7);
    expect(storedElements(MULTI_PROJECT).find((row) => row.id === topDupId)?.x).toBe(baseX - 240);
    await browser.waitUntil(async () => (await $(CANVAS).getAttribute('data-designer-guides')) === null);
    await undoButton.click();
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeClear + 8);

    // Holding Ctrl bypasses snapping for the exact same drag, landing unsnapped at baseX - 238 with no guides.
    try {
      await browser.performActions([
        { actions: [{ type: 'keyDown', value: Key.Control }], id: 'designer-snap-bypass-key', type: 'key' },
        {
          actions: [
            { duration: 0, type: 'pause' },
            { duration: 0, type: 'pointerMove', x: snapStart.x, y: snapStart.y },
            { button: 0, type: 'pointerDown' },
            { duration: 0, type: 'pointerMove', x: snapNearBaseLeft.x, y: snapNearBaseLeft.y },
            { button: 0, type: 'pointerUp' },
          ],
          id: 'designer-snap-bypass-ptr',
          parameters: { pointerType: 'mouse' },
          type: 'pointer',
        },
      ]);
    } finally {
      await browser.releaseActions();
    }
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeClear + 9);
    expect(storedElements(MULTI_PROJECT).find((row) => row.id === topDupId)?.x).toBe(baseX - 238);
    await undoButton.click();
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeClear + 10);

    // Row 28 (Align a selection): disabled with 1 element, aligns 2 selected leaving 3rd untouched,
    // works via toolbar button and keyboard shortcut, and restores with one undo.
    const alignLeftBtn = $('[data-designer-align="left"]');
    await expect(alignLeftBtn).toBeDisabled();
    await expect(alignLeftBtn).toHaveAttribute('aria-label', expect.stringContaining('select at least 2'));

    await $('[data-designer-add-rectangle]').click();
    await browser.waitUntil(() => storedElements(MULTI_PROJECT).length === 3);
    const existingIds = [baseId, topDupId];
    const alignThirdRow = storedElements(MULTI_PROJECT).find((row) => !existingIds.includes(String(row.id)));
    if (!alignThirdRow) {
      throw new Error('third element was not added for alignment');
    }
    const alignThirdId = String(alignThirdRow.id);
    const revBeforeAlign = Number(storedElements(MULTI_PROJECT)[0]?.revision);

    async function shiftClickLayer(id: string): Promise<void> {
      try {
        await browser.performActions([
          { actions: [{ type: 'keyDown', value: Key.Shift }], id: 'designer-shift-layer', type: 'key' },
        ]);
        await $(`[data-designer-layer="${id}"]`).click();
      } finally {
        await browser.releaseActions();
      }
    }

    // Select baseId and topDupId while leaving alignThirdId unselected.
    await $(`[data-designer-layer="${baseId}"]`).click();
    await shiftClickLayer(topDupId);
    await browser.waitUntil(
      async () =>
        (await browser.execute(() => document.querySelectorAll('[data-designer-layer-selected]').length)) === 2,
    );
    await expect(alignLeftBtn).toBeEnabled();

    await alignLeftBtn.click();
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeAlign + 1);
    const alignedLeftRows = storedElements(MULTI_PROJECT);
    expect(alignedLeftRows.find((row) => row.id === baseId)?.x).toBe(baseX);
    expect(alignedLeftRows.find((row) => row.id === topDupId)?.x).toBe(baseX);
    expect(alignedLeftRows.find((row) => row.id === alignThirdId)?.x).toBe(alignThirdRow.x);
    expect(alignedLeftRows.find((row) => row.id === alignThirdId)?.y).toBe(alignThirdRow.y);

    // Keyboard shortcut Alt+S aligns bottom.
    await browser.keys([Key.Alt, 's']);
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeAlign + 2);
    const alignedBottomRows = storedElements(MULTI_PROJECT);
    expect(alignedBottomRows.find((row) => row.id === baseId)?.y).toBe(baseY + 24);
    expect(alignedBottomRows.find((row) => row.id === topDupId)?.y).toBe(baseY + 24);
    expect(alignedBottomRows.find((row) => row.id === alignThirdId)?.y).toBe(alignThirdRow.y);

    // Undo restores both alignment actions cleanly.
    await undoButton.click();
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeAlign + 3);
    expect(storedElements(MULTI_PROJECT).find((row) => row.id === baseId)?.y).toBe(baseY);
    await undoButton.click();
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeAlign + 4);
    expect(storedElements(MULTI_PROJECT).find((row) => row.id === topDupId)?.x).toBe(baseX + 24);

    // Row 29 (Distribute a selection): disabled button explains why with 2 selected, equal gaps
    // result for 3 unequal-width elements, and one undo restores all previous positions.
    const distHorizontalBtn = $('[data-designer-distribute="horizontal"]');
    const distVerticalBtn = $('[data-designer-distribute="vertical"]');
    await expect(distHorizontalBtn).toBeDisabled();
    await expect(distHorizontalBtn).toHaveAttribute('aria-label', expect.stringContaining('select at least 3'));
    await expect(distVerticalBtn).toBeDisabled();
    await expect(distVerticalBtn).toHaveAttribute('aria-label', expect.stringContaining('select at least 3'));

    async function setSingleRectXWidth(id: string, nextX: number, nextWidth: number): Promise<void> {
      await $(`[data-designer-layer="${id}"]`).click();
      const xInput = $('[data-designer-geometry="x"]');
      const widthInput = $('[data-designer-geometry="width"]');
      await xInput.click();
      await replaceFocusedValue(String(nextX));
      await browser.keys(Key.Enter);
      await browser.waitUntil(() => storedElements(MULTI_PROJECT).find((row) => row.id === id)?.x === nextX);
      await widthInput.click();
      await replaceFocusedValue(String(nextWidth));
      await browser.keys(Key.Enter);
      await browser.waitUntil(() => storedElements(MULTI_PROJECT).find((row) => row.id === id)?.width === nextWidth);
    }

    // Unequal widths: base=[40..100] (60), topDup=[130..230] (100), alignThird=[350..400] (50).
    // Span=360, sum of widths=210 => equal gap = 75 => topDup moves to x=175 ([175..275]).
    await setSingleRectXWidth(baseId, 40, 60);
    await setSingleRectXWidth(topDupId, 130, 100);
    await setSingleRectXWidth(alignThirdId, 350, 50);

    await $(`[data-designer-layer="${baseId}"]`).click();
    await shiftClickLayer(topDupId);
    await shiftClickLayer(alignThirdId);
    await browser.waitUntil(
      async () =>
        (await browser.execute(() => document.querySelectorAll('[data-designer-layer-selected]').length)) === 3,
    );
    await expect(distHorizontalBtn).toBeEnabled();

    const revBeforeDist = Number(storedElements(MULTI_PROJECT)[0]?.revision);
    await distHorizontalBtn.click();
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeDist + 1);
    const distributedRows = storedElements(MULTI_PROJECT);
    const distBase = distributedRows.find((row) => row.id === baseId);
    const distMid = distributedRows.find((row) => row.id === topDupId);
    const distLast = distributedRows.find((row) => row.id === alignThirdId);
    expect(distBase?.x).toBe(40);
    expect(distMid?.x).toBe(175);
    expect(distLast?.x).toBe(350);
    // Verify equal gaps: (175 - (40 + 60)) === 75 and (350 - (175 + 100)) === 75.
    expect(Number(distMid?.x) - (Number(distBase?.x) + Number(distBase?.width))).toBe(75);
    expect(Number(distLast?.x) - (Number(distMid?.x) + Number(distMid?.width))).toBe(75);

    // One undo restores topDupId back to x=130.
    await undoButton.click();
    await browser.waitUntil(() => Number(storedElements(MULTI_PROJECT)[0]?.revision) === revBeforeDist + 2);
    expect(storedElements(MULTI_PROJECT).find((row) => row.id === topDupId)?.x).toBe(130);
  });

  it('restores the confirmed pixels and retries a refused save and read', async function () {
    if (process.platform !== 'win32') {
      this.skip();
    }
    await clickWithText('[data-designer-projects] button', 'First rectangle');
    await checkFill(BLUE);
    await clickCanvas(SEED.x + 8, SEED.y + 8);
    const first = storedElement('First rectangle');
    const database = openValidationStore();
    try {
      database.exec(
        "CREATE TRIGGER designer_test_refuse BEFORE UPDATE OF fill ON designer_elements BEGIN SELECT RAISE(ABORT, 'test fault'); END",
      );
      try {
        await $('[data-designer-fill-swatch="#00ff00"]').click();
        await $(DOCUMENT_ERROR).waitForDisplayed();
        await checkFill(BLUE);
        expect(storedElement('First rectangle')).toEqual(first);
      } finally {
        database.exec('DROP TRIGGER designer_test_refuse');
      }
      await $(`${DOCUMENT_ERROR} button`).click();
      await waitForGone(DOCUMENT_ERROR);
      await checkFill(GREEN);
      await browser.waitUntil(() => storedElement('First rectangle').fill === '#00ff00');

      await clickWithText('[data-designer-projects] button', 'Second rectangle');
      await checkFill(ORANGE);
      // In WAL mode a writer lock still allows readers. Make this table temporarily
      // unavailable on the validation database so the next real project read fails.
      database.exec('ALTER TABLE designer_elements RENAME TO designer_test_unavailable');
      try {
        await clickWithText('[data-designer-projects] button', 'First rectangle');
        await $(DOCUMENT_ERROR).waitForDisplayed();
        await checkFill(GREEN);
      } finally {
        database.exec('ALTER TABLE designer_test_unavailable RENAME TO designer_elements');
      }
      await $(`${DOCUMENT_ERROR} button`).click();
      await waitForGone(DOCUMENT_ERROR);
      await checkFill(GREEN);
      expect(storedElement('First rectangle')).toMatchObject({
        ...first,
        fill: '#00ff00',
        revision: Number(first.revision) + 1,
      });
    } finally {
      database.close();
    }
    await setPluginEnabled('designer', false);
    await browser.waitUntil(async () => (await graphicsSurfaces()).length === 0);
  });
});
