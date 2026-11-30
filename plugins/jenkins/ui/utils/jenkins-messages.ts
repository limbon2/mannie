// Localized message formatting for Jenkins plugin error codes, statuses,
// mentions, work items, and tool cards (ADR-0019; ADR-0084).
import type { WorkItem } from '@mannie/plugin-sdk';
import { hostRefusalMessage, ipcFailureMessage } from '@mannie/plugin-sdk/messages';
import type { MentionSummary } from '@mannie/plugin-sdk/slots';

import type { AuthMode, BuildStatus, JenkinsError, JobKind, ServerStatus } from '../generated/bindings.js';
import { m } from '../generated/messages.js';
import type { JenkinsFailure } from '../types/jenkins.js';

const ERRORS: Record<JenkinsError['code'], () => string> = {
  api_error: () => m.jenkins_error_api_error(),
  authentication_failed: () => m.jenkins_error_authentication_failed(),
  build_not_found: () => m.jenkins_error_build_not_found(),
  certificate_expired: () => m.jenkins_error_certificate_expired(),
  certificate_inspect_failed: () => m.jenkins_error_certificate_inspect_failed(),
  certificate_mismatch: () => m.jenkins_error_certificate_mismatch(),
  certificate_untrusted: () => m.jenkins_error_certificate_untrusted(),
  connection_failed: () => m.jenkins_error_connection_failed(),
  credentials_failed: () => m.jenkins_error_credentials_failed(),
  csrf_failed: () => m.jenkins_error_csrf_failed(),
  invalid_request: () => m.jenkins_error_invalid_request(),
  job_not_found: () => m.jenkins_error_job_not_found(),
  name_taken: () => m.jenkins_error_name_taken(),
  password_param_refused: () => m.jenkins_error_password_param_refused(),
  permission_denied: () => m.jenkins_error_permission_denied(),
  pin_mismatch: () => m.jenkins_error_pin_mismatch(),
  queue_item_not_found: () => m.jenkins_error_queue_item_not_found(),
  queue_job_mismatch: () => m.jenkins_error_queue_job_mismatch(),
  redirect_refused: () => m.jenkins_error_redirect_refused(),
  server_not_found: () => m.jenkins_error_server_not_found(),
  storage_failed: () => m.jenkins_error_storage_failed(),
  timeout: () => m.jenkins_error_timeout(),
  token_missing: () => m.jenkins_error_token_missing(),
  transport_not_allowed: () => m.jenkins_error_transport_not_allowed(),
};

const TOOL_FAILURES: Readonly<Partial<Record<string, () => string>>> = {
  ...ERRORS,
  server_changed: () => m.jenkins_error_server_changed(),
};

const FIELDS: Readonly<Partial<Record<string, () => string>>> = {
  apiToken: () => m.jenkins_invalid_api_token(),
  baseUrl: () => m.jenkins_invalid_base_url(),
  jobPath: () => m.jenkins_invalid_job_path(),
  name: () => m.jenkins_invalid_name(),
  note: () => m.jenkins_invalid_note(),
  username: () => m.jenkins_invalid_username(),
};

const CERTIFICATE_ERROR_CODES: ReadonlySet<JenkinsError['code']> = new Set<JenkinsError['code']>([
  'certificate_expired',
  'certificate_mismatch',
  'certificate_untrusted',
]);

/** Human-readable message for a Jenkins IPC failure. */
export function jenkinsFailureMessage(failure: JenkinsFailure): string {
  if (failure.kind === 'ipc') {
    return ipcFailureMessage();
  }

  const { error } = failure;
  if (error.origin === 'plugin') {
    return ERRORS[error.code]();
  }

  const field = error.code === 'invalid_input' ? error.field : null;
  const fieldMessage = field === null ? undefined : FIELDS[field];
  if (fieldMessage !== undefined) {
    return fieldMessage();
  }

  return hostRefusalMessage(error, m.jenkins_plugin_name());
}

/** Whether an IPC failure indicates an untrusted, mismatched, or expired TLS certificate. */
export function isCertificateFailure(failure: JenkinsFailure): boolean {
  if (failure.kind !== 'core') {
    return false;
  }

  const { error } = failure;
  if (error.origin !== 'plugin') {
    return false;
  }

  return CERTIFICATE_ERROR_CODES.has(error.code);
}

