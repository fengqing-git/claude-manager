import { apiError } from '../errors';
import { COLORS, type DeliveryUpdate } from '../types';
import { type MockInstance, type MockProxy, mockHardware } from './fixtures';
import type { MockRuntime } from './runtime';

/**
 * Account copies the company delivers, as the daemon reports them: a download in steps, an
 * import, then a new account whose proxy joins the list like any the person added. Without
 * background activity (tests), every step follows at once.
 */
export class MockDeliveries {
  private count = 0;

  constructor(private readonly runtime: MockRuntime) {}

  /** A download reports as the daemon does, at most four times a second. */
  private get tick(): number {
    return this.runtime.options.live ? 250 : 0;
  }

  private get importTime(): number {
    return this.runtime.options.live ? 1800 : 0;
  }

  /** A copy downloads, imports and becomes an account (`Acme Support`, then `Acme Support 2`). */
  deliver(): void {
    this.count += 1;
    const name = this.count === 1 ? 'Acme Support' : `Acme Support ${this.count}`;
    const base = { id: crypto.randomUUID(), fileName: `${name} 2026-11-16.cmaccount` };
    this.download(base, () => {
      this.emit({ ...base, state: 'importing' });
      this.runtime.schedule(this.importTime, () => {
        const entry = this.importAccount(name);
        this.emit({
          ...base,
          state: 'imported',
          instance: entry.instance.id,
          accountName: entry.instance.name,
        });
      });
    });
  }

  /** A copy downloads, then can't be imported: the disk has no room for another account. */
  failNoDisk(): void {
    const base = { id: crypto.randomUUID(), fileName: 'Acme Research 2026-11-16.cmaccount' };
    this.download(base, () => {
      this.emit({ ...base, state: 'importing' });
      this.runtime.schedule(this.importTime / 2, () =>
        this.emit({
          ...base,
          state: 'failed',
          error: apiError('not_enough_disk', 'not enough disk space to import the account'),
        }),
      );
    });
  }

  private download(base: Pick<DeliveryUpdate, 'id' | 'fileName'>, then: () => void): void {
    let percent = 0;
    const step = () => {
      this.emit({ ...base, state: 'downloading', percent });
      if (percent >= 100) {
        then();
        return;
      }
      percent = Math.min(100, percent + 4 + Math.floor(Math.random() * 5));
      this.runtime.schedule(this.tick, step);
    };
    step();
  }

  private importAccount(name: string): MockInstance {
    const { runtime } = this;
    const { state } = runtime;
    const now = runtime.timestamp();
    const proxy: MockProxy = {
      proxy: {
        id: crypto.randomUUID(),
        name: this.count === 1 ? 'Acme Tokyo Gateway' : `Acme Tokyo Gateway ${this.count}`,
        host: 'gw.acme.example',
        port: 1080,
        hasCredentials: true,
        protocol: 'socks5',
        detail: null,
        frontId: null,
        createdAt: now,
        updatedAt: now,
      },
      credentials: { username: 'acme', password: 'acme-password' },
      behavior: {
        exitIp: '198.51.100.73',
        country: 'JP',
        latencyMs: 46,
        reachable: true,
      },
    };
    state.proxies.push(proxy);
    runtime.emit({ event: 'proxy.changed', data: structuredClone(proxy.proxy) });
    const slot = state.nextSlot;
    state.nextSlot += 1;
    const entry: MockInstance = {
      instance: {
        id: crypto.randomUUID(),
        slot,
        name,
        color: COLORS[(slot - 1) % COLORS.length] ?? 'teal',
        proxyId: proxy.proxy.id,
        environment: { timezone: 'Asia/Tokyo', locale: 'en_US.UTF-8' },
        followProxyRegion: false,
        isTimezoneSettled: true,
        resources: { cpus: 4, memoryMib: 8192, diskGib: 64 },
        hardware: mockHardware(),
        proxyLocationOverride: null,
        shareSessions: false,
        syncHostSessions: true,
        lanAccess: false,
        buildPlace: 'host',
        engine: 'auto',
        claudeOptions: [],
        avatar: null,
        sortOrder: Math.max(0, ...state.instances.map((other) => other.instance.sortOrder)) + 1,
        createdAt: now,
        updatedAt: now,
      },
      status: {
        state: { kind: 'stopped' },
        since: now,
        sessions: 0,
        pendingRestart: false,
        signedInAs: 'support@acme.example',
        lastError: null,
      },
      // A copy arrives with its Linux already set up and signed in.
      provisioned: true,
      firstBootDone: true,
    };
    state.instances.push(entry);
    state.diskUsage.set(entry.instance.id, { linux: 6_200_000_000 });
    runtime.emit({ event: 'instance.changed', data: runtime.view(entry) });
    return entry;
  }

  private emit(update: DeliveryUpdate): void {
    this.runtime.emit({ event: 'delivery.changed', data: update });
  }
}
