import type { Unsubscribe } from '../client';
import { type DesktopAppBridge, type DesktopStatus, isOpenElsewhere } from '../desktopApp';
import { apiError, DaemonError, toApiError } from '../errors';
import type { ApiError, DesktopApp, InstanceId, InstanceStatus } from '../types';
import { disksOf } from './disks';
import { ids } from './fixtures';
import type { MockRuntime } from './runtime';

/**
 * `?desktopApp=` in the preview: `fail` makes each account's first installation stop partway,
 * `unsupported` stands for a computer that can't show Claude Desktop.
 */
export type DesktopAppMode = 'normal' | 'fail' | 'unsupported';

export function desktopAppModeFromUrl(): DesktopAppMode {
  if (typeof window === 'undefined') return 'normal';
  const value = new URLSearchParams(window.location.search).get('desktopApp');
  return value === 'fail' || value === 'unsupported' ? value : 'normal';
}

/** About the size of the `claude-desktop` package and what it pulls in. */
const INSTALL_BYTES = 183_900_000;
const CHUNK_BYTES = 6_000_000;
/** apt names the download's size only after it has resolved the packages. */
const TICKS_WITHOUT_TOTAL = 2;
const FAIL_AT = 0.42;

interface Timing {
  latency: number;
  tick: number;
  opening: number;
  /** Claude Desktop saving and quitting before Linux ends the session. */
  closing: number;
}

const LIVE: Timing = { latency: 120, tick: 280, opening: 1100, closing: 2200 };
const QUIET: Timing = { latency: 0, tick: 5, opening: 10, closing: 0 };

interface Run {
  cancelled: boolean;
}

/**
 * Stands in for the shell's Claude Desktop sessions: starts the account when needed, installs
 * Claude Desktop the first time with growing byte counts, then opens it. Work has it installed.
 * An account's Google Chrome opens at once, as its own app.
 */
