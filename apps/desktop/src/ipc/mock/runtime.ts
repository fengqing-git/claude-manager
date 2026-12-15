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
import type { MockPluginChat } from './pluginChats';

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
  /** A conversation a plugin opened, run likewise (`pluginChats.ts`). */
  pluginChat?: MockPluginChat;
  /** The signed-in person's team browser is on from the start (`?guestBrowser` in the preview). */
  guestBrowser?: boolean;
}

/** Development only: `?guestBrowser` opens the browser preview with the team browser on. */
export function guestBrowserFromUrl(): boolean {
  if (!import.meta.env.DEV || typeof window === 'undefined') return false;
  return new URLSearchParams(window.location.search).has('guestBrowser');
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
  /** The team browser switch staff keep on the server for whoever is signed in. */
  private teamBrowser: boolean;
  /** Accounts whose Google Chrome the shell has open (`MockDesktopApp`). */
  private readonly chromeOpen = new Set<string>();
  /** Accounts whose Linux asked for a page while their Chrome was closed. */
  private readonly chromeOffers = new Set<string>();

  constructor(state: MockState, options: RuntimeOptions) {
    this.state = state;
    this.options = options;
    this.teamBrowser = options.guestBrowser ?? false;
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
      desktopWanted: [...this.chromeOffers].map((instance) => ({
        instance,
        app: 'chrome' as const,
        fromGuest: true,
      })),
      browsers: this.sortedInstances().map((entry) => this.browserStatus(entry.instance.id)),
      guestBrowser: this.isGuestBrowserActive(),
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
   * Whether web pages open in the Google Chrome inside the account's Linux: while the team
   * browser is on, everywhere but on Windows. `browserTestMode` keeps the browser of this
   * computer, as the daemon's `GuestBrowserChoice::Never` does.
   */
  isGuestBrowserActive(): boolean {
    return this.teamBrowser && !isWindows() && !this.options.browserTestMode;
  }

  /**
   * Staff turn the team browser on or off. Clients hear when the accounts' browser changes, and
   * turning to Google Chrome closes the browsers of this computer, as the daemon does.
   */
  setTeamBrowser(isOn: boolean): void {
    const before = this.isGuestBrowserActive();
    this.teamBrowser = isOn;
    const isActive = this.isGuestBrowserActive();
    if (isActive === before) return;
    this.emit({ event: 'browser.guest', data: { isActive } });
    if (!isActive) {
      // Nothing waits for Chrome any more.
      this.chromeOffers.clear();
      return;
    }
    for (const [instance, status] of this.browsers) {
      if (status.state !== 'stopped') this.stopBrowser(instance);
    }
  }

  /**
   * A program in the account's Linux asks for a page. Chrome that is open shows it; otherwise it
   * waits, and the app is told without opening anything (`desktop.wanted` with `fromGuest`).
   */
  pageFromLinux(instance: string): void {
    if (!this.isGuestBrowserActive() || this.chromeOpen.has(instance)) return;
    this.chromeOffers.add(instance);
    this.emit({ event: 'desktop.wanted', data: { instance, app: 'chrome', fromGuest: true } });
  }

  /** The person asked for the account's Chrome (`browser.open`): the shell opens it. */
  showChrome(instance: string): void {
    this.chromeOffers.delete(instance);
    this.emit({ event: 'desktop.wanted', data: { instance, app: 'chrome' } });
  }

  /** The shell opened or closed the account's Chrome; open, it takes what waited. */
  chromeChanged(instance: string, isOpen: boolean): void {
    if (isOpen) {
      this.chromeOpen.add(instance);
      this.chromeOffers.delete(instance);
    } else {
      this.chromeOpen.delete(instance);
    }
  }

  /**
   * The sign-in page handed on for `manual`, the one that shows a code. On a Mac the account's
   * Chrome reaches Claude Code's own listener, so the page returns there instead.
   */
  signInPage(manual: string): string {
    if (!this.isGuestBrowserActive() || !isMac()) return manual;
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
