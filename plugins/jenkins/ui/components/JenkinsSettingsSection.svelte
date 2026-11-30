<script lang="ts">
  import * as Alert from '@mannie/plugin-sdk/components/alert';
  import { Button } from '@mannie/plugin-sdk/components/button';
  import * as Empty from '@mannie/plugin-sdk/components/empty';
  import * as Item from '@mannie/plugin-sdk/components/item';
  import { Skeleton } from '@mannie/plugin-sdk/components/skeleton';
  import CircleAlertIcon from '@mannie/plugin-sdk/icons/circle-alert';
  import WorkflowIcon from '@mannie/plugin-sdk/icons/workflow';

  import { m } from '../generated/messages.js';
  import { jenkinsActions } from '../state/jenkins-actions.svelte.js';
  import { serverList } from '../state/servers.svelte.js';
  import { jenkinsFailureMessage } from '../utils/jenkins-messages.js';

  import JenkinsServerRow from './JenkinsServerRow.svelte';

  function retryLoad(): void {
    serverList.retry();
  }

  function addServer(): void {
    jenkinsActions.startAdd();
  }
</script>

{#if serverList.status === 'error'}
  <Alert.Root variant="destructive">
    <CircleAlertIcon />
    <Alert.Title>{m.jenkins_list_failed_title()}</Alert.Title>
    <Alert.Description>
      {serverList.failure === null ? '' : jenkinsFailureMessage(serverList.failure)}
    </Alert.Description>
    <Alert.Action>
      <Button size="sm" variant="outline" onclick={retryLoad}>{m.jenkins_try_again()}</Button>
    </Alert.Action>
  </Alert.Root>
{:else if serverList.status === 'loading'}
  <div class="flex flex-col gap-3" aria-busy="true">
    <span class="sr-only" role="status">{m.jenkins_loading()}</span>
    <Skeleton class="h-28 w-full" />
    <Skeleton class="h-28 w-full" />
  </div>
{:else if serverList.servers.length === 0}
  <Empty.Root class="border">
    <Empty.Header>
      <Empty.Media variant="icon">
        <WorkflowIcon />
      </Empty.Media>
      <Empty.Title>{m.jenkins_empty_title()}</Empty.Title>
      <Empty.Description>{m.jenkins_empty_description()}</Empty.Description>
    </Empty.Header>

    <Empty.Content>
      <Button data-jenkins-add="" onclick={addServer}>{m.jenkins_add_server()}</Button>
    </Empty.Content>
  </Empty.Root>
{:else}
  <div class="flex flex-col gap-4">
    <div>
      <Button data-jenkins-add="" variant="outline" onclick={addServer}>{m.jenkins_add_server()}</Button>
    </div>

    <Item.Group aria-label={m.jenkins_servers_label()}>
      {#each serverList.servers as server (server.id)}
        <JenkinsServerRow {server} />
      {/each}
    </Item.Group>
  </div>
{/if}
