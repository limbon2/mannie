/** Default fill color for newly created rectangles. */
export const DEFAULT_FILL = '#ff0000';

/** Curated sRGB preset swatches shown in the Fill control. */
export const FILL_SWATCHES = [
  '#ff0000',
  '#f97316',
  '#eab308',
  '#00ff00',
  '#0000ff',
  '#8b5cf6',
  '#111827',
  '#ffffff',
] as const;

const CANONICAL_HEX_PATTERN = /^#[0-9a-f]{6}$/;
const SHORT_HEX_PATTERN = /^[0-9a-fA-F]{3}$/;
const FULL_HEX_PATTERN = /^[0-9a-fA-F]{6}$/;

/** Returns true when a color string is already canonical lowercase `#rrggbb`. */
export function isCanonicalFill(value: string): boolean {
  return CANONICAL_HEX_PATTERN.test(value);
}

/**
 * Parses a 3- or 6-digit hex color (with or without a leading `#`) into canonical lowercase `#rrggbb`.
 * Returns null for incomplete or malformed inputs.
 */
export function parseHexFill(input: string): string | null {
  const trimmed = input.trim();
  const body = trimmed.startsWith('#') ? trimmed.slice(1) : trimmed;
  if (SHORT_HEX_PATTERN.test(body)) {
    const lower = body.toLowerCase();
    return `#${lower[0]}${lower[0]}${lower[1]}${lower[1]}${lower[2]}${lower[2]}`;
  }
  if (FULL_HEX_PATTERN.test(body)) {
    return `#${body.toLowerCase()}`;
  }
  return null;
}
