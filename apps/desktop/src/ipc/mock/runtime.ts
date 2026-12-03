import { isMac, isWindows } from '@/lib/platform';
import type { ConnectionState } from '../client';
import { apiError, DaemonError } from '../errors';
import type {
  BrowserStatus,
  DaemonEvent,
  ErrorCode,
  InstanceStatus,
  InstanceView,
  Snapshot,
  SystemStatus,
} from '../types';
import type { MockInstance, MockState } from './fixtures';
import type { MockPhoneChat } from './phoneChats';

export interface RuntimeOptions {
  /** Background activity: boots advancing, sessions opening, health checks. */
  live: boolean;
  /** Simulated round trip for calls, in milliseconds. */
  latency: number;
  /** Enables simulated browser success for interface tests, never the native runtime. */
  browserTestMode?: boolean;
  /**
   * The sample accounts' past conversations in `conversations.index`; by default only with
   * background activity, so a test starts from tabs alone unless it asks for them.
   */
  sampleConversations?: boolean;
  /** A conversation a phone started, run by the background service with no tab (`phoneChats.ts`). */
  phoneChat?: MockPhoneChat;
}

/** Shared plumbing for the mock: state, events, timers, and lookups. */
export class MockRuntime {
  readonly state: MockState;
  readonly options: RuntimeOptions;
  readonly browsers = new Map<string, BrowserStatus>();
  private readonly listeners = new Set<(event: DaemonEvent) => void>();
  private readonly connectionListeners = new Set<(state: ConnectionState) => void>();
  private readonly timers = new Set<ReturnType<typeof setTimeout>>();
  private connection: ConnectionState = 'connecting';

  constructor(state: MockState, options: RuntimeOptions) {
    this.state = state;
    this.options = options;
  }

  now(): number {
    return Date.now();
  }

  timestamp(): string {
    return new Date().toISOString();
  }

  /** Runs `task` later; the returned function cancels it. */
  schedule(milliseconds: number, task: () => void): () => void {
    const timer = setTimeout(() => {
      this.timers.delete(timer);
      task();
    }, milliseconds);
    this.timers.add(timer);
    return () => {
      clearTimeout(timer);
      this.timers.delete(timer);
    };
  }

  sleep(milliseconds: number): Promise<void> {
    return new Promise((resolve) => this.schedule(milliseconds, resolve));
  }

  dispose(): void {
    for (const timer of this.timers) clearTimeout(timer);
    this.timers.clear();
    this.listeners.clear();
    this.connectionListeners.clear();
  }

  // ── Connection and events ──

  connectionState(): ConnectionState {
    return this.connection;
  }

  setConnection(state: ConnectionState): void {
    if (this.connection === state) return;
    this.connection = state;
    for (const listener of this.connectionListeners) listener(state);
    if (state === 'connected') this.sendSnapshot();
  }

  onConnectionChange(listener: (state: ConnectionState) => void): () => void {
    this.connectionListeners.add(listener);
    return () => this.connectionListeners.delete(listener);
  }

  subscribe(listener: (event: DaemonEvent) => void): () => void {
    this.listeners.add(listener);
    if (this.connection === 'connected') {
      const snapshot = this.snapshot();
      queueMicrotask(() => listener({ event: 'snapshot', data: snapshot }));
    }
    return () => this.listeners.delete(listener);
  }

  /** Delivers an event the way the wire would: after the current task, in order. */
  emit(event: DaemonEvent): void {
    if (this.connection !== 'connected') return;
    queueMicrotask(() => {
      for (const listener of this.listeners) listener(event);
    });
  }

  sendSnapshot(): void {
    this.emit({ event: 'snapshot', data: this.snapshot() });
  }

  fail(code: ErrorCode, message: string, params?: Record<string, string>): never {
    throw new DaemonError(apiError(code, message, params));
  }

  // ── Views ──

  view(entry: MockInstance): InstanceView {
    // Like the daemon, the two flags go out only when true.
    return structuredClone({
      instance: entry.instance,
      status: entry.status,
      ...(entry.proxyHidden ? { proxyHidden: true } : {}),
      ...(entry.managed ? { managed: true } : {}),
    });
  }

  sortedInstances(): MockInstance[] {
    return [...this.state.instances].sort(
      (a, b) => a.instance.sortOrder - b.instance.sortOrder || a.instance.slot - b.instance.slot,
    );
  }

  systemStatus(): SystemStatus {
    const running = this.state.instances.filter((entry) =>
      ['starting', 'running', 'stopping'].includes(entry.status.state.kind),
    ).length;
    return {
      daemonVersion: '0.1.0',
      protocol: 4,
      pid: 4242,
      profile: 'dev',
      runtime: 'fake',
      startedAt: this.state.startedAt,
      recoveredFromCrash: false,
      instances: this.state.instances.length,
      running,
      sessions: this.state.sessions.length,
      dataDir: '/Users/me/Library/Application Support/dev.zoe.claude-manager.dev',
      logDir: '/Users/me/Library/Logs/dev.zoe.claude-manager.dev',
    };
  }

