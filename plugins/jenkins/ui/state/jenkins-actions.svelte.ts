// Shared modal dialogs and connection test state for Jenkins servers and
// parameterized build triggers (plugins/jenkins/docs/README.md; ADR-0084).
import { call } from '@mannie/plugin-sdk/ipc';

import {
  type AuthMode,
  type CertificateInfo,
  commands,
  type ServerView,
  type TestConnectionResult,
  type TriggerBuildResult,
} from '../generated/bindings.js';
import type { JenkinsFailure, TriggerBuildTarget } from '../types/jenkins.js';
import { isCertificateFailure, isServerGone } from '../utils/jenkins-messages.js';
import { openBuild } from '../utils/jenkins-places.js';

import { serverList } from './servers.svelte.js';

/** Editable form state for adding or editing a Jenkins server. */
export interface ServerEditRequest {
  apiToken: string;
  authMode: AuthMode;
  baseUrl: string;
  failure: JenkinsFailure | null;
  name: string;
  note: string;
  saving: boolean;
  readonly server: ServerView | null;
  username: string;
}

/** Confirmation state for removing a Jenkins server. */
export interface ServerRemoveRequest {
  failure: JenkinsFailure | null;
  removing: boolean;
  readonly server: ServerView;
}

/** TLS certificate inspection and leaf pinning dialog state. */
export interface CertificateRequest {
  clearing: boolean;
  failure: JenkinsFailure | null;
  info: CertificateInfo | null;
  inspecting: boolean;
  pinning: boolean;
  server: ServerView;
}

/** Parameterized build trigger dialog state (secret values cleared immediately on submit/close). */
export interface TriggerBuildRequest {
  failure: JenkinsFailure | null;
  readonly onTriggered?: (result: TriggerBuildResult) => void;
  readonly parameters: Record<string, string>;
  readonly secretParameters: Record<string, string>;
  submitting: boolean;
  readonly target: TriggerBuildTarget;
}

/** Per-server connection test state shown inline in Settings and ServerOverview. */
export interface ServerTestState {
  readonly failure: JenkinsFailure | null;
  readonly result: TestConnectionResult | null;
  readonly status: 'failed' | 'passed' | 'testing';
}

/** Coordinates all Jenkins dialogs and connection tests in this window. */
export class JenkinsActions {
  cert: CertificateRequest | null = $state(null);
  certOpen = $state(false);
  edit: ServerEditRequest | null = $state(null);
  editOpen = $state(false);
  removeOpen = $state(false);
  removing: ServerRemoveRequest | null = $state(null);
  tests: Record<string, ServerTestState> = $state({});
  trigger: TriggerBuildRequest | null = $state(null);
  triggerOpen = $state(false);

  /** Closes every open Jenkins modal dialog and wipes transient secret inputs. */
  closeAll(): void {
    if (this.edit !== null) {
      this.edit.apiToken = '';
    }
    this.#wipeTriggerSecrets();
    this.editOpen = false;
    this.edit = null;
    this.removeOpen = false;
    this.removing = null;
    this.certOpen = false;
    this.cert = null;
    this.triggerOpen = false;
    this.trigger = null;
  }

  /** Opens the Add Jenkins server dialog. */
  startAdd(): void {
    this.edit = {
      apiToken: '',
      authMode: 'api_token',
      baseUrl: '',
      failure: null,
      name: '',
      note: '',
      saving: false,
      server: null,
      username: '',
    };
    this.editOpen = true;
  }

  /** Opens the Edit Jenkins server dialog. */
  startEdit(server: ServerView): void {
    this.edit = {
      apiToken: '',
      authMode: server.authMode,
      baseUrl: server.baseUrl,
      failure: null,
      name: server.name,
      note: server.note,
      saving: false,
      server,
      username: server.username,
    };
    this.editOpen = true;
  }

