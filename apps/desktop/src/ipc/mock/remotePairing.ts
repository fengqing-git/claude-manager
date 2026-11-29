import type { PairingQr, PairingView } from '../types';
import { REQUESTING_PHONE, sampleQrText } from './remoteSamples';
import type { MockRuntime } from './runtime';

/** `PAIRING_OFFER_LIFETIME` and `PAIRING_REQUEST_TIMEOUT` in cm-proto. */
const OFFER_LIFETIME = 120_000;
const REQUEST_TIMEOUT = 120_000;
/** The QR code of the 「expire」 script lives this long, so its end can be watched. */
const SHORT_LIFETIME = 8_000;
/** How long the person takes to scan with the phone. */
const SCAN_DELAY = 2_400;
/** When the second phone that scanned the same code turns up. */
const SECOND_SCAN_DELAY = 4_500;

/**
 * What the next pairing does. `request`: a phone scans and asks (in the preview by itself after
 * a moment; in tests when `scenarios.phoneScans` says so). `expire`: nobody scans and the
 * code runs out. `refuse`: a phone asks, and allowing it fails at the keychain. `conflict`: a
 * second phone scans the same code while the first one waits. `wait`: nothing happens.
 */
export type MockPairingScript = 'request' | 'expire' | 'refuse' | 'conflict' | 'wait';

export type PairingAnswer =
  | { kind: 'refused' }
  | { kind: 'failed' }
  | {
      kind: 'allowed';
      name: string;
      platform: typeof REQUESTING_PHONE.platform;
      appVersion: string;
    };

/** One pairing at a time, as the daemon keeps it: the offer, the request, and how it ended. */
export class MockPairing {
  view: PairingView | undefined;
  script: MockPairingScript = 'request';
  private timers: (() => void)[] = [];

  constructor(
    private readonly runtime: MockRuntime,
    /** Called on every change; `remote.pairing` goes out only when the view is set. */
    private readonly onChange: (view: PairingView | undefined) => void,
  ) {}

  /** Without background activity the scripts run fast, so tests don't wait them out. */
  private later(milliseconds: number, task: () => void): void {
    this.timers.push(this.runtime.schedule(this.scaled(milliseconds), task));
  }

  private scaled(milliseconds: number): number {
    return this.runtime.options.live ? milliseconds : Math.round(milliseconds / 50);
  }

  private set(view: PairingView | undefined): void {
    this.view = view;
    this.onChange(view);
  }

  private stopTimers(): void {
    for (const cancel of this.timers) cancel();
    this.timers = [];
  }

  /** Whether a phone could still ask, so the relay connection is wanted. */
  isUnderWay(): boolean {
    return this.view?.state === 'waiting' || this.view?.state === 'requested';
  }

  begin(): PairingQr {
    this.stopTimers();
    const lifetime = this.script === 'expire' ? this.scaled(SHORT_LIFETIME) : OFFER_LIFETIME;
    const expiresAt = new Date(this.runtime.now() + lifetime).toISOString();
    this.set({ state: 'waiting', expiresAt });
    this.timers.push(
      this.runtime.schedule(lifetime, () => {
        if (this.view?.state === 'waiting') this.set({ state: 'expired' });
      }),
    );
    // Without background activity nobody scans until told to (`scenarios.phoneScans`).
    const scans =
      this.script === 'request' || this.script === 'refuse' || this.script === 'conflict';
    if (scans && this.runtime.options.live) this.later(SCAN_DELAY, () => this.request());
    return { qr: sampleQrText(), expiresAt };
  }

  /** A phone that scanned the code asks to pair; also how the scenarios open on a request. */
  request(): void {
    this.stopTimers();
    const timeout = REQUEST_TIMEOUT;
    this.set({
      state: 'requested',
      name: REQUESTING_PHONE.name,
      platform: REQUESTING_PHONE.platform,
      appVersion: REQUESTING_PHONE.appVersion,
      check: REQUESTING_PHONE.check,
      expiresAt: new Date(this.runtime.now() + timeout).toISOString(),
    });
    this.timers.push(
      this.runtime.schedule(timeout, () => {
        if (this.view?.state === 'requested') this.set({ state: 'expired' });
      }),
    );
    if (this.script === 'conflict') {
      this.later(SECOND_SCAN_DELAY, () => {
        if (this.view?.state === 'requested') this.set({ state: 'conflict' });
      });
    }
  }

  /** The person answered the phone in `requested`; null when there is none. */
  answer(allow: boolean): PairingAnswer | null {
    const view = this.view;
    if (view?.state !== 'requested') return null;
    this.stopTimers();
    if (!allow) {
      this.set({ state: 'refused' });
      return { kind: 'refused' };
    }
    if (this.script === 'refuse') {
      this.set({ state: 'refused' });
      return { kind: 'failed' };
    }
    return {
      kind: 'allowed',
      name: view.name,
      platform: REQUESTING_PHONE.platform,
      appVersion: view.appVersion,
    };
  }

  /** A second phone scans the code the first one used: both are refused. */
  conflict(): void {
    if (this.view?.state !== 'requested') return;
    this.stopTimers();
    this.set({ state: 'conflict' });
  }

  /** The asking phone gives its request up before the person answers. */
  withdraw(): void {
    if (this.view?.state !== 'requested') return;
    this.stopTimers();
    this.set({ state: 'withdrawn' });
  }

  /** Nobody answered the phone that asked in time. */
  timeOut(): void {
    if (this.view?.state !== 'requested') return;
    this.stopTimers();
    this.set({ state: 'expired' });
  }

  paired(phone: string, name: string, isUnverified: boolean): void {
    this.set({ state: 'paired', phone, name, ...(isUnverified ? { isUnverified } : {}) });
  }

  /**
   * `remote.pairCancel`, a fresh scenario, or signing out: the pairing is gone. `quietly` leaves
   * telling to the caller; returns whether there was one.
   */
  clear(quietly = false): boolean {
    this.stopTimers();
    if (this.view === undefined) return false;
    this.view = undefined;
    if (!quietly) this.onChange(undefined);
    return true;
  }
}
