<script lang="ts">
  import { FieldHelp } from '@mannie/plugin-sdk/components';
  import * as Alert from '@mannie/plugin-sdk/components/alert';
  import { Button } from '@mannie/plugin-sdk/components/button';
  import * as Dialog from '@mannie/plugin-sdk/components/dialog';
  import * as Field from '@mannie/plugin-sdk/components/field';
  import { Input } from '@mannie/plugin-sdk/components/input';
  import * as Select from '@mannie/plugin-sdk/components/select';
  import { Spinner } from '@mannie/plugin-sdk/components/spinner';
  import { Textarea } from '@mannie/plugin-sdk/components/textarea';
  import CircleAlertIcon from '@mannie/plugin-sdk/icons/circle-alert';
  import TriangleAlertIcon from '@mannie/plugin-sdk/icons/triangle-alert';

  import { m } from '../generated/messages.js';
  import { MAX_NAME_CHARS, MAX_NOTE_CHARS, MAX_URL_CHARS, MAX_USERNAME_CHARS } from '../generated/plugin.js';
  import { jenkinsActions } from '../state/jenkins-actions.svelte.js';
  import { authModeLabel, jenkinsFailureMessage, refusedField } from '../utils/jenkins-messages.js';

  let nameInput: HTMLInputElement | null = $state(null);

  const request = $derived(jenkinsActions.edit);
  const isNew = $derived(request?.server === null);
  const isApiToken = $derived(request?.authMode === 'api_token');
  const keepsStoredToken = $derived(!isNew && request?.server?.tokenSet === true);
  const refused = $derived(refusedField(request?.failure ?? null));
  const endpointChanged = $derived(
    request?.server?.pinnedCertSha256 !== null &&
      request?.server !== null &&
      request !== null &&
      urlOriginChanged(request.server.baseUrl, request.baseUrl),
  );
  const tokenHelp = $derived(
    isNew
      ? m.jenkins_field_api_token_description()
      : `${m.jenkins_field_api_token_keep()} ${m.jenkins_field_api_token_description()}`,
  );
  const tokenPlaceholder = $derived(
    keepsStoredToken ? m.jenkins_field_api_token_keep() : m.jenkins_field_api_token_placeholder(),
  );

  function urlOriginChanged(previousUrl: string, nextRaw: string): boolean {
    try {
      const prev = new URL(previousUrl);
      const next = new URL(nextRaw.trim());
      return prev.origin !== next.origin;
    } catch {
      return false;
    }
  }

  function focusName(event: Event): void {
    if (nameInput !== null) {
      event.preventDefault();
      nameInput.focus();
    }
  }

  function closeDialog(): void {
    jenkinsActions.editOpen = false;
  }

  function handleAuthModeChange(value: string): void {
    if (request === null) {
      return;
    }

    if (value === 'api_token') {
      request.authMode = 'api_token';
    } else if (value === 'anonymous') {
      request.authMode = 'anonymous';
    }
  }

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    if (request === null) {
      return;
    }

    if (request.saving) {
      return;
    }

    void jenkinsActions.confirmServer(request);
  }
</script>

