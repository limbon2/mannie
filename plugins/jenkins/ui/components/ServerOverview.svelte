<script lang="ts">
  import * as Alert from '@mannie/plugin-sdk/components/alert';
  import { Badge } from '@mannie/plugin-sdk/components/badge';
  import { Button } from '@mannie/plugin-sdk/components/button';
  import * as Empty from '@mannie/plugin-sdk/components/empty';
  import { Input } from '@mannie/plugin-sdk/components/input';
  import { Skeleton } from '@mannie/plugin-sdk/components/skeleton';
  import { Spinner } from '@mannie/plugin-sdk/components/spinner';
  import * as Table from '@mannie/plugin-sdk/components/table';
  import AtSignIcon from '@mannie/plugin-sdk/icons/at-sign';
  import CircleAlertIcon from '@mannie/plugin-sdk/icons/circle-alert';
  import FolderIcon from '@mannie/plugin-sdk/icons/folder';
  import PencilIcon from '@mannie/plugin-sdk/icons/pencil';
  import PlayIcon from '@mannie/plugin-sdk/icons/play';
  import RefreshCwIcon from '@mannie/plugin-sdk/icons/refresh-cw';
  import SearchIcon from '@mannie/plugin-sdk/icons/search';
  import ShieldCheckIcon from '@mannie/plugin-sdk/icons/shield-check';
  import TrashIcon from '@mannie/plugin-sdk/icons/trash';
  import WorkflowIcon from '@mannie/plugin-sdk/icons/workflow';

  import type { JobSummary, ServerView } from '../generated/bindings.js';
  import { m } from '../generated/messages.js';
  import { jenkinsActions } from '../state/jenkins-actions.svelte.js';
  import { serverList } from '../state/servers.svelte.js';
  import { isContainerKind, mentionForServer, mentionInChat } from '../utils/jenkins-format.js';
  import {
    authModeLabel,
    isCertificateFailure,
    jenkinsFailureMessage,
    jobKindLabel,
    serverStatusLabel,
  } from '../utils/jenkins-messages.js';
  import { openBuild, openJob } from '../utils/jenkins-places.js';

  import JenkinsStatusBadge from './JenkinsStatusBadge.svelte';

  interface Props {
    readonly server: ServerView;
  }

  let { server }: Props = $props();

  let filterText = $state('');

  const rootEntry = $derived(serverList.folderEntry(server.id, null));
  const test = $derived(jenkinsActions.tests[server.id] as (typeof jenkinsActions.tests)[string] | undefined);
  const isTesting = $derived(test?.status === 'testing');
  const testResult = $derived(test?.status === 'passed' ? test.result : null);
  const testFailure = $derived(test?.failure ?? null);
  const hasTestStatus = $derived(isTesting || testResult !== null || testFailure !== null);
  const rootLoading = $derived(rootEntry === undefined || rootEntry.status === 'loading');
  const rootFailure = $derived(rootEntry?.failure ?? null);
  const canInspectRootCert = $derived(server.isHttps && rootFailure !== null && isCertificateFailure(rootFailure));
  const isPinned = $derived(server.pinnedCertFingerprint !== null);
  const trustLabel = $derived.by(() => {
    if (!server.isHttps) {
      return m.jenkins_trust_http_local();
    }

    return isPinned ? m.jenkins_trust_pinned() : m.jenkins_trust_os();
  });
  const needle = $derived(filterText.trim().toLowerCase());
  const filteredJobs = $derived.by(() => {
    const jobs = rootEntry?.jobs ?? [];
    if (needle === '') {
      return jobs;
    }

    return jobs.filter((job) => jobMatchesNeedle(job, needle));
  });

  function jobMatchesNeedle(job: JobSummary, query: string): boolean {
    const nameMatches = job.displayName.toLowerCase().includes(query);
    const pathMatches = job.fullPath.toLowerCase().includes(query);
    return nameMatches || pathMatches;
  }

  function refreshJobs(): void {
    void serverList.loadFolder(server.id, null, true);
  }

  function runTest(): void {
    void jenkinsActions.testConnection(server);
  }

  function inspectCert(): void {
    jenkinsActions.startInspectCert(server);
  }

  function editServer(): void {
    jenkinsActions.startEdit(server);
  }

  function removeServer(): void {
    jenkinsActions.startRemove(server);
  }

  function mentionServer(): void {
    void mentionInChat(mentionForServer(server));
  }

  function openJobRow(job: JobSummary): void {
    void openJob(server.id, job.fullPath);
  }

  function openLastBuild(job: JobSummary): void {
    if (job.lastBuildNumber !== null) {
      void openBuild(server.id, job.fullPath, job.lastBuildNumber);
    }
  }

  $effect(() => {
    const currentId = server.id;
    void serverList.loadFolder(currentId, null);
  });
