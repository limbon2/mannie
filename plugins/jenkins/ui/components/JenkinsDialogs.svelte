<script lang="ts">
  import * as Alert from '@mannie/plugin-sdk/components/alert';
  import * as AlertDialog from '@mannie/plugin-sdk/components/alert-dialog';
  import { Button } from '@mannie/plugin-sdk/components/button';
  import CircleAlertIcon from '@mannie/plugin-sdk/icons/circle-alert';
  import { onDestroy } from 'svelte';

  import { m } from '../generated/messages.js';
  import { jenkinsActions } from '../state/jenkins-actions.svelte.js';
  import { jenkinsFailureMessage } from '../utils/jenkins-messages.js';

  import JenkinsCertificateDialog from './JenkinsCertificateDialog.svelte';
  import JenkinsServerDialog from './JenkinsServerDialog.svelte';
  import TriggerBuildDialog from './TriggerBuildDialog.svelte';

  const removing = $derived(jenkinsActions.removing);

  function confirmRemove(): void {
    if (removing !== null) {
      void jenkinsActions.confirmRemove(removing);
    }
  }

  onDestroy(() => {
    jenkinsActions.closeAll();
  });
</script>

<JenkinsServerDialog />
<JenkinsCertificateDialog />
<TriggerBuildDialog />

<AlertDialog.Root bind:open={jenkinsActions.removeOpen}>
  <AlertDialog.Content class="data-[size=default]:sm:max-w-md">
    {#if removing !== null}
      <AlertDialog.Header>
        <AlertDialog.Title>{m.jenkins_remove_title({ server: removing.server.name })}</AlertDialog.Title>
        <AlertDialog.Description>{m.jenkins_remove_description()}</AlertDialog.Description>
      </AlertDialog.Header>

      <div class="text-sm" role="status">
        {#if removing.removing}
          <span>{m.jenkins_removing()}</span>
        {/if}
      </div>

      {#if removing.failure !== null}
        <Alert.Root variant="destructive">
          <CircleAlertIcon />
          <Alert.Title>{m.jenkins_remove_failed_title()}</Alert.Title>
          <Alert.Description>{jenkinsFailureMessage(removing.failure)}</Alert.Description>
        </Alert.Root>
      {/if}

      <AlertDialog.Footer>
        <AlertDialog.Cancel>{m.jenkins_cancel()}</AlertDialog.Cancel>
        <Button
          data-jenkins-remove-confirm=""
          disabled={removing.removing}
          variant="destructive"
          onclick={confirmRemove}
        >
          {m.jenkins_remove_confirm()}
        </Button>
      </AlertDialog.Footer>
    {/if}
  </AlertDialog.Content>
</AlertDialog.Root>
