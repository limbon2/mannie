// Self-contained loopback fake Jenkins HTTP server for WebDriver E2E tests (V18; ADR-0084).
import { createServer, type IncomingMessage, type Server, type ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';

export interface RecordedTrigger {
  readonly jobPath: string;
  readonly parameters: Record<string, string>;
}

export interface RecordedStop {
  readonly buildNumber: number;
  readonly jobPath: string;
  readonly mode: string;
}

interface FakeBuild {
  building: boolean;
  duration: number;
  logText: string;
  number: number;
  parameters: Record<string, string>;
  result: string | null;
  streamPollsLeft: number;
  timestamp: number;
}

interface ParsedJobRoute {
  readonly jobPath: string;
  readonly rest: string;
}

interface QueueEntry {
  readonly buildNumber: number;
  readonly jobPath: string;
}

export class FakeJenkinsE2eServer {
  readonly apiToken = 'e2e-planted-jenkins-token-88a1c3';
  readonly baseUrl: string;
  readonly ownerPasswordValue = 'e2e-planted-build-password-77d9';
  readonly passwordDefaultValue = 'e2e-planted-default-secret-55b2';
  readonly port: number;
  readonly stops: RecordedStop[] = [];
  readonly triggers: RecordedTrigger[] = [];
  readonly username = 'e2e-ci';
  readonly #builds = new Map<string, FakeBuild[]>();
  readonly #queue = new Map<number, QueueEntry>();
  #nextQueueId = 800;
  readonly #server: Server;

  private constructor(server: Server, port: number) {
    this.#server = server;
    this.port = port;
    this.baseUrl = `http://127.0.0.1:${String(port)}/jenkins`;

    this.#builds.set('team-a/deploy', [
      {
        building: false,
        duration: 42_000,
        logText: [
          'Step 1: checkout release branch',
          'Step 2: run database migrations',
          'ERROR: staging migration check failed',
          'Finished: FAILURE',
        ].join('\n'),
        number: 12,
        parameters: { DRY_RUN: 'false', ENV: 'staging' },
        result: 'FAILURE',
        streamPollsLeft: 0,
        timestamp: 1_760_000_000_000,
      },
    ]);
    this.#builds.set('smoke-tests', [
      {
        building: true,
        duration: 8_000,
        logText: 'Starting smoke-tests #5\nRunning health checks...\n',
        number: 5,
        parameters: {},
        result: null,
        streamPollsLeft: 2,
        timestamp: 1_760_001_000_000,
      },
    ]);
  }

  static async start(): Promise<FakeJenkinsE2eServer> {
    const server = createServer();

    await new Promise<void>((resolve) => {
      server.listen(0, '127.0.0.1', () => {
        resolve();
      });
    });

    const address = server.address() as AddressInfo;
    const instance = new FakeJenkinsE2eServer(server, address.port);
    server.on('request', (req, res) => {
      void instance.#handle(req, res);
    });
    return instance;
  }

  async stop(): Promise<void> {
    await new Promise<void>((resolve, reject) => {
      this.#server.close((error) => {
        if (error) {
          reject(error);
        } else {
          resolve();
        }
      });
    });
  }

  async #handle(req: IncomingMessage, res: ServerResponse): Promise<void> {
    const rawUrl = new URL(req.url ?? '/', 'http://127.0.0.1');
    const relPath = rawUrl.pathname.startsWith('/jenkins') ? rawUrl.pathname.slice('/jenkins'.length) : null;
    res.setHeader('X-Jenkins', '2.492.1');

    if (relPath === null) {
      res.writeHead(404);
      res.end('prefix mismatch');
      return;
    }

    const expectedAuth = `Basic ${Buffer.from(`${this.username}:${this.apiToken}`).toString('base64')}`;
    if (req.headers.authorization !== expectedAuth) {
      res.writeHead(401);
      res.end('Unauthorized');
      return;
    }

    const bodyText = await readBody(req);
    const method = req.method ?? 'GET';

    const isRootApi = method === 'GET' && relPath === '/api/json';
    if (isRootApi) {
      sendJson(res, 200, {
        jobs: [
          {
            _class: 'com.cloudbees.hudson.plugins.folder.Folder',
            buildable: false,
            displayName: 'Team A',
            fullName: 'team-a',
            name: 'team-a',
            url: `${this.baseUrl}/job/team-a/`,
          },
          {
            _class: 'hudson.model.FreeStyleProject',
            buildable: true,
            color: 'blue_anime',
            displayName: 'Smoke Tests',
            fullName: 'smoke-tests',
            inQueue: false,
            lastBuild: {
              building: true,
              duration: 8_000,
              number: 5,
              result: null,
              timestamp: 1_760_001_000_000,
            },
            name: 'smoke-tests',
            url: `${this.baseUrl}/job/smoke-tests/`,
          },
        ],
      });
      return;
    }

    const isTeamFolderApi = method === 'GET' && relPath === '/job/team-a/api/json';
    if (isTeamFolderApi) {
      sendJson(res, 200, {
        _class: 'com.cloudbees.hudson.plugins.folder.Folder',
        description: 'Team A pipelines',
        displayName: 'Team A',
        fullName: 'team-a',
        jobs: [
          {
            _class: 'org.jenkinsci.plugins.workflow.job.WorkflowJob',
            buildable: true,
            color: 'red',
            displayName: 'Backend Deploy',
            fullName: 'team-a/deploy',
            inQueue: false,
            lastBuild: {
              building: false,
              duration: 42_000,
              number: 12,
              result: 'FAILURE',
              timestamp: 1_760_000_000_000,
            },
            name: 'deploy',
            url: `${this.baseUrl}/job/team-a/job/deploy/`,
          },
        ],
        name: 'team-a',
      });
      return;
    }

    const isDeployJobApi = method === 'GET' && relPath === '/job/team-a/job/deploy/api/json';
    if (isDeployJobApi) {
      const builds = this.#builds.get('team-a/deploy') ?? [];
      const extraStringParams = Array.from({ length: 10 }, (_, idx) => ({
        _class: 'hudson.model.StringParameterDefinition',
        defaultParameterValue: { value: `value-${String(idx + 1)}` },
        description: `Extra deployment parameter ${String(idx + 1)}`,
        name: `EXTRA_PARAM_${String(idx + 1)}`,
      }));
      sendJson(res, 200, {
        _class: 'org.jenkinsci.plugins.workflow.job.WorkflowJob',
        buildable: true,
        builds: builds.map((b) => ({
          building: b.building,
          duration: b.duration,
          number: b.number,
          result: b.result,
          timestamp: b.timestamp,
          url: `${this.baseUrl}/job/team-a/job/deploy/${String(b.number)}/`,
        })),
        color: builds[0]?.result === 'SUCCESS' ? 'blue' : 'red',
        description: 'Deploys backend services',
        displayName: 'Backend Deploy',
        fullName: 'team-a/deploy',
        inQueue: false,
        name: 'deploy',
        nextBuildNumber: (builds[0]?.number ?? 0) + 1,
        property: [
          {
            _class: 'hudson.model.ParametersDefinitionProperty',
            parameterDefinitions: [
              {
                _class: 'hudson.model.ChoiceParameterDefinition',
                choices: ['dev', 'staging', 'production', 'canary'],
                defaultParameterValue: { value: 'staging' },
                description: 'Target environment',
                name: 'ENV',
              },
              {
                _class: 'org.biouno.unochoice.ChoiceParameter',
                defaultParameterValue: { value: 'us-east-1' },
                description: 'Target cloud region (Active Choices)',
                name: 'REGION',
              },
              {
                _class: 'hudson.model.BooleanParameterDefinition',
                defaultParameterValue: { value: false },
                description: 'Dry run only',
                name: 'DRY_RUN',
              },
              {
                _class: 'hudson.model.PasswordParameterDefinition',
                defaultParameterValue: { value: this.passwordDefaultValue },
                description: 'Deploy secret',
                name: 'DEPLOY_SECRET',
              },
              ...extraStringParams,
            ],
          },
        ],
      });
      return;
    }

    const isDeployBuildForm = method === 'GET' && relPath === '/job/team-a/job/deploy/build';
    if (isDeployBuildForm) {
      const html = [
        '<!doctype html><html><body>',
        '<form method="post" action="build?delay=0sec">',
        '<div name="parameter"><input name="name" type="hidden" value="REGION">',
        '<select name="value">',
        '<option value="us-east-1" selected="selected">us-east-1</option>',
        '<option value="eu-west-1">eu-west-1</option>',
        '<option value="ap-south-1">ap-south-1</option>',
        '<option value="sa-east-1">sa-east-1</option>',
        '</select></div>',
        '<div name="parameter"><input name="name" type="hidden" value="DEPLOY_SECRET">',
        `<input type="password" name="value" value="${this.passwordDefaultValue}">`,
        '</div>',
        '</form></body></html>',
      ].join('');
      const bytes = Buffer.from(html, 'utf8');
      res.writeHead(200, {
        'Content-Length': String(bytes.length),
        'Content-Type': 'text/html; charset=utf-8',
      });
      res.end(bytes);
      return;
    }

    const isSmokeJobApi = method === 'GET' && relPath === '/job/smoke-tests/api/json';
    if (isSmokeJobApi) {
      const builds = this.#builds.get('smoke-tests') ?? [];
      sendJson(res, 200, {
        _class: 'hudson.model.FreeStyleProject',
        buildable: true,
        builds: builds.map((b) => ({
          building: b.building,
          duration: b.duration,
          number: b.number,
          result: b.result,
          timestamp: b.timestamp,
          url: `${this.baseUrl}/job/smoke-tests/${String(b.number)}/`,
        })),
        color: builds[0]?.building ? 'blue_anime' : 'blue',
        description: 'Smoke verification suite',
        displayName: 'Smoke Tests',
        fullName: 'smoke-tests',
        inQueue: false,
        name: 'smoke-tests',
        nextBuildNumber: (builds[0]?.number ?? 0) + 1,
        property: [],
      });
      return;
    }

    const isQueueItemApi = method === 'GET' && relPath.startsWith('/queue/item/') && relPath.endsWith('/api/json');
    if (isQueueItemApi) {
      const id = Number.parseInt(relPath.slice('/queue/item/'.length, -'/api/json'.length), 10);
      const item = this.#queue.get(id);
      if (item === undefined) {
        res.writeHead(404);
        res.end('Not found');
        return;
      }
      sendJson(res, 200, {
        cancelled: false,
        executable: { number: item.buildNumber },
        id,
        inQueueSince: Date.now(),
        task: { fullName: item.jobPath, name: item.jobPath.split('/').at(-1) },
        why: '',
      });
      return;
    }

    const parsed = parseJobRoute(relPath);
    if (parsed !== null) {
      const { jobPath, rest } = parsed;

      const isTriggerPost = method === 'POST' && (rest === '/build' || rest === '/buildWithParameters');
      if (isTriggerPost) {
        const params = Object.fromEntries(new URLSearchParams(bodyText).entries());
        this.triggers.push({ jobPath, parameters: params });
        const list = this.#builds.get(jobPath) ?? [];
        const nextNumber = (list[0]?.number ?? 0) + 1;
        list.unshift({
          building: true,
          duration: 1_200,
          logText: `Started ${jobPath} #${String(nextNumber)} (ENV=${params.ENV ?? 'default'})\n`,
          number: nextNumber,
          parameters: params,
          result: null,
          streamPollsLeft: 1,
          timestamp: Date.now(),
        });
        this.#builds.set(jobPath, list);
        const qid = this.#nextQueueId;

        this.#nextQueueId += 1;
        this.#queue.set(qid, { buildNumber: nextNumber, jobPath });
        res.writeHead(201, { Location: `${this.baseUrl}/queue/item/${String(qid)}/` });
        res.end();
        return;
      }

      const buildMatch = /^\/(\d+|lastBuild|lastFailedBuild)\/(.+)$/u.exec(rest);
      if (buildMatch !== null) {
        const [, selector = '', action = ''] = buildMatch;
        const list = this.#builds.get(jobPath) ?? [];
        const build = findBuild(list, selector);

        const isStopPost = method === 'POST' && (action === 'stop' || action === 'term' || action === 'kill');
        if (isStopPost) {
          const buildNumber = Number.parseInt(selector, 10);
          this.stops.push({ buildNumber, jobPath, mode: action });
          if (build !== undefined) {
            build.building = false;
            build.result = 'ABORTED';
            build.streamPollsLeft = 0;
          }
          res.writeHead(200);
          res.end();
          return;
        }

        if (build === undefined) {
          res.writeHead(404);
          res.end('Build not found');
          return;
        }

        const isBuildDetailGet = method === 'GET' && action === 'api/json';
        if (isBuildDetailGet) {
          sendJson(res, 200, {
            actions: [
              {
                _class: 'hudson.model.CauseAction',
                causes: [{ shortDescription: 'Started by user e2e-ci' }],
              },
              {
                _class: 'hudson.model.ParametersAction',
                parameters: Object.entries(build.parameters)
                  .filter(([name]) => name !== 'DEPLOY_SECRET')
                  .map(([name, value]) => ({ name, value })),
              },
            ],
            building: build.building,
            duration: build.duration,
            estimatedDuration: 20_000,
            fullDisplayName: `${jobPath} #${String(build.number)}`,
            number: build.number,
            result: build.result,
            timestamp: build.timestamp,
            url: `${this.baseUrl}/job/${jobPath.replaceAll('/', '/job/')}/${String(build.number)}/`,
          });
          return;
        }

        const isProgressiveLogGet = method === 'GET' && action === 'logText/progressiveText';
        if (isProgressiveLogGet) {
          const start = Number.parseInt(rawUrl.searchParams.get('start') ?? '0', 10);
          let hasMore = false;
          if (build.streamPollsLeft > 0) {
            build.streamPollsLeft -= 1;
            if (build.streamPollsLeft === 0) {
              build.logText += 'Finished: SUCCESS\n';
              build.building = false;
              build.result = 'SUCCESS';
            }
            hasMore = true;
          }
          const bytes = Buffer.from(build.logText, 'utf8');
          const slice = start >= bytes.length ? '' : bytes.subarray(start).toString('utf8');
          const headers: Record<string, string> = {
            'Content-Type': 'text/plain; charset=utf-8',
            'X-Text-Size': String(bytes.length),
          };
          if (hasMore) {
            headers['X-More-Data'] = 'true';
          }
          res.writeHead(200, headers);
          res.end(slice);
          return;
        }
      }
    }

    res.writeHead(404);
    res.end(`Unhandled ${method} ${relPath}`);
  }
}

