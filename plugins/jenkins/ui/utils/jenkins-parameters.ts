// Pure helpers for normalizing Jenkins build parameter choice options before
// rendering them in the Build with Parameters dialog (ADR-0084).
import type { ParameterDefinition } from '../generated/bindings.js';

/** Normalized option rendered inside a Jenkins choice parameter dropdown. */
export interface ChoiceOption {
  readonly isEmpty: boolean;
  readonly label: string;
  readonly rawValue: string;
  readonly selectValue: string;
}

/**
 * Deduplicates Jenkins choice values while preserving order, includes any
 * non-empty default or current selection missing from the list, and assigns a
 * collision-free sentinel value when an empty string (`""`) is a valid choice.
 *
 * Returns an empty array when the parameter has no choices at all so callers
 * can fall back to an editable text input instead of rendering an empty menu.
 */
export function buildChoiceOptions(
  param: ParameterDefinition,
  currentValue: string | undefined,
  emptyLabel: string,
): readonly ChoiceOption[] {
  const seen = new Set<string>();
  const rawValues: string[] = [];

  for (const choice of param.choices) {
    if (!seen.has(choice)) {
      seen.add(choice);
      rawValues.push(choice);
    }
  }

  if (rawValues.length === 0) {
    return [];
  }

  const defaultVal = param.defaultValue;
  const shouldPrependDefault = defaultVal !== null && defaultVal !== '' && !seen.has(defaultVal);
  if (shouldPrependDefault) {
    seen.add(defaultVal);
    rawValues.unshift(defaultVal);
  }

  const shouldPrependCurrent = currentValue !== undefined && currentValue !== '' && !seen.has(currentValue);
  if (shouldPrependCurrent) {
    seen.add(currentValue);
    rawValues.unshift(currentValue);
  }

  let emptySentinel = '__mannie_empty_choice__';
  while (seen.has(emptySentinel)) {
    emptySentinel += '_';
  }

  return rawValues.map((rawValue) => ({
    isEmpty: rawValue === '',
    label: rawValue === '' ? emptyLabel : rawValue,
    rawValue,
    selectValue: rawValue === '' ? emptySentinel : rawValue,
  }));
}
