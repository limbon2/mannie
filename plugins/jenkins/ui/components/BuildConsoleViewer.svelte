<script lang="ts">
  import * as Alert from '@mannie/plugin-sdk/components/alert';
  import { Badge } from '@mannie/plugin-sdk/components/badge';
  import { Button } from '@mannie/plugin-sdk/components/button';
  import * as CodeBlock from '@mannie/plugin-sdk/components/code-block';
  import { Input } from '@mannie/plugin-sdk/components/input';
  import { Spinner } from '@mannie/plugin-sdk/components/spinner';
  import { Switch } from '@mannie/plugin-sdk/components/switch';
  import CheckIcon from '@mannie/plugin-sdk/icons/check';
  import CircleAlertIcon from '@mannie/plugin-sdk/icons/circle-alert';
  import CopyIcon from '@mannie/plugin-sdk/icons/copy';
  import SearchIcon from '@mannie/plugin-sdk/icons/search';
  import TriangleAlertIcon from '@mannie/plugin-sdk/icons/triangle-alert';
  import { onDestroy } from 'svelte';

  import { m } from '../generated/messages.js';
  import type { BuildLogSession } from '../state/build-log.svelte.js';
  import { jenkinsFailureMessage } from '../utils/jenkins-messages.js';

  interface Props {
    readonly highlightLine?: number | null;
    readonly session: BuildLogSession;
  }

  let { highlightLine = null, session }: Props = $props();

  let searchQuery = $state('');
  let autoScroll = $state(true);
  let copied = $state(false);
  let scrollContainer = $state<HTMLPreElement | null>(null);

  let copiedTimer: ReturnType<typeof setTimeout> | null = null;

  const lines = $derived(session.text === '' ? [] : session.text.split(/\r?\n/u));
  const needle = $derived(searchQuery.trim().toLowerCase());
  const matchCount = $derived.by(() => {
    if (needle === '') {
      return 0;
    }

    let count = 0;

    for (const line of lines) {
      if (line.toLowerCase().includes(needle)) {
        count += 1;
      }
    }

    return count;
  });

  function isMatchingLine(line: string): boolean {
    if (needle === '') {
      return false;
    }

    return line.toLowerCase().includes(needle);
  }

  async function copyLog(): Promise<void> {
    if (session.text === '') {
      return;
    }

    try {
      await navigator.clipboard.writeText(session.text);

      copied = true;

      if (copiedTimer !== null) {
        clearTimeout(copiedTimer);
      }

      copiedTimer = setTimeout(() => {
        copied = false;
      }, 2000);
    } catch {
      // Clipboard write may be refused in headless environments.
    }
  }

  function handleCopyClick(): void {
    void copyLog();
  }

  function lineRowClass(lineNumber: number, line: string): string {
    if (highlightLine === lineNumber) {
      return 'bg-primary/15 font-medium';
    }

    if (isMatchingLine(line)) {
      return 'bg-accent';
    }

    return '';
  }

  $effect(() => {
    const container = scrollContainer;
    if (container === null) {
      return;
    }

    const hasText = session.text.length > 0;
    const hasHighlight = highlightLine !== null;
    const shouldFollow = autoScroll && !hasHighlight;

    if (hasText && shouldFollow) {
      container.scrollTop = container.scrollHeight;
    }
  });

  $effect(() => {
    const container = scrollContainer;
    const targetLine = highlightLine;

    if (targetLine === null) {
      return;
    }

    if (container === null) {
      return;
    }

    const row = container.querySelector<HTMLElement>(`[data-jenkins-log-line="${String(targetLine)}"]`);

    if (row !== null) {
      autoScroll = false;
      row.scrollIntoView({ block: 'center' });
    }
  });

  onDestroy(() => {
    if (copiedTimer !== null) {
      clearTimeout(copiedTimer);
    }
  });
</script>

<section class="flex flex-col gap-3" data-jenkins-console="">
  <div class="flex flex-wrap items-center justify-between gap-2">
    <div class="flex items-center gap-2">
      <h2 class="text-base font-medium">{m.jenkins_console_heading()}</h2>
      {#if session.streamState === 'streaming'}
        <Badge class="gap-1" data-jenkins-console-state="streaming" variant="secondary">
          <Spinner class="size-3" aria-hidden="true" />
          <span>{m.jenkins_console_live()}</span>
        </Badge>
      {:else if session.streamState === 'complete'}
        <Badge data-jenkins-console-state="complete" variant="outline">{m.jenkins_console_complete()}</Badge>
      {/if}
    </div>

    <div class="flex flex-wrap items-center gap-3">
      <div class="relative w-56">
        <SearchIcon
          class="pointer-events-none absolute inset-s-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground"
        />
        <Input
          class="h-8 ps-8 text-xs"
          aria-label={m.jenkins_console_search_label()}
          data-jenkins-console-search=""
          placeholder={m.jenkins_console_search_placeholder()}
          bind:value={searchQuery}
        />
      </div>

      {#if needle !== ''}
        <span class="text-xs text-muted-foreground" role="status">
          {m.jenkins_console_matches({ count: String(matchCount) })}
        </span>
      {/if}

      <label class="flex cursor-pointer items-center gap-1.5 text-xs text-muted-foreground">
        <Switch bind:checked={autoScroll} />
        <span>{m.jenkins_console_autoscroll()}</span>
      </label>

      <Button disabled={session.text === ''} size="sm" type="button" variant="outline" onclick={handleCopyClick}>
        {#if copied}
          <CheckIcon data-icon="inline-start" />
          {m.jenkins_console_copied()}
        {:else}
          <CopyIcon data-icon="inline-start" />
          {m.jenkins_console_copy()}
        {/if}
      </Button>
    </div>
  </div>

  {#if session.truncated}
    <Alert.Root>
      <TriangleAlertIcon />
      <Alert.Description>{m.jenkins_console_truncated()}</Alert.Description>
    </Alert.Root>
  {/if}

  {#if session.failure !== null}
    <Alert.Root variant="destructive">
      <CircleAlertIcon />
      <Alert.Title>{m.jenkins_console_failed_title()}</Alert.Title>
      <Alert.Description>{jenkinsFailureMessage(session.failure)}</Alert.Description>
    </Alert.Root>
  {/if}

  <CodeBlock.Root size="sm">
    <CodeBlock.Content
      class="max-h-128 text-xs/5"
      aria-label={m.jenkins_console_heading()}
      data-jenkins-console-output=""
      role="log"
      wrap
      bind:ref={scrollContainer}
    >
      {#if lines.length === 0}
        <span class="text-muted-foreground">{m.jenkins_console_empty()}</span>
      {:else}
        {#each lines as line, idx (idx)}
          <div class="flex gap-3 rounded-xs px-1 {lineRowClass(idx + 1, line)}" data-jenkins-log-line={idx + 1}>
            <span class="w-10 shrink-0 text-end text-muted-foreground select-none">{idx + 1}</span>
            <span class="min-w-0 break-all whitespace-pre-wrap" data-content>{line}</span>
          </div>
        {/each}
      {/if}
    </CodeBlock.Content>
  </CodeBlock.Root>
</section>
