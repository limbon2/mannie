// Tests for the Jenkins plugin UI registration (ADR-0030, decision 11; ADR-0084).
import { TestPluginContext } from '@mannie/plugin-sdk/testing';
import { describe, expect, it, vi } from 'vitest';

import plugin from '../../ui/index.js';

const list = vi.hoisted(() => ({
  find: vi.fn(),
  follow: vi.fn(),
}));
const navigation = vi.hoisted(() => ({
  openConversationId: vi.fn(() => null),
  openSettings: vi.fn(() => Promise.resolve()),
  openView: vi.fn(() => Promise.resolve()),
  startConversation: vi.fn(() => Promise.resolve()),
  viewParameters: vi.fn(() => new URLSearchParams()),
}));
const actions = vi.hoisted(() => ({ startAdd: vi.fn() }));

vi.mock('../../ui/state/servers.svelte.js', () => ({ serverList: list }));
vi.mock('../../ui/state/jenkins-actions.svelte.js', () => ({ jenkinsActions: actions }));
vi.mock('@mannie/plugin-sdk/navigation', () => navigation);

describe('the Jenkins plugin', () => {
  it('registers all slots and exposes them only while the plugin is turned on', () => {
    const context = new TestPluginContext('jenkins');

    plugin.register(context);
    const whileOff = [
      context.shell.navigation.entries,
      context.shell.views.entries,
      context.shell.sidebarPanels.entries,
      context.shell.settingsSections.entries,
      context.shell.commands.entries,
    ];
    context.turnOn();

    expect(whileOff).toEqual([[], [], [], [], []]);
    expect(context.shell.navigation.entries.map((entry) => entry.id)).toEqual(['jenkins']);
    expect(context.shell.navigation.entries[0]?.sidebarResizable).toBe(true);
    expect(context.shell.views.entries.map((entry) => entry.id)).toEqual(['jenkins']);
    expect(context.shell.sidebarPanels.entries.map((entry) => entry.id)).toEqual(['jenkins.servers']);
    expect(context.shell.settingsSections.entries.map((entry) => entry.id)).toEqual(['jenkins.settings']);
    expect(context.shell.overlays.entries.map((entry) => entry.id)).toEqual(['jenkins.dialogs']);
    expect(context.shell.mentionKinds.entries.map((entry) => entry.id)).toEqual(['jenkins']);
    expect(context.shell.contextKinds.entries.map((entry) => entry.id)).toEqual(['jenkins']);
    expect(context.shell.commands.entries.map((entry) => entry.id)).toEqual(['jenkins.open', 'jenkins.add-server']);
    expect(context.shell.toolKinds.entries.map((entry) => entry.id)).toEqual([
      'jenkins_list_jobs',
      'jenkins_get_job',
      'jenkins_get_build',
      'jenkins_read_build_log',
      'jenkins_wait_for_build',
      'jenkins_trigger_build',
      'jenkins_stop_build',
      'jenkins_cancel_queue',
    ]);
    expect(list.follow).toHaveBeenCalledWith(context);
  });

  it('opens Jenkins and starts Add Server from the command palette', async () => {
    const context = new TestPluginContext('jenkins', true);
    plugin.register(context);
    const addCommand = context.shell.commands.entries.find((entry) => entry.id === 'jenkins.add-server');

    addCommand?.run();
    await Promise.resolve();

    expect(navigation.openView).toHaveBeenCalledWith('jenkins', undefined, undefined);
    expect(actions.startAdd).toHaveBeenCalled();
  });

  it('opens cited build logs at the exact server, job, build, and line', () => {
    const context = new TestPluginContext('jenkins', true);
    plugin.register(context);
    const [contextKind] = context.shell.contextKinds.entries;

    contextKind.open?.run('srv-1/42/team-a%2Fbackend%2Fdeploy#L41-L43');

    expect(navigation.openView).toHaveBeenCalledWith(
      'jenkins',
      {
        build: '42',
        job: 'team-a/backend/deploy',
        line: '41',
        server: 'srv-1',
      },
      undefined,
    );
  });

  it('words mentions, tool failures, start failure, and turn-off question', () => {
    const context = new TestPluginContext('jenkins', true);
    plugin.register(context);
    const [mentionKind] = context.shell.mentionKinds.entries;
    const triggerTool = context.shell.toolKinds.entries.find((entry) => entry.id === 'jenkins_trigger_build');

    expect(mentionKind.variantName('server')).not.toBeNull();
    expect(mentionKind.variantName('job')).not.toBeNull();
    expect(mentionKind.variantName('build')).not.toBeNull();
    expect(mentionKind.variantName('other')).toBeNull();
    expect(mentionKind.warning('not_ready')).not.toBeNull();
    expect(mentionKind.refusal('server_not_found')).not.toBeNull();
    expect(mentionKind.refusal('invalid_target')).not.toBeNull();
    expect(mentionKind.summary({ code: 'build', values: { build: 12 } })).toContain('12');

    expect(triggerTool?.failure('password_param_refused')).not.toBeNull();
    expect(triggerTool?.failure('queue_job_mismatch')).not.toBeNull();
    expect(triggerTool?.failure('server_changed')).not.toBeNull();
    expect(triggerTool?.failure('unknown_code')).toBeNull();
    expect(
      triggerTool?.summary({
        arguments: {},
        data: null,
        failure: null,
        status: 'completed',
      }),
    ).not.toBeNull();

    expect(plugin.failure?.('storage_failed')).not.toBeNull();
    expect(plugin.failure?.('other')).toBeNull();
    expect(plugin.offQuestion?.([{ code: 'log_streams', count: 2 }])).toContain('2');
    expect(plugin.offQuestion?.([])).toBeNull();
  });
});
