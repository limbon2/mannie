// Progressive console log stream controller for one Jenkins build
// (plugins/jenkins/docs/README.md; ADR-0084).
import { batchChannel, call, type ChannelMessage, type SubscriptionId, unsubscribe } from '@mannie/plugin-sdk/ipc';

import { type BuildLogUpdate, type BuildStatus, channels } from '../generated/bindings.js';
import type { JenkinsFailure } from '../types/jenkins.js';

/** Live progressive console log state for a single Jenkins build. */
export class BuildLogSession {
  building = $state(true);
  complete = $state(false);
  durationMs = $state(0);
  failure: JenkinsFailure | null = $state(null);
  status: BuildStatus = $state('running');
  streamState: 'complete' | 'error' | 'idle' | 'streaming' = $state('idle');
  text = $state('');
  truncated = $state(false);
  #generation = 0;
  #subscription: SubscriptionId | null = null;

  /** Starts following progressive console output for a specific build. */
  start(serverId: string, jobPath: string, buildNumber: number): void {
    this.stop();
    this.text = '';
    this.failure = null;
    this.complete = false;
    this.truncated = false;
    this.building = true;
    this.streamState = 'streaming';
    void this.#subscribe(serverId, jobPath, buildNumber);
  }

  /** Stops the active console log subscription cleanly. */
  stop(): void {
    this.#generation += 1;
    const previous = this.#subscription;

    this.#subscription = null;
    if (previous !== null) {
      void unsubscribe(previous);
    }
  }

  #apply(message: ChannelMessage<BuildLogUpdate>): void {
    switch (message.kind) {
      case 'ended': {
        if (this.streamState === 'streaming') {
          this.streamState = 'complete';
          this.complete = true;
        }
        return;
      }
      case 'item': {
        this.#applyItem(message.item);
      }
    }
  }

  #applyItem(item: BuildLogUpdate): void {
    switch (item.kind) {
      case 'chunk': {
        if (item.text !== '') {
          this.text += item.text;
        }
        if (item.truncated) {
          this.truncated = true;
        }
        return;
      }
      case 'complete': {
        this.status = item.status;
        this.durationMs = item.durationMs;
        this.building = false;
        this.complete = true;
        this.streamState = 'complete';
        return;
      }
      case 'error': {
        this.failure = {
          error: { ...item.error, description: '', origin: 'plugin' },
          kind: 'core',
        };
        this.streamState = 'error';
        return;
      }
      case 'status': {
        this.status = item.status;
        this.building = item.building;
        this.durationMs = item.durationMs;
      }
    }
  }

  async #subscribe(serverId: string, jobPath: string, buildNumber: number): Promise<void> {
    const generation = this.#generation;
    const channel = batchChannel<ChannelMessage<BuildLogUpdate>>(
      (items) => {
        if (generation !== this.#generation) {
          return;
        }
        for (const item of items) {
          this.#apply(item);
        }
      },
      () => {
        const isCurrent = generation === this.#generation;
        if (isCurrent && !this.complete) {
          this.start(serverId, jobPath, buildNumber);
        }
      },
    );

    const outcome = await call(() =>
      channels.followBuildLog(
        {
          buildNumber,
          jobPath,
          serverId,
        },
        channel,
      ),
    );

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
    this.streamState = 'error';
  }
}
