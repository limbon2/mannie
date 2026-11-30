// Frontend types for the Jenkins plugin UI (plugins/jenkins/docs/README.md; ADR-0084).
import type { PluginCallFailure } from '@mannie/plugin-sdk/ipc';

import type { JenkinsError, JobSummary, ParameterDefinition } from '../generated/bindings.js';

/** IPC failure returned by any Jenkins plugin command or channel. */
export type JenkinsFailure = PluginCallFailure<JenkinsError>;

/** Cached children for one server root or nested folder in the Jenkins sidebar tree. */
export interface FolderTreeEntry {
  readonly failure: JenkinsFailure | null;
  readonly jobs: readonly JobSummary[];
  readonly status: 'error' | 'loading' | 'ready';
}

/** Prepared target for the parameterized build trigger dialog. */
export interface TriggerBuildTarget {
  readonly displayName: string;
  readonly jobPath: string;
  readonly parameters: readonly ParameterDefinition[];
  readonly serverId: string;
  readonly serverName: string;
}