  snapshot(): Snapshot {
    return structuredClone({
      system: this.systemStatus(),
      instances: this.sortedInstances().map((entry) => this.view(entry)),
      proxies: this.state.proxies.map((entry) => entry.proxy),
      folders: this.state.folders,
      preferences: this.state.preferences,
      components: this.state.components,
      logins: this.state.logins,
      authorizations: this.state.authorizations,
      desktopWanted: [],
      browsers: this.sortedInstances().map((entry) => this.browserStatus(entry.instance.id)),
    });
  }

  // ── Lookups ──

  /** Resolves a reference the way the daemon does: UUID, slot, `claudeN`, then name. */
  findInstance(reference: string): MockInstance {
    const text = reference.trim();
    const byId = this.state.instances.find((entry) => entry.instance.id === text);
    if (byId) return byId;
    const slotText = /^[0-9]+$/.test(text) ? text : /^claude([0-9]+)$/i.exec(text)?.[1];
    if (slotText !== undefined) {
      const slot = Number(slotText);
      const bySlot = this.state.instances.find((entry) => entry.instance.slot === slot);
      if (bySlot) return bySlot;
    } else {
      const lower = text.toLowerCase();
      const byName = this.state.instances.find(
        (entry) => entry.instance.name.toLowerCase() === lower,
      );
      if (byName) return byName;
    }
    return this.fail('not_found', `account ${text} was not found`, {
      what: 'account',
      reference: text,
    });
  }

  /** A proxy from the list: what a person may pick, edit or delete. */
  findProxy(id: string) {
    const entry = this.state.proxies.find((candidate) => candidate.proxy.id === id);
    return entry ?? this.fail('not_found', `proxy ${id} was not found`, { reference: id });
  }

  /** Any proxy an account can go through, the company's hidden ones included: to test or use. */
  findUsableProxy(id: string) {
    const hidden = this.state.hiddenProxies.find((candidate) => candidate.proxy.id === id);
    return hidden ?? this.findProxy(id);
  }

  findFolder(id: string) {
    const folder = this.state.folders.find((candidate) => candidate.id === id);
    return folder ?? this.fail('not_found', `folder ${id} was not found`, { reference: id });
  }

  /**
   * Whether web pages open in the Google Chrome inside the account's Linux: everywhere but on
   * Windows. `browserTestMode` plays the old browser of this computer instead, as the daemon's
   * `legacy_host_browser` option does.
   */
  usesGuestBrowser(): boolean {
    return !isWindows() && !this.options.browserTestMode;
  }

  /**
   * The sign-in page handed on for `manual`, the one that shows a code. On a Mac the account's
   * Chrome reaches Claude Code's own listener, so the page returns there instead.
   */
  signInPage(manual: string): string {
    if (!this.usesGuestBrowser() || !isMac()) return manual;
    return manual.replace(
      encodeURIComponent('https://platform.claude.com/oauth/code/callback'),
      encodeURIComponent('http://localhost:54545/callback'),
    );
  }

  // ── Mutations that always emit ──

  browserStatus(instance: string): BrowserStatus {
    return structuredClone(
      this.browsers.get(instance) ?? {
        instance,
        state: 'stopped',
        unavailable: null,
        error: null,
        fingerprintVersion: 1,
      },
    );
  }

  setBrowser(status: BrowserStatus): BrowserStatus {
    this.browsers.set(status.instance, structuredClone(status));
    this.emit({ event: 'browser.status', data: structuredClone(status) });
    return structuredClone(status);
  }

  stopBrowser(instance: string): BrowserStatus {
    return this.setBrowser({
      ...this.browserStatus(instance),
      state: 'stopped',
      unavailable: null,
      error: null,
    });
  }

  setStatus(entry: MockInstance, patch: Partial<InstanceStatus>): void {
    const stateChanged = patch.state !== undefined && patch.state.kind !== entry.status.state.kind;
    entry.status = {
      ...entry.status,
      ...patch,
      since: patch.since ?? (stateChanged ? this.timestamp() : entry.status.since),
    };
    this.emit({
      event: 'instance.status',
      data: { instance: entry.instance.id, status: structuredClone(entry.status) },
    });
  }

  instanceChanged(entry: MockInstance): void {
    entry.instance.updatedAt = this.timestamp();
    this.emit({ event: 'instance.changed', data: this.view(entry) });
  }

  sessionCount(instanceId: string): number {
    return this.state.sessions.filter((session) => session.instance === instanceId).length;
  }
}
