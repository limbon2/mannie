// The words of sources as the plugin's views show them (plugins/notebooks/
// docs/README.md, sources): what a source is, its size and pages, where it is
// in its life with why it failed or waits, its progress, and where a section
// of its text stands.
import { formatBytes, formatCount, formatList } from '@mannie/plugin-sdk/format';

import type { SectionPlace, SourceKind, SourceView } from '../generated/bindings.js';
import { m } from '../generated/messages.js';

import { sourceFailureMessage } from './notebooks-messages.js';

/** Warning title and description shown in the source viewer when PDF pages failed to read. */
export interface SkippedPagesNotice {
  readonly description: string;
  readonly title: string;
}

/** Most skipped page numbers listed inline on a source row before summarizing the rest. */
const ROW_SKIPPED_PAGES_LIMIT = 5;

/** Most skipped page numbers listed in the source viewer banner before summarizing the rest. */
const VIEWER_SKIPPED_PAGES_LIMIT = 20;

/**
 * Where a source is in its life as the owner reads it: a source that is
 * indexed and waits after its server failed is paused.
 */
export type SourcePhase = 'failed' | 'indexing' | 'paused' | 'reading' | 'ready' | 'waiting';

/** What a source is, such as "PDF". */
export function sourceKindLabel(kind: SourceKind): string {
  switch (kind) {
    case 'markdown': {
      return m.notebooks_source_kind_markdown();
    }
    case 'pdf': {
      return m.notebooks_source_kind_pdf();
    }
    case 'text': {
      return m.notebooks_source_kind_text();
    }
  }
}

/** The source's kind, size and pages, such as "PDF · 2.4 MB · 12 pages". */
export function sourceDetails(source: SourceView): string {
  const parts = [sourceKindLabel(source.kind), formatBytes(source.bytes)];
  if (source.pages !== null) {
    parts.push(m.notebooks_source_pages({ count: source.pages }));
  }
  return parts.join(' · ');
}

/** Where a source is in its life. */
export function sourcePhase(source: SourceView): SourcePhase {
  const isPaused = source.state === 'indexing' && source.failure !== null;
  return isPaused ? 'paused' : source.state;
}

/** The words of a source's phase, such as "Ready". */
export function sourcePhaseLabel(phase: SourcePhase): string {
  switch (phase) {
    case 'failed': {
      return m.notebooks_source_state_failed();
    }
    case 'indexing': {
      return m.notebooks_source_state_indexing();
    }
    case 'paused': {
      return m.notebooks_source_state_paused();
    }
    case 'reading': {
      return m.notebooks_source_state_reading();
    }
    case 'ready': {
      return m.notebooks_source_state_ready();
    }
    case 'waiting': {
      return m.notebooks_source_state_waiting();
    }
  }
}

/** Why a source failed or why its indexing waits, or `null` while nothing went wrong. */
export function sourceProblem(source: SourceView): string | null {
  const reason = sourceFailureMessage(source.failure ?? '');
  switch (sourcePhase(source)) {
    case 'failed': {
      return reason;
    }
    case 'paused': {
      return m.notebooks_source_paused_description({ reason });
    }
    case 'indexing':
    case 'reading':
    case 'ready':
    case 'waiting': {
      return null;
    }
  }
}

/** How far a source's indexing is, such as "12 of 40 passages". */
export function sourceProgress(source: SourceView): string {
  return m.notebooks_source_progress({ embedded: formatCount(source.embedded), total: formatCount(source.passages) });
}

/** The size of a source's search, such as "40 passages". */
export function sourcePassages(source: SourceView): string {
  return m.notebooks_source_passages({ count: source.passages });
}

/** Warning line for a source row when one or more PDF pages failed to read, or `null` when none were skipped. */
export function sourceSkippedPagesWarning(
  source: SourceView,
  maxListed: number = ROW_SKIPPED_PAGES_LIMIT,
): string | null {
  const count = source.skippedPageCount;
  if (count <= 0) {
    return null;
  }
  const shown = source.skippedPages.slice(0, maxListed).map((page) => formatCount(page));
  if (shown.length === 0) {
    return m.notebooks_source_skipped_pages_count({ count });
  }
  const isOneSkipped = count === 1;
  const hasOneShown = shown.length === 1;
  if (isOneSkipped && hasOneShown) {
    return m.notebooks_source_skipped_page({ page: shown[0] });
  }
  const more = count - shown.length;
  const pages = formatList(shown);
  return more > 0
    ? m.notebooks_source_skipped_pages_more({ count, more, pages })
    : m.notebooks_source_skipped_pages({ count, pages });
}

/** Warning banner title and description for the source viewer when PDF pages failed to read. */
export function viewerSkippedPagesWarning(
  source: SourceView,
  maxListed: number = VIEWER_SKIPPED_PAGES_LIMIT,
): SkippedPagesNotice | null {
  const count = source.skippedPageCount;
  if (count <= 0) {
    return null;
  }
  const title = m.notebooks_viewer_skipped_pages_title({ count });
  const shown = source.skippedPages.slice(0, maxListed).map((page) => formatCount(page));
  if (shown.length === 0) {
    return { description: m.notebooks_viewer_skipped_pages_description_count(), title };
  }
  const isOneSkipped = count === 1;
  const hasOneShown = shown.length === 1;
  if (isOneSkipped && hasOneShown) {
    return { description: m.notebooks_viewer_skipped_page_description({ page: shown[0] }), title };
  }
  const more = count - shown.length;
  const pages = formatList(shown);
  const description =
    more > 0
      ? m.notebooks_viewer_skipped_pages_description_more({ more, pages })
      : m.notebooks_viewer_skipped_pages_description({ pages });
  return { description, title };
}

/**
 * Whether a source can be tried again: one that failed while it was
 * indexed. One that failed while it was read has lost its bytes.
 */
export function canRetry(source: SourceView): boolean {
  const failed = source.state === 'failed';
  const wasRead = source.passages > 0;
  return failed && wasRead;
}

/** Where a section stands, such as "Page 3" or "Optics › Lenses", or `null` for the whole of a text. */
export function sectionPlaceLabel(place: SectionPlace): string | null {
  switch (place.kind) {
    case 'headings': {
      return place.path.length === 0 ? null : place.path.join(' › ');
    }
    case 'page': {
      return m.notebooks_page({ page: place.number });
    }
    case 'whole': {
      return null;
    }
  }
}
