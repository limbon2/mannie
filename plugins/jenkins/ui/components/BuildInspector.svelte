<script lang="ts">
  import * as Alert from '@mannie/plugin-sdk/components/alert';
  import { Button } from '@mannie/plugin-sdk/components/button';
  import * as DropdownMenu from '@mannie/plugin-sdk/components/dropdown-menu';
  import { Skeleton } from '@mannie/plugin-sdk/components/skeleton';
  import { Spinner } from '@mannie/plugin-sdk/components/spinner';
  import * as Table from '@mannie/plugin-sdk/components/table';
  import AtSignIcon from '@mannie/plugin-sdk/icons/at-sign';
  import ChevronDownIcon from '@mannie/plugin-sdk/icons/chevron-down';
  import ChevronRightIcon from '@mannie/plugin-sdk/icons/chevron-right';
  import CircleAlertIcon from '@mannie/plugin-sdk/icons/circle-alert';
  import RefreshCwIcon from '@mannie/plugin-sdk/icons/refresh-cw';
  import SquareIcon from '@mannie/plugin-sdk/icons/square';
  import { call } from '@mannie/plugin-sdk/ipc';
  import { onDestroy } from 'svelte';

  import { type BuildDetail, commands, type ServerView, type StopMode } from '../generated/bindings.js';
  import { m } from '../generated/messages.js';
  import { BuildLogSession } from '../state/build-log.svelte.js';
  import type { JenkinsFailure } from '../types/jenkins.js';
  import { formatBuildDuration, formatTimestamp, mentionForBuild, mentionInChat } from '../utils/jenkins-format.js';
  import { jenkinsFailureMessage } from '../utils/jenkins-messages.js';
  import { openJob, openServer } from '../utils/jenkins-places.js';

  import BuildConsoleViewer from './BuildConsoleViewer.svelte';
  import JenkinsStatusBadge from './JenkinsStatusBadge.svelte';

  interface Props {
    readonly buildNumber: number;
    readonly highlightLine?: number | null;
    readonly jobPath: string;
    readonly server: ServerView;
  }

  let { buildNumber, highlightLine = null, jobPath, server }: Props = $props();

  const logSession = new BuildLogSession();

  let detail = $state<BuildDetail | null>(null);
  let status = $state<'error' | 'loading' | 'ready'>('loading');
  let failure = $state<JenkinsFailure | null>(null);
  let stopping = $state(false);
  let stopNotice = $state<string | null>(null);
  let stopError = $state<string | null>(null);

  let loadGeneration = 0;

  const breadcrumbs = $derived.by(() => {
    const parts = jobPath.split('/').filter((segment) => segment !== '');
    return parts.map((label, idx) => ({
      label,
      path: parts.slice(0, idx + 1).join('/'),
    }));
  });
  const liveStatus = $derived.by(() => {
    const isComplete = logSession.streamState === 'complete';
    const isStreaming = logSession.streamState === 'streaming';

    if (isComplete || isStreaming) {
      if (logSession.complete) {
        return logSession.status;
      }

      return detail?.status ?? logSession.status;
    }

    return detail?.status ?? 'unknown';
  });
  const liveBuilding = $derived(detail !== null && detail.building && !logSession.complete);
  const liveDuration = $derived(logSession.durationMs > 0 ? logSession.durationMs : (detail?.durationMs ?? 0));

  async function loadBuild(serverId: string, path: string, num: number): Promise<void> {
    loadGeneration += 1;
    const gen = loadGeneration;

    status = 'loading';
    failure = null;

    const outcome = await call(() =>
      commands.getBuild({
        build: String(num),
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
  }

  function refresh(): void {
    void loadBuild(server.id, jobPath, buildNumber);
    logSession.start(server.id, jobPath, buildNumber);
  }

  async function stopBuild(mode: StopMode): Promise<void> {
    stopping = true;
    stopNotice = null;
    stopError = null;

    const outcome = await call(() =>
      commands.stopBuild({
        buildNumber,
        jobPath,
        mode,
        serverId: server.id,
      }),
    );

    stopping = false;
    if (!outcome.ok) {
      stopError = m.jenkins_build_stop_failed({ reason: jenkinsFailureMessage(outcome.failure) });
      return;
    }

    stopNotice = m.jenkins_build_stop_requested({ build: String(buildNumber) });
    void loadBuild(server.id, jobPath, buildNumber);
  }

  function mentionBuild(): void {
    void mentionInChat(mentionForBuild(server, jobPath, buildNumber));
  }

  $effect(() => {
    const currentServerId = server.id;
    const currentJobPath = jobPath;
    const currentBuild = buildNumber;

    stopNotice = null;
    stopError = null;
    void loadBuild(currentServerId, currentJobPath, currentBuild);
    logSession.start(currentServerId, currentJobPath, currentBuild);

    return () => {
      logSession.stop();
    };
  });

  onDestroy(() => {
    logSession.stop();
  });
</script>

<div class="mx-auto flex w-full max-w-5xl flex-col gap-6 p-6" data-jenkins-build-inspector={buildNumber}>
  <nav
    class="flex flex-wrap items-center gap-1 text-xs text-muted-foreground"
    aria-label={m.jenkins_breadcrumb_servers()}
  >
    <button
      class="hover:text-foreground hover:underline focus-visible:underline focus-visible:outline-none"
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

    <ChevronRightIcon class="size-3 shrink-0" aria-hidden="true" />
    <span class="font-mono text-foreground">#{String(buildNumber)}</span>
  </nav>

  {#if status === 'loading'}
    <div class="flex flex-col gap-3" aria-busy="true">
      <span class="sr-only" role="status">{m.jenkins_loading_build()}</span>
      <Skeleton class="h-12 w-full" />
      <Skeleton class="h-48 w-full" />
    </div>
  {:else if status === 'error'}
    <Alert.Root variant="destructive">
      <CircleAlertIcon />
      <Alert.Title>{m.jenkins_build_failed_title()}</Alert.Title>
      <Alert.Description>{failure === null ? '' : jenkinsFailureMessage(failure)}</Alert.Description>
      <Alert.Action>
        <Button size="sm" type="button" variant="outline" onclick={refresh}>{m.jenkins_try_again()}</Button>
      </Alert.Action>
    </Alert.Root>
  {:else if detail !== null}
    <div class="flex flex-wrap items-start justify-between gap-4">
      <div class="flex min-w-0 flex-col gap-1.5">
        <div class="flex flex-wrap items-center gap-2">
          <h1 class="text-xl font-semibold tracking-tight">
            {m.jenkins_build_title({ build: String(detail.number) })}
          </h1>
          <JenkinsStatusBadge status={liveStatus} />
        </div>

        <p class="text-xs text-muted-foreground">
          {formatTimestamp(detail.timestamp)} · {formatBuildDuration(liveDuration)}
        </p>

        {#if detail.causes.length > 0}
          <p class="text-xs text-muted-foreground" data-content>
            {m.jenkins_build_causes()}: {detail.causes.join('; ')}
          </p>
        {/if}
      </div>

      <div class="flex flex-wrap items-center gap-2">
        {#if liveBuilding}
          <DropdownMenu.Root>
            <DropdownMenu.Trigger>
              {#snippet child({ props })}
                <Button
                  {...props}
                  data-jenkins-stop-build=""
                  disabled={stopping}
                  size="sm"
                  type="button"
                  variant="destructive"
                >
                  {#if stopping}
                    <Spinner class="size-3.5" aria-hidden="true" />
                    {m.jenkins_build_stopping()}
                  {:else}
                    <SquareIcon data-icon="inline-start" />
                    {m.jenkins_build_stop()}
                    <ChevronDownIcon data-icon="inline-end" />
                  {/if}
                </Button>
              {/snippet}
            </DropdownMenu.Trigger>

            <DropdownMenu.Content align="end">
              <DropdownMenu.Item data-jenkins-stop-mode="stop" onSelect={() => void stopBuild('stop')}>
                {m.jenkins_build_stop_graceful()}
              </DropdownMenu.Item>
              <DropdownMenu.Item data-jenkins-stop-mode="term" onSelect={() => void stopBuild('term')}>
                {m.jenkins_build_stop_term()}
              </DropdownMenu.Item>
              <DropdownMenu.Item
                data-jenkins-stop-mode="kill"
                variant="destructive"
                onSelect={() => void stopBuild('kill')}
              >
                {m.jenkins_build_stop_kill()}
              </DropdownMenu.Item>
            </DropdownMenu.Content>
          </DropdownMenu.Root>
        {/if}

        <Button data-jenkins-mention-build="" size="sm" type="button" variant="outline" onclick={mentionBuild}>
          <AtSignIcon data-icon="inline-start" />
          {m.jenkins_mention_in_chat()}
        </Button>

        <Button size="sm" type="button" variant="outline" onclick={refresh}>
          <RefreshCwIcon data-icon="inline-start" />
          {m.jenkins_refresh()}
        </Button>
      </div>
    </div>

    {#if stopNotice !== null}
      <p class="text-sm text-muted-foreground" data-jenkins-stop-notice="" role="status">{stopNotice}</p>
    {/if}

    {#if stopError !== null}
      <Alert.Root variant="destructive">
        <CircleAlertIcon />
        <Alert.Description>{stopError}</Alert.Description>
      </Alert.Root>
    {/if}

    {#if detail.parameters.length > 0}
      <div class="flex flex-col gap-2">
        <h2 class="text-base font-medium">{m.jenkins_build_parameters()}</h2>
        <div class="rounded-md border">
          <Table.Root>
            <Table.Header>
              <Table.Row>
                <Table.Head>{m.jenkins_col_parameter()}</Table.Head>
                <Table.Head>{m.jenkins_col_value()}</Table.Head>
              </Table.Row>
            </Table.Header>

            <Table.Body>
              {#each detail.parameters as param (param.name)}
                <Table.Row>
                  <Table.Cell class="font-mono text-xs" data-content>{param.name}</Table.Cell>
                  <Table.Cell class="font-mono text-xs wrap-anywhere" data-content dir="ltr">
                    {param.value}
                  </Table.Cell>
                </Table.Row>
              {/each}
            </Table.Body>
          </Table.Root>
        </div>
      </div>
    {/if}

    <BuildConsoleViewer {highlightLine} session={logSession} />
  {/if}
</div>
