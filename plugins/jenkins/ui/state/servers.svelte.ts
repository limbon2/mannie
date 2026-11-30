// Live list of registered Jenkins servers and per-folder job tree cache
// (plugins/jenkins/docs/README.md; ADR-0084). Follows `follow_servers` only
// while the plugin is turned on (ADR-0034, decision 8).
import type { PluginContext } from '@mannie/plugin-sdk';
import { batchChannel, call, type ChannelMessage, type SubscriptionId, unsubscribe } from '@mannie/plugin-sdk/ipc';
import { SvelteMap, SvelteSet } from 'svelte/reactivity';

import { channels, commands, type ServerListUpdate, type ServerView } from '../generated/bindings.js';
import type { FolderTreeEntry, JenkinsFailure } from '../types/jenkins.js';

function normalizeFolderPath(folderPath: string | null): string | null {
  if (folderPath === null) {
    return null;
  }

  if (folderPath === '') {
    return null;
  }

  return folderPath;
}

function treeKey(serverId: string, folderPath: string | null): string {
  const normalized = normalizeFolderPath(folderPath);
  return normalized === null ? `${serverId}::/` : `${serverId}::${normalized}`;
}

/** Shared live Jenkins server list and lazy folder/job cache for this window. */
export class JenkinsServerList {
  /** Cached folder/root job lists keyed by `serverId::folderPath`. */
  readonly folders = new SvelteMap<string, FolderTreeEntry>();
  /** Expanded tree nodes (server IDs and `serverId::folderPath` keys). */
  readonly expanded = new SvelteSet<string>();
  /** Why the server list could not be read, if it could not. */
  failure: JenkinsFailure | null = $state(null);
  /** Registered Jenkins servers in display order. */
  servers: ServerView[] = $state([]);
  status: 'error' | 'loading' | 'ready' = $state('loading');
  #following = false;
  #generation = 0;
  #received = 0;
  #subscription: SubscriptionId | null = null;

  /** Looks up a server by ID, if present. */
  find(id: string): ServerView | undefined {
    return this.servers.find((server) => server.id === id);
  }

  /** Returns the first registered server, if any. */
  firstServer(): ServerView | undefined {
    return this.servers[0];
  }

  /** Subscribes while the plugin is on; subsequent calls are no-ops. */
  follow(plugin: Pick<PluginContext, 'whileOn'>): void {
    if (this.#following) {
      return;
    }
    this.#following = true;
    plugin.whileOn(
      () => void this.#subscribe(),
      () => {
        this.#end();
      },
    );
  }

  /** Removes a deleted server optimistically and clears its cached folders. */
  forget(id: string): void {
    this.servers = this.servers.filter((server) => server.id !== id);
    this.clearServerFolders(id);
  }

  /** Clears cached job listings for one server (for example after refresh or endpoint edit). */
  clearServerFolders(serverId: string): void {
    const prefix = `${serverId}::`;
    for (const key of [...this.folders.keys()]) {
      if (key.startsWith(prefix)) {
        this.folders.delete(key);
      }
    }
  }

  /** Clears all cached job listings across all servers and reloads expanded nodes. */
  refreshAll(): void {
    this.folders.clear();
    for (const server of this.servers) {
      if (this.expanded.has(server.id)) {
        void this.loadFolder(server.id, null, true);
      }
    }
  }

  /** Returns the cached entry for a server root or folder, if loaded. */
  folderEntry(serverId: string, folderPath: string | null): FolderTreeEntry | undefined {
    return this.folders.get(treeKey(serverId, folderPath));
  }

  /** Loads jobs at a server root (`folderPath = null`) or inside a folder. */
  async loadFolder(serverId: string, folderPath: string | null, force = false): Promise<void> {
    const key = treeKey(serverId, folderPath);
    const current = this.folders.get(key);
    const alreadyLoaded = current !== undefined && (current.status === 'loading' || current.status === 'ready');
    if (!force && alreadyLoaded) {
      return;
    }

    this.folders.set(key, {
      failure: null,
      jobs: current?.jobs ?? [],
      status: 'loading',
    });

    const outcome = await call(() =>
      commands.listJobs({
        folderPath: normalizeFolderPath(folderPath),
        serverId,
      }),
    );

    if (outcome.ok) {
      this.folders.set(key, {
        failure: null,
        jobs: outcome.data,
        status: 'ready',
      });
      return;
    }

    this.folders.set(key, {
      failure: outcome.failure,
      jobs: [],
      status: 'error',
    });
  }

  /** Toggles expansion of a server root in the sidebar and lazily loads its jobs. */
  toggleServer(serverId: string): void {
    if (this.expanded.has(serverId)) {
      this.expanded.delete(serverId);
      return;
    }
    this.expanded.add(serverId);
    void this.loadFolder(serverId, null);
  }

  /** Toggles expansion of a folder/multibranch node in the sidebar and lazily loads its children. */
  toggleFolder(serverId: string, folderPath: string): void {
    const key = treeKey(serverId, folderPath);
    if (this.expanded.has(key)) {
      this.expanded.delete(key);
      return;
    }
    this.expanded.add(key);
    void this.loadFolder(serverId, folderPath);
  }

  /** Whether a folder node is currently expanded. */
  isFolderExpanded(serverId: string, folderPath: string): boolean {
    return this.expanded.has(treeKey(serverId, folderPath));
  }

  /** Number of channel snapshots applied so far. */
  get received(): number {
    return this.#received;
  }

  /** Retries subscribing after an error. */
  retry(): void {
    void this.#subscribe();
  }

  /** Applies a command result optimistically if no newer channel update arrived since `received`. */
  upsert(server: ServerView, received: number): void {
    if (received !== this.#received) {
      return;
    }
    const index = this.servers.findIndex((known) => known.id === server.id);

    this.servers = index === -1 ? [...this.servers, server] : this.servers.with(index, server);
  }

  #apply(message: ChannelMessage<ServerListUpdate>): void {
    switch (message.kind) {
      case 'ended': {
        if (message.reason === 'lagged') {
          void this.#subscribe();
        }
        return;
      }
      case 'item': {
        this.#received += 1;
        this.servers = message.item.servers;
        this.status = 'ready';
        this.failure = null;
      }
    }
  }

  #end(): void {
    this.#generation += 1;
    const previous = this.#subscription;

    this.#subscription = null;
    if (previous !== null) {
      void unsubscribe(previous);
    }
    this.servers = [];
    this.folders.clear();
    this.expanded.clear();
    this.failure = null;
    this.status = 'loading';
  }

  async #subscribe(): Promise<void> {
    this.#generation += 1;
    const generation = this.#generation;
    const previous = this.#subscription;

    this.#subscription = null;
    if (previous !== null) {
      void unsubscribe(previous);
    }
    if (this.servers.length === 0) {
      this.status = 'loading';
    }
    const channel = batchChannel<ChannelMessage<ServerListUpdate>>(
      (items) => {
        if (generation !== this.#generation) {
          return;
        }
        for (const item of items) {
          this.#apply(item);
        }
      },
      () => {
        if (generation === this.#generation) {
          void this.#subscribe();
        }
      },
    );
    const outcome = await call(() => channels.followServers(channel));
    if (generation !== this.#generation) {
      if (outcome.ok) {
        void unsubscribe(outcome.data);
      }
      return;
    }
    if (outcome.ok) {
      this.#subscription = outcome.data;
      return;
    }
    this.failure = outcome.failure;
    this.status = 'error';
  }
}

/** Shared live Jenkins server list for this window. */
export const serverList = new JenkinsServerList();