export class MockDesktopApp implements DesktopAppBridge {
  readonly isSupported: boolean;
  private readonly current = new Map<InstanceId, DesktopStatus>();
  /** Accounts whose Google Chrome is up. */
  private readonly chrome = new Set<InstanceId>();
  private readonly runs = new Map<InstanceId, { run: Run; done: Promise<void> }>();
  private readonly listeners = new Set<(status: DesktopStatus) => void>();
  private readonly installed = new Set<InstanceId>([ids.work]);
  private readonly failures = new Map<InstanceId, ApiError>();
  private readonly failedOnce = new Set<InstanceId>();
  private readonly timing: Timing;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly startAccount: (instance: InstanceId) => Promise<InstanceStatus>,
    private readonly mode: DesktopAppMode = 'normal',
  ) {
    this.isSupported = mode !== 'unsupported';
    this.timing = runtime.options.live ? LIVE : QUIET;
    runtime.subscribe((event) => {
      // As the shell does: Chrome the person asked for opens; what only Linux asked for waits.
      if (event.event === 'desktop.wanted') {
        const { instance, app, fromGuest } = event.data;
        if (app === 'chrome' && !fromGuest) this.open(instance, app).catch(() => {});
        return;
      }
      if (event.event !== 'instance.status') return;
      this.followAccount(event.data.instance, event.data.status);
    });
  }

  async open(instance: InstanceId, app: DesktopApp = 'claude'): Promise<void> {
    if (this.timing.latency > 0) await this.runtime.sleep(this.timing.latency);
    if (!this.isSupported) {
      throw new DaemonError(apiError('invalid_request', 'Claude Desktop is not available here'));
    }
    const entry = this.runtime.findInstance(instance);
    const id = entry.instance.id;
    if (entry.status.state.kind === 'deleting' || entry.status.state.kind === 'stopping') {
      throw new DaemonError(
        apiError('busy', 'the account is busy', { account: entry.instance.name }),
      );
    }
    disksOf(this.runtime).refuseUse(entry);
    if (app === 'chrome') {
      this.chrome.add(id);
      this.runtime.chromeChanged(id, true);
      this.send({ instance: id, app, phase: 'running' });
      return;
    }
    const existing = this.runs.get(id);
    if (existing) return existing.done;
    if (this.current.get(id)?.phase === 'running') return;
    const run: Run = { cancelled: false };
    const done = this.run(id, run)
      .catch((error: unknown) => {
        const failure = toApiError(error);
        if (!run.cancelled) this.publish({ instance: id, phase: 'failed', error: failure });
        throw new DaemonError(failure);
      })
      .finally(() => this.runs.delete(id));
    this.runs.set(id, { run, done });
    return done;
  }

  /** Quits the account's app, as `desktop_close` does once it has ended. */
  async close(instance: InstanceId, app: DesktopApp = 'claude'): Promise<void> {
    if (app === 'chrome') {
      this.closeChrome(instance);
      return;
    }
    if (!this.current.has(instance)) return;
    this.cancel(instance);
    if (this.timing.closing > 0) await this.runtime.sleep(this.timing.closing);
    this.closeWindows(instance);
  }

  /** Nothing else shows the preview's apps: taking one over only opens it here. */
  takeOver(instance: InstanceId, app: DesktopApp = 'claude'): Promise<void> {
    return this.open(instance, app);
  }

  /** As the shell does, a refusal kept for Claude Desktop goes, and it says the app is closed. */
  async dismiss(instance: InstanceId, app: DesktopApp = 'claude'): Promise<void> {
    const status = this.current.get(instance);
    if (app !== 'claude' || status?.phase !== 'failed' || !isOpenElsewhere(status.error)) return;
    this.publish({ instance, phase: 'closed' });
  }

  /** Whether the account's Claude Desktop is up, as the daemon sees it. */
  isUp(instance: InstanceId): boolean {
    return this.current.get(instance)?.phase === 'running';
  }

  async statuses(): Promise<DesktopStatus[]> {
    const chrome = [...this.chrome].map(
      (instance): DesktopStatus => ({ instance, app: 'chrome', phase: 'running' }),
    );
    return structuredClone([...this.current.values(), ...chrome]);
  }

  onStatus(listener: (status: DesktopStatus) => void): Unsubscribe {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** The next installation for the account stops partway with `error`. */
  failNextInstall(instance: InstanceId, error: ApiError): void {
    this.failures.set(instance, error);
  }

  /** The person closed every window of the account's Claude Desktop. */
  closeWindows(instance: InstanceId): void {
    this.cancel(instance);
    this.publish({ instance, phase: 'closed' });
  }

  /** A status for an account the window doesn't know, as a stale event would be. */
  publishForeign(status: DesktopStatus): void {
    if (status.app === 'chrome') this.send(status);
    else this.publish(status);
  }

  private closeChrome(instance: InstanceId): void {
    if (!this.chrome.delete(instance)) return;
    this.runtime.chromeChanged(instance, false);
    this.send({ instance, app: 'chrome', phase: 'closed' });
  }

  private async run(instance: InstanceId, run: Run): Promise<void> {
    const entry = this.runtime.findInstance(instance);
    if (entry.status.state.kind !== 'running') {
      const state = entry.status.state;
      this.publish({
        instance,
        phase: 'starting',
        ...(state.kind === 'starting' ? { bootPhase: state.phase } : {}),
      });
      const status = await this.startAccount(instance);
      if (run.cancelled) return;
      if (status.state.kind === 'failed') throw new DaemonError(status.state.error);
      if (status.state.kind !== 'running') {
        this.publish({ instance, phase: 'closed' });
        return;
      }
    }
    if (!this.installed.has(instance)) {
      await this.install(instance, run);
      if (run.cancelled) return;
    }
    this.publish({ instance, phase: 'opening' });
    await this.runtime.sleep(this.timing.opening);
    if (run.cancelled) return;
    this.publish({ instance, phase: 'running' });
  }

  private async install(instance: InstanceId, run: Run): Promise<void> {
    const failure = this.plannedFailure(instance);
    let received = 0;
    this.publish({ instance, phase: 'installing', received });
    for (let tick = 1; received < INSTALL_BYTES; tick += 1) {
      await this.runtime.sleep(this.timing.tick);
      if (run.cancelled) return;
      received = Math.min(INSTALL_BYTES, received + CHUNK_BYTES * (1 + Math.random() * 1.4));
      if (failure && received > INSTALL_BYTES * FAIL_AT) throw new DaemonError(failure);
      this.publish({
        instance,
        phase: 'installing',
        received: Math.round(received),
        ...(tick > TICKS_WITHOUT_TOTAL ? { total: INSTALL_BYTES } : {}),
      });
    }
    this.installed.add(instance);
  }

  private plannedFailure(instance: InstanceId): ApiError | null {
    const planned = this.failures.get(instance);
    if (planned) {
      this.failures.delete(instance);
      return planned;
    }
    if (this.mode !== 'fail' || this.failedOnce.has(instance)) return null;
    this.failedOnce.add(instance);
    return apiError('internal', 'apt-get install claude-desktop exited with status 100');
  }

  /** Stopping or deleting the account ends its Claude Desktop, as the shell's session would. */
  private followAccount(instance: InstanceId, status: InstanceStatus): void {
    const { kind: state } = status.state;
    // `moving` comes after a rest or a failure: nothing of the account runs then either.
    const isDown = ['stopping', 'stopped', 'moving', 'deleting'].includes(state);
    if (isDown) this.closeChrome(instance);
    const current = this.current.get(instance);
    if (!current || current.phase === 'failed') return;
    const kind = status.state.kind;
    if (kind === 'starting' && current.phase === 'starting') {
      this.publish({ instance, phase: 'starting', bootPhase: status.state.phase });
    } else if (isDown) {
      this.closeWindows(instance);
    }
  }

  private cancel(instance: InstanceId): void {
    const existing = this.runs.get(instance);
    if (existing) existing.run.cancelled = true;
  }

  private publish(status: DesktopStatus): void {
    if (status.phase === 'closed') this.current.delete(status.instance);
    else this.current.set(status.instance, status);
    this.send(status);
  }

  private send(status: DesktopStatus): void {
    const message = structuredClone(status);
    queueMicrotask(() => {
      for (const listener of this.listeners) listener(structuredClone(message));
    });
  }
}
