<script lang="ts">
  import * as Sidebar from '@mannie/plugin-sdk/components/sidebar';
  import ChevronDownIcon from '@mannie/plugin-sdk/icons/chevron-down';
  import ChevronRightIcon from '@mannie/plugin-sdk/icons/chevron-right';
  import ServerIcon from '@mannie/plugin-sdk/icons/server';

  import type { ServerView } from '../generated/bindings.js';
  import { m } from '../generated/messages.js';
  import { serverList } from '../state/servers.svelte.js';
  import { openServer, shownJobPath, shownServerId } from '../utils/jenkins-places.js';

  import JenkinsPanelJobNode from './JenkinsPanelJobNode.svelte';

  interface Props {
    readonly query: string;
    readonly server: ServerView;
  }

  let { query, server }: Props = $props();

  const isExpanded = $derived(serverList.expanded.has(server.id));
  const rootEntry = $derived(serverList.folderEntry(server.id, null));
  const isRootLoading = $derived(rootEntry === undefined || rootEntry.status === 'loading');
  const isActive = $derived(shownServerId() === server.id && shownJobPath() === null);
  const needle = $derived(query.trim().toLowerCase());
  const visibleJobs = $derived.by(() => {
    const jobs = rootEntry?.jobs ?? [];
    if (needle === '') {
      return jobs;
    }

    return jobs.filter((job) => {
      const nameMatches = job.displayName.toLowerCase().includes(needle);
      const pathMatches = job.fullPath.toLowerCase().includes(needle);
      return nameMatches || pathMatches;
    });
  });

  function selectServer(): void {
    if (!isExpanded) {
      serverList.toggleServer(server.id);
    }
    void openServer(server.id);
  }

  function toggleServer(event: MouseEvent): void {
    event.stopPropagation();
    serverList.toggleServer(server.id);
  }
</script>

<Sidebar.MenuItem>
  <div class="flex items-center gap-0.5">
    <button
      class="inline-flex size-6 shrink-0 items-center justify-center rounded-sm text-muted-foreground hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:ring-2 focus-visible:ring-sidebar-ring focus-visible:outline-none"
      aria-expanded={isExpanded}
      aria-label={isExpanded
        ? m.jenkins_panel_collapse_server({ server: server.name })
        : m.jenkins_panel_expand_server({ server: server.name })}
      data-jenkins-server-toggle={server.name}
      type="button"
      onclick={toggleServer}
    >
      {#if isExpanded}
        <ChevronDownIcon class="size-3.5" aria-hidden="true" />
      {:else}
        <ChevronRightIcon class="size-3.5" aria-hidden="true" />
      {/if}
    </button>

    <Sidebar.MenuButton
      class="min-w-0 flex-1"
      data-jenkins-sidebar-server={server.name}
      {isActive}
      onclick={selectServer}
    >
      <ServerIcon class="size-4 shrink-0" aria-hidden="true" />
      <span class="truncate" data-content>{server.name}</span>
    </Sidebar.MenuButton>
  </div>

  {#if isExpanded}
    <Sidebar.MenuSub>
      {#if isRootLoading}
        <Sidebar.MenuSubItem>
          <span class="px-2 py-1 text-xs text-muted-foreground">{m.jenkins_panel_loading_jobs()}</span>
        </Sidebar.MenuSubItem>
      {:else if rootEntry?.status === 'error'}
        <Sidebar.MenuSubItem>
          <span class="px-2 py-1 text-xs text-destructive">{m.jenkins_jobs_failed_title()}</span>
        </Sidebar.MenuSubItem>
      {:else if visibleJobs.length === 0}
        <Sidebar.MenuSubItem>
          <span class="px-2 py-1 text-xs text-muted-foreground">{m.jenkins_panel_empty_folder()}</span>
        </Sidebar.MenuSubItem>
      {:else}
        {#each visibleJobs as job (job.fullPath)}
          <JenkinsPanelJobNode {job} {query} serverId={server.id} />
        {/each}
      {/if}
    </Sidebar.MenuSub>
  {/if}
</Sidebar.MenuItem>
