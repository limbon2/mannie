// @ts-check
// Checks that no stylesheet of the desktop app's frontend contains CSS patterns
// that hurt restyle or GPU performance on low-end integrated graphics:
// - `*` after a `:has()`, as Tailwind's `group-has-*` variants compile to
//   (docs/roadmap/m14-validation.md);
// - universal-subject `:has()` selectors such as `:is(.cls > *):has(...)`,
//   which Blink indexes in its universal rule bucket;
// - `@keyframes` animating `filter` (such as `tw-animate-css` `blur(0)`) or
//   non-composited `background-position` (such as `tw-shimmer`);
// - scroll-driven `animation-timeline: scroll(...)` masks and `mask-composite`
//   fades on scrolling blocks;
// - `backdrop-filter` declarations on overlays.
//
// `task build` and `task e2e:build` run this script after the frontend build.
//
// Usage: node scripts/check-css.mjs

import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

/** The characters that open and close a group in which a comma does not end a selector. */
const OPENERS = new Set(['(', '[']);
const CLOSERS = new Set([')', ']']);

/** Top-level CSS combinators separating compound selectors. */
const COMBINATORS = new Set([' ', '\t', '\n', '\r', '>', '+', '~']);

/** Characters that begin a CSS tag name outside pseudo-classes. */
const TAG_START = /[a-zA-Z_-]/u;

/** Characters allowed inside a CSS pseudo-class or pseudo-element identifier. */
const PSEUDO_NAME = /[a-zA-Z0-9_-]/u;

/** A `:has()` with up to two levels of parentheses inside, then `*`, with or without a combinator before it. */
const STAR_AFTER_HAS = /:has\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\)\s*[>+~]?\s*\*/u;

/** Keyframe properties that force GPU filter passes or main-thread repaints. */
const EXPENSIVE_KEYFRAME_PROPERTIES = [
  { pattern: /(?<![a-z-])filter\s*:/u, property: 'filter' },
  { pattern: /(?<![a-z-])background-position\s*:/u, property: 'background-position' },
];

