// End-to-end validation of the Jenkins plugin (V18; ADR-0084):
// - Plugin starts off on new installation, lists its keyed secrets, store,
//   commands, channels, and sockets grants.
// - Turning it on adds the Jenkins activity with a resizable sidebar tree.
// - Adding a server, browsing nested folders/jobs, triggering a parameterized
//   build with a masked password input, following live console output, and
//   stopping a running build all work directly in the Jenkins activity.
// - Agents inspect jobs and read build logs without prompting (producing
//   clickable `cite:jenkins/...` links) and trigger builds under scoped
//   `Access::JenkinsJob` approvals while redacting API tokens and password
//   defaults from transcripts and approvals.
// - Every view and dialog passes axe WCAG 2.1 AA in both light and dark themes.
import {
  addProfile,
  callMessage,
  clickInLatestTurn,
  LATEST_MAIN_TURN,
  send,
  startNewConversation,
  waitForCompleteReply,
  waitForToolStatus,
} from '#e2e/chat.ts';
import { deleteProviderProfiles } from '#e2e/harness.ts';
import {
  axeViolations,
  leaveSettings,
  openPluginUses,
  openSettings,
  runCommand,
  setPluginEnabled,
  waitForApp,
  waitForGone,
  waitForShownText,
} from '#e2e/page.ts';
import { MODELS, type ProviderServer, startProviderServer } from '#e2e/provider-server.ts';
import { Key } from 'webdriverio';

import { FakeJenkinsE2eServer } from './support/server.ts';

const PLUGIN = '[data-plugin="jenkins"]';
const SERVER_NAME = 'e2e-jenkins';
const ROW = `[data-jenkins-server="${SERVER_NAME}"]`;

async function axeInBothThemes(): Promise<void> {
  for (const dark of [false, true]) {
    await browser.execute((isDark: boolean) => {
      document.documentElement.classList.toggle('dark', isDark);
    }, dark);
    expect(await axeViolations()).toEqual([]);
  }
  await browser.execute(() => {
    document.documentElement.classList.remove('dark');
  });
}

async function fill(selector: string, text: string): Promise<void> {
  const field = $(selector);
  await field.waitForDisplayed();
  await field.click();
  await field.clearValue();
  await field.addValue(text);
}

