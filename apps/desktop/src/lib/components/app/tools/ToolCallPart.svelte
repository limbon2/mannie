<script lang="ts">
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import { untrack } from 'svelte';

  import PlanCard from '#lib/components/app/plans/PlanCard.svelte';
  import PluginsSettingsLink from '#lib/components/app/plugins/PluginsSettingsLink.svelte';
  import * as Trace from '#lib/components/ui/trace/index.js';
  import type { Access, ToolCallView } from '#lib/generated/bindings.js';
  import { m } from '#lib/paraglide/messages.js';
  import { getConversationContext } from '#lib/state/conversation-context.js';
  import { questionDrafts } from '#lib/state/question-drafts.svelte.js';
  import { secondClock } from '#lib/state/second-clock.js';
  import { getShellSlots } from '#lib/state/shell-slots.svelte.js';
  import { toolsActions } from '#lib/state/tools-actions.svelte.js';
  import type { PartRendererProps } from '#lib/types/shell-slots.js';
  import { failedForPluginOff } from '#lib/utils/plugins-messages.js';
  import {
    callToolKind,
    findToolKind,
    pluginFailure,
    pluginFailureMessage,
    toolKindCall,
  } from '#lib/utils/tool-kinds.js';
  import { commandState, isRunning, startedCommand } from '#lib/utils/tools-background.js';
  import { savedFileChange } from '#lib/utils/tools-file-changes.js';
  import {
    notRunMessage,
    toolFailureMessage,
    toolsFailureMessage,
    uncertainMessage,
  } from '#lib/utils/tools-messages.js';
  import {
    type CallStatus,
    callStatus,
    callSummary,
    commandOutcomeSummary,
    RUN_COMMAND,
    toolIcon,
  } from '#lib/utils/tools-summaries.js';

  import BackgroundCommandActions from './BackgroundCommandActions.svelte';
  import QuestionAnswers from './QuestionAnswers.svelte';
  import QuestionCard from './QuestionCard.svelte';
  import ToolApproval from './ToolApproval.svelte';
  import ToolCallDetails from './ToolCallDetails.svelte';
  import ToolFileChange from './ToolFileChange.svelte';
  import ToolFileSummary from './ToolFileSummary.svelte';

  // A tool call in the reply (docs/features/system-tools/tool-activity.md,
  // tool calls in the reply): one row, like the row of reasoning, with the
  // activity that the model named or the line that Mannie built, and the
  // statuses that need the owner's eye. The details open below the row, and
  // a request for the owner waits below it with what the core prepared. The
  // core replaces the whole call with every change, so the row shows its
  // latest state. A status region announces a request without taking the
  // focus. A call of a plugin's tool takes its icon, its line, the sentence
  // of its failure and its details from the tool kind that its plugin
  // registered, if one did (ADR-0039). A call that started a command in the
  // background shows the command's state instead, with its output and Stop
  // in its details (ADR-0041). A call of `ask_owner` shows its questions below
  // the row while it waits, and what the owner answered afterwards, without
  // opening the row (ADR-0058).
  let { conversationId, part }: PartRendererProps = $props();

  const slots = getShellSlots();
  const context = getConversationContext();

  let open = $state(false);
  let row = $state<HTMLElement | null>(null);

  const call: ToolCallView | null = $derived(part.content.kind === 'tool_call' ? part.content.call : null);
  const kind = $derived(
    call === null ? undefined : callToolKind(call, (tool, plugin) => findToolKind(slots.toolKinds, tool, plugin)),
  );
  const runsCommand = $derived(
    call?.tool === RUN_COMMAND && (call.status === 'executing' || call.status === 'running'),
  );
  /**
   * The command that the call started in the background, while the
   * conversation shows it: a call of `start_command`, or of a plugin's tool
   * that starts one on a remote host (ADR-0041, decision 11).
   */
  const started = $derived(call === null ? undefined : startedCommand(context.backgroundCommands, part.id));
  const backgroundRuns = $derived(started !== undefined && isRunning(started));
  // Only a running command reads the clock, so other rows start no timer.
  const now = $derived(runsCommand || backgroundRuns ? secondClock.now : 0);
  const summary = $derived(call === null ? '' : lineOf(call));
  const activity = $derived(call?.activity ?? null);
  const file = $derived(savedFileChange(call));
  const hasCommandAccess = $derived(call?.accesses.some(isCommandAccess) ?? false);
  const outcomeNote = $derived.by(() => {
    if (!hasCommandAccess) {
      return null;
    }
    const outcome = call?.result?.outcome;
    return outcome?.kind === 'command_ran' ? commandOutcomeSummary(outcome) : null;
  });
  const hasRowReplacement = $derived(activity !== null || file !== null);
  const showsSummary = $derived(hasRowReplacement && !hasCommandAccess);
  const Icon = $derived(kind?.icon ?? toolIcon(call?.tool ?? ''));
  const request = $derived(call?.status === 'awaiting_approval' ? call.request : null);
  const asks = $derived(call?.status === 'awaiting_answer');
  const questions = $derived(call?.questions ?? []);
  /** What the owner answered, once the call's questions have an answer. */
  const answers = $derived.by(() => {
    const outcome = call?.result?.outcome;
    return outcome?.kind === 'question_answered' ? outcome.answers : null;
  });
  /** The title of the plan that the call saved, if it saved one. */
  const savedPlan = $derived.by(() => {
    const outcome = call?.result?.outcome;
    return outcome?.kind === 'plan_saved' ? outcome.title : null;
  });
  const decisionFailure = $derived(toolsActions.decisionFailures[part.id] ?? null);
  const explanation = $derived(call === null ? null : explain(call));

  /** Gives the row the focus that the card took with it, unless another element took the focus since. */
  function returnFocusToRow(): void {
    const focusIsLost = document.activeElement === null || document.activeElement === document.body;
    if (focusIsLost) {
      row?.focus();
    }
  }

  /** The row's status: the call's, or the state of the command that it started. */
  function statusOf(current: ToolCallView, at: number): CallStatus {
    if (started === undefined) {
      return callStatus(current, at);
    }
    return { label: commandState(started, at), quiet: false, tone: 'done' };
  }

  /** Whether an access already displays a command block in the details. */
  function isCommandAccess(access: Access): boolean {
    switch (access.kind) {
      case 'command':
      case 'remote_command':
      case 'terminal_command': {
        return true;
      }
      case 'app_config':
      case 'browser_action':
      case 'browser_control':
      case 'database':
      case 'external_tool':
      case 'jenkins_job':
      case 'network_request':
      case 'path':
      case 'program':
      case 'project':
      case 'proxmox_vm': {
        return false;
      }
    }
  }

  /** Maps the call's tone to the Trace line status. */
  function traceStatusOf(tone: CallStatus['tone']): 'error' | 'running' | undefined {
    if (tone === 'busy') {
      return 'running';
    }
    return tone === 'failed' ? 'error' : undefined;
  }

  /** The call's line: its tool kind's, or the one that Mannie builds. */
  function lineOf(current: ToolCallView): string {
    const kindLine = kind === undefined ? null : kind.summary(toolKindCall(current));
    return kindLine ?? callSummary(current);
  }

  /** What the owner should know about how the call ended, beyond its status. */
  function explain(current: ToolCallView): string | null {
    switch (current.status) {
      case 'canceled': {
        return questions.length > 0 ? m.tools_question_canceled_description() : m.tools_canceled_description();
      }
      case 'completed': {
        const outcome = current.result?.outcome;
        if (outcome?.kind === 'failed') {
          return toolFailureMessage(outcome.failure);
        }
        if (outcome?.kind === 'question_declined') {
          return m.tools_question_declined_description();
        }
        const code = pluginFailure(current);
        return code === null ? null : pluginFailureMessage(kind, code);
      }
      case 'denied': {
        return m.tools_denied_description();
      }
      case 'not_run': {
        return current.notRun === null ? null : notRunMessage(current.notRun);
      }
      case 'uncertain': {
        return uncertainMessage(current.interruption ?? null);
      }
      case 'awaiting_answer':
      case 'awaiting_approval':
      case 'executing':
      case 'pending':
      case 'receiving':
      case 'running': {
        return null;
      }
    }
  }

  // A question that no longer waits, whatever ended it, needs no draft. While
  // the conversation shows it, this is the one place that learns of its end.
  // The drafts stay untracked, so typing in another question reruns nothing.
  $effect(() => {
    const finished = questions.length > 0 && !asks;
    if (finished) {
      untrack(() => {
        questionDrafts.forget(part.id);
      });
    }
  });
