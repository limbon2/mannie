<script lang="ts">
  import * as Alert from '@mannie/plugin-sdk/components/alert';
  import { Badge } from '@mannie/plugin-sdk/components/badge';
  import { Button } from '@mannie/plugin-sdk/components/button';
  import * as Empty from '@mannie/plugin-sdk/components/empty';
  import { Skeleton } from '@mannie/plugin-sdk/components/skeleton';
  import * as Table from '@mannie/plugin-sdk/components/table';
  import AtSignIcon from '@mannie/plugin-sdk/icons/at-sign';
  import ChevronRightIcon from '@mannie/plugin-sdk/icons/chevron-right';
  import CircleAlertIcon from '@mannie/plugin-sdk/icons/circle-alert';
  import FolderIcon from '@mannie/plugin-sdk/icons/folder';
  import PlayIcon from '@mannie/plugin-sdk/icons/play';
  import RefreshCwIcon from '@mannie/plugin-sdk/icons/refresh-cw';
  import WorkflowIcon from '@mannie/plugin-sdk/icons/workflow';
  import { call } from '@mannie/plugin-sdk/ipc';

  import {
    commands,
    type JobDetail,
    type JobSummary,
    type ServerView,
    type TriggerBuildResult,
  } from '../generated/bindings.js';
  import { m } from '../generated/messages.js';
  import { jenkinsActions } from '../state/jenkins-actions.svelte.js';
  import { serverList } from '../state/servers.svelte.js';
  import type { JenkinsFailure } from '../types/jenkins.js';
  import {
    formatBuildDuration,
    formatTimestamp,
    isContainerKind,
    mentionForJob,
    mentionInChat,
  } from '../utils/jenkins-format.js';
  import { jenkinsFailureMessage, jobKindLabel } from '../utils/jenkins-messages.js';
  import { openBuild, openJob, openServer } from '../utils/jenkins-places.js';

  import JenkinsStatusBadge from './JenkinsStatusBadge.svelte';

  interface Props {
    readonly jobPath: string;
    readonly server: ServerView;
  }

  let { jobPath, server }: Props = $props();

  let detail = $state<JobDetail | null>(null);
  let status = $state<'error' | 'loading' | 'ready'>('loading');
  let failure = $state<JenkinsFailure | null>(null);
  let notice = $state<string | null>(null);

  let loadGeneration = 0;

  const breadcrumbs = $derived.by(() => {
    const parts = jobPath.split('/').filter((segment) => segment !== '');
    return parts.map((label, idx) => ({
      label,
      path: parts.slice(0, idx + 1).join('/'),
    }));
  });
  const isContainer = $derived(detail !== null && isContainerKind(detail.kind));
  const folderEntry = $derived(isContainer ? serverList.folderEntry(server.id, jobPath) : undefined);
  const folderLoading = $derived(folderEntry === undefined || folderEntry.status === 'loading');
  const folderJobs = $derived(folderEntry?.jobs ?? []);

  async function loadJob(serverId: string, path: string): Promise<void> {
    loadGeneration += 1;
    const gen = loadGeneration;

    status = 'loading';
    failure = null;

    const outcome = await call(() =>
      commands.getJob({
        buildsLimit: 25,
        jobPath: path,
        serverId,
      }),
    );

    if (gen !== loadGeneration) {
      return;
    }

    if (!outcome.ok) {
      failure = outcome.failure;
      status = 'error';
      detail = null;
      return;
    }

    detail = outcome.data;
    status = 'ready';

    if (isContainerKind(outcome.data.kind)) {
      void serverList.loadFolder(serverId, path, true);
    }
  }

  function refresh(): void {
    void loadJob(server.id, jobPath);
  }

  function startTrigger(): void {
    if (detail === null) {
      return;
    }

    jenkinsActions.startTriggerBuild(
      {
        displayName: detail.displayName,
        jobPath: detail.fullPath,
        parameters: detail.parameters,
        serverId: server.id,
        serverName: server.name,
      },
      handleTriggered,
    );
  }

  function handleTriggered(result: TriggerBuildResult): void {
    if (result.buildNumber !== null) {
      notice = m.jenkins_trigger_started_build({ build: String(result.buildNumber) });
    } else if (result.queueId !== null) {
      notice = m.jenkins_trigger_queued({ queueId: String(result.queueId) });
    }
    void loadJob(server.id, jobPath);
  }

  function mentionJob(): void {
    void mentionInChat(mentionForJob(server, jobPath));
  }

  function openChild(child: JobSummary): void {
    void openJob(server.id, child.fullPath);
  }

  function openBuildRow(buildNumber: number): void {
    if (detail !== null) {
      void openBuild(server.id, detail.fullPath, buildNumber);
    }
  }

  $effect(() => {
    const currentServerId = server.id;
    const currentJobPath = jobPath;

    notice = null;
    void loadJob(currentServerId, currentJobPath);
  });
