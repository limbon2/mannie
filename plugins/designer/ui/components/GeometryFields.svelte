<script lang="ts">
  import * as Field from '@mannie/plugin-sdk/components/field';
  import { Input } from '@mannie/plugin-sdk/components/input';
  import { formatCount } from '@mannie/plugin-sdk/format';

  import { m } from '../generated/messages.js';
  import type { ProjectViewport } from '../state/viewport.svelte.js';
  import { DOCUMENT_LIMIT, type GeometryField } from '../utils/canvas-geometry.js';
  import { MAX_ROTATION_INPUT_DEGREES } from '../utils/canvas-rotate.js';

  interface Props {
    viewport: ProjectViewport;
  }

  type GeometryInputEvent = Event & { currentTarget: HTMLInputElement };
  type GeometryFocusEvent = FocusEvent & { currentTarget: HTMLInputElement };

  const fields = ['x', 'y', 'width', 'height'] as const;
  const labels = {
    height: m.designer_geometry_height,
    width: m.designer_geometry_width,
    x: m.designer_geometry_x,
    y: m.designer_geometry_y,
  };

  let { viewport }: Props = $props();

  const id = $props.id();

  let group = $state<HTMLFieldSetElement | null>(null);

  const anyGeometryInvalid = $derived(fields.some((field) => viewport.geometryInvalid(field)));
  const rotationInvalid = $derived(viewport.rotationInvalid());
  const anyInvalid = $derived(anyGeometryInvalid || rotationInvalid);

  function change(field: GeometryField, event: GeometryInputEvent): void {
    viewport.changeGeometry(field, event.currentTarget.value);
  }

  function changeRotation(event: GeometryInputEvent): void {
    viewport.changeRotation(event.currentTarget.value);
  }

  function cancelBeforeNavigation(event: PointerEvent): void {
    const primary = event.button === 0 && event.isPrimary;
    const target = event.target;
    const hasElement = target instanceof Element;
    if (!primary || !group?.contains(document.activeElement) || !hasElement) {
      return;
    }

    // Pointer-down transfers focus before a project or dialog button handles its click.
    const targetProject = target.closest<HTMLButtonElement>('button[data-designer-project]')?.dataset.designerProject;
    const switchesProject = targetProject !== undefined && targetProject !== viewport.projectId;
    const opensDialog = target.closest('[data-designer-projects-add], [aria-haspopup="dialog"]') !== null;
    if (switchesProject || opensDialog) {
      viewport.cancelPreview();
    }
  }

  function shouldCancelBlur(event: GeometryFocusEvent): boolean {
    const target = event.relatedTarget;
    const dialog = target instanceof Element && target.closest('[role="dialog"], [role="alertdialog"]') !== null;
    const inactive = event.currentTarget.closest('[inert]') !== null || !document.hasFocus();
    return dialog || inactive;
  }

  function leave(field: GeometryField, event: GeometryFocusEvent): void {
    if (shouldCancelBlur(event)) {
      viewport.cancelGeometry(field);
      return;
    }

    viewport.commitGeometry(field);
  }

  function leaveRotation(event: GeometryFocusEvent): void {
    if (shouldCancelBlur(event)) {
      viewport.cancelRotation();
      return;
    }

    viewport.commitRotation();
  }

  function handleKey(field: GeometryField, event: KeyboardEvent): void {
    if (event.isComposing) {
      return;
    }
    if (event.key === 'Enter') {
      event.preventDefault();
      viewport.commitGeometry(field);
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      viewport.cancelGeometry(field);
    }
  }

  function handleRotationKey(event: KeyboardEvent): void {
    if (event.isComposing) {
      return;
    }
    if (event.key === 'Enter') {
      event.preventDefault();
      viewport.commitRotation();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      viewport.cancelRotation();
    }
  }
</script>

<svelte:window onpointerdowncapture={cancelBeforeNavigation} />

<Field.Set class="min-w-0 shrink-0 gap-1" bind:ref={group}>
  <Field.Legend class="sr-only">{m.designer_geometry_label()}</Field.Legend>

  <Field.Group class="grid max-w-md grid-cols-5 gap-2">
    {#each fields as field (field)}
      {const invalid = $derived(viewport.geometryInvalid(field))}
      {const disabled = $derived(!viewport.canEditField(field))}
      <Field.Field class="min-w-0 gap-1" data-disabled={disabled} data-invalid={invalid}>
        <Field.Label for={`${id}-${field}`}>{labels[field]()}</Field.Label>
        <Input
          id={`${id}-${field}`}
          class="h-8 px-2 text-xs"
          aria-describedby={invalid ? `${id}-error` : undefined}
          aria-invalid={invalid}
          autocomplete="off"
          data-designer-geometry={field}
          {disabled}
          inputmode="decimal"
          type="text"
          value={viewport.geometryText(field)}
          onblur={(event: GeometryFocusEvent) => leave(field, event)}
          oninput={(event: GeometryInputEvent) => change(field, event)}
          onkeydown={(event: KeyboardEvent) => handleKey(field, event)}
        />
      </Field.Field>
    {/each}

    <Field.Field class="min-w-0 gap-1" data-disabled={!viewport.canEditRotation} data-invalid={rotationInvalid}>
      <Field.Label for={`${id}-rotation`}>{m.designer_geometry_rotation()}</Field.Label>
      <Input
        id={`${id}-rotation`}
        class="h-8 px-2 text-xs"
        aria-describedby={rotationInvalid ? `${id}-error` : undefined}
        aria-invalid={rotationInvalid}
        autocomplete="off"
        data-designer-geometry="rotation"
        disabled={!viewport.canEditRotation}
        inputmode="decimal"
        type="text"
        value={viewport.rotationText()}
        onblur={leaveRotation}
        oninput={changeRotation}
        onkeydown={handleRotationKey}
      />
    </Field.Field>
  </Field.Group>

  <!-- Reserve the message's height. Resizing the native surface cancels an active preview. -->
  <Field.Error id={`${id}-error`} class={anyInvalid ? undefined : 'invisible'} aria-hidden={!anyInvalid}>
    {#if rotationInvalid && !anyGeometryInvalid}
      {m.designer_rotation_invalid({
        max: formatCount(MAX_ROTATION_INPUT_DEGREES),
        min: formatCount(-MAX_ROTATION_INPUT_DEGREES),
      })}
    {:else}
      {m.designer_geometry_invalid({
        max: formatCount(DOCUMENT_LIMIT),
        min: formatCount(-DOCUMENT_LIMIT),
        size: formatCount(1),
      })}
    {/if}
  </Field.Error>
</Field.Set>