<Dialog.Root bind:open={jenkinsActions.editOpen}>
  <Dialog.Content class="sm:max-w-lg" showCloseButton={false} onOpenAutoFocus={focusName}>
    {#if request !== null}
      <form class="flex flex-col gap-4" data-jenkins-server-dialog="" onsubmit={submit}>
        <Dialog.Header>
          <Dialog.Title>
            {request.server === null ? m.jenkins_add_title() : m.jenkins_edit_title({ server: request.server.name })}
          </Dialog.Title>
          <Dialog.Description>{m.jenkins_server_description()}</Dialog.Description>
        </Dialog.Header>

        <Field.Group>
          <Field.Field data-invalid={refused === 'name' || undefined}>
            <div class="flex items-center gap-1">
              <Field.Label for="jenkins-server-name">{m.jenkins_field_name()}</Field.Label>
              <FieldHelp
                id="jenkins-server-name-help"
                field={m.jenkins_field_name()}
                text={m.jenkins_field_name_description()}
              />
            </div>
            <Input
              id="jenkins-server-name"
              aria-describedby="jenkins-server-name-help"
              aria-invalid={refused === 'name'}
              autocomplete="off"
              disabled={request.saving}
              maxlength={MAX_NAME_CHARS}
              placeholder={m.jenkins_field_name_placeholder()}
              required
              spellcheck="false"
              bind:ref={nameInput}
              bind:value={request.name}
            />
          </Field.Field>

          <Field.Field data-invalid={refused === 'baseUrl' || undefined}>
            <div class="flex items-center gap-1">
              <Field.Label for="jenkins-server-url">{m.jenkins_field_base_url()}</Field.Label>
              <FieldHelp
                id="jenkins-server-url-help"
                field={m.jenkins_field_base_url()}
                text={m.jenkins_field_base_url_description()}
              />
            </div>
            <Input
              id="jenkins-server-url"
              class="font-mono"
              aria-describedby="jenkins-server-url-help"
              aria-invalid={refused === 'baseUrl'}
              autocomplete="off"
              dir="ltr"
              disabled={request.saving}
              maxlength={MAX_URL_CHARS}
              placeholder={m.jenkins_field_base_url_placeholder()}
              required
              spellcheck="false"
              bind:value={request.baseUrl}
            />
          </Field.Field>

          {#if endpointChanged}
            <Alert.Root>
              <TriangleAlertIcon />
              <Alert.Description>{m.jenkins_edit_endpoint_warning()}</Alert.Description>
            </Alert.Root>
          {/if}

          <Field.Field>
            <div class="flex items-center gap-1">
              <Field.Label for="jenkins-server-auth">{m.jenkins_field_auth_mode()}</Field.Label>
              <FieldHelp
                id="jenkins-server-auth-help"
                field={m.jenkins_field_auth_mode()}
                text={m.jenkins_field_auth_mode_description()}
              />
            </div>

            <Select.Root
              disabled={request.saving}
              type="single"
              value={request.authMode}
              onValueChange={handleAuthModeChange}
            >
              <Select.Trigger
                id="jenkins-server-auth"
                class="w-full"
                aria-describedby="jenkins-server-auth-help"
                data-jenkins-auth-mode=""
              >
                {authModeLabel(request.authMode)}
              </Select.Trigger>
              <Select.Content>
                <Select.Item data-jenkins-auth-option="api_token" value="api_token">
                  {m.jenkins_auth_api_token()}
                </Select.Item>
                <Select.Item data-jenkins-auth-option="anonymous" value="anonymous">
                  {m.jenkins_auth_anonymous()}
                </Select.Item>
              </Select.Content>
            </Select.Root>
          </Field.Field>

          {#if isApiToken}
            <Field.Field data-invalid={refused === 'username' || undefined}>
              <div class="flex items-center gap-1">
                <Field.Label for="jenkins-server-username">{m.jenkins_field_username()}</Field.Label>
                <FieldHelp
                  id="jenkins-server-username-help"
                  field={m.jenkins_field_username()}
                  text={m.jenkins_field_username_description()}
                />
              </div>
              <Input
                id="jenkins-server-username"
                aria-describedby="jenkins-server-username-help"
                aria-invalid={refused === 'username'}
                autocomplete="off"
                dir="ltr"
                disabled={request.saving}
                maxlength={MAX_USERNAME_CHARS}
                placeholder={m.jenkins_field_username_placeholder()}
                required
                spellcheck="false"
                bind:value={request.username}
              />
            </Field.Field>

            <Field.Field data-invalid={refused === 'apiToken' || undefined}>
              <div class="flex items-center gap-1">
                <Field.Label for="jenkins-server-token">{m.jenkins_field_api_token()}</Field.Label>
                <FieldHelp id="jenkins-server-token-help" field={m.jenkins_field_api_token()} text={tokenHelp} />
              </div>
              <Input
                id="jenkins-server-token"
                aria-describedby="jenkins-server-token-help"
                aria-invalid={refused === 'apiToken'}
                autocomplete="off"
                disabled={request.saving}
                placeholder={tokenPlaceholder}
                required={isNew || !keepsStoredToken}
                type="password"
                bind:value={request.apiToken}
              />
            </Field.Field>
          {/if}

          <Field.Field data-invalid={refused === 'note' || undefined}>
            <div class="flex items-center gap-1">
              <Field.Label for="jenkins-server-note">{m.jenkins_field_note()}</Field.Label>
              <FieldHelp
                id="jenkins-server-note-help"
                field={m.jenkins_field_note()}
                text={m.jenkins_field_note_description()}
              />
            </div>
            <Textarea
              id="jenkins-server-note"
              class="max-h-36"
              aria-describedby="jenkins-server-note-help"
              aria-invalid={refused === 'note'}
              disabled={request.saving}
              maxlength={MAX_NOTE_CHARS}
              placeholder={m.jenkins_field_note_placeholder()}
              bind:value={request.note}
            />
          </Field.Field>
        </Field.Group>

        <div role="status">
          {#if request.saving}
            <p class="flex items-center gap-2 text-sm text-muted-foreground">
              <Spinner aria-hidden="true" />
              <span>{m.jenkins_saving()}</span>
            </p>
          {/if}
        </div>

        {#if request.failure !== null}
          <Alert.Root variant="destructive">
            <CircleAlertIcon />
            <Alert.Title>{m.jenkins_save_failed_title()}</Alert.Title>
            <Alert.Description>{jenkinsFailureMessage(request.failure)}</Alert.Description>
          </Alert.Root>
        {/if}

        <Dialog.Footer>
          <Button type="button" variant="outline" onclick={closeDialog}>
            {m.jenkins_cancel()}
          </Button>
          <Button data-jenkins-server-submit="" disabled={request.saving} type="submit">
            {isNew ? m.jenkins_add() : m.jenkins_save()}
          </Button>
        </Dialog.Footer>
      </form>
    {/if}
  </Dialog.Content>
</Dialog.Root>
