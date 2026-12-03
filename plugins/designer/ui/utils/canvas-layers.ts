import type { DocumentElement } from '../generated/bindings.js';

export interface LayerRow {
  element: DocumentElement;
  id: string;
  number: number;
  stackingIndex: number;
}

/** Returns elements in frontmost-first display order (end of elements array is top of list). */
export function layerRows(elements: readonly DocumentElement[]): LayerRow[] {
  const rows: LayerRow[] = [];
  for (let index = elements.length - 1; index >= 0; index -= 1) {
    const element = elements[index];
    rows.push({
      element,
      id: element.id,
      number: index + 1,
      stackingIndex: index,
    });
  }
  return rows;
}

/** Computes the next layer ID when stepping up or down through frontmost-first rows. */
export function adjacentLayerId(
  rows: readonly LayerRow[],
  currentId: string | null,
  direction: 'down' | 'up',
): string | null {
  if (rows.length === 0) {
    return null;
  }
  if (currentId === null) {
    return direction === 'down' ? rows[0].id : rows[rows.length - 1].id;
  }
  const index = rows.findIndex((row) => row.id === currentId);
  if (index === -1) {
    return rows[0].id;
  }
  const nextIndex = direction === 'down' ? Math.min(rows.length - 1, index + 1) : Math.max(0, index - 1);
  return rows[nextIndex].id;
}
