<script lang="ts">
  import * as Alert from '@mannie/plugin-sdk/components/alert';
  import { Button } from '@mannie/plugin-sdk/components/button';
  import * as Empty from '@mannie/plugin-sdk/components/empty';
  import { Skeleton } from '@mannie/plugin-sdk/components/skeleton';
  import CircleAlertIcon from '@mannie/plugin-sdk/icons/circle-alert';
  import PlusIcon from '@mannie/plugin-sdk/icons/plus';
  import WorkflowIcon from '@mannie/plugin-sdk/icons/workflow';

  import { m } from '../generated/messages.js';
  import { jenkinsActions } from '../state/jenkins-actions.svelte.js';
  import { serverList } from '../state/servers.svelte.js';
  import { jenkinsFailureMessage } from '../utils/jenkins-messages.js';
  import { openServer, shownBuildNumber, shownJobPath, shownLine, shownServerId } from '../utils/jenkins-places.js';

  import BuildInspector from './BuildInspector.svelte';
  import JobOverview from './JobOverview.svelte';
  import ServerOverview from './ServerOverview.svelte';

  const serverId = $derived(shownServerId());
  const jobPath = $derived(shownJobPath());
  const buildNumber = $derived(shownBuildNumber());
  const line = $derived(shownLine());
  const isBare = $derived(serverId === null);
  const isReady = $derived(serverList.status === 'ready');
  const isLoading = $derived(serverList.status === 'loading');
  const selectedServer = $derived(serverId === null ? undefined : serverList.find(serverId));
  const fallbackServer = $derived(isBare && isReady ? serverList.firstServer() : undefined);
  const waits = $derived(isLoading || fallbackServer !== undefined);
  const activeBuild = $derived.by(() => {
    if (jobPath === null) {
      return null;
    }

    if (buildNumber === null) {
      return null;
    }

    return { buildNumber, jobPath };
  });

  function retryLoad(): void {
    serverList.retry();
  }

  function addServer(): void {
    jenkinsActions.startAdd();
  }

  $effect(() => {
    if (fallbackServer !== undefined) {
      void openServer(fallbackServer.id, { replace: true });
    }
  });
</script>

{#if serverList.status === 'error'}
  <div class="mx-auto w-full max-w-3xl p-6">
    <Alert.Root variant="destructive">
      <CircleAlertIcon />
      <Alert.Title>{m.jenkins_list_failed_title()}</Alert.Title>
      <Alert.Description>
        {serverList.failure === null ? '' : jenkinsFailureMessage(serverList.failure)}
      </Alert.Description>
      <Alert.Action>
        <Button size="sm" type="button" variant="outline" onclick={retryLoad}>
          {m.jenkins_try_again()}
        </Button>
      </Alert.Action>
    </Alert.Root>
  </div>
{:else if waits}
  <div class="mx-auto flex w-full max-w-3xl flex-col gap-3 p-6" aria-busy="true">
    <span class="sr-only" role="status">{m.jenkins_loading()}</span>
    <Skeleton class="h-16 w-full" />
    <Skeleton class="h-32 w-full" />
  </div>
{:else if serverId !== null}
  {#if selectedServer === undefined}
    <Empty.Root class="flex-1">
      <Empty.Header>
        <Empty.Media variant="icon">
          <WorkflowIcon />
        </Empty.Media>
        <Empty.Title>{m.jenkins_server_missing_title()}</Empty.Title>
        <Empty.Description>{m.jenkins_server_missing_description()}</Empty.Description>
      </Empty.Header>
    </Empty.Root>
  {:else if activeBuild !== null}
    <BuildInspector
      buildNumber={activeBuild.buildNumber}
      highlightLine={line}
      jobPath={activeBuild.jobPath}
      server={selectedServer}
    />
  {:else if jobPath !== null}
    <JobOverview {jobPath} server={selectedServer} />
  {:else}
    <ServerOverview server={selectedServer} />
  {/if}
{:else}
  <Empty.Root class="flex-1" data-jenkins-empty="">
    <Empty.Header>
      <Empty.Media variant="icon">
        <WorkflowIcon />
      </Empty.Media>
      <Empty.Title>{m.jenkins_empty_title()}</Empty.Title>
      <Empty.Description>{m.jenkins_empty_description()}</Empty.Description>
    </Empty.Header>

    <Empty.Content>
      <Button data-jenkins-empty-add="" type="button" onclick={addServer}>
        <PlusIcon data-icon="inline-start" />
        {m.jenkins_add_server()}
      </Button>
    </Empty.Content>
  </Empty.Root>
{/if}
