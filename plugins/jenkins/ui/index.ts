// Frontend entry point of the Jenkins plugin (plugins/jenkins/docs/README.md; ADR-0084):
// registers the Jenkins activity bar entry, its main view and resizable server/folder
// tree sidebar, Settings section, modal overlays, `@jenkins` mention kind, citations-only
// context kind for `cite:jenkins/...` build log links, structured tool cards for all 8
// Jenkins tools, and command palette entries.
import { definePlugin } from '@mannie/plugin-sdk';
import ClockIcon from '@mannie/plugin-sdk/icons/clock';
import FileTextIcon from '@mannie/plugin-sdk/icons/file-text';
import ListIcon from '@mannie/plugin-sdk/icons/list';
import PlayIcon from '@mannie/plugin-sdk/icons/play';
import ServerIcon from '@mannie/plugin-sdk/icons/server';
import SquareIcon from '@mannie/plugin-sdk/icons/square';
import WorkflowIcon from '@mannie/plugin-sdk/icons/workflow';
import type { Message } from '@mannie/plugin-sdk/slots';
import type { Component } from 'svelte';

import JenkinsDialogs from './components/JenkinsDialogs.svelte';
import JenkinsPanel from './components/JenkinsPanel.svelte';
import JenkinsSettingsSection from './components/JenkinsSettingsSection.svelte';
import JenkinsToolDetails from './components/JenkinsToolDetails.svelte';
import JenkinsView from './components/JenkinsView.svelte';
import { m } from './generated/messages.js';
import { jenkinsActions } from './state/jenkins-actions.svelte.js';
import { serverList } from './state/servers.svelte.js';
import {
  jenkinsMentionRefusal,
  jenkinsMentionSummary,
  jenkinsMentionVariantName,
  jenkinsMentionWarning,
  jenkinsOffQuestion,
  jenkinsStartFailureMessage,
  jenkinsToolFailure,
} from './utils/jenkins-messages.js';
import {
  JENKINS_VIEW,
  openBuild,
  openJenkins,
  parseCiteKey,
  SETTINGS_SECTION,
  shownBuildNumber,
  shownJobPath,
  shownServerId,
} from './utils/jenkins-places.js';

interface JenkinsToolRegistration {
  readonly icon: Component;
  readonly id: string;
  readonly label: Message;
}

const JENKINS_TOOLS: readonly JenkinsToolRegistration[] = [
  { icon: ListIcon, id: 'jenkins_list_jobs', label: m.jenkins_tool_list_jobs },
  { icon: WorkflowIcon, id: 'jenkins_get_job', label: m.jenkins_tool_get_job },
  { icon: WorkflowIcon, id: 'jenkins_get_build', label: m.jenkins_tool_get_build },
  { icon: FileTextIcon, id: 'jenkins_read_build_log', label: m.jenkins_tool_read_build_log },
  { icon: ClockIcon, id: 'jenkins_wait_for_build', label: m.jenkins_tool_wait_for_build },
  { icon: PlayIcon, id: 'jenkins_trigger_build', label: m.jenkins_tool_trigger_build },
  { icon: SquareIcon, id: 'jenkins_stop_build', label: m.jenkins_tool_stop_build },
  { icon: SquareIcon, id: 'jenkins_cancel_queue', label: m.jenkins_tool_cancel_queue },
];

function mentionIcon(variant: string): Component {
  if (variant === 'server') {
    return ServerIcon;
  }
  return WorkflowIcon;
}

function activeTitle(): string {
  const srvId = shownServerId();
  const job = shownJobPath();
  const build = shownBuildNumber();

  if (job !== null) {
    return build === null ? job : `${job} #${String(build)}`;
  }

  if (srvId !== null) {
    const server = serverList.find(srvId);
    if (server !== undefined) {
      return server.name;
    }
  }

  return m.jenkins_view_title();
}

function titleShowsContent(): boolean {
  const srvId = shownServerId();
  if (srvId === null) {
    return false;
  }

  if (shownJobPath() !== null) {
    return true;
  }

  return serverList.find(srvId) !== undefined;
}

function openCitedBuildLog(key: string): void {
  const parsed = parseCiteKey(key);
  if (parsed === null) {
    return;
  }

  void openBuild(parsed.serverId, parsed.jobPath, parsed.buildNumber, undefined, parsed.startLine);
}

export default definePlugin({
  failure: jenkinsStartFailureMessage,
  offQuestion: jenkinsOffQuestion,
  register(context) {
    const { slots } = context;
    serverList.follow(context);

    slots.navigation.register({
      icon: WorkflowIcon,
      id: JENKINS_VIEW,
      label: m.jenkins_navigation_label,
      order: 30,
      sidebarResizable: true,
      view: JENKINS_VIEW,
    });

    slots.views.register({
      component: JenkinsView,
      id: JENKINS_VIEW,
      title: activeTitle,
      titleIsContent: titleShowsContent,
    });

    slots.sidebarPanels.register({
      activity: JENKINS_VIEW,
      component: JenkinsPanel,
      id: 'jenkins.servers',
      order: 0,
    });

    slots.settingsSections.register({
      component: JenkinsSettingsSection,
      description: m.jenkins_settings_description,
      icon: WorkflowIcon,
      id: SETTINGS_SECTION,
      order: 38,
      title: m.jenkins_settings_title,
    });

    slots.overlays.register({
      component: JenkinsDialogs,
      id: 'jenkins.dialogs',
    });

    slots.mentionKinds.register({
      group: m.jenkins_mention_group,
      icon: mentionIcon,
      id: context.id,
      order: 45,
      refusal: jenkinsMentionRefusal,
      summary: jenkinsMentionSummary,
      variantName: jenkinsMentionVariantName,
      warning: jenkinsMentionWarning,
    });

    // Citations only: no context provider has this ID (ADR-0054, decision 3).
    slots.contextKinds.register({
      failure: () => null,
      found: (_labels, count) => m.jenkins_context_found({ count }),
      gathering: m.jenkins_context_gathering,
      icon: FileTextIcon,
      id: context.id,
      noun: m.jenkins_context_noun,
      open: { label: m.jenkins_show_in_activity, run: openCitedBuildLog },
    });

    for (const tool of JENKINS_TOOLS) {
      slots.toolKinds.register({
        details: JenkinsToolDetails,
        failure: jenkinsToolFailure,
        icon: tool.icon,
        id: tool.id,
        summary: () => tool.label(),
      });
    }

    slots.commands.register({
      group: m.jenkins_command_group,
      id: 'jenkins.open',
      label: m.jenkins_command_open,
      order: 0,
      run: () => {
        void openJenkins();
      },
    });

    slots.commands.register({
      group: m.jenkins_command_group,
      id: 'jenkins.add-server',
      label: m.jenkins_command_add_server,
      order: 1,
      run: () => {
        void openJenkins().then(() => {
          jenkinsActions.startAdd();
        });
      },
    });
  },
});
