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

  import type { ParameterDefinition } from '../generated/bindings.js';
  import { m } from '../generated/messages.js';
  import { jenkinsActions } from '../state/jenkins-actions.svelte.js';
  import { jenkinsFailureMessage } from '../utils/jenkins-messages.js';
  import { buildChoiceOptions, type ChoiceOption } from '../utils/jenkins-parameters.js';

  const request = $derived(jenkinsActions.trigger);
  const parameters = $derived(request?.target.parameters ?? []);
  const dialogDescription = $derived.by(() => {
    if (request === null) {
      return '';
    }

    if (parameters.length > 0) {
      return m.jenkins_trigger_description();
    }

    return m.jenkins_trigger_no_params({
      job: request.target.jobPath,
      server: request.target.serverName,
    });
  });
  const choiceOptionsByName = $derived.by(() => {
    const map: Record<string, readonly ChoiceOption[]> = {};
    const emptyLabel = m.jenkins_trigger_empty_choice();

    for (const param of parameters) {
      if (param.kind === 'choice') {
        map[param.name] = buildChoiceOptions(param, request?.parameters[param.name], emptyLabel);
      }
    }

    return map;
  });

  function optionsFor(name: string): readonly ChoiceOption[] {
    return choiceOptionsByName[name] ?? [];
  }

  function hasChoiceDropdown(param: ParameterDefinition): boolean {
    if (param.kind !== 'choice') {
      return false;
    }

    return optionsFor(param.name).length > 0;
  }

  function selectedChoiceValue(name: string): string {
    const current = request?.parameters[name];
    if (current === undefined) {
      return '';
    }

    const match = optionsFor(name).find((option) => option.rawValue === current);
    return match?.selectValue ?? current;
  }

  function selectedChoiceLabel(name: string): string {
    const current = request?.parameters[name];
    if (current === undefined) {
      return m.jenkins_trigger_select_choice();
    }

    const match = optionsFor(name).find((option) => option.rawValue === current);
    if (match !== undefined) {
      return match.label;
    }

    return current === '' ? m.jenkins_trigger_select_choice() : current;
  }

  function selectedChoiceIsContent(name: string): boolean {
    const current = request?.parameters[name];
    if (current === undefined) {
      return false;
    }

    return current !== '';
  }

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

  function setChoiceParam(name: string, selectValue: string): void {
    if (request === null) {
      return;
    }

    const match = optionsFor(name).find((option) => option.selectValue === selectValue);

    request.parameters[name] = match === undefined ? selectValue : match.rawValue;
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
  <Dialog.Content class="flex max-h-[85vh] flex-col overflow-hidden sm:max-w-lg" showCloseButton={false}>
    {#if request !== null}
      <form class="flex min-h-0 flex-1 flex-col gap-4" data-jenkins-trigger-dialog="" onsubmit={submit}>
        <Dialog.Header class="shrink-0">
          <Dialog.Title>{m.jenkins_trigger_title({ job: request.target.displayName })}</Dialog.Title>
          <Dialog.Description>{dialogDescription}</Dialog.Description>
        </Dialog.Header>

        {#if parameters.length > 0}
          <div class="-mx-1 min-h-0 flex-1 overflow-y-auto px-1 pe-3" data-jenkins-trigger-fields="">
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
                    <Field.Label class="font-mono" data-content for={paramInputId(param.name)}>
                      {param.name}
                    </Field.Label>

                    {#if hasChoiceDropdown(param)}
                      <Select.Root
                        disabled={request.submitting}
                        type="single"
                        value={selectedChoiceValue(param.name)}
                        onValueChange={(val: string) => setChoiceParam(param.name, val)}
                      >
                        <Select.Trigger id={paramInputId(param.name)} class="w-full" data-jenkins-param={param.name}>
                          <span class="truncate" data-content={selectedChoiceIsContent(param.name) ? '' : undefined}>
                            {selectedChoiceLabel(param.name)}
                          </span>
                        </Select.Trigger>

                        <Select.Content>
                          {#each optionsFor(param.name) as option (option.selectValue)}
                            <Select.Item label={option.label} value={option.selectValue}>
                              <span class="truncate" data-content={option.isEmpty ? undefined : ''}>
                                {option.label}
                              </span>
                            </Select.Item>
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
          </div>
        {/if}

        <div class={request.submitting ? 'shrink-0' : 'sr-only'} role="status">
          {#if request.submitting}
            <p class="flex items-center gap-2 text-sm text-muted-foreground">
              <Spinner aria-hidden="true" />
              <span>{m.jenkins_trigger_starting()}</span>
            </p>
          {/if}
        </div>

        {#if request.failure !== null}
          <Alert.Root class="shrink-0" variant="destructive">
            <CircleAlertIcon />
            <Alert.Title>{m.jenkins_trigger_failed_title()}</Alert.Title>
            <Alert.Description>{jenkinsFailureMessage(request.failure)}</Alert.Description>
          </Alert.Root>
        {/if}

        <Dialog.Footer class="shrink-0">
          <Button data-jenkins-trigger-cancel="" type="button" variant="outline" onclick={closeDialog}>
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