</script>

{#if call !== null}
  {const status = $derived(statusOf(call, now))}
  <!-- The negative margins bring consecutive rows closer together than the
       reply's other parts, so a run of tool calls reads as one list. -->
  <div class="-my-1 flex min-w-0 flex-col gap-2" data-tool-status={call.status}>
    <Trace.Collapsible bind:open>
      <Trace.CollapsibleTrigger data-tool-toggle bind:ref={row}>
        <Trace.Line status={traceStatusOf(status.tone)}>
          <Trace.Icon>
            {#if status.tone === 'busy'}
              <LoaderCircleIcon class="animate-spin" />
            {:else}
              <Icon />
            {/if}
          </Trace.Icon>
          {#if file !== null}
            <ToolFileSummary {file} />
          {:else if activity === null}
            <Trace.Title>{summary}</Trace.Title>
          {:else}
            <Trace.Title data-content dir="auto">{activity}</Trace.Title>
          {/if}
          {#if status.quiet}
            <span class="sr-only">{status.label}</span>
          {:else}
            <Trace.Description
              class={[
                'text-muted-foreground',
                status.tone === 'attention' && 'font-medium text-foreground',
                status.tone === 'failed' && 'text-destructive',
              ]}
            >
              {status.label}
            </Trace.Description>
          {/if}
        </Trace.Line>
      </Trace.CollapsibleTrigger>
      <Trace.CollapsibleContent class="flex flex-col gap-2 text-foreground">
        {#if file !== null}
          <ToolFileChange {file} />
          {#if activity !== null}
            <p class="text-sm wrap-anywhere" data-content dir="auto">{activity}</p>
          {/if}
        {/if}
        {#if showsSummary}
          <p class="text-sm wrap-anywhere">{summary}</p>
        {/if}
        {#if explanation !== null}
          <p class={['text-sm', status.tone === 'failed' && 'text-destructive']}>{explanation}</p>
        {/if}
        {#if started !== undefined}
          <BackgroundCommandActions command={started} {conversationId} />
        {/if}
        <ToolCallDetails {call} {conversationId} hasFileChange={file !== null} {kind} {outcomeNote} partId={part.id} />
      </Trace.CollapsibleContent>
    </Trace.Collapsible>
    {#if decisionFailure !== null}
      <p class="text-sm text-destructive" role="alert">{toolsFailureMessage(decisionFailure)}</p>
      {#if failedForPluginOff(decisionFailure)}
        <PluginsSettingsLink />
      {/if}
    {/if}
    {#if request !== null}
      <ToolApproval accesses={call.accesses} {conversationId} partId={part.id} {request} />
    {/if}
    {#if asks}
      <QuestionCard {conversationId} partId={part.id} {questions} returnFocus={returnFocusToRow} />
    {:else if answers !== null}
      <QuestionAnswers {answers} {questions} />
    {/if}
    {#if savedPlan !== null}
      <PlanCard {conversationId} title={savedPlan} />
    {/if}
  </div>
  <!-- Announces a request when the call starts to wait for the owner. -->
  <p class="sr-only" role="status">
    {#if request !== null}
      <span>{m.tools_approval_announce({ summary })}</span>
    {:else if asks}
      <span>{m.tools_question_announce()}</span>
      {#each questions as question, index (index)}
        <span data-content dir="auto">{question.text}</span>
      {/each}
    {/if}
  </p>
{/if}
