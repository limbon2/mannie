// Navigation addresses and citation parsing for the Jenkins activity
// (plugins/jenkins/docs/README.md; ADR-0045; ADR-0054; ADR-0084).
import { type NavigateOptions, openView, viewParameters } from '@mannie/plugin-sdk/navigation';

/** The plugin's view and activity bar ID. */
export const JENKINS_VIEW = 'jenkins';

/** The plugin's Settings section ID. */
export const SETTINGS_SECTION = 'jenkins.settings';

/** View search parameter naming the active Jenkins server ID. */
export const SERVER_PARAMETER = 'server';

/** View search parameter naming the active job or folder full path. */
export const JOB_PARAMETER = 'job';

/** View search parameter naming the active build number. */
export const BUILD_PARAMETER = 'build';

/** View search parameter naming the highlighted console line number from a citation. */
export const LINE_PARAMETER = 'line';

/** Parsed target of a `cite:jenkins/<serverId>/<buildNumber>/<encodedJobPath>[#Lstart-Lend]` link. */
export interface ParsedJenkinsCite {
  readonly buildNumber: number;
  readonly endLine: number | null;
  readonly jobPath: string;
  readonly serverId: string;
  readonly startLine: number | null;
}

/** The server ID currently named by the view's address, or `null`. */
export function shownServerId(): string | null {
  return viewParameters().get(SERVER_PARAMETER);
}

/** The job or folder full path currently named by the view's address, or `null`. */
export function shownJobPath(): string | null {
  return viewParameters().get(JOB_PARAMETER);
}

function parsePositiveInt(raw: string | null): number | null {
  if (raw === null) {
    return null;
  }

  const parsed = Number.parseInt(raw, 10);
  const isPositive = parsed > 0;
  return Number.isInteger(parsed) && isPositive ? parsed : null;
}

/** The positive build number currently named by the view's address, or `null`. */
export function shownBuildNumber(): number | null {
  return parsePositiveInt(viewParameters().get(BUILD_PARAMETER));
}

/** The highlighted console line number named by the view's address, or `null`. */
export function shownLine(): number | null {
  return parsePositiveInt(viewParameters().get(LINE_PARAMETER));
}

/** Opens the bare Jenkins activity view. */
export function openJenkins(options?: NavigateOptions): Promise<void> {
  return openView(JENKINS_VIEW, undefined, options);
}

/** Opens a Jenkins server overview in the Jenkins activity. */
export function openServer(serverId: string, options?: NavigateOptions): Promise<void> {
  return openView(JENKINS_VIEW, { [SERVER_PARAMETER]: serverId }, options);
}

/** Opens a Jenkins job or folder in the Jenkins activity. */
export function openJob(serverId: string, jobPath: string, options?: NavigateOptions): Promise<void> {
  return openView(
    JENKINS_VIEW,
    {
      [JOB_PARAMETER]: jobPath,
      [SERVER_PARAMETER]: serverId,
    },
    options,
  );
}

/** Opens a specific Jenkins build and live console viewer in the Jenkins activity. */
export function openBuild(
  serverId: string,
  jobPath: string,
  buildNumber: number,
  options?: NavigateOptions,
  line?: number | null,
): Promise<void> {
  const params: Record<string, string> = {
    [BUILD_PARAMETER]: String(buildNumber),
    [JOB_PARAMETER]: jobPath,
    [SERVER_PARAMETER]: serverId,
  };

  const hasPositiveLine = line !== undefined && line !== null && line > 0;
  if (hasPositiveLine) {
    params[LINE_PARAMETER] = String(line);
  }

  return openView(JENKINS_VIEW, params, options);
}

/** Parses a Jenkins citation key (`<serverId>/<buildNumber>/<encodedJobPath>[#Lstart[-Lend]]`). */
export function parseCiteKey(rawKey: string): ParsedJenkinsCite | null {
  const hashIndex = rawKey.indexOf('#');
  const base = hashIndex === -1 ? rawKey : rawKey.slice(0, hashIndex);
  const fragment = hashIndex === -1 ? null : rawKey.slice(hashIndex + 1);
  if (base === '') {
    return null;
  }

  const firstSlash = base.indexOf('/');
  if (firstSlash <= 0) {
    return null;
  }

  const secondSlash = base.indexOf('/', firstSlash + 1);
  if (secondSlash <= firstSlash + 1) {
    return null;
  }

  const serverId = base.slice(0, firstSlash);
  const buildStr = base.slice(firstSlash + 1, secondSlash);
  const encodedJob = base.slice(secondSlash + 1);
  const buildNumber = parsePositiveInt(buildStr);

  if (buildNumber === null) {
    return null;
  }

  if (encodedJob === '') {
    return null;
  }

  let jobPath: string;
  try {
    jobPath = decodeURIComponent(encodedJob);
  } catch {
    return null;
  }

  let startLine: number | null = null;
  let endLine: number | null = null;

  if (fragment !== null) {
    const match = /^L(\d+)(?:-L(\d+))?$/u.exec(fragment);
    if (match !== null) {
      startLine = parsePositiveInt(match.at(1) ?? null);
      endLine = parsePositiveInt(match.at(2) ?? null);
    }
  }

  return {
    buildNumber,
    endLine,
    jobPath,
    serverId,
    startLine,
  };
}