  /** Submits the Add or Edit server form. */
  async confirmServer(request: ServerEditRequest): Promise<void> {
    request.saving = true;
    request.failure = null;
    const received = serverList.received;
    const tokenTrimmed = request.apiToken.trim();
    const isApiToken = request.authMode === 'api_token';
    const hasReplacementToken = isApiToken && tokenTrimmed !== '';
    const existing = request.server;

    const outcome =
      existing === null
        ? await call(() =>
            commands.addServer({
              apiToken: isApiToken ? tokenTrimmed : null,
              authMode: request.authMode,
              baseUrl: request.baseUrl.trim(),
              name: request.name.trim(),
              note: request.note.trim(),
              username: isApiToken ? request.username.trim() : '',
            }),
          )
        : await call(() =>
            commands.updateServer({
              apiToken: hasReplacementToken ? tokenTrimmed : null,
              authMode: request.authMode,
              baseUrl: request.baseUrl.trim(),
              name: request.name.trim(),
              note: request.note.trim(),
              serverId: existing.id,
              username: isApiToken ? request.username.trim() : '',
            }),
          );

    request.saving = false;
    if (!outcome.ok) {
      request.failure = outcome.failure;
      return;
    }

    request.apiToken = '';
    serverList.upsert(outcome.data, received);
    serverList.clearServerFolders(outcome.data.id);
    this.editOpen = false;
    this.edit = null;
  }

  /** Opens the Remove Jenkins server confirmation dialog. */
  startRemove(server: ServerView): void {
    this.removing = {
      failure: null,
      removing: false,
      server,
    };
    this.removeOpen = true;
  }

  /** Confirms removal of a Jenkins server. */
  async confirmRemove(request: ServerRemoveRequest): Promise<void> {
    request.removing = true;
    request.failure = null;
    const outcome = await call(() => commands.removeServer({ serverId: request.server.id }));

    request.removing = false;

    if (!outcome.ok && !isServerGone(outcome.failure)) {
      request.failure = outcome.failure;
      return;
    }

    serverList.forget(request.server.id);
    const nextTests: Record<string, ServerTestState> = {};
    for (const [id, entry] of Object.entries(this.tests)) {
      if (id !== request.server.id) {
        nextTests[id] = entry;
      }
    }
    this.tests = nextTests;
    this.removeOpen = false;
    this.removing = null;
  }

  /** Opens the TLS certificate inspection and leaf pinning dialog for an HTTPS server. */
  startInspectCert(server: ServerView): void {
    const request: CertificateRequest = {
      clearing: false,
      failure: null,
      info: null,
      inspecting: false,
      pinning: false,
      server,
    };

    this.cert = request;
    this.certOpen = true;
    void this.inspectCertificate(request);
  }

  /** Runs a TLS-only handshake inspection for `request.server`. */
  async inspectCertificate(request: CertificateRequest): Promise<void> {
    request.inspecting = true;
    request.failure = null;
    const outcome = await call(() => commands.inspectCertificate({ serverId: request.server.id }));

    request.inspecting = false;

    if (!outcome.ok) {
      request.failure = outcome.failure;
      return;
    }

    request.info = outcome.data;
  }

  /** Pins the inspected leaf certificate SHA-256 fingerprint on `request.server`. */
  async confirmPinCertificate(request: CertificateRequest): Promise<void> {
    if (request.info === null) {
      return;
    }

    request.pinning = true;
    request.failure = null;
    const received = serverList.received;
    const sha256 = request.info.sha256;
    const outcome = await call(() =>
      commands.pinCertificate({
        serverId: request.server.id,
        sha256,
      }),
    );

    request.pinning = false;

    if (!outcome.ok) {
      request.failure = outcome.failure;
      return;
    }

    serverList.upsert(outcome.data, received);
    request.server = outcome.data;

    await this.inspectCertificate(request);
  }

