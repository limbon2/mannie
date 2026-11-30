<script lang="ts">
  import { Button } from '@mannie/plugin-sdk/components/button';
  import WorkflowIcon from '@mannie/plugin-sdk/icons/workflow';
  import type { ToolKindDetailsProps } from '@mannie/plugin-sdk/slots';

  import { m } from '../generated/messages.js';
  import { openBuild, openJob, openServer } from '../utils/jenkins-places.js';

  let { call }: ToolKindDetailsProps = $props();

  const serverId = $derived(readStringField(call.data, 'serverId'));
  const serverName = $derived(readStringField(call.data, 'serverName'));
  const jobPath = $derived(readStringField(call.data, 'jobPath'));
  const buildNumber = $derived(readNumberField(call.data, 'buildNumber'));
  const queueId = $derived(readNumberField(call.data, 'queueId'));
  const status = $derived(readStringField(call.data, 'status'));
  const linesShown = $derived(readNumberField(call.data, 'linesShown'));
  const totalLines = $derived(readNumberField(call.data, 'totalLines'));
  const hasLines = $derived(linesShown !== null && totalLines !== null);
  const hasDetails = $derived(
    serverName !== null || jobPath !== null || buildNumber !== null || queueId !== null || status !== null || hasLines,
  );
  const canOpenActivity = $derived(serverId !== null);

  function readStringField(data: Readonly<Record<string, unknown>> | null, key: string): string | null {
    const value = data?.[key];
    if (typeof value !== 'string') {
      return null;
    }

    return value === '' ? null : value;
  }

  function readNumberField(data: Readonly<Record<string, unknown>> | null, key: string): number | null {
    const value = data?.[key];
    if (typeof value !== 'number') {
      return null;
    }

    return Number.isFinite(value) ? value : null;
  }

  function openInJenkins(): void {
    if (serverId === null) {
      return;
    }

    const hasBuild = jobPath !== null && buildNumber !== null && buildNumber > 0;
    if (hasBuild) {
      void openBuild(serverId, jobPath, buildNumber);
      return;
    }

    if (jobPath !== null) {
      void openJob(serverId, jobPath);
      return;
    }

    void openServer(serverId);
  }
</script>

{#if hasDetails}
  <div class="flex flex-col gap-2">
    <dl class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 text-xs">
      {#if serverName !== null}
        <dt class="text-muted-foreground">{m.jenkins_tool_detail_server()}</dt>
        <dd class="wrap-anywhere" data-content dir="auto">{serverName}</dd>
      {/if}

      {#if jobPath !== null}
        <dt class="text-muted-foreground">{m.jenkins_tool_detail_job()}</dt>
        <dd class="font-mono wrap-anywhere" data-content dir="ltr">{jobPath}</dd>
      {/if}

      {#if buildNumber !== null}
        <dt class="text-muted-foreground">{m.jenkins_tool_detail_build()}</dt>
        <dd class="font-mono" data-content dir="ltr">#{String(buildNumber)}</dd>
      {/if}

      {#if queueId !== null}
        <dt class="text-muted-foreground">{m.jenkins_tool_detail_queue()}</dt>
        <dd class="font-mono" data-content dir="ltr">#{String(queueId)}</dd>
      {/if}

      {#if status !== null}
        <dt class="text-muted-foreground">{m.jenkins_tool_detail_status()}</dt>
        <dd class="font-mono" data-content dir="ltr">{status}</dd>
      {/if}

      {#if hasLines}
        <dt class="text-muted-foreground">{m.jenkins_tool_detail_lines()}</dt>
        <dd class="font-mono" data-content dir="ltr">
          {m.jenkins_tool_detail_lines_value({
            shown: String(linesShown),
            total: String(totalLines),
          })}
        </dd>
      {/if}
    </dl>

    {#if canOpenActivity}
      <Button class="self-start" size="sm" variant="outline" onclick={openInJenkins}>
        <WorkflowIcon data-icon="inline-start" />
        {m.jenkins_show_in_activity()}
      </Button>
    {/if}
  </div>
{/if}
