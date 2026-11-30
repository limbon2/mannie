// @ts-check
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';

import {
  expensiveDeclarations,
  expensiveKeyframes,
  starsAfterHas,
  universalHasSelectors,
} from '../../scripts/check-css.mjs';

describe('starsAfterHas', () => {
  it("finds Tailwind's group-has variants, a root that :has() a descendant, and a :has() with nested parentheses", () => {
    const css = [
      '.group-has-\\[\\>svg\\]\\/alert\\:col-start-2:is(:where(.group\\/alert):has(>svg) *){grid-column-start:2}',
      ':root:has([data-pane-resizer][data-active=pointer]) *{cursor:ew-resize!important}',
      '.a:is(:where(.group\\/field):has(:where([data-orientation=horizontal])) *){text-wrap:balance}',
      '.b:has(>[data-x])>*{margin:0}',
    ].join('');

    assert.deepEqual(starsAfterHas(css), [
      '.group-has-\\[\\>svg\\]\\/alert\\:col-start-2:is(:where(.group\\/alert):has(>svg) *)',
      ':root:has([data-pane-resizer][data-active=pointer]) *',
      '.a:is(:where(.group\\/field):has(:where([data-orientation=horizontal])) *)',
      '.b:has(>[data-x])>*',
    ]);
  });

  it('leaves a :has() on the element it styles, or followed by a named element, and :has() in an at-rule', () => {
    const css = [
      '.has-data-checked\\:border-primary:has([data-checked]){border-color:red}',
      '[data-slot=alert]:has(>svg)>[data-slot=alert-title]{grid-column-start:2}',
      '.c:has(>[data-slot=field-content]) [role=radio]{margin-top:1px}',
      '@supports selector(:has(*)){.d{color:red}}',
      '* {outline-color:red}',
      '/* :root:has(.x) * */.e{color:red}',
    ].join('\n');

    assert.deepEqual(starsAfterHas(css), []);
  });

  it('finds the selector that puts * after a :has() in a list, and only that one', () => {
    const css = '.f:hover,.g:is(:where(.group\\/item):has([data-slot=item-description]) *),.h{color:red}';

    assert.deepEqual(starsAfterHas(css), ['.g:is(:where(.group\\/item):has([data-slot=item-description]) *)']);
  });
});

describe('universalHasSelectors', () => {
  it('finds Tailwind *:has-[...] child selectors and bare universal :has() subjects', () => {
    const css = [
      ':is(.\\*\\:has-\\[\\>\\[data-slot\\=trace-line\\]\\]\\:flex>*):has(>[data-slot=trace-line]){display:flex}',
      ':is(.\\*\\:has-\\[\\>\\[data-slot\\=code-block-title\\]\\]\\:min-w-0>*):has(>[data-slot=code-block-title]){min-width:0}',
      '[data-slot=code-block-header] > :has(>[data-slot=code-block-title]){min-width:0}',
      '*:has([data-active]){color:red}',
      ':is(.a, *):has(.b){color:blue}',
    ].join('');

    assert.deepEqual(universalHasSelectors(css), [
      ':is(.\\*\\:has-\\[\\>\\[data-slot\\=trace-line\\]\\]\\:flex>*):has(>[data-slot=trace-line])',
      ':is(.\\*\\:has-\\[\\>\\[data-slot\\=code-block-title\\]\\]\\:min-w-0>*):has(>[data-slot=code-block-title])',
      '[data-slot=code-block-header] > :has(>[data-slot=code-block-title])',
      '*:has([data-active])',
      ':is(.a, *):has(.b)',
    ]);
  });

  it('allows :has() on subjects with concrete class, tag, attribute or keyed :is() selectors', () => {
    const css = [
      '.dark\\:has-disabled\\:bg-input\\/30:is(.dark *):has(:disabled){background:red}',
      '[data-slot=trace] > :is(a, button):has(>[data-slot=trace-line]){display:flex}',
      'div:has(>[data-command-group-items]){display:contents}',
      '[data-side-panel-tab]:has(>[role=tab][aria-selected=true]){color:red}',
      '@supports selector(:has(*)){.d{color:red}}',
    ].join('');

    assert.deepEqual(universalHasSelectors(css), []);
  });
});

describe('expensiveKeyframes', () => {
  it('flags filter and background-position animations inside @keyframes', () => {
    const css = [
      '@keyframes enter{0%{opacity:0;filter:blur(var(--tw-enter-blur,0))}}',
      '@keyframes tw-shimmer{0%{background-position:100% 0}to{background-position:0 0}}',
      '@keyframes spin{to{transform:rotate(360deg)}}',
    ].join('');

    assert.deepEqual(expensiveKeyframes(css), [
      { name: 'enter', property: 'filter' },
      { name: 'tw-shimmer', property: 'background-position' },
    ]);
  });

  it('allows compositor-only transform and opacity keyframes', () => {
    const css = [
      '@keyframes enter{0%{opacity:0;transform:scale3d(.95,.95,.95)}}',
      '@keyframes exit{to{opacity:0;transform:translate3d(0,0,0)}}',
      '/* @keyframes bad{from{filter:blur(4px)}} */',
    ].join('');

    assert.deepEqual(expensiveKeyframes(css), []);
  });
});

describe('expensiveDeclarations', () => {
  it('flags scroll-driven mask timelines, mask-composite and backdrop-filter declarations', () => {
    const css = [
      '.scroll-fade-x{-webkit-mask-composite:source-in;mask-composite:intersect;animation-timeline:scroll(self inline)}',
      '.overlay{backdrop-filter:blur(4px)}',
    ].join('');

    assert.deepEqual(expensiveDeclarations(css), [
      'scroll-driven animation-timeline mask',
      'mask-composite render surface',
      'backdrop-filter blur',
    ]);
  });

  it('ignores transition-property lists mentioning backdrop-filter and comments', () => {
    const css = [
      '.transition{transition-property:opacity,transform,filter,-webkit-backdrop-filter,backdrop-filter}',
      '/* backdrop-filter: blur(4px); mask-composite: intersect; animation-timeline: scroll(self y); */',
    ].join('');

    assert.deepEqual(expensiveDeclarations(css), []);
  });
});
