<script lang="ts">
  import { Badge } from '@mannie/plugin-sdk/components/badge';
  import { Button } from '@mannie/plugin-sdk/components/button';
  import * as DropdownMenu from '@mannie/plugin-sdk/components/dropdown-menu';
  import * as Item from '@mannie/plugin-sdk/components/item';
  import { Spinner } from '@mannie/plugin-sdk/components/spinner';
  import EllipsisVerticalIcon from '@mannie/plugin-sdk/icons/ellipsis-vertical';

  import type { ServerStatus, ServerView } from '../generated/bindings.js';
  import { m } from '../generated/messages.js';
  import { jenkinsActions } from '../state/jenkins-actions.svelte.js';
  import { authModeLabel, jenkinsFailureMessage, serverStatusLabel } from '../utils/jenkins-messages.js';

  interface Props {
    readonly server: ServerView;
  }

  let { server }: Props = $props();

  const test = $derived(jenkinsActions.tests[server.id] as (typeof jenkinsActions.tests)[string] | undefined);
  const isTesting = $derived(test?.status === 'testing');
  const testResult = $derived(test?.status === 'passed' ? test.result : null);
  const testFailure = $derived(test?.failure ?? null);
  const isPinned = $derived(server.pinnedCertFingerprint !== null);
  const trustLabel = $derived.by(() => {
    if (!server.isHttps) {
      return m.jenkins_trust_http_local();
    }

    return isPinned ? m.jenkins_trust_pinned() : m.jenkins_trust_os();
  });
  const trustKind = $derived.by(() => {
    if (!server.isHttps) {
      return 'http_local';
    }

    return isPinned ? 'pinned' : 'os';
  });
  const canTest = $derived(server.status === 'ready' && !isTesting);

  function statusVariant(status: ServerStatus): 'destructive' | 'secondary' {
    return status === 'token_missing' ? 'destructive' : 'secondary';
  }

  function inspectCert(): void {
    jenkinsActions.startInspectCert(server);
  }

  function testConnection(): void {
    void jenkinsActions.testConnection(server);
  }

  function editServer(): void {
    jenkinsActions.startEdit(server);
  }

  function removeServer(): void {
    jenkinsActions.startRemove(server);
  }
</script>

<Item.Root data-jenkins-server={server.name} role="listitem" variant="outline">
  <Item.Content class="min-w-0 gap-2">
    <div class="flex min-w-0 flex-wrap items-center gap-2">
      <Item.Title class="min-w-0 wrap-anywhere" data-content>{server.name}</Item.Title>
      <Badge data-jenkins-status={server.status} variant={statusVariant(server.status)}>
        {serverStatusLabel(server.status)}
      </Badge>
      <Badge variant="outline">{authModeLabel(server.authMode)}</Badge>
      <Badge data-jenkins-trust={trustKind} variant="outline">{trustLabel}</Badge>
    </div>

    <p class="font-mono text-sm wrap-anywhere text-muted-foreground" data-content dir="ltr">
      {server.authMode === 'api_token' ? `${server.username} @ ${server.baseUrl}` : server.baseUrl}
    </p>

    {#if server.note !== ''}
      <p class="text-sm wrap-anywhere whitespace-pre-wrap" data-content dir="auto">{server.note}</p>
    {/if}

    {#if server.pinnedCertFingerprint !== null}
      <p class="font-mono text-xs wrap-anywhere text-muted-foreground" data-content dir="ltr">
        {server.pinnedCertFingerprint}
      </p>
    {/if}

    <div class="text-sm" role="status">
      {#if isTesting}
        <p class="flex items-center gap-2 text-muted-foreground">
          <Spinner aria-hidden="true" />
          <span>{m.jenkins_testing({ server: server.name })}</span>
        </p>
      {:else if testResult !== null}
        <p data-jenkins-test="passed">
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
        <p class="text-destructive" data-jenkins-test="failed">
          {m.jenkins_test_failed({ reason: jenkinsFailureMessage(testFailure), server: server.name })}
        </p>
      {/if}
    </div>
  </Item.Content>

  <Item.Actions class="self-start">
    <DropdownMenu.Root>
      <DropdownMenu.Trigger>
        {#snippet child({ props })}
          <Button
            {...props}
            aria-label={m.jenkins_server_actions({ server: server.name })}
            data-jenkins-actions=""
            size="icon-sm"
            variant="ghost"
          >
            <EllipsisVerticalIcon />
          </Button>
        {/snippet}
      </DropdownMenu.Trigger>

      <DropdownMenu.Content align="end">
        <DropdownMenu.Group>
          {#if server.isHttps}
            <DropdownMenu.Item data-jenkins-inspect-cert="" onSelect={inspectCert}>
              {m.jenkins_inspect_cert()}
            </DropdownMenu.Item>
          {/if}
          <DropdownMenu.Item data-jenkins-test-connection="" disabled={!canTest} onSelect={testConnection}>
            {m.jenkins_test_connection()}
          </DropdownMenu.Item>
          <DropdownMenu.Item data-jenkins-edit="" onSelect={editServer}>
            {m.jenkins_edit()}
          </DropdownMenu.Item>
        </DropdownMenu.Group>

        <DropdownMenu.Separator />

        <DropdownMenu.Group>
          <DropdownMenu.Item data-jenkins-remove="" variant="destructive" onSelect={removeServer}>
            {m.jenkins_remove()}
          </DropdownMenu.Item>
        </DropdownMenu.Group>
      </DropdownMenu.Content>
    </DropdownMenu.Root>
  </Item.Actions>
</Item.Root>