  /** Clears the pinned TLS certificate on `request.server`, restoring OS trust. */
  async clearCertificatePin(request: CertificateRequest): Promise<void> {
    request.clearing = true;
    request.failure = null;
    const received = serverList.received;
    const outcome = await call(() => commands.clearCertificatePin({ serverId: request.server.id }));

    request.clearing = false;

    if (!outcome.ok) {
      request.failure = outcome.failure;
      return;
    }

    serverList.upsert(outcome.data, received);
    request.server = outcome.data;

    await this.inspectCertificate(request);
  }

  /** Runs `test_connection` and updates per-server test state; opens cert dialog on untrusted TLS. */
  async testConnection(server: ServerView): Promise<void> {
    this.tests = {
      ...this.tests,
      [server.id]: { failure: null, result: null, status: 'testing' },
    };

    const outcome = await call(() => commands.testConnection({ serverId: server.id }));
    if (outcome.ok) {
      this.tests = {
        ...this.tests,
        [server.id]: { failure: null, result: outcome.data, status: 'passed' },
      };
      return;
    }

    this.tests = {
      ...this.tests,
      [server.id]: { failure: outcome.failure, result: null, status: 'failed' },
    };

    if (server.isHttps && isCertificateFailure(outcome.failure)) {
      this.startInspectCert(server);
    }
  }

  /** Opens the build trigger dialog (with typed inputs for parameterized jobs). */
  startTriggerBuild(target: TriggerBuildTarget, onTriggered?: (result: TriggerBuildResult) => void): void {
    const parameters: Record<string, string> = {};
    const secretParameters: Record<string, string> = {};

    for (const param of target.parameters) {
      if (param.kind === 'password') {
        secretParameters[param.name] = '';
      } else if (param.kind === 'boolean') {
        parameters[param.name] = param.defaultValue === 'true' ? 'true' : 'false';
      } else if (param.kind === 'choice') {
        const firstChoice = param.choices.at(0) ?? '';
        const hasUsableDefault =
          param.defaultValue !== null && (param.defaultValue !== '' || param.choices.includes(''));

        parameters[param.name] = hasUsableDefault ? (param.defaultValue ?? firstChoice) : firstChoice;
      } else {
        parameters[param.name] = param.defaultValue ?? '';
      }
    }

    this.trigger = {
      failure: null,
      onTriggered,
      parameters,
      secretParameters,
      submitting: false,
      target,
    };
    this.triggerOpen = true;
  }

  /** Submits a build trigger on behalf of the owner and clears password inputs immediately. */
  async confirmTriggerBuild(request: TriggerBuildRequest): Promise<void> {
    request.submitting = true;
    request.failure = null;

    const regularParams: Record<string, string> = {};
    const secretParams: Record<string, string> = {};

    for (const param of request.target.parameters) {
      if (param.kind === 'password') {
        const val = request.secretParameters[param.name] ?? '';
        if (val !== '') {
          secretParams[param.name] = val;
        }
      } else {
        const hasValue = Object.hasOwn(request.parameters, param.name);

        regularParams[param.name] = hasValue ? request.parameters[param.name] : '';
      }
    }

    const outcome = await call(() =>
      commands.triggerBuild({
        jobPath: request.target.jobPath,
        parameters: regularParams,
        secretParameters: secretParams,
        serverId: request.target.serverId,
      }),
    );

    request.submitting = false;

    if (!outcome.ok) {
      request.failure = outcome.failure;
      return;
    }

    this.#wipeTriggerSecrets();
    this.triggerOpen = false;
    this.trigger = null;
    request.onTriggered?.(outcome.data);

    if (outcome.data.buildNumber !== null) {
      void openBuild(request.target.serverId, request.target.jobPath, outcome.data.buildNumber);
    }
  }

  #wipeTriggerSecrets(): void {
    if (this.trigger === null) {
      return;
    }

    for (const key of Object.keys(this.trigger.secretParameters)) {
      this.trigger.secretParameters[key] = '';
    }
  }
}

/** Shared Jenkins dialog and action controller for this window. */
export const jenkinsActions = new JenkinsActions();
