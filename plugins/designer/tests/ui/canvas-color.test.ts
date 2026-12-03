import { describe, expect, it } from 'vitest';

import { DEFAULT_FILL, FILL_SWATCHES, isCanonicalFill, parseHexFill } from '../../ui/utils/canvas-color.js';

describe('canvas-color', () => {
  it('defines canonical default fill and preset swatches', () => {
    expect(isCanonicalFill(DEFAULT_FILL)).toBe(true);
    expect(FILL_SWATCHES.length).toBeGreaterThanOrEqual(6);
    for (const swatch of FILL_SWATCHES) {
      expect(isCanonicalFill(swatch)).toBe(true);
    }
  });

  it('parses 6-digit hex with or without leading hash and normalizes to lowercase', () => {
    expect(parseHexFill('#00FF80')).toBe('#00ff80');
    expect(parseHexFill('00ff80')).toBe('#00ff80');
    expect(parseHexFill('  #AaBbCc  ')).toBe('#aabbcc');
  });

  it('expands 3-digit hex shorthand to canonical 6-digit hex', () => {
    expect(parseHexFill('#0f0')).toBe('#00ff00');
    expect(parseHexFill('F0A')).toBe('#ff00aa');
    expect(parseHexFill(' #123 ')).toBe('#112233');
  });

  it('rejects incomplete, alpha, named and malformed color strings', () => {
    expect(parseHexFill('')).toBeNull();
    expect(parseHexFill('#')).toBeNull();
    expect(parseHexFill('#12')).toBeNull();
    expect(parseHexFill('#1234')).toBeNull();
    expect(parseHexFill('#12345')).toBeNull();
    expect(parseHexFill('#12345678')).toBeNull();
    expect(parseHexFill('#gggggg')).toBeNull();
    expect(parseHexFill('red')).toBeNull();
    expect(parseHexFill('rgb(255, 0, 0)')).toBeNull();
  });

  it('checks canonical lowercase 6-digit hex strictly', () => {
    expect(isCanonicalFill('#ff0000')).toBe(true);
    expect(isCanonicalFill('#FF0000')).toBe(false);
    expect(isCanonicalFill('#f00')).toBe(false);
    expect(isCanonicalFill('ff0000')).toBe(false);
  });
});
