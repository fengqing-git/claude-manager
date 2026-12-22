import { type DesktopAppBridge, type DesktopStatus, isOpenElsewhere } from '@/ipc/desktopApp';
import type { ApiError, InstanceId } from '@/ipc/types';

/** More accounts than anyone keeps; statuses for ones the window never shows stay bounded. */
const MAX_TRACKED = 64;

/**
 * Closed, or never opened here because another Claude Manager shows it: that refusal is asked
 * about in a dialog, not left on the account's row as a failure.
 */
function leavesNothing(status: DesktopStatus): boolean {
  return status.phase === 'closed' || (status.phase === 'failed' && isOpenElsewhere(status.error));
}

/**
 * Every account's Claude Desktop status, kept once per bridge: one listener for the whole
 * window, seeded from the shell when first read, so a reloaded page shows what is still going.
 * What the shell says of an account's Chrome is another app's and is left alone.
 */
export class DesktopStatuses {
  private readonly statuses = new Map<InstanceId, DesktopStatus>();
  private readonly listeners = new Set<() => void>();
  private readonly hearers = new Set<(status: DesktopStatus) => void>();
  private isStarted = false;

  constructor(private readonly bridge: DesktopAppBridge) {}

  readonly subscribe = (listener: () => void): (() => void) => {
    this.start();
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  /**
   * Hears each status of an account's Claude Desktop as the shell sends it, those that leave
   * nothing here too: it closed, or another Claude Manager shows it.
   */
  hear(listener: (status: DesktopStatus) => void): () => void {
    this.start();
    this.hearers.add(listener);
    return () => this.hearers.delete(listener);
  }

  get(instance: InstanceId): DesktopStatus | null {
    return this.statuses.get(instance) ?? null;
  }

  /** A failed open the shell didn't report as a status. */
  fail(instance: InstanceId, error: ApiError): void {
    if (this.get(instance)?.phase === 'failed') return;
    this.save({ instance, phase: 'failed', error });
  }

  /** Trying again takes the last failure away at once; the shell's next status follows. */
  forgetFailure(instance: InstanceId): void {
    if (this.get(instance)?.phase !== 'failed') return;
    this.statuses.delete(instance);
    this.notify();
  }

  private start(): void {
    if (this.isStarted) return;
    this.isStarted = true;
    // Listen first: a status heard while the list is on its way is newer than the list.
    const heard = new Set<InstanceId>();
    this.bridge.onStatus((status) => {
      if (status.app === 'chrome') return;
      heard.add(status.instance);
      this.save(status);
      for (const hear of [...this.hearers]) hear(status);
    });
    this.bridge.statuses().then(
      (list) => {
        let changed = false;
        for (const status of list) {
          if (status.app === 'chrome') continue;
          if (heard.has(status.instance) || leavesNothing(status)) continue;
          this.put(status);
          changed = true;
        }
        if (changed) this.notify();
      },
      () => {},
    );
  }

  private save(status: DesktopStatus): void {
    if (leavesNothing(status)) this.statuses.delete(status.instance);
    else this.put(status);
    this.notify();
  }

  private put(status: DesktopStatus): void {
    this.statuses.delete(status.instance);
    this.statuses.set(status.instance, status);
    if (this.statuses.size <= MAX_TRACKED) return;
    const oldest = this.statuses.keys().next().value;
    if (oldest !== undefined) this.statuses.delete(oldest);
  }

  private notify(): void {
    for (const listener of [...this.listeners]) listener();
  }
}

const stores = new WeakMap<DesktopAppBridge, DesktopStatuses>();

export function desktopStatusesOf(bridge: DesktopAppBridge): DesktopStatuses {
  let store = stores.get(bridge);
  if (!store) {
    store = new DesktopStatuses(bridge);
    stores.set(bridge, store);
  }
  return store;
}
