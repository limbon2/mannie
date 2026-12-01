// Server-side render tests for Jenkins UI components: activity empty/overview
// states, status badges, live console viewer, Settings section, and tool card details.
import { render } from 'svelte/server';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import BuildConsoleViewer from '../../../ui/components/BuildConsoleViewer.svelte';
import JenkinsSettingsSection from '../../../ui/components/JenkinsSettingsSection.svelte';
import JenkinsStatusBadge from '../../../ui/components/JenkinsStatusBadge.svelte';
import JenkinsToolDetails from '../../../ui/components/JenkinsToolDetails.svelte';
import JenkinsView from '../../../ui/components/JenkinsView.svelte';
import type { BuildStatus, ParameterDefinition, ServerView } from '../../../ui/generated/bindings.js';
import { BuildLogSession } from '../../../ui/state/build-log.svelte.js';
import { jenkinsActions } from '../../../ui/state/jenkins-actions.svelte.js';
import { serverList } from '../../../ui/state/servers.svelte.js';
import { buildChoiceOptions } from '../../../ui/utils/jenkins-parameters.js';

const parameters = vi.hoisted(() => ({ search: new URLSearchParams() }));

vi.mock('@mannie/plugin-sdk/navigation', () => ({
  openConversationId: vi.fn(() => null),
  openView: vi.fn(() => Promise.resolve()),
  startConversation: vi.fn(() => Promise.resolve()),
  viewParameters: () => parameters.search,
}));

function sampleServer(): ServerView {
  return {
    authMode: 'api_token',
    baseUrl: 'https://ci.example.com/jenkins',
    id: 'srv-1',
    isHttps: true,
    name: 'Main CI',
    note: 'Production builds',
    pinnedCertAt: null,
    pinnedCertFingerprint: null,
    pinnedCertSha256: null,
    pinnedCertSubject: null,
    status: 'ready',
    tokenSet: true,
    username: 'ci-bot',
  };
}

beforeEach(() => {
  parameters.search = new URLSearchParams();
  serverList.servers = [];
  serverList.folders.clear();
  serverList.expanded.clear();
  serverList.status = 'ready';
  serverList.failure = null;
  jenkinsActions.closeAll();
});

describe('Jenkins UI components', () => {
  it('renders empty JenkinsView and populated ServerOverview when selected', () => {
    const emptyBody = render(JenkinsView).body;
    expect(emptyBody).toContain('data-jenkins-empty');
    expect(emptyBody).toContain('data-jenkins-empty-add');

    serverList.servers = [sampleServer()];
    serverList.folders.set('srv-1::/', {
      failure: null,
      jobs: [
        {
          buildable: true,
          displayName: 'Backend Deploy',
          fullPath: 'team-a/backend/deploy',
          kind: 'pipeline',
          lastBuildNumber: 12,
          name: 'deploy',
          status: 'failure',
          url: 'https://ci.example.com/jenkins/job/team-a/job/backend/job/deploy/',
        },
      ],
      status: 'ready',
    });
    parameters.search = new URLSearchParams('server=srv-1');

    const overviewBody = render(JenkinsView).body;
    expect(overviewBody).toContain('data-jenkins-server-overview="Main CI"');
    expect(overviewBody).toContain('Backend Deploy');
    expect(overviewBody).toContain('#12');
  });

  it('renders BuildConsoleViewer with line numbers, highlighted line, and truncation notice', () => {
    const session = new BuildLogSession();

    session.text = 'Line 1: init\nLine 2: ERROR checksum mismatch\nLine 3: done';
    session.streamState = 'complete';
    session.complete = true;
    session.truncated = true;

    const body = render(BuildConsoleViewer, {
      props: {
        highlightLine: 2,
        session,
      },
    }).body;

    expect(body).toContain('data-jenkins-console');
    expect(body).toContain('data-jenkins-log-line="2"');
    expect(body).toContain('ERROR checksum mismatch');
    expect(body).toContain('truncated');
  });

  it('renders JenkinsSettingsSection empty and populated server rows', () => {
    const emptyHtml = render(JenkinsSettingsSection).body;
    expect(emptyHtml).toContain('data-jenkins-add');

    serverList.servers = [sampleServer()];
    const populatedHtml = render(JenkinsSettingsSection).body;
    expect(populatedHtml).toContain('data-jenkins-server="Main CI"');
    expect(populatedHtml).toContain('ci-bot @ https://ci.example.com/jenkins');
  });

  it('renders JenkinsStatusBadge with explicit localized text for every build status', () => {
    const statuses: readonly BuildStatus[] = [
      'success',
      'failure',
      'unstable',
      'aborted',
      'running',
      'not_built',
      'disabled',
      'unknown',
    ];

    for (const status of statuses) {
      const html = render(JenkinsStatusBadge, { props: { status } }).body;
      expect(html).toContain(`data-jenkins-build-status="${status}"`);
    }
  });

  it('renders JenkinsToolDetails with build metadata and Open in Jenkins action', () => {
    const body = render(JenkinsToolDetails, {
      props: {
        call: {
          arguments: {},
          data: {
            buildNumber: 12,
            jobPath: 'team-a/backend/deploy',
            linesShown: 3,
            serverId: 'srv-1',
            serverName: 'Main CI',
            status: 'FAILURE',
            totalLines: 120,
          },
          failure: null,
          status: 'completed',
        },
        conversationId: '0199e0f2-0000-7000-8000-000000000001',
      },
    }).body;

    expect(body).toContain('Main CI');
    expect(body).toContain('team-a/backend/deploy');
    expect(body).toContain('#12');
    expect(body).toContain('3 of 120');
    expect(body).toContain('Open in Jenkins');
  });

  it('normalizes choice options with deduplication, empty-choice sentinel, default prepending, and empty fallback', () => {
    const dedupParam: ParameterDefinition = {
      choices: ['', 'staging', 'production', 'staging'],
      defaultValue: 'canary',
      description: 'Target environment',
      hasDefault: true,
      kind: 'choice',
      name: 'ENV',
      rawType: 'hudson.model.ChoiceParameterDefinition',
    };
    const options = buildChoiceOptions(dedupParam, 'canary', '(Empty)');
    expect(options.map((opt) => opt.rawValue)).toEqual(['canary', '', 'staging', 'production']);
    expect(options[1]?.isEmpty).toBe(true);
    expect(options[1]?.label).toBe('(Empty)');
    expect(options[1]?.selectValue).not.toBe('');

    const emptyParam: ParameterDefinition = {
      choices: [],
      defaultValue: 'us-east-1',
      description: 'Dynamic choice without options',
      hasDefault: true,
      kind: 'choice',
      name: 'DYNAMIC_EMPTY',
      rawType: 'org.biouno.unochoice.CascadeChoiceParameter',
    };
    expect(buildChoiceOptions(emptyParam, 'us-east-1', '(Empty)')).toEqual([]);

    // startTriggerBuild picks the first choice when Jenkins sends an empty default not in choices.
    jenkinsActions.startTriggerBuild({
      displayName: 'Backend Deploy',
      jobPath: 'team-a/deploy',
      parameters: [
        {
          choices: ['dev', 'staging'],
          defaultValue: '',
          description: '',
          hasDefault: false,
          kind: 'choice',
          name: 'TARGET',
          rawType: 'hudson.model.ChoiceParameterDefinition',
        },
      ],
      serverId: 'srv-1',
      serverName: 'Main CI',
    });
    expect(jenkinsActions.trigger?.parameters.TARGET).toBe('dev');
  });
});
