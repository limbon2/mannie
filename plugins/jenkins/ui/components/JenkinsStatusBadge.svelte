<script lang="ts">
  import { Badge } from '@mannie/plugin-sdk/components/badge';
  import { Spinner } from '@mannie/plugin-sdk/components/spinner';
  import BanIcon from '@mannie/plugin-sdk/icons/ban';
  import CircleCheckIcon from '@mannie/plugin-sdk/icons/circle-check';
  import CircleDashedIcon from '@mannie/plugin-sdk/icons/circle-dashed';
  import CircleQuestionMarkIcon from '@mannie/plugin-sdk/icons/circle-question-mark';
  import CircleXIcon from '@mannie/plugin-sdk/icons/circle-x';
  import TriangleAlertIcon from '@mannie/plugin-sdk/icons/triangle-alert';

  import type { BuildStatus } from '../generated/bindings.js';
  import { buildStatusBadgeVariant } from '../utils/jenkins-format.js';
  import { buildStatusLabel } from '../utils/jenkins-messages.js';

  interface Props {
    readonly status: BuildStatus;
  }

  let { status }: Props = $props();

  const label = $derived(buildStatusLabel(status));
  const variant = $derived(buildStatusBadgeVariant(status));
  const isStopped = $derived(status === 'aborted' || status === 'disabled');
</script>

<Badge class="gap-1" data-jenkins-build-status={status} {variant}>
  {#if status === 'running'}
    <Spinner class="size-3" aria-hidden="true" />
  {:else if status === 'success'}
    <CircleCheckIcon class="size-3" aria-hidden="true" />
  {:else if status === 'failure'}
    <CircleXIcon class="size-3" aria-hidden="true" />
  {:else if status === 'unstable'}
    <TriangleAlertIcon class="size-3" aria-hidden="true" />
  {:else if isStopped}
    <BanIcon class="size-3" aria-hidden="true" />
  {:else if status === 'not_built'}
    <CircleDashedIcon class="size-3" aria-hidden="true" />
  {:else}
    <CircleQuestionMarkIcon class="size-3" aria-hidden="true" />
  {/if}

  <span>{label}</span>
</Badge>
