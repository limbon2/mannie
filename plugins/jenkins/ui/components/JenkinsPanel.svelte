<script lang="ts">
  import * as DropdownMenu from '@mannie/plugin-sdk/components/dropdown-menu';
  import { Input } from '@mannie/plugin-sdk/components/input';
  import * as Sidebar from '@mannie/plugin-sdk/components/sidebar';
  import EllipsisVerticalIcon from '@mannie/plugin-sdk/icons/ellipsis-vertical';
  import PlusIcon from '@mannie/plugin-sdk/icons/plus';
  import RefreshCwIcon from '@mannie/plugin-sdk/icons/refresh-cw';
  import SearchIcon from '@mannie/plugin-sdk/icons/search';

  import type { ServerView } from '../generated/bindings.js';
  import { m } from '../generated/messages.js';
  import { jenkinsActions } from '../state/jenkins-actions.svelte.js';
  import { serverList } from '../state/servers.svelte.js';

  import JenkinsPanelServer from './JenkinsPanelServer.svelte';

  let query = $state('');

  const normalizedQuery = $derived(query.trim().toLowerCase());
  const filteredServers = $derived(serverList.servers.filter((server) => serverMatches(server, normalizedQuery)));

  function serverMatches(server: ServerView, needle: string): boolean {
    if (needle === '') {
      return true;
    }

    const nameMatches = server.name.toLowerCase().includes(needle);
    const urlMatches = server.baseUrl.toLowerCase().includes(needle);
    if (nameMatches || urlMatches) {
      return true;
    }

    const rootEntry = serverList.folderEntry(server.id, null);
    if (rootEntry === undefined) {
      return false;
    }

    return rootEntry.jobs.some((job) => {
      const displayMatches = job.displayName.toLowerCase().includes(needle);
      const pathMatches = job.fullPath.toLowerCase().includes(needle);
      return displayMatches || pathMatches;
    });
  }

  function addServer(): void {
    jenkinsActions.startAdd();
  }

  function refreshAll(): void {
    serverList.refreshAll();
  }
</script>

<Sidebar.Group class="group-data-[collapsible=icon]:hidden" data-jenkins-panel="">
  <Sidebar.GroupLabel>{m.jenkins_panel_title()}</Sidebar.GroupLabel>

  <DropdownMenu.Root>
    <DropdownMenu.Trigger>
      {#snippet child({ props })}
        <Sidebar.GroupAction
          {...props}
          aria-label={m.jenkins_panel_actions_menu()}
          data-jenkins-panel-actions=""
          title={m.jenkins_panel_actions_menu()}
        >
          <EllipsisVerticalIcon />
          <span class="sr-only">{m.jenkins_panel_actions_menu()}</span>
        </Sidebar.GroupAction>
      {/snippet}
    </DropdownMenu.Trigger>

    <DropdownMenu.Content class="w-max max-w-80 min-w-44" align="end">
      <DropdownMenu.Item data-jenkins-panel-add="" onSelect={addServer}>
        <PlusIcon />
        {m.jenkins_add_server()}
      </DropdownMenu.Item>

      <DropdownMenu.Item data-jenkins-panel-refresh="" onSelect={refreshAll}>
        <RefreshCwIcon />
        {m.jenkins_panel_refresh()}
      </DropdownMenu.Item>
    </DropdownMenu.Content>
  </DropdownMenu.Root>

  <Sidebar.GroupContent class="flex flex-col gap-2">
    {#if serverList.servers.length > 0}
      <div class="relative px-2">
        <SearchIcon
          class="pointer-events-none absolute inset-s-4 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground"
        />
        <Input
          class="h-7 ps-7 text-xs"
          aria-label={m.jenkins_panel_search_label()}
          placeholder={m.jenkins_panel_search_placeholder()}
          bind:value={query}
        />
      </div>
    {/if}

    {#if serverList.status === 'loading'}
      <Sidebar.Menu aria-busy="true">
        {#each [0, 1] as placeholder (placeholder)}
          <Sidebar.MenuItem>
            <Sidebar.MenuSkeleton showIcon />
          </Sidebar.MenuItem>
        {/each}
      </Sidebar.Menu>
    {:else if serverList.status === 'error'}
      <p class="px-2 text-xs text-destructive">{m.jenkins_panel_failed()}</p>
    {:else if serverList.servers.length === 0}
      <p class="px-2 text-xs text-muted-foreground">{m.jenkins_panel_empty()}</p>
    {:else if filteredServers.length === 0}
      <p class="px-2 text-xs text-muted-foreground">{m.jenkins_panel_no_matches()}</p>
    {:else}
      <Sidebar.Menu>
        {#each filteredServers as server (server.id)}
          <JenkinsPanelServer {query} {server} />
        {/each}
      </Sidebar.Menu>
    {/if}
  </Sidebar.GroupContent>
</Sidebar.Group>
