<script lang="ts">
  import * as Alert from '@mannie/plugin-sdk/components/alert';
  import { Button } from '@mannie/plugin-sdk/components/button';
  import { Checkbox } from '@mannie/plugin-sdk/components/checkbox';
  import * as Dialog from '@mannie/plugin-sdk/components/dialog';
  import * as Field from '@mannie/plugin-sdk/components/field';
  import { Input } from '@mannie/plugin-sdk/components/input';
  import * as Select from '@mannie/plugin-sdk/components/select';
  import { Spinner } from '@mannie/plugin-sdk/components/spinner';
  import { Textarea } from '@mannie/plugin-sdk/components/textarea';
  import CircleAlertIcon from '@mannie/plugin-sdk/icons/circle-alert';
  import PlayIcon from '@mannie/plugin-sdk/icons/play';

  import { m } from '../generated/messages.js';
  import { jenkinsActions } from '../state/jenkins-actions.svelte.js';
  import { jenkinsFailureMessage } from '../utils/jenkins-messages.js';

  const request = $derived(jenkinsActions.trigger);
  const parameters = $derived(request?.target.parameters ?? []);

  function closeDialog(): void {
    jenkinsActions.triggerOpen = false;
  }

  function paramInputId(name: string): string {
    return `jenkins-param-${name}`;
  }

  function setBooleanParam(name: string, checked: 'indeterminate' | boolean): void {
    if (request !== null) {
      request.parameters[name] = checked === true ? 'true' : 'false';
    }
  }

  function setChoiceParam(name: string, value: string): void {
    if (request !== null) {
      request.parameters[name] = value;
    }
  }

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    if (request === null) {
      return;
    }

    if (request.submitting) {
      return;
    }

    void jenkinsActions.confirmTriggerBuild(request);
  }
</script>

<Dialog.Root bind:open={jenkinsActions.triggerOpen}>
  <Dialog.Content class="max-h-[85vh] overflow-y-auto sm:max-w-lg" showCloseButton={false}>
    {#if request !== null}
      <form class="flex flex-col gap-4" data-jenkins-trigger-dialog="" onsubmit={submit}>
        <Dialog.Header>
          <Dialog.Title>{m.jenkins_trigger_title({ job: request.target.displayName })}</Dialog.Title>
          <Dialog.Description>
            {parameters.length > 0
              ? m.jenkins_trigger_description()
              : m.jenkins_trigger_no_params({
                  job: request.target.jobPath,
                  server: request.target.serverName,
                })}
          </Dialog.Description>
        </Dialog.Header>

        {#if parameters.length > 0}
          <Field.Group>
            {#each parameters as param (param.name)}
              <Field.Field>
                {#if param.kind === 'boolean'}
                  <label
                    class="flex cursor-pointer items-center gap-2 text-sm font-medium"
                    for={paramInputId(param.name)}
                  >
                    <Checkbox
                      id={paramInputId(param.name)}
                      checked={(request.parameters[param.name] ?? 'false') === 'true'}
                      data-jenkins-param={param.name}
                      disabled={request.submitting}
                      onCheckedChange={(checked: 'indeterminate' | boolean) => setBooleanParam(param.name, checked)}
                    />
                    <span class="font-mono" data-content>{param.name}</span>
                  </label>
                {:else}
                  <Field.Label class="font-mono" data-content for={paramInputId(param.name)}>{param.name}</Field.Label>

                  {#if param.kind === 'choice'}
                    <Select.Root
                      disabled={request.submitting}
                      type="single"
                      value={request.parameters[param.name] ?? ''}
                      onValueChange={(val: string) => setChoiceParam(param.name, val)}
                    >
                      <Select.Trigger id={paramInputId(param.name)} class="w-full" data-jenkins-param={param.name}>
                        {request.parameters[param.name] || m.jenkins_trigger_select_choice()}
                      </Select.Trigger>
                      <Select.Content>
                        {#each param.choices as choice (choice)}
                          <Select.Item value={choice}>{choice}</Select.Item>
                        {/each}
                      </Select.Content>
                    </Select.Root>
                  {:else if param.kind === 'text'}
                    <Textarea
                      id={paramInputId(param.name)}
                      class="max-h-40 font-mono text-xs"
                      data-jenkins-param={param.name}
                      disabled={request.submitting}
                      bind:value={request.parameters[param.name]}
                    />
                  {:else if param.kind === 'password'}
                    <Input
                      id={paramInputId(param.name)}
                      autocomplete="off"
                      data-jenkins-param={param.name}
                      data-jenkins-param-secret=""
                      disabled={request.submitting}
                      placeholder={param.hasDefault
                        ? m.jenkins_trigger_password_keep()
                        : m.jenkins_trigger_password_placeholder()}
                      type="password"
                      bind:value={request.secretParameters[param.name]}
                    />
                  {:else}
                    <Input
                      id={paramInputId(param.name)}
                      class="font-mono text-xs"
                      autocomplete="off"
                      data-jenkins-param={param.name}
                      disabled={request.submitting}
                      bind:value={request.parameters[param.name]}
                    />
                  {/if}
                {/if}

                {#if param.description.trim() !== ''}
                  <Field.Description data-content>{param.description}</Field.Description>
                {/if}
              </Field.Field>
            {/each}
          </Field.Group>
        {/if}

        <div role="status">
          {#if request.submitting}
            <p class="flex items-center gap-2 text-sm text-muted-foreground">
              <Spinner aria-hidden="true" />
              <span>{m.jenkins_trigger_starting()}</span>
            </p>
          {/if}
        </div>

        {#if request.failure !== null}
          <Alert.Root variant="destructive">
            <CircleAlertIcon />
            <Alert.Title>{m.jenkins_trigger_failed_title()}</Alert.Title>
            <Alert.Description>{jenkinsFailureMessage(request.failure)}</Alert.Description>
          </Alert.Root>
        {/if}

        <Dialog.Footer>
          <Button type="button" variant="outline" onclick={closeDialog}>
            {m.jenkins_cancel()}
          </Button>
          <Button data-jenkins-trigger-submit="" disabled={request.submitting} type="submit">
            <PlayIcon data-icon="inline-start" />
            {m.jenkins_trigger_submit()}
          </Button>
        </Dialog.Footer>
      </form>
    {/if}
  </Dialog.Content>
</Dialog.Root>
