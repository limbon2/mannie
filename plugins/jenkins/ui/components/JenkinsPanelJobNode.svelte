<script lang="ts">
  import * as Sidebar from '@mannie/plugin-sdk/components/sidebar';
  import { Spinner } from '@mannie/plugin-sdk/components/spinner';
  import ChevronDownIcon from '@mannie/plugin-sdk/icons/chevron-down';
  import ChevronRightIcon from '@mannie/plugin-sdk/icons/chevron-right';
  import CircleCheckIcon from '@mannie/plugin-sdk/icons/circle-check';
  import CircleDashedIcon from '@mannie/plugin-sdk/icons/circle-dashed';
  import CircleXIcon from '@mannie/plugin-sdk/icons/circle-x';
  import FolderIcon from '@mannie/plugin-sdk/icons/folder';
  import FolderOpenIcon from '@mannie/plugin-sdk/icons/folder-open';
  import TriangleAlertIcon from '@mannie/plugin-sdk/icons/triangle-alert';

  import type { JobSummary } from '../generated/bindings.js';
  import { m } from '../generated/messages.js';
  import { serverList } from '../state/servers.svelte.js';
  import { isContainerKind } from '../utils/jenkins-format.js';
  import { buildStatusLabel } from '../utils/jenkins-messages.js';
  import { openJob, shownJobPath, shownServerId } from '../utils/jenkins-places.js';

  import JenkinsPanelJobNode from './JenkinsPanelJobNode.svelte';

  interface Props {
    readonly job: JobSummary;
    readonly query: string;
    readonly serverId: string;
  }

  let { job, query, serverId }: Props = $props();

  const isContainer = $derived(isContainerKind(job.kind));
  const isExpanded = $derived(isContainer && serverList.isFolderExpanded(serverId, job.fullPath));
  const folderEntry = $derived(isContainer ? serverList.folderEntry(serverId, job.fullPath) : undefined);
  const isFolderLoading = $derived(folderEntry === undefined || folderEntry.status === 'loading');
  const isActive = $derived(shownServerId() === serverId && shownJobPath() === job.fullPath);
  const needle = $derived(query.trim().toLowerCase());
  const visibleChildren = $derived.by(() => {
    const children = folderEntry?.jobs ?? [];
    if (needle === '') {
      return children;
    }

    return children.filter((child) => {
      const nameMatches = child.displayName.toLowerCase().includes(needle);
      const pathMatches = child.fullPath.toLowerCase().includes(needle);
      return nameMatches || pathMatches;
    });
  });

  function handleSelect(): void {
    if (isContainer && !isExpanded) {
      serverList.toggleFolder(serverId, job.fullPath);
    }
    void openJob(serverId, job.fullPath);
  }

  function handleToggle(event: MouseEvent): void {
    event.stopPropagation();
    serverList.toggleFolder(serverId, job.fullPath);
  }
</script>

<Sidebar.MenuSubItem>
  <div class="flex items-center gap-0.5">
    {#if isContainer}
      <button
        class="inline-flex size-5 shrink-0 items-center justify-center rounded-sm text-muted-foreground hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:ring-2 focus-visible:ring-sidebar-ring focus-visible:outline-none"
        aria-expanded={isExpanded}
        aria-label={isExpanded
          ? m.jenkins_panel_collapse_folder({ folder: job.displayName })
          : m.jenkins_panel_expand_folder({ folder: job.displayName })}
        data-jenkins-tree-toggle={job.fullPath}
        type="button"
        onclick={handleToggle}
      >
        {#if isExpanded}
          <ChevronDownIcon class="size-3.5" aria-hidden="true" />
        {:else}
          <ChevronRightIcon class="size-3.5" aria-hidden="true" />
        {/if}
      </button>
    {/if}

    <Sidebar.MenuSubButton
      class="min-w-0 flex-1"
      data-jenkins-tree-job={job.fullPath}
      {isActive}
      onclick={handleSelect}
    >
      {#snippet child({ props })}
        <button {...props} type="button">
          {#if isContainer}
            {#if isExpanded}
              <FolderOpenIcon class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
            {:else}
              <FolderIcon class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
            {/if}
          {:else if job.status === 'running'}
            <Spinner class="size-3 shrink-0" aria-label={buildStatusLabel(job.status)} />
          {:else if job.status === 'success'}
            <CircleCheckIcon class="size-3.5 shrink-0 text-primary" aria-label={buildStatusLabel(job.status)} />
          {:else if job.status === 'failure'}
            <CircleXIcon class="size-3.5 shrink-0 text-destructive" aria-label={buildStatusLabel(job.status)} />
          {:else if job.status === 'unstable'}
            <TriangleAlertIcon
              class="size-3.5 shrink-0 text-muted-foreground"
              aria-label={buildStatusLabel(job.status)}
            />
          {:else}
            <CircleDashedIcon
              class="size-3.5 shrink-0 text-muted-foreground"
              aria-label={buildStatusLabel(job.status)}
            />
          {/if}

          <span class="truncate" data-content>{job.displayName}</span>
        </button>
      {/snippet}
    </Sidebar.MenuSubButton>
  </div>

  {#if isExpanded}
    <Sidebar.MenuSub>
      {#if isFolderLoading}
        <Sidebar.MenuSubItem>
          <span class="px-2 py-1 text-xs text-muted-foreground">{m.jenkins_panel_loading_jobs()}</span>
        </Sidebar.MenuSubItem>
      {:else if folderEntry?.status === 'error'}
        <Sidebar.MenuSubItem>
          <span class="px-2 py-1 text-xs text-destructive">{m.jenkins_jobs_failed_title()}</span>
        </Sidebar.MenuSubItem>
      {:else if visibleChildren.length === 0}
        <Sidebar.MenuSubItem>
          <span class="px-2 py-1 text-xs text-muted-foreground">{m.jenkins_panel_empty_folder()}</span>
        </Sidebar.MenuSubItem>
      {:else}
        {#each visibleChildren as childJob (childJob.fullPath)}
          <JenkinsPanelJobNode job={childJob} {query} {serverId} />
        {/each}
      {/if}
    </Sidebar.MenuSub>
  {/if}
</Sidebar.MenuSubItem>
