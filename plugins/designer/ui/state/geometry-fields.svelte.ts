import type { LayerRect } from '@mannie/plugin-sdk/surface';

import { formatGeometryValue, type GeometryEdit, type GeometryField, geometryInput } from '../utils/canvas-geometry.js';
import { normalizeRotation, parseRotationInput } from '../utils/canvas-rotate.js';

interface FieldDraft {
  invalid: boolean;
  text: string;
}

/** The accepted values include completed edits waiting their turn to reach the store. */
export class GeometryFields {
  #accepted = $state.raw<LayerRect | null>(null);
  #acceptedRotation = $state<number>(0);
  #drafts = $state<Partial<Record<GeometryField, FieldDraft | null>>>({});
  #rotationDraft = $state<FieldDraft | null>(null);
  #active: 'rotation' | GeometryField | null = null;

  reset(accepted: LayerRect | null, rotation = 0): void {
    this.#accepted = accepted;
    this.#acceptedRotation = normalizeRotation(rotation);
    this.cancelDrafts();
  }

  accept(geometry: LayerRect | null): void {
    this.#accepted = geometry;
  }

  acceptRotation(rotation: number): void {
    this.#acceptedRotation = normalizeRotation(rotation);
  }

  get accepted(): LayerRect | null {
    return this.#accepted;
  }

  get acceptedRotation(): number {
    return this.#acceptedRotation;
  }

  text(field: GeometryField): string {
    const value = this.#accepted?.[field];
    return this.#drafts[field]?.text ?? (value === undefined ? '' : formatGeometryValue(value));
  }

  rotationText(): string {
    if (this.#accepted === null) {
      return '';
    }
    return this.#rotationDraft?.text ?? formatGeometryValue(this.#acceptedRotation);
  }

  invalid(field: GeometryField): boolean {
    return this.#drafts[field]?.invalid === true;
  }

  rotationInvalid(): boolean {
    return this.#rotationDraft?.invalid === true;
  }

  change(field: GeometryField, text: string): void {
    if (!this.#accepted) {
      return;
    }
    const invalid = this.invalid(field) && geometryInput(this.#accepted, field, text) === null;

    this.#drafts[field] = { invalid, text };
    this.#active = field;
  }

  changeRotation(text: string): void {
    if (!this.#accepted) {
      return;
    }
    const invalid = this.rotationInvalid() && parseRotationInput(text) === null;

    this.#rotationDraft = { invalid, text };
    this.#active = 'rotation';
  }

  get preview(): LayerRect | null {
    const field = this.#active;
    const isGeometryField = field !== null && field !== 'rotation';
    if (!isGeometryField || !this.#accepted) {
      return null;
    }
    const draft = this.#drafts[field];
    return draft ? geometryInput(this.#accepted, field, draft.text) : null;
  }

  get rotationPreview(): number | null {
    const editingRotation = this.#active === 'rotation';
    if (!editingRotation || !this.#accepted || !this.#rotationDraft) {
      return null;
    }
    return parseRotationInput(this.#rotationDraft.text);
  }

  commit(field: GeometryField): GeometryEdit | null {
    const draft = this.#drafts[field];
    if (!draft || !this.#accepted) {
      return null;
    }
    const next = geometryInput(this.#accepted, field, draft.text);
    if (!next) {
      draft.invalid = true;
      return null;
    }
    this.cancel(field);
    if (next[field] === this.#accepted[field]) {
      return null;
    }
    this.#accepted = next;
    return { field, value: next[field] };
  }

  commitRotation(): number | null {
    const draft = this.#rotationDraft;
    if (!draft || !this.#accepted) {
      return null;
    }
    const next = parseRotationInput(draft.text);
    if (next === null) {
      draft.invalid = true;
      return null;
    }
    this.cancelRotation();
    if (next === this.#acceptedRotation) {
      return null;
    }
    this.#acceptedRotation = next;
    return next;
  }

  cancel(field: GeometryField): void {
    this.#drafts[field] = null;
    if (this.#active === field) {
      this.#active = null;
    }
  }

  cancelRotation(): void {
    this.#rotationDraft = null;
    if (this.#active === 'rotation') {
      this.#active = null;
    }
  }

  cancelDrafts(keepErrors = false): void {
    this.#active = null;
    if (keepErrors) {
      // Showing a field error can resize the viewport. Keep its text available for correction.
      this.#drafts = Object.fromEntries(Object.entries(this.#drafts).filter(([, draft]) => draft?.invalid));
      if (!this.#rotationDraft?.invalid) {
        this.#rotationDraft = null;
      }
    } else {
      this.#drafts = {};
      this.#rotationDraft = null;
    }
  }
}