function findBuild(list: readonly FakeBuild[], selector: string): FakeBuild | undefined {
  if (selector === 'lastBuild') {
    return list[0];
  }

  if (selector === 'lastFailedBuild') {
    return list.find((item) => item.result === 'FAILURE');
  }

  return list.find((item) => String(item.number) === selector);
}

function sendJson(res: ServerResponse, status: number, payload: unknown): void {
  const bytes = Buffer.from(JSON.stringify(payload), 'utf8');
  res.writeHead(status, {
    'Content-Length': String(bytes.length),
    'Content-Type': 'application/json',
  });
  res.end(bytes);
}

function readBody(req: IncomingMessage): Promise<string> {
  return new Promise((resolve, reject) => {
    const chunks: Buffer[] = [];
    req.on('data', (chunk: Buffer) => {
      chunks.push(chunk);
    });
    req.on('end', () => {
      resolve(Buffer.concat(chunks).toString('utf8'));
    });
    req.on('error', reject);
  });
}

function parseJobRoute(relPath: string): ParsedJobRoute | null {
  const segments = relPath.replace(/^\/+/u, '').split('/');
  const jobSegments: string[] = [];
  let idx = 0;

  while (idx + 1 < segments.length) {
    if (segments[idx] !== 'job') {
      break;
    }

    jobSegments.push(decodeURIComponent(segments[idx + 1] ?? ''));
    idx += 2;
  }

  if (jobSegments.length === 0) {
    return null;
  }

  const remaining = segments.slice(idx);
  const rest = remaining.length === 0 ? '' : `/${remaining.join('/')}`;
  return { jobPath: jobSegments.join('/'), rest };
}
