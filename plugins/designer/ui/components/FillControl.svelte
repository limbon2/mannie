<script lang="ts">
  import { Button } from '@mannie/plugin-sdk/components/button';
  import * as Field from '@mannie/plugin-sdk/components/field';
  import { Input } from '@mannie/plugin-sdk/components/input';

  import { m } from '../generated/messages.js';
  import type { ProjectViewport } from '../state/viewport.svelte.js';
  import { FILL_SWATCHES } from '../utils/canvas-color.js';

  interface Props {
    viewport: ProjectViewport;
  }

  type FillInputEvent = Event & { currentTarget: HTMLInputElement };
  type FillFocusEvent = FocusEvent & { currentTarget: HTMLInputElement };

  let { viewport }: Props = $props();

  const id = $props.id();

  let group = $state<HTMLFieldSetElement | null>(null);

  const invalid = $derived(viewport.fillInvalid());
  const currentColor = $derived(viewport.fillColor());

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

  function shouldCancelBlur(event: FillFocusEvent): boolean {
    const target = event.relatedTarget;
    const dialog = target instanceof Element && target.closest('[role="dialog"], [role="alertdialog"]') !== null;
    const inactive = event.currentTarget.closest('[inert]') !== null || !document.hasFocus();
    return dialog || inactive;
  }

  function handleHexInput(event: FillInputEvent): void {
    viewport.changeFillText(event.currentTarget.value);
  }

  function handleHexBlur(event: FillFocusEvent): void {
    if (shouldCancelBlur(event)) {
      viewport.cancelFillText();
      return;
    }
    viewport.commitFillText();
  }

  function handleHexKey(event: KeyboardEvent): void {
    if (event.isComposing) {
      return;
    }
    if (event.key === 'Enter') {
      event.preventDefault();
      viewport.commitFillText();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      viewport.cancelFillText();
    }
  }

  function handlePickerInput(event: FillInputEvent): void {
    viewport.previewFillColor(event.currentTarget.value);
  }

  function handlePickerChange(event: FillInputEvent): void {
    viewport.commitFillColor(event.currentTarget.value);
  }

  function selectSwatch(color: string): void {
    viewport.commitFillColor(color);
  }
</script>

<svelte:window onpointerdowncapture={cancelBeforeNavigation} />

<Field.Set class="min-w-0 shrink-0 gap-1" data-designer-fill="" bind:ref={group}>
  <Field.Legend class="sr-only">{m.designer_fill_label()}</Field.Legend>

  <div class="flex flex-wrap items-end gap-2">
    <Field.Field class="w-36 min-w-0 gap-1" data-disabled={!viewport.canEditGeometry} data-invalid={invalid}>
      <Field.Label for={`${id}-hex`}>{m.designer_fill_label()}</Field.Label>
      <div class="flex items-center gap-1.5">
        <input
          class="size-8 shrink-0 cursor-pointer rounded-md border border-input bg-background p-0.5 disabled:cursor-not-allowed disabled:opacity-50"
          aria-label={m.designer_fill_picker()}
          data-designer-fill-picker=""
          disabled={!viewport.canEditGeometry}
          type="color"
          value={currentColor}
          onchange={handlePickerChange}
          oninput={handlePickerInput}
        />
        <Input
          id={`${id}-hex`}
          class="h-8 min-w-0 px-2 font-mono text-xs"
          aria-describedby={invalid ? `${id}-error` : undefined}
          aria-invalid={invalid}
          aria-label={m.designer_fill_hex()}
          autocomplete="off"
          data-designer-fill-hex=""
          disabled={!viewport.canEditGeometry}
          spellcheck={false}
          type="text"
          value={viewport.fillText()}
          onblur={handleHexBlur}
          oninput={handleHexInput}
          onkeydown={handleHexKey}
        />
      </div>
    </Field.Field>

    <div class="flex flex-wrap items-center gap-1 pb-1" aria-label={m.designer_fill_label()} role="group">
      {#each FILL_SWATCHES as swatch (swatch)}
        {const active = $derived(viewport.canEditGeometry && currentColor === swatch)}
        <Button
          class="size-6 rounded-sm p-0.5"
          aria-label={m.designer_fill_swatch({ color: swatch })}
          aria-pressed={active}
          data-designer-fill-swatch={swatch}
          disabled={!viewport.canEditGeometry}
          size="icon-sm"
          title={swatch}
          variant={active ? 'secondary' : 'outline'}
          onclick={() => selectSwatch(swatch)}
        >
          <span class="size-full rounded-[2px] border border-border" style:background-color={swatch}></span>
        </Button>
      {/each}
    </div>
  </div>

  <!-- Reserve the message's height. Resizing the native surface cancels an active preview. -->
  <Field.Error
    id={`${id}-error`}
    class={invalid ? undefined : 'invisible'}
    aria-hidden={!invalid}
    data-designer-fill-error=""
  >
    {m.designer_fill_invalid()}
  </Field.Error>
</Field.Set>
