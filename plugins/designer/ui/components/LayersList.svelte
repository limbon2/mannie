<script lang="ts">
  import { Button } from '@mannie/plugin-sdk/components/button';
  import * as Sidebar from '@mannie/plugin-sdk/components/sidebar';
  import { formatCount } from '@mannie/plugin-sdk/format';
  import SquareIcon from '@mannie/plugin-sdk/icons/square';

  import { m } from '../generated/messages.js';
  import { activeCanvas } from '../state/active-canvas.svelte.js';
  import { deleteShortcutOf } from '../utils/canvas-elements.js';
  import { adjacentLayerId, layerRows } from '../utils/canvas-layers.js';

  let listRef = $state<HTMLElement | null>(null);

  const viewport = $derived(activeCanvas.viewport);
  const rows = $derived(viewport ? layerRows(viewport.elements) : []);
  const isLoading = $derived(viewport !== null && viewport.loading && viewport.confirmed === null);
  const hasDocumentFailure = $derived(
    viewport !== null && viewport.documentError !== null && viewport.confirmed === null,
  );

  function selectLayer(id: string): void {
    viewport?.selectById(id);
  }

  function focusLayerRow(id: string): void {
    const target = listRef?.querySelector<HTMLButtonElement>(`[data-designer-layer="${id}"]`);
    target?.focus();
  }

  function handleLayerKeyDown(id: string, event: KeyboardEvent): void {
    if (!viewport) {
      return;
    }
    const isArrow = event.key === 'ArrowDown' || event.key === 'ArrowUp';
    if (isArrow) {
      const direction = event.key === 'ArrowDown' ? 'down' : 'up';
      const nextId = adjacentLayerId(rows, id, direction);
      if (nextId !== null) {
        event.preventDefault();
        viewport.selectById(nextId);
        focusLayerRow(nextId);
      }
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      viewport.selectById(null);
      return;
    }
    if (deleteShortcutOf(event) && viewport.canDelete) {
      event.preventDefault();
      event.stopPropagation();
      const deletingLast = rows.length <= 1;
      viewport.deleteSelected();
      if (deletingLast) {
        document.querySelector<HTMLButtonElement>('[data-designer-add-rectangle]')?.focus();
      } else {
        document.querySelector<HTMLButtonElement>('[data-designer-canvas]')?.focus();
      }
    }
  }
</script>

{#if viewport !== null}
  <Sidebar.Group class="group-data-[collapsible=icon]:hidden" data-designer-layers="">
    <Sidebar.GroupLabel>{m.designer_layers_title()}</Sidebar.GroupLabel>

    <Sidebar.GroupContent>
      {#if isLoading}
        <p class="px-2 text-xs text-muted-foreground" data-designer-layers-loading="">
          {m.designer_layers_loading()}
        </p>
      {:else if viewport.failure !== null}
        <div
          class="flex flex-col items-start gap-2 px-2 text-xs text-muted-foreground"
          data-designer-layers-error=""
          role="alert"
        >
          <p>{viewport.failure.message}</p>
          {#if viewport.failure.retry}
            <Button size="sm" variant="outline" onclick={() => void viewport.open()}>{m.designer_try_again()}</Button>
          {/if}
        </div>
      {:else if hasDocumentFailure}
        <div
          class="flex flex-col items-start gap-2 px-2 text-xs text-muted-foreground"
          data-designer-layers-error=""
          role="alert"
        >
          <p>{viewport.documentError}</p>
          <Button size="sm" variant="outline" onclick={() => viewport.retryDocument()}>{m.designer_try_again()}</Button>
        </div>
      {:else if rows.length === 0}
        <p class="px-2 text-xs text-muted-foreground" data-designer-layers-empty="">{m.designer_layers_empty()}</p>
      {:else}
        <div bind:this={listRef} class="max-h-72 overflow-y-auto overscroll-contain" data-designer-layers-scroll="">
          <Sidebar.Menu>
            {#each rows as row (row.id)}
              {const selected = $derived(viewport.selectedId === row.id)}
              <Sidebar.MenuItem>
                <Sidebar.MenuButton
                  aria-current={selected ? 'true' : undefined}
                  data-designer-layer={row.id}
                  data-designer-layer-selected={selected ? '' : undefined}
                  isActive={selected}
                  onclick={() => selectLayer(row.id)}
                  onkeydown={(event: KeyboardEvent) => handleLayerKeyDown(row.id, event)}
                >
                  <SquareIcon class="size-3.5 shrink-0" />
                  <span class="truncate">{m.designer_layer_rectangle({ number: formatCount(row.number) })}</span>
                </Sidebar.MenuButton>
              </Sidebar.MenuItem>
            {/each}
          </Sidebar.Menu>
        </div>
      {/if}
    </Sidebar.GroupContent>
  </Sidebar.Group>
{/if}
