// Locale-aware formatting and mention helpers for the Jenkins UI (ADR-0019; ADR-0054; ADR-0084).
import { formatDuration } from '@mannie/plugin-sdk/format';
import { mention, type MentionOfEntry } from '@mannie/plugin-sdk/message-box';
import { openConversationId, startConversation } from '@mannie/plugin-sdk/navigation';
import { tick } from 'svelte';

import type { BuildStatus, JobKind, ServerView } from '../generated/bindings.js';
import { PLUGIN_ID } from '../generated/plugin.js';

const dateTimeFormat = new Intl.DateTimeFormat(undefined, {
  dateStyle: 'medium',
  timeStyle: 'short',
});

/** Formats a UTC millisecond timestamp for display in the owner's locale. */
export function formatTimestamp(utcMillis: number): string {
  const isValid = Number.isFinite(utcMillis) && utcMillis > 0;
  if (!isValid) {
    return '—';
  }

  return dateTimeFormat.format(new Date(utcMillis));
}

/** Formats a build duration in milliseconds using the core's locale formatter. */
export function formatBuildDuration(durationMs: number): string {
  const isValid = Number.isFinite(durationMs) && durationMs > 0;
  if (!isValid) {
    return '0s';
  }

  return formatDuration(durationMs);
}

/** Whether a job kind represents a container (`folder` or `multibranch`). */
export function isContainerKind(kind: JobKind): boolean {
  const isFolder = kind === 'folder';
  const isMultibranch = kind === 'multibranch';
  return isFolder || isMultibranch;
}

/** Badge variant for a build status. */
export function buildStatusBadgeVariant(status: BuildStatus): 'default' | 'destructive' | 'outline' | 'secondary' {
  switch (status) {
    case 'failure': {
      return 'destructive';
    }
    case 'running': {
      return 'default';
    }
    case 'success':
    case 'unstable': {
      return 'secondary';
    }
    case 'aborted':
    case 'disabled':
    case 'not_built':
    case 'unknown': {
      return 'outline';
    }
  }
}

/** Builds a mention payload for a Jenkins server. */
export function mentionForServer(server: ServerView): MentionOfEntry {
  return {
    entry: {
      expands: false,
      key: `server:${server.id}`,
      label: server.name,
      token: `@${server.name}`,
      variant: 'server',
      warning: server.status === 'ready' ? null : 'not_ready',
    },
    provider: PLUGIN_ID,
  };
}

/** Builds a mention payload for a Jenkins job. */
export function mentionForJob(server: ServerView, jobPath: string): MentionOfEntry {
  return {
    entry: {
      expands: false,
      key: `job:${server.id}:${jobPath}`,
      label: `${jobPath} (${server.name})`,
      token: `@${server.name}:${jobPath}`,
      variant: 'job',
      warning: server.status === 'ready' ? null : 'not_ready',
    },
    provider: PLUGIN_ID,
  };
}

/** Builds a mention payload for a specific Jenkins build. */
export function mentionForBuild(server: ServerView, jobPath: string, buildNumber: number): MentionOfEntry {
  return {
    entry: {
      expands: false,
      key: `build:${server.id}:${jobPath}#${String(buildNumber)}`,
      label: `${jobPath} #${String(buildNumber)} (${server.name})`,
      token: `@${server.name}:${jobPath}#${String(buildNumber)}`,
      variant: 'build',
      warning: server.status === 'ready' ? null : 'not_ready',
    },
    provider: PLUGIN_ID,
  };
}

/** Inserts a Jenkins mention into the open chat composer, or opens a new conversation with it. */
export async function mentionInChat(mentioned: MentionOfEntry): Promise<void> {
  const existing = openConversationId();
  if (existing !== null) {
    const outcome = mention(existing, mentioned);
    if (outcome === 'added') {
      return;
    }
  }

  await startConversation();
  await tick();
  mention('new-conversation', mentioned);
}