/** Declarations that allocate offscreen mask surfaces or blur behind overlays. */
const EXPENSIVE_DECLARATIONS = [
  { pattern: /(?<![a-z-])animation-timeline\s*:\s*scroll\(/u, reason: 'scroll-driven animation-timeline mask' },
  { pattern: /(?<![a-z-])(?:-webkit-)?mask-composite\s*:/u, reason: 'mask-composite render surface' },
  { pattern: /(?<![a-z-])(?:-webkit-)?backdrop-filter\s*:/u, reason: 'backdrop-filter blur' },
];

/**
 * Strips CSS block comments from a stylesheet.
 * @param {string} css
 * @returns {string}
 */
function stripComments(css) {
  return css.replaceAll(/\/\*[\s\S]*?\*\//gu, '');
}

/**
 * Advances past a balanced `(...)` or `[...]` group starting at `start`, returning
 * the index of the closing delimiter (or the end of the string).
 * @param {string} text
 * @param {number} start
 * @returns {number}
 */
function findMatchingCloser(text, start) {
  let depth = 0;
  for (let index = start; index < text.length; index += 1) {
    const character = text[index] ?? '';
    if (character === '\\') {
      index += 1;
      continue;
    }
    if (OPENERS.has(character)) {
      depth += 1;
    } else if (CLOSERS.has(character)) {
      depth -= 1;
      if (depth === 0) {
        return index;
      }
    }
  }
  return text.length - 1;
}

/**
 * Advances past an identifier (tag, class or ID) starting at `start`, honoring
 * backslash escapes, and returns the index of the first character after it.
 * @param {string} text
 * @param {number} start
 * @returns {number}
 */
function skipIdentifier(text, start) {
  let index = start;
  while (index < text.length) {
    const character = text[index] ?? '';
    if (character === '\\') {
      index += 2;
      continue;
    }
    const endsToken =
      character === ':' || character === '[' || character === '.' || character === '#' || character === '*';
    if (endsToken || COMBINATORS.has(character)) {
      break;
    }
    index += 1;
  }
  return index;
}

/**
 * The selectors of a selector list, split at its commas outside parentheses,
 * brackets and backslash escapes.
 * @param {string} list
 * @returns {string[]}
 */
function selectorsOf(list) {
  const selectors = [];
  let depth = 0;
  let start = 0;
  for (let index = 0; index < list.length; index += 1) {
    const character = list[index] ?? '';
    if (character === '\\') {
      index += 1;
      continue;
    }
    const isComma = character === ',';
    const isOutsideGroups = depth === 0;
    if (OPENERS.has(character)) {
      depth += 1;
    } else if (CLOSERS.has(character)) {
      depth -= 1;
    } else if (isComma && isOutsideGroups) {
      selectors.push(list.slice(start, index).trim());
      start = index + 1;
    }
  }
  selectors.push(list.slice(start).trim());
  return selectors;
}

/**
 * The rightmost compound selector of a complex selector, after the last
 * top-level combinator.
 * @param {string} selector
 * @returns {string}
 */
function subjectCompound(selector) {
  let depth = 0;
  let lastCombinator = -1;
  for (let index = 0; index < selector.length; index += 1) {
    const character = selector[index] ?? '';
    if (character === '\\') {
      index += 1;
      continue;
    }
    const isTopLevelCombinator = depth === 0 && COMBINATORS.has(character);
    if (OPENERS.has(character)) {
      depth += 1;
    } else if (CLOSERS.has(character)) {
      depth -= 1;
    } else if (isTopLevelCombinator) {
      lastCombinator = index;
    }
  }
  return selector.slice(lastCombinator + 1).trim();
}

/**
 * Whether `compound[index]` is a character inside a pseudo-class or pseudo-element name.
 * @param {string} compound
 * @param {number} index
 * @returns {boolean}
 */
function isPseudoNameAt(compound, index) {
  const withinBounds = index < compound.length;
  const matchesName = PSEUDO_NAME.test(compound[index] ?? '');
  return withinBounds && matchesName;
}

/**
 * Inspects a single compound selector for concrete Blink RuleSet keys, top-level
 * `:has(...)`, and `:is(...)`/`:where(...)` arguments.
 * @param {string} compound
 * @returns {{ hasKey: boolean, hasTopLevelHas: boolean, isOrWhereArgs: string[] }}
 */
function inspectCompound(compound) {
  let hasKey = false;
  let hasTopLevelHas = false;
  /** @type {string[]} */
  const isOrWhereArgs = [];

  let index = 0;
  while (index < compound.length) {
    const character = compound[index] ?? '';
    if (character === ':') {
      index += 1;
      if (compound[index] === ':') {
        index += 1;
      }
      const nameStart = index;
      while (isPseudoNameAt(compound, index)) {
        index += 1;
      }
      const name = compound.slice(nameStart, index).toLowerCase();
      if (compound[index] === '(') {
        const close = findMatchingCloser(compound, index);
        const inner = compound.slice(index + 1, close);
        const isBranchPseudo = name === 'is' || name === 'where';
        if (name === 'has') {
          hasTopLevelHas = true;
        } else if (isBranchPseudo) {
          isOrWhereArgs.push(inner);
        }
        index = close + 1;
      }
      continue;
    }

    if (character === '[') {
      hasKey = true;
      index = findMatchingCloser(compound, index) + 1;
      continue;
    }

    if (character === '*') {
      index += 1;
      continue;
    }

    const isClassOrId = character === '.' || character === '#';
    if (isClassOrId) {
      hasKey = true;
      index = skipIdentifier(compound, index + 1);
      continue;
    }

    const isTagStart = character === '\\' || TAG_START.test(character);
    if (isTagStart) {
      hasKey = true;
      index = skipIdentifier(compound, index);
      continue;
    }

    index += 1;
  }

  return { hasKey, hasTopLevelHas, isOrWhereArgs };
}

/**
 * Whether a selector gives Blink a concrete tag, class, ID or attribute key on
 * its subject compound selector (directly or across every branch of `:is()`/`:where()`).
 * @param {string} selector
 * @returns {boolean}
 */
function hasConcreteSubjectKey(selector) {
  const compound = subjectCompound(selector);
  if (compound === '') {
    return false;
  }
  const { hasKey, isOrWhereArgs } = inspectCompound(compound);
  if (hasKey) {
    return true;
  }
  return isOrWhereArgs.some((argument) => {
    const branches = selectorsOf(argument).filter((branch) => branch !== '');
    const hasBranches = branches.length > 0;
    const everyBranchKeyed = branches.every((branch) => hasConcreteSubjectKey(branch));
    return hasBranches && everyBranchKeyed;
  });
}

/**
 * The selectors of a stylesheet that put `*` after a `:has()`.
 * @param {string} css
 * @returns {string[]}
 */
export function starsAfterHas(css) {
  const withoutComments = stripComments(css);
  const found = [];
  // The text before each `{` is a rule's selector list or an at-rule's prelude.
  for (const part of withoutComments.split('{')) {
    const prelude = part.slice(part.lastIndexOf('}') + 1).trim();
    if (prelude.startsWith('@') || !prelude.includes(':has(')) {
      continue;
    }
    found.push(...selectorsOf(prelude).filter((selector) => STAR_AFTER_HAS.test(selector)));
  }
  return found;
}

/**
 * The selectors of a stylesheet whose subject combines `:has()` with a universal
 * selector (no concrete tag, class, ID or attribute key on the subject).
 * @param {string} css
 * @returns {string[]}
 */
export function universalHasSelectors(css) {
  const withoutComments = stripComments(css);
  const found = [];
  for (const part of withoutComments.split('{')) {
    const prelude = part.slice(part.lastIndexOf('}') + 1).trim();
    if (prelude.startsWith('@') || !prelude.includes(':has(')) {
      continue;
    }
    for (const selector of selectorsOf(prelude)) {
      const { hasTopLevelHas } = inspectCompound(subjectCompound(selector));
      if (hasTopLevelHas && !hasConcreteSubjectKey(selector)) {
        found.push(selector);
      }
    }
  }
  return found;
}

/**
 * Finds the end index (exclusive) of a `{ ... }` block whose opening brace sits
 * just before `bodyStart`.
 * @param {string} text
 * @param {number} bodyStart
 * @returns {number}
 */
function findBlockEnd(text, bodyStart) {
  let depth = 1;
  let cursor = bodyStart;
  while (cursor < text.length) {
    if (depth === 0) {
      break;
    }
    const character = text[cursor];
    if (character === '{') {
      depth += 1;
    } else if (character === '}') {
      depth -= 1;
    }
    cursor += 1;
  }
  return cursor;
}

/**
 * The `@keyframes` blocks of a stylesheet that animate GPU-expensive or
 * non-composited properties (`filter` or `background-position`).
 * @param {string} css
 * @returns {Array<{ name: string, property: string }>}
 */
export function expensiveKeyframes(css) {
  const withoutComments = stripComments(css);
  /** @type {Array<{ name: string, property: string }>} */
  const found = [];
  const pattern = /@keyframes\s+([^\s{]+)\s*\{/gu;
  let match = pattern.exec(withoutComments);
  while (match !== null) {
    const name = match[1] ?? '';
    const bodyStart = match.index + match[0].length;
    const cursor = findBlockEnd(withoutComments, bodyStart);
    const body = withoutComments.slice(bodyStart, cursor - 1);
    for (const check of EXPENSIVE_KEYFRAME_PROPERTIES) {
      if (check.pattern.test(body)) {
        found.push({ name, property: check.property });
      }
    }
    pattern.lastIndex = cursor;
    match = pattern.exec(withoutComments);
  }
  return found;
}

/**
 * Expensive rendering declarations (`animation-timeline: scroll(...)`,
 * `mask-composite`, `backdrop-filter`) found in a stylesheet.
 * @param {string} css
 * @returns {string[]}
 */
export function expensiveDeclarations(css) {
  const withoutComments = stripComments(css);
  const found = [];
  for (const check of EXPENSIVE_DECLARATIONS) {
    if (check.pattern.test(withoutComments)) {
      found.push(check.reason);
    }
  }
  return found;
}

/**
 * The stylesheets below a folder.
 * @param {string} folder
 * @returns {string[]}
 */
function stylesheetsBelow(folder) {
  return readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith('.css'))
    .map((entry) => join(entry.parentPath, entry.name));
}

const isMain = process.argv[1] === fileURLToPath(import.meta.url);
if (isMain) {
  const output = resolve(import.meta.dirname, '..', 'apps', 'desktop', '.svelte-kit', 'output', 'client');
  if (!existsSync(output)) {
    console.error(`error: ${output} is missing: build the desktop app's frontend first`);
    process.exit(1);
  }
  const stylesheets = stylesheetsBelow(output);
  let failed = false;
  for (const file of stylesheets) {
    const css = readFileSync(file, 'utf8');
    const name = relative(output, file);
    for (const selector of starsAfterHas(css)) {
      console.error(
        `error: ${name} puts * after a :has(), which makes every change of the page restyle all of it: ${selector}`,
      );
      failed = true;
    }
    for (const selector of universalHasSelectors(css)) {
      console.error(
        `error: ${name} combines a universal subject with :has(), putting the rule in Blink's universal bucket: ${selector}`,
      );
      failed = true;
    }
    for (const keyframe of expensiveKeyframes(css)) {
      console.error(
        `error: ${name} animates ${keyframe.property} in @keyframes ${keyframe.name}, hurting low-end GPU performance`,
      );
      failed = true;
    }
    for (const reason of expensiveDeclarations(css)) {
      console.error(`error: ${name} emits a ${reason}, hurting low-end GPU performance`);
      failed = true;
    }
  }
  if (failed) {
    process.exit(1);
  }
  console.log(`check-css: ${String(stylesheets.length)} stylesheet(s) passed all selector and GPU checks`);
}