</script>

<div class="mx-auto flex w-full max-w-5xl flex-col gap-6 p-6" data-jenkins-job-overview={jobPath}>
  <nav
    class="flex flex-wrap items-center gap-1 text-xs text-muted-foreground"
    aria-label={m.jenkins_breadcrumb_servers()}
  >
    <button
      class="hover:text-foreground hover:underline focus-visible:underline focus-visible:outline-none"
      data-jenkins-crumb-server=""
      type="button"
      onclick={() => void openServer(server.id)}
    >
      <span data-content>{server.name}</span>
    </button>

    {#each breadcrumbs as crumb (crumb.path)}
      <ChevronRightIcon class="size-3 shrink-0" aria-hidden="true" />
      <button
        class="hover:text-foreground hover:underline focus-visible:underline focus-visible:outline-none"
        type="button"
        onclick={() => void openJob(server.id, crumb.path)}
      >
        <span data-content>{crumb.label}</span>
      </button>
    {/each}
  </nav>

  {#if status === 'loading'}
    <div class="flex flex-col gap-3" aria-busy="true">
      <span class="sr-only" role="status">{m.jenkins_loading_job()}</span>
      <Skeleton class="h-12 w-full" />
      <Skeleton class="h-32 w-full" />
    </div>
  {:else if status === 'error'}
    <Alert.Root variant="destructive">
      <CircleAlertIcon />
      <Alert.Title>{m.jenkins_job_failed_title()}</Alert.Title>
      <Alert.Description>{failure === null ? '' : jenkinsFailureMessage(failure)}</Alert.Description>
      <Alert.Action>
        <Button size="sm" type="button" variant="outline" onclick={refresh}>{m.jenkins_try_again()}</Button>
      </Alert.Action>
    </Alert.Root>
  {:else if detail !== null}
    <div class="flex flex-wrap items-start justify-between gap-4">
      <div class="flex min-w-0 flex-col gap-1.5">
        <div class="flex flex-wrap items-center gap-2">
          <h1 class="text-xl font-semibold tracking-tight wrap-anywhere" data-content>{detail.displayName}</h1>
          <Badge variant="outline">{jobKindLabel(detail.kind)}</Badge>
          {#if !isContainer}
            <JenkinsStatusBadge status={detail.status} />
          {/if}

          {#if detail.inQueue}
            <Badge variant="secondary">{m.jenkins_job_in_queue()}</Badge>
          {/if}

          {#if !isContainer && !detail.buildable}
            <Badge variant="outline">{m.jenkins_job_not_buildable()}</Badge>
          {/if}
        </div>

        <p class="font-mono text-xs text-muted-foreground" data-content dir="ltr">{detail.fullPath}</p>

        {#if detail.description.trim() !== ''}
          <p class="text-sm whitespace-pre-wrap text-muted-foreground" data-content dir="auto">
            {detail.description}
          </p>
        {/if}
      </div>

      <div class="flex flex-wrap items-center gap-2">
        {#if !isContainer && detail.buildable}
          <Button data-jenkins-run-build="" size="sm" type="button" onclick={startTrigger}>
            <PlayIcon data-icon="inline-start" />
            {detail.parameters.length > 0 ? m.jenkins_build_with_parameters() : m.jenkins_run_build()}
          </Button>
        {/if}

        <Button data-jenkins-mention-job="" size="sm" type="button" variant="outline" onclick={mentionJob}>
          <AtSignIcon data-icon="inline-start" />
          {m.jenkins_mention_in_chat()}
        </Button>

        <Button size="sm" type="button" variant="outline" onclick={refresh}>
          <RefreshCwIcon data-icon="inline-start" />
          {m.jenkins_refresh()}
        </Button>
      </div>
    </div>

    {#if notice !== null}
      <p class="text-sm text-muted-foreground" data-jenkins-trigger-notice="" role="status">{notice}</p>
    {/if}

    {#if isContainer}
      <div class="flex flex-col gap-3">
        <h2 class="text-base font-medium">{m.jenkins_job_subjobs_heading()}</h2>

        {#if folderLoading}
          <Skeleton class="h-24 w-full" />
        {:else if folderEntry?.status === 'error'}
          <Alert.Root variant="destructive">
            <CircleAlertIcon />
            <Alert.Title>{m.jenkins_jobs_failed_title()}</Alert.Title>
            <Alert.Description>
              {folderEntry.failure === null ? '' : jenkinsFailureMessage(folderEntry.failure)}
            </Alert.Description>
          </Alert.Root>
        {:else if folderJobs.length === 0}
          <Empty.Root class="border">
            <Empty.Header>
              <Empty.Media variant="icon">
                <FolderIcon />
              </Empty.Media>
              <Empty.Title>{m.jenkins_overview_empty_jobs()}</Empty.Title>
            </Empty.Header>
          </Empty.Root>
        {:else}
          <div class="rounded-md border">
            <Table.Root>
              <Table.Header>
                <Table.Row>
                  <Table.Head>{m.jenkins_col_job()}</Table.Head>
                  <Table.Head>{m.jenkins_col_kind()}</Table.Head>
                  <Table.Head>{m.jenkins_col_status()}</Table.Head>
                  <Table.Head>{m.jenkins_col_last_build()}</Table.Head>
                </Table.Row>
              </Table.Header>

              <Table.Body>
                {#each folderJobs as child (child.fullPath)}
                  <Table.Row data-jenkins-subjob-row={child.fullPath}>
                    <Table.Cell>
                      <button
                        class="inline-flex items-center gap-2 font-medium hover:underline focus-visible:underline focus-visible:outline-none"
                        data-jenkins-open-job={child.fullPath}
                        type="button"
                        onclick={() => openChild(child)}
                      >
                        {#if isContainerKind(child.kind)}
                          <FolderIcon class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                        {:else}
                          <WorkflowIcon class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                        {/if}
                        <span data-content>{child.displayName}</span>
                      </button>
                    </Table.Cell>
                    <Table.Cell class="text-xs text-muted-foreground">{jobKindLabel(child.kind)}</Table.Cell>
                    <Table.Cell>
                      {#if !isContainerKind(child.kind)}
                        <JenkinsStatusBadge status={child.status} />
                      {/if}
                    </Table.Cell>
                    <Table.Cell class="font-mono text-xs">
                      {child.lastBuildNumber === null ? m.jenkins_no_builds() : `#${String(child.lastBuildNumber)}`}
                    </Table.Cell>
                  </Table.Row>
                {/each}
              </Table.Body>
            </Table.Root>
          </div>
        {/if}
      </div>
    {:else}
      {#if detail.parameters.length > 0}
        <div class="flex flex-col gap-2">
          <h2 class="text-base font-medium">{m.jenkins_job_parameters_heading()}</h2>
          <div class="flex flex-wrap gap-2">
            {#each detail.parameters as param (param.name)}
              <Badge data-content variant="outline">{param.name} ({param.kind})</Badge>
            {/each}
          </div>
        </div>
      {/if}

      <div class="flex flex-col gap-3">
        <h2 class="text-base font-medium">{m.jenkins_job_builds_heading()}</h2>

        {#if detail.builds.length === 0}
          <Empty.Root class="border">
            <Empty.Header>
              <Empty.Media variant="icon">
                <WorkflowIcon />
              </Empty.Media>
              <Empty.Title>{m.jenkins_no_builds()}</Empty.Title>
            </Empty.Header>
          </Empty.Root>
        {:else}
          <div class="rounded-md border">
            <Table.Root>
              <Table.Header>
                <Table.Row>
                  <Table.Head>{m.jenkins_col_build()}</Table.Head>
                  <Table.Head>{m.jenkins_col_status()}</Table.Head>
                  <Table.Head>{m.jenkins_col_started()}</Table.Head>
                  <Table.Head>{m.jenkins_col_duration()}</Table.Head>
                </Table.Row>
              </Table.Header>

              <Table.Body>
                {#each detail.builds as build (build.number)}
                  <Table.Row data-jenkins-build-row={build.number}>
                    <Table.Cell class="font-mono text-sm">
                      <button
                        class="font-medium hover:underline focus-visible:underline focus-visible:outline-none"
                        data-jenkins-open-build={build.number}
                        type="button"
                        onclick={() => openBuildRow(build.number)}
                      >
                        #{String(build.number)}
                      </button>
                    </Table.Cell>

                    <Table.Cell>
                      <JenkinsStatusBadge status={build.status} />
                    </Table.Cell>
                    <Table.Cell class="text-xs text-muted-foreground">
                      {formatTimestamp(build.timestamp)}
                    </Table.Cell>
                    <Table.Cell class="font-mono text-xs text-muted-foreground">
                      {formatBuildDuration(build.durationMs)}
                    </Table.Cell>
                  </Table.Row>
                {/each}
              </Table.Body>
            </Table.Root>
          </div>
        {/if}
      </div>
    {/if}
  {/if}
</div>