</script>

<div class="mx-auto flex w-full max-w-5xl flex-col gap-6 p-6" data-jenkins-server-overview={server.name}>
  <div class="flex flex-wrap items-start justify-between gap-4">
    <div class="flex min-w-0 flex-col gap-1.5">
      <div class="flex flex-wrap items-center gap-2">
        <h1 class="text-xl font-semibold tracking-tight wrap-anywhere" data-content>{server.name}</h1>
        <Badge variant={server.status === 'token_missing' ? 'destructive' : 'secondary'}>
          {serverStatusLabel(server.status)}
        </Badge>
        <Badge variant="outline">{authModeLabel(server.authMode)}</Badge>
        <Badge variant="outline">{trustLabel}</Badge>
      </div>

      <p class="font-mono text-sm wrap-anywhere text-muted-foreground" data-content dir="ltr">
        {server.authMode === 'api_token' ? `${server.username} @ ${server.baseUrl}` : server.baseUrl}
      </p>

      {#if server.note !== ''}
        <p class="text-sm wrap-anywhere whitespace-pre-wrap text-muted-foreground" data-content dir="auto">
          {server.note}
        </p>
      {/if}
    </div>

    <div class="flex flex-wrap items-center gap-2">
      <Button
        data-jenkins-overview-test=""
        disabled={server.status !== 'ready' || isTesting}
        size="sm"
        type="button"
        variant="outline"
        onclick={runTest}
      >
        {m.jenkins_test_connection()}
      </Button>

      {#if server.isHttps}
        <Button data-jenkins-overview-cert="" size="sm" type="button" variant="outline" onclick={inspectCert}>
          <ShieldCheckIcon data-icon="inline-start" />
          {m.jenkins_inspect_cert()}
        </Button>
      {/if}

      <Button data-jenkins-mention-server="" size="sm" type="button" variant="outline" onclick={mentionServer}>
        <AtSignIcon data-icon="inline-start" />
        {m.jenkins_mention_in_chat()}
      </Button>

      <Button size="sm" type="button" variant="outline" onclick={editServer}>
        <PencilIcon data-icon="inline-start" />
        {m.jenkins_edit()}
      </Button>

      <Button size="sm" type="button" variant="outline" onclick={removeServer}>
        <TrashIcon data-icon="inline-start" />
        {m.jenkins_remove()}
      </Button>
    </div>
  </div>

  {#if hasTestStatus}
    <div class="text-sm" role="status">
      {#if isTesting}
        <p class="flex items-center gap-2 text-muted-foreground">
          <Spinner aria-hidden="true" />
          <span>{m.jenkins_testing({ server: server.name })}</span>
        </p>
      {:else if testResult !== null}
        <p class="text-muted-foreground" data-jenkins-overview-test-result="passed">
          {testResult.jenkinsVersion !== null
            ? m.jenkins_test_passed({
                count: String(testResult.jobCount),
                server: server.name,
                version: testResult.jenkinsVersion,
              })
            : m.jenkins_test_passed_no_version({
                count: String(testResult.jobCount),
                server: server.name,
              })}
        </p>
      {:else if testFailure !== null}
        <p class="text-destructive" data-jenkins-overview-test-result="failed">
          {m.jenkins_test_failed({ reason: jenkinsFailureMessage(testFailure), server: server.name })}
        </p>
      {/if}
    </div>
  {/if}

  <div class="flex flex-col gap-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <h2 class="text-base font-medium">{m.jenkins_overview_jobs_heading()}</h2>

      <div class="flex items-center gap-2">
        <div class="relative w-56">
          <SearchIcon
            class="pointer-events-none absolute inset-s-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            class="h-8 ps-8 text-xs"
            aria-label={m.jenkins_overview_filter_placeholder()}
            placeholder={m.jenkins_overview_filter_placeholder()}
            bind:value={filterText}
          />
        </div>

        <Button data-jenkins-overview-refresh="" size="sm" type="button" variant="outline" onclick={refreshJobs}>
          <RefreshCwIcon data-icon="inline-start" />
          {m.jenkins_refresh()}
        </Button>
      </div>
    </div>

    {#if rootLoading}
      <div class="flex flex-col gap-2" aria-busy="true">
        <span class="sr-only" role="status">{m.jenkins_loading_jobs()}</span>
        <Skeleton class="h-10 w-full" />
        <Skeleton class="h-10 w-full" />
        <Skeleton class="h-10 w-full" />
      </div>
    {:else if rootEntry?.status === 'error'}
      <Alert.Root variant="destructive">
        <CircleAlertIcon />
        <Alert.Title>{m.jenkins_jobs_failed_title()}</Alert.Title>
        <Alert.Description>
          {rootFailure === null ? '' : jenkinsFailureMessage(rootFailure)}
        </Alert.Description>
        <Alert.Action>
          <div class="flex items-center gap-2">
            {#if canInspectRootCert}
              <Button size="sm" type="button" variant="outline" onclick={inspectCert}>
                {m.jenkins_inspect_cert()}
              </Button>
            {/if}
            <Button size="sm" type="button" variant="outline" onclick={refreshJobs}>
              {m.jenkins_try_again()}
            </Button>
          </div>
        </Alert.Action>
      </Alert.Root>
    {:else if filteredJobs.length === 0}
      <Empty.Root class="border">
        <Empty.Header>
          <Empty.Media variant="icon">
            <WorkflowIcon />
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
              <Table.Head class="text-end">{m.jenkins_col_actions()}</Table.Head>
            </Table.Row>
          </Table.Header>

          <Table.Body>
            {#each filteredJobs as job (job.fullPath)}
              <Table.Row data-jenkins-job-row={job.fullPath}>
                <Table.Cell>
                  <button
                    class="inline-flex items-center gap-2 text-start font-medium hover:underline focus-visible:underline focus-visible:outline-none"
                    data-jenkins-open-job={job.fullPath}
                    type="button"
                    onclick={() => openJobRow(job)}
                  >
                    {#if isContainerKind(job.kind)}
                      <FolderIcon class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                    {:else}
                      <WorkflowIcon class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                    {/if}
                    <span data-content>{job.displayName}</span>
                  </button>
                </Table.Cell>
                <Table.Cell class="text-xs text-muted-foreground">{jobKindLabel(job.kind)}</Table.Cell>
                <Table.Cell>
                  {#if !isContainerKind(job.kind)}
                    <JenkinsStatusBadge status={job.status} />
                  {/if}
                </Table.Cell>

                <Table.Cell class="font-mono text-xs">
                  {#if job.lastBuildNumber !== null}
                    <button
                      class="hover:underline focus-visible:underline focus-visible:outline-none"
                      type="button"
                      onclick={() => openLastBuild(job)}
                    >
                      #{String(job.lastBuildNumber)}
                    </button>
                  {:else}
                    <span class="text-muted-foreground">{m.jenkins_no_builds()}</span>
                  {/if}
                </Table.Cell>

                <Table.Cell class="text-end">
                  {#if job.buildable && !isContainerKind(job.kind)}
                    <Button size="sm" type="button" variant="ghost" onclick={() => openJobRow(job)}>
                      <PlayIcon class="size-3.5" aria-hidden="true" />
                      {m.jenkins_run_build()}
                    </Button>
                  {/if}
                </Table.Cell>
              </Table.Row>
            {/each}
          </Table.Body>
        </Table.Root>
      </div>
    {/if}
  </div>
</div>