describe('Jenkins', () => {
  let jenkins: FakeJenkinsE2eServer;
  let provider: ProviderServer;

  before(async function () {
    this.timeout(60_000);
    jenkins = await FakeJenkinsE2eServer.start();
    provider = await startProviderServer();

    await waitForApp();
  });

  after(async () => {
    await jenkins.stop();
    await deleteProviderProfiles();
    await provider.close();
  });

  it('lists Jenkins off with its grants, then turns on and opens the Jenkins activity', async () => {
    await openSettings('plugins.settings');
    await expect($(PLUGIN)).toHaveAttribute('data-plugin-state', 'off');

    await openPluginUses('jenkins');

    await expect($(`${PLUGIN} [data-plugin-service="secrets"] [data-plugin-service-sensitive]`)).toBeDisplayed();
    const family = $(`${PLUGIN} [data-plugin-secret^="jenkins/server/"]`);
    await expect(family).toBeDisplayed();
    await waitForShownText(family, 'jenkins/server/<key>');
    await expect($(`${PLUGIN} [data-plugin-service="store"]`)).toBeDisplayed();
    await expect($(`${PLUGIN} [data-plugin-command="add_server"]`)).toBeDisplayed();
    await expect($(`${PLUGIN} [data-plugin-channel="follow_servers"]`)).toBeDisplayed();
    await expect($(`${PLUGIN} [data-plugin-channel="follow_build_log"]`)).toBeDisplayed();
    await expect($(`${PLUGIN} [data-plugin-native="sockets"]`)).toBeDisplayed();

    await setPluginEnabled('jenkins', true);
    await leaveSettings();

    await runCommand('Open Jenkins');
    await $('[data-jenkins-panel]').waitForDisplayed();
    await $('[data-jenkins-empty]').waitForDisplayed();

    const sidebarResizer = $('[data-shell-sidebar-resizer]');
    await expect(sidebarResizer).toBeDisplayed();
    const beforeSidebar = Number(await sidebarResizer.getAttribute('aria-valuenow'));
    await browser.execute(() => {
      document.querySelector<HTMLElement>('[data-shell-sidebar-resizer]')?.focus();
    });
    await browser.keys(Key.ArrowRight);
    const afterSidebar = Number(await sidebarResizer.getAttribute('aria-valuenow'));
    expect(afterSidebar).toBeGreaterThan(beforeSidebar);

    await axeInBothThemes();
  });

  it('adds a server, browses nested folders, triggers a parameterized build, and streams live console output', async () => {
    await $('[data-jenkins-empty-add]').click();
    await $('[data-jenkins-server-dialog]').waitForDisplayed();
    await fill('#jenkins-server-name', SERVER_NAME);
    await fill('#jenkins-server-url', jenkins.baseUrl);
    await fill('#jenkins-server-username', jenkins.username);
    await fill('#jenkins-server-token', jenkins.apiToken);
    await fill('#jenkins-server-note', 'E2E Jenkins controller');
    await axeInBothThemes();
    await $('[data-jenkins-server-submit]').click();

    await $(`[data-jenkins-server-overview="${SERVER_NAME}"]`).waitForDisplayed({ timeout: 15_000 });
    await $('[data-jenkins-open-job="team-a"]').waitForDisplayed({ timeout: 15_000 });
    await axeInBothThemes();

    // Drill into Team A -> Backend Deploy -> trigger parameterized build with masked password param.
    await $('[data-jenkins-open-job="team-a"]').click();
    await $('[data-jenkins-open-job="team-a/deploy"]').waitForDisplayed({ timeout: 15_000 });
    await $('[data-jenkins-open-job="team-a/deploy"]').click();
    await $('[data-jenkins-job-overview="team-a/deploy"]').waitForDisplayed({ timeout: 15_000 });
    await axeInBothThemes();

    await $('[data-jenkins-run-build]').click();
    await $('[data-jenkins-trigger-dialog]').waitForDisplayed();

    // Long parameter lists scroll inside the fields region while keeping Cancel and Start build pinned in view.
    const layoutMetrics = await browser.execute(() => {
      const dialog = document.querySelector<HTMLElement>('[data-slot="dialog-content"]');
      const fields = document.querySelector<HTMLElement>('[data-jenkins-trigger-fields]');
      const cancel = document.querySelector<HTMLElement>('[data-jenkins-trigger-cancel]');
      const submit = document.querySelector<HTMLElement>('[data-jenkins-trigger-submit]');
      if (!dialog || !fields || !cancel || !submit) {
        return null;
      }

      const dialogRect = dialog.getBoundingClientRect();
      const cancelRect = cancel.getBoundingClientRect();
      const submitRect = submit.getBoundingClientRect();
      return {
        cancelInsideDialog: cancelRect.top >= dialogRect.top && cancelRect.bottom <= dialogRect.bottom + 2,
        cancelInViewport: cancelRect.bottom <= window.innerHeight && cancelRect.height > 0,
        fieldsScrolls: fields.scrollHeight > fields.clientHeight,
        submitInsideDialog: submitRect.top >= dialogRect.top && submitRect.bottom <= dialogRect.bottom + 2,
        submitInViewport: submitRect.bottom <= window.innerHeight && submitRect.height > 0,
      };
    });
    expect(layoutMetrics).toEqual({
      cancelInsideDialog: true,
      cancelInViewport: true,
      fieldsScrolls: true,
      submitInsideDialog: true,
      submitInViewport: true,
    });

    // Dynamic Active Choices parameter (`REGION`, no `choices` in /api/json) shows all options visibly.
    await $('[data-jenkins-param="REGION"]').click();
    await $('[data-slot="select-content"][data-state="open"]').waitForDisplayed();
    const regionDropdown = await browser.execute(() => {
      const content = document.querySelector<HTMLElement>('[data-slot="select-content"][data-state="open"]');
      const items = content ? [...content.querySelectorAll<HTMLElement>('[data-slot="select-item"]')] : [];
      const contentRect = content?.getBoundingClientRect();
      return {
        contentHeight: contentRect?.height ?? 0,
        values: items.map((item) => item.dataset.value ?? ''),
        visibleItems: items.filter((item) => {
          if (contentRect === undefined) {
            return false;
          }

          const rect = item.getBoundingClientRect();
          const hasHeight = rect.height > 0;
          const withinVerticalBounds = rect.top >= contentRect.top - 2 && rect.bottom <= contentRect.bottom + 2;
          return hasHeight && withinVerticalBounds;
        }).length,
      };
    });
    expect(regionDropdown.values).toEqual(['us-east-1', 'eu-west-1', 'ap-south-1', 'sa-east-1']);
    expect(regionDropdown.contentHeight).toBeGreaterThan(80);
    expect(regionDropdown.visibleItems).toBe(4);
    await $('[data-slot="select-item"][data-value="eu-west-1"]').click();
    await waitForGone('[data-slot="select-content"]');
    await waitForShownText($('[data-jenkins-param="REGION"]'), 'eu-west-1');

    // Static ChoiceParameterDefinition (`ENV`) also shows all 4 options and applies selection.
    await $('[data-jenkins-param="ENV"]').click();
    await $('[data-slot="select-content"][data-state="open"]').waitForDisplayed();
    const envOptions = await browser.execute(() => {
      const content = document.querySelector<HTMLElement>('[data-slot="select-content"][data-state="open"]');
      const items = content ? [...content.querySelectorAll<HTMLElement>('[data-slot="select-item"]')] : [];
      return items.map((item) => item.dataset.value ?? '');
    });
    expect(envOptions).toEqual(['dev', 'staging', 'production', 'canary']);
    await $('[data-slot="select-item"][data-value="production"]').click();
    await waitForGone('[data-slot="select-content"]');
    await waitForShownText($('[data-jenkins-param="ENV"]'), 'production');

    await fill('[data-jenkins-param="DEPLOY_SECRET"]', jenkins.ownerPasswordValue);
    await axeInBothThemes();
    await $('[data-jenkins-trigger-submit]').click();

    // Navigates straight to build #13 and streams progressive console output to completion.
    await $('[data-jenkins-build-inspector="13"]').waitForDisplayed({ timeout: 15_000 });
    await waitForShownText($('[data-jenkins-console-output]'), /Finished: SUCCESS/u);
    await axeInBothThemes();

    const triggeredWithExpectedParams = jenkins.triggers.some((item) => {
      const matchesJob = item.jobPath === 'team-a/deploy';
      const matchesEnv = item.parameters.ENV === 'production';
      const matchesRegion = item.parameters.REGION === 'eu-west-1';
      const matchesSecret = item.parameters.DEPLOY_SECRET === jenkins.ownerPasswordValue;
      return matchesJob && matchesEnv && matchesRegion && matchesSecret;
    });
    expect(triggeredWithExpectedParams).toBe(true);

    // Inspect running build `smoke-tests #5` and stop it gracefully.
    await $(`[data-jenkins-sidebar-server="${SERVER_NAME}"]`).click();
    await $('[data-jenkins-open-job="smoke-tests"]').waitForDisplayed({ timeout: 15_000 });
    await $('[data-jenkins-open-job="smoke-tests"]').click();
    await $('[data-jenkins-open-build="5"]').waitForDisplayed({ timeout: 15_000 });
    await $('[data-jenkins-open-build="5"]').click();
    await $('[data-jenkins-build-inspector="5"]').waitForDisplayed({ timeout: 15_000 });
    await $('[data-jenkins-stop-build]').click();
    await $('[data-jenkins-stop-mode="stop"]').waitForDisplayed();
    await $('[data-jenkins-stop-mode="stop"]').click();
    await $('[data-jenkins-stop-notice]').waitForDisplayed({ timeout: 15_000 });
    const stoppedSmokeBuild = jenkins.stops.some((item) => {
      const matchesJob = item.jobPath === 'smoke-tests';
      const matchesBuild = item.buildNumber === 5;
      return matchesJob && matchesBuild;
    });
    expect(stoppedSmokeBuild).toBe(true);
  });

  it('lets agents inspect jobs and logs without prompting and triggers builds under scoped approval without leaking secrets', async () => {
    await addProfile(provider.baseUrl, { model: MODELS.tools, name: 'Tools', useTools: true });
    await runCommand('Show Chat');
    await startNewConversation();

    // 1. Read-only job inspection runs automatically and never leaks password parameter defaults.
    await send(
      callMessage('jenkins_get_job', {
        buildsLimit: 10,
        jobPath: 'team-a/deploy',
        server: SERVER_NAME,
      }),
    );
    const jobReply = await waitForCompleteReply();
    expect(jobReply).toContain('team-a/deploy');
    expect(jobReply).not.toContain(jenkins.apiToken);
    expect(jobReply).not.toContain(jenkins.passwordDefaultValue);
    await waitForToolStatus('completed');

    // 2. Read-only build log inspection runs automatically and returns matching lines.
    await send(
      callMessage('jenkins_read_build_log', {
        build: '12',
        contextLines: 1,
        jobPath: 'team-a/deploy',
        maxLines: 10,
        mode: 'search',
        query: 'staging migration',
        server: SERVER_NAME,
        startByte: null,
        startLine: null,
      }),
    );
    const logReply = await waitForCompleteReply();
    expect(logReply).toContain('staging migration check failed');
    await waitForToolStatus('completed');

    // 3. Triggering a build asks for scoped JenkinsJob approval showing server, URL, and job path.
    await send(
      callMessage('jenkins_trigger_build', {
        jobPath: 'team-a/deploy',
        parameters: { DRY_RUN: 'true', ENV: 'staging' },
        server: SERVER_NAME,
      }),
    );
    await waitForToolStatus('awaiting_approval');

    const shownAccess = await $$(`${LATEST_MAIN_TURN} [data-jenkins-job]`).filter((el) => el.isDisplayed());
    expect(shownAccess).toHaveLength(1);
    for (const access of shownAccess) {
      await waitForShownText(access, expect.stringContaining(SERVER_NAME));
      await waitForShownText(access, expect.stringContaining(jenkins.baseUrl));
    }
    await waitForShownText($(LATEST_MAIN_TURN), expect.stringContaining('team-a/deploy'));
    await axeInBothThemes();
    await clickInLatestTurn('Allow once');

    const triggerReply = await waitForCompleteReply();
    expect(triggerReply).not.toContain(jenkins.apiToken);
    expect(triggerReply).not.toContain(jenkins.ownerPasswordValue);
    await waitForToolStatus('completed');
  });

  it('removes the Jenkins server cleanly in Settings', async () => {
    await openSettings('jenkins.settings');
    await $(`${ROW} [data-jenkins-actions]`).click();
    const removeItem = $('[data-slot="dropdown-menu-content"] [data-jenkins-remove]');
    await removeItem.waitForDisplayed();
    await axeInBothThemes();
    await removeItem.click();
    await axeInBothThemes();
    await $('[data-jenkins-remove-confirm]').click();

    await waitForGone(ROW);
    await leaveSettings();
  });
});