/** Input field refused by validation, if any. */
export function refusedField(failure: JenkinsFailure | null): string | null {
  if (failure?.kind !== 'core') {
    return null;
  }

  const { error } = failure;
  if (error.origin === 'plugin') {
    if (error.code === 'transport_not_allowed') {
      return 'baseUrl';
    }

    if (error.code === 'name_taken') {
      return 'name';
    }

    return null;
  }

  return error.code === 'invalid_input' ? error.field : null;
}

/** Whether a failure means the server is already deleted. */
export function isServerGone(failure: JenkinsFailure): boolean {
  if (failure.kind !== 'core') {
    return false;
  }

  const { error } = failure;
  if (error.origin !== 'plugin') {
    return false;
  }

  return error.code === 'server_not_found';
}

/** Localized badge text for a server's readiness status. */
export function serverStatusLabel(status: ServerStatus): string {
  switch (status) {
    case 'ready': {
      return m.jenkins_status_ready();
    }
    case 'token_missing': {
      return m.jenkins_status_token_missing();
    }
  }
}

/** Localized label for an authentication mode. */
export function authModeLabel(mode: AuthMode): string {
  switch (mode) {
    case 'anonymous': {
      return m.jenkins_auth_anonymous();
    }
    case 'api_token': {
      return m.jenkins_auth_api_token();
    }
  }
}

/** Localized label for a Jenkins job kind. */
export function jobKindLabel(kind: JobKind): string {
  switch (kind) {
    case 'folder': {
      return m.jenkins_kind_folder();
    }
    case 'freestyle': {
      return m.jenkins_kind_freestyle();
    }
    case 'multibranch': {
      return m.jenkins_kind_multibranch();
    }
    case 'other': {
      return m.jenkins_kind_other();
    }
    case 'pipeline': {
      return m.jenkins_kind_pipeline();
    }
  }
}

/** Localized label for a Jenkins build status. */
export function buildStatusLabel(status: BuildStatus): string {
  switch (status) {
    case 'aborted': {
      return m.jenkins_build_status_aborted();
    }
    case 'disabled': {
      return m.jenkins_build_status_disabled();
    }
    case 'failure': {
      return m.jenkins_build_status_failure();
    }
    case 'not_built': {
      return m.jenkins_build_status_not_built();
    }
    case 'running': {
      return m.jenkins_build_status_running();
    }
    case 'success': {
      return m.jenkins_build_status_success();
    }
    case 'unknown': {
      return m.jenkins_build_status_unknown();
    }
    case 'unstable': {
      return m.jenkins_build_status_unstable();
    }
  }
}

/** Start failure message shown on the Plugins page. */
export function jenkinsStartFailureMessage(code: string): string | null {
  return code === 'storage_failed' ? m.jenkins_start_failed() : null;
}

/** Confirmation message shown when turning off the plugin with active console streams. */
export function jenkinsOffQuestion(items: readonly WorkItem[]): string | null {
  const streams = items.find((item) => item.code === 'log_streams');
  if (streams === undefined) {
    return null;
  }

  if (streams.count <= 0) {
    return null;
  }

  return m.jenkins_off_question({ count: streams.count });
}

/** Tool card failure message for a Jenkins tool failure code. */
export function jenkinsToolFailure(code: string): string | null {
  const lookup = TOOL_FAILURES[code];
  return lookup === undefined ? null : lookup();
}

/** Mention refusal message. */
export function jenkinsMentionRefusal(code: string): string | null {
  if (code === 'server_not_found') {
    return m.jenkins_mention_server_not_found();
  }
  if (code === 'invalid_target') {
    return m.jenkins_mention_invalid_target();
  }
  return null;
}

/** Mention summary text for sent mentions. */
export function jenkinsMentionSummary(summary: MentionSummary): string | null {
  if (summary.code === 'server') {
    return m.jenkins_mention_summary_server();
  }
  if (summary.code === 'job') {
    return m.jenkins_mention_summary_job();
  }
  if (summary.code === 'build') {
    const build = summary.values?.build;
    return m.jenkins_mention_summary_build({ build: build === undefined ? '' : String(build) });
  }
  return null;
}

/** Screen-reader variant label for Jenkins mentions. */
export function jenkinsMentionVariantName(variant: string): string | null {
  if (variant === 'server') {
    return m.jenkins_mention_server();
  }
  if (variant === 'job') {
    return m.jenkins_mention_job();
  }
  if (variant === 'build') {
    return m.jenkins_mention_build();
  }
  return null;
}

/** Warning badge text for mentions of servers missing a token. */
export function jenkinsMentionWarning(code: string): string | null {
  return code === 'not_ready' ? m.jenkins_mention_not_ready() : null;
}
