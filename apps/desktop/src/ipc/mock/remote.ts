import type { Methods } from '../methods';
import type {
  AuthStatus,
  PairingView,
  PhoneNotice,
  RemoteLink,
  RemoteLinkReason,
  RemoteLinkState,
  RemoteStatus,
} from '../types';
import { MockPhoneNotices } from './remoteNotices';
import { MockPairing, type MockPairingScript } from './remotePairing';
import { MockPresence, type MockPresenceAnswer } from './remotePresence';
import {
  type MockPhone,
  newPairedPhone,
  SIGNED_IN_PHONE,
  sampleNotice,
  samplePhones,
} from './remoteSamples';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

/** `MAX_PAIRED_PHONES` and `MAX_REMOTE_ACTIVITY` in cm-proto. */
const PHONE_LIMIT = 5;
const MAX_ACTIVITY = 50;
const MAX_NAME_BYTES = 64;
const CONNECT_DELAY = 1_200;
const FIRST_RETRY = 10_000;
const LONGEST_RETRY = 30_000;
/** How long the daemon waits after the relay's member limit, as after a program error. */
const DEVICE_LIMIT_WAIT = 5 * 60_000;
/** The server's master switch off without a `Retry-After`: the daemon tries again in an hour. */
const SERVER_PAUSE_WAIT = 60 * 60_000;

/**
 * Where phone remote control starts in the mock; `?phoneRemote=<name>` picks one for the browser
 * preview, `scenarios.phoneRemote` switches at any time (the developer page lists them all). The
 * pairing ones are 「已連線」 with two phones, plus what the next 「加入手機」 does
 * (`pairingRequested` opens on a phone asking).
 */
export const MOCK_REMOTE_SCENARIOS = [
  'off',
  'idle',
  'connecting',
  'connected',
  'pairingRequested',
  'expired',
  'refused',
  'conflict',
  'limitReached',
  'newPhone',
  'signOutFailed',
  'keychainFailed',
  'retrying',
  'deviceLimit',
  'serverPaused',
  'replaced',
] as const;

export type MockRemoteScenario = (typeof MOCK_REMOTE_SCENARIOS)[number];

export function phoneRemoteFromUrl(): MockRemoteScenario {
  if (typeof window === 'undefined') return 'off';
  const value = new URLSearchParams(window.location.search).get('phoneRemote');
  return MOCK_REMOTE_SCENARIOS.find((scenario) => scenario === value) ?? 'off';
}

const SCRIPTS: Partial<Record<MockRemoteScenario, MockPairingScript>> = {
  expired: 'expire',
  refused: 'refuse',
  conflict: 'conflict',
};

/** States the daemon stays in until something happens; `remote.reconnect` leaves the first three. */
const HELD = new Set<RemoteLinkState>(['retrying', 'replaced', 'keychainFailed']);

/** The daemon's `reason` on keychain errors: the catalog's own words are about proxies. */
const PAIRINGS = { reason: 'phone_pairings' };

/** What the phones' terminals do when a phone may no longer have one, or is sent away from one. */
export interface MockTerminalSide {
  /** The phone's terminal switch went off, or the phone went: every terminal it has ends. */
  switchedOff(phone: string): void;
  /** `remote.phoneTerminalEnd`: the phone leaves that host's terminal. */
  end(phone: string, host: string): void;
}

/** Why a name is refused, as the daemon's `invalid_name` says in `reason`. */
function nameProblem(name: string): string | null {
  const bytes = new TextEncoder().encode(name).length;
  if (bytes < 1) return 'empty';
  if (bytes > MAX_NAME_BYTES) return 'too_long';
  if (/[\p{Cc}\p{Cf}]/u.test(name) || name.trim() !== name) return 'invalid_characters';
  return null;
}

/**
 * The daemon's `remote` subsystem as the app sees it: the switch, one relay connection, the paired
 * phones with their switches and activity, one pairing at a time, and the notices about phones.
 * Signing out forgets every phone, as the daemon voids its pairings.
 */
export class MockRemote {
  private phones: MockPhone[] = [];
  private link: RemoteLink;
  private timers: (() => void)[] = [];
  private retryDelay = FIRST_RETRY;
  private isBeginning = false;
  private signOutFails = false;
  private readonly notices = new MockPhoneNotices();
  /** Phones that signed in while this computer's pairing was open, as the daemon holds them. */
  private parked: PhoneNotice[] = [];
  private readonly pairing: MockPairing;
  /**
   * The system's verification before a QR code is made, phone remote control is turned on, or
   * one of a phone's switches is.
   */
  private readonly presence: MockPresence;
  /** Each `remote.pairBegin`; a later one, `remote.pairCancel` or a scenario voids the earlier. */
  private beginAttempt = 0;
  /** The QR code on offer was made without the system verifying the person. */
  private isOfferUnverified = false;
  /** The account server couldn't be reached at the last word about signing in. */
  private wasOffline = false;
  /** The phones' terminals, once the chat hosts are there to hold them. */
  terminals: MockTerminalSide | null = null;

  constructor(
    private readonly runtime: MockRuntime,
    private readonly auth: () => AuthStatus,
    initial: MockRemoteScenario,
  ) {
    this.link = { state: 'off', since: runtime.timestamp() };
    this.pairing = new MockPairing(runtime, (view) => this.pairingChanged(view));
    this.presence = new MockPresence(runtime);
    runtime.subscribe((event) => {
      if (event.event === 'auth.changed') this.authChanged(event.data);
    });
    this.scenario(initial);
  }

  // ── State ──

  private get isEnabled(): boolean {
    return this.runtime.state.preferences.phoneRemote;
  }

  private setEnabledPreference(enabled: boolean): void {
    const { state } = this.runtime;
    if (state.preferences.phoneRemote === enabled) return;
    state.preferences = { ...state.preferences, phoneRemote: enabled };
    this.runtime.emit({ event: 'prefs.changed', data: structuredClone(state.preferences) });
  }

  /** A paired phone, or a pairing that could still bring one, is what the connection is for. */
  private hasWork(): boolean {
    return this.phones.length > 0 || this.isBeginning || this.pairing.isUnderWay();
  }

  status(): RemoteStatus {
    const notices = this.notices.view(
      (device) => this.phones.find((entry) => entry.device === device)?.phone.id,
    );
    return {
      isEnabled: this.isEnabled,
      link: { ...this.link },
      phones: this.phones.map((entry) => ({ ...entry.phone })),
      ...(this.pairing.view ? { pairing: { ...this.pairing.view } } : {}),
      isKeepingAwake:
        this.link.state === 'connected' && this.phones.some((e) => e.phone.isConnected),
      phoneLimit: PHONE_LIMIT,
      ...(notices.length > 0 ? { notices } : {}),
    };
  }

  private changed(): void {
    this.runtime.emit({ event: 'remote.changed', data: this.status() });
  }

  private pairingChanged(view: PairingView | undefined): void {
    if (view) this.runtime.emit({ event: 'remote.pairing', data: { ...view } });
    this.settleNotices();
    if (!this.hasWork() && !HELD.has(this.link.state)) {
      this.settle();
      return;
    }
    this.changed();
  }

  private later(milliseconds: number, task: () => void): void {
    const delay = this.runtime.options.live ? milliseconds : Math.round(milliseconds / 50);
    this.timers.push(this.runtime.schedule(delay, task));
  }

  private stopTimers(): void {
    for (const cancel of this.timers) cancel();
    this.timers = [];
  }

  // ── The relay connection ──

  /** `since` changes with the state only; a reason shows with `idle` and `retrying`. */
  private setLink(state: RemoteLinkState, retryAt?: number, reason?: RemoteLinkReason): void {
    const since = this.link.state === state ? this.link.since : this.runtime.timestamp();
    const shown = state === 'idle' || state === 'retrying' ? reason : undefined;
    this.link = {
      state,
      since,
      ...(retryAt !== undefined ? { retryAt: new Date(retryAt).toISOString() } : {}),
      ...(shown ? { reason: shown } : {}),
    };
    if (state !== 'connected') this.phonesOffline();
  }

  /** Where the connection goes by itself from what is known now, as the daemon decides. */
  private settle(): void {
    this.stopTimers();
    const auth = this.auth();
    if (!this.isEnabled) this.setLink('off');
    else if (auth.state === 'signedOut') this.setLink('idle', undefined, 'signedOut');
    else if (!this.hasWork()) this.setLink('idle', undefined, 'noPhones');
    else if (auth.offlineSince !== undefined) {
      this.retry();
      return;
    } else if (this.link.state !== 'connected') {
      this.setLink('connecting');
      this.later(CONNECT_DELAY, () => this.connected());
    }
    this.changed();
  }

  private connected(): void {
    this.retryDelay = FIRST_RETRY;
    this.setLink('connected');
    const now = this.runtime.timestamp();
    for (const entry of this.phones) {
      const isOnline = entry.presence !== 'offline' && !entry.phone.isSignedOut;
      entry.phone.isOnline = isOnline;
      entry.phone.isConnected = isOnline && entry.presence === 'connected';
      if (isOnline) entry.phone.lastSeenAt = now;
    }
    this.changed();
  }

  private phonesOffline(): void {
    const now = this.runtime.timestamp();
    for (const entry of this.phones) {
      if (entry.phone.isOnline) entry.phone.lastSeenAt = now;
      entry.phone.isOnline = false;
      entry.phone.isConnected = false;
    }
  }

  /** The server can't be reached: wait, try, fail again, wait longer. */
  private retry(): void {
    this.setLink('retrying', this.runtime.now() + this.retryDelay, 'unreachable');
    this.changed();
    const wait = this.retryDelay;
    this.retryDelay = Math.min(this.retryDelay * 2, LONGEST_RETRY);
    this.timers.push(
      this.runtime.schedule(wait, () => {
        this.setLink('connecting');
        this.changed();
        this.later(1_500, () => this.retry());
      }),
    );
  }

  /** The server's master switch is off: it says to come back later, and does let in by then. */
  private serverPaused(): void {
    this.setLink('retrying', this.runtime.now() + SERVER_PAUSE_WAIT, 'phoneRemoteOff');
    this.changed();
    this.timers.push(this.runtime.schedule(SERVER_PAUSE_WAIT, () => this.connected()));
  }

  /** The member has as many devices connected as the relay allows; the next try gets in. */
  private deviceLimit(): void {
    this.setLink('retrying', this.runtime.now() + DEVICE_LIMIT_WAIT, 'deviceLimit');
    this.changed();
    this.timers.push(this.runtime.schedule(DEVICE_LIMIT_WAIT, () => this.connected()));
  }

  // ── Outside changes ──

  private authChanged(status: AuthStatus): void {
    if (status.state === 'signedOut') {
      this.forget();
      return;
    }
    // Signing in, or the server going away or coming back, is what moves the connection.
    const isOffline = status.offlineSince !== undefined;
    const wasSignedOut = this.link.state === 'idle' && this.link.reason === 'signedOut';
    if (isOffline === this.wasOffline && !wasSignedOut) return;
    this.wasOffline = isOffline;
    if (this.isEnabled) this.settle();
  }

  /** Signing out, a member change or removing all data: every pairing and notice is void. */
  forget(): void {
    this.beginAttempt += 1;
    for (const entry of this.phones) this.terminals?.switchedOff(entry.phone.id);
    this.phones = [];
    this.notices.clear();
    this.parked = [];
    this.pairing.clear();
    this.settle();
  }

  /** Development: puts phone remote control in one of the named states. */
  scenario(name: MockRemoteScenario): void {
    this.stopTimers();
    this.beginAttempt += 1;
    this.isOfferUnverified = false;
    this.pairing.clear();
    this.notices.clear();
    this.parked = [];
    this.pairing.script = SCRIPTS[name] ?? 'request';
    const count = name === 'off' || name === 'idle' ? 0 : name === 'limitReached' ? 5 : 2;
    this.phones = samplePhones(count, this.runtime.now());
    this.setEnabledPreference(name !== 'off');
    this.retryDelay = FIRST_RETRY;
    const now = this.runtime.now();
    if (name === 'newPhone') {
      this.notices.add(sampleNotice('newPhone', SIGNED_IN_PHONE.name, now, SIGNED_IN_PHONE.ago));
    } else if (name === 'signOutFailed') {
      this.notices.add(sampleNotice('signOutFailed', '舊的 iPhone', now));
    }
    switch (name) {
      case 'off':
      case 'idle':
        this.settle();
        return;
      case 'connecting':
      case 'keychainFailed':
      case 'replaced':
        this.setLink(name);
        this.changed();
        return;
      case 'retrying':
        this.retry();
        return;
      case 'deviceLimit':
        this.deviceLimit();
        return;
      case 'serverPaused':
        this.serverPaused();
        return;
      default:
        this.connected();
        if (name === 'pairingRequested') this.pairing.request();
    }
  }

  // ── Methods ──

  private find(phone: string): MockPhone {
    const entry = this.phones.find((candidate) => candidate.phone.id === phone);
    if (!entry) return this.runtime.fail('not_found', 'no such phone', { phone });
    return entry;
  }

  /** Forgets a phone here, settling the connection when it was the last one. */
  private drop(entry: MockPhone): void {
    this.terminals?.switchedOff(entry.phone.id);
    this.phones = this.phones.filter((candidate) => candidate !== entry);
    if (!this.hasWork() && !HELD.has(this.link.state)) this.settle();
    else this.changed();
  }

  private setEnabled: Handler<'remote.setEnabled'> = async ({ enabled }) => {
    // As the daemon does: turning it on asks the system first; turning it off never does.
    if (enabled && !this.isEnabled) await this.presence.confirm();
    this.setEnabledPreference(enabled);
    if (!enabled) {
      this.beginAttempt += 1;
      this.pairing.clear();
      this.setLink('off');
    }
    this.settle();
    return this.status();
  };

  private reconnect: Handler<'remote.reconnect'> = () => {
    const { state } = this.link;
    const isPaused = state === 'retrying' || state === 'replaced' || state === 'keychainFailed';
    if (!isPaused) return null;
    this.stopTimers();
    this.setLink('connecting');
    this.changed();
    // Without the account server, the new try fails like the ones before it.
    this.later(CONNECT_DELAY, () =>
      this.auth().offlineSince === undefined ? this.connected() : this.retry(),
    );
    return null;
  };

  private pairBegin: Handler<'remote.pairBegin'> = async () => {
    const attempt = ++this.beginAttempt;
    const auth = this.auth();
    if (!this.isEnabled) this.runtime.fail('invalid_request', 'phone remote control is off');
    if (auth.state === 'signedOut') this.runtime.fail('auth_required', 'sign in first');
    if (auth.offlineSince !== undefined) {
      this.runtime.fail('server_unreachable', 'the server could not be reached');
    }
    if (this.link.state === 'retrying' && this.link.reason === 'phoneRemoteOff') {
      const wait = this.link.retryAt ? Date.parse(this.link.retryAt) - this.runtime.now() : 0;
      this.runtime.fail('phone_remote_off', 'phone remote control is paused on the server', {
        retryAfter: String(Math.max(1, Math.ceil(wait / 1000))),
      });
    }
    if (this.link.state === 'keychainFailed') {
      this.runtime.fail('keychain_failed', 'the keychain could not be read', PAIRINGS);
    }
    if (this.phones.length >= PHONE_LIMIT) {
      this.runtime.fail('phone_limit_reached', 'this computer has as many phones as it may', {
        limit: String(PHONE_LIMIT),
      });
    }
    // As the daemon does: the system verifies the person before anything changes, and a later
    // pairing or a cancel meanwhile voids this one.
    const { isUnverified } = await this.presence.confirm();
    if (attempt !== this.beginAttempt) {
      this.runtime.fail('cancelled', 'another pairing or a cancel took its place');
    }
    // The old pairing ends and the connection starts before the new code.
    this.isBeginning = true;
    const hadPairing = this.pairing.clear(true);
    if (this.link.state === 'idle') this.settle();
    else if (hadPairing) this.changed();
    const qr = this.pairing.begin();
    this.isOfferUnverified = isUnverified;
    this.isBeginning = false;
    return qr;
  };

  private pairCancel: Handler<'remote.pairCancel'> = () => {
    this.beginAttempt += 1;
    this.pairing.clear();
    return null;
  };

  private pairAnswer: Handler<'remote.pairAnswer'> = async ({ allow, canUseFullAccess }) => {
    // As the daemon does: the system verified the person when the code was made; full access
    // along with the pairing asks once more, and the phone may stop asking meanwhile.
    if (allow && this.pairing.view?.state !== 'requested') {
      return this.runtime.fail('not_found', 'no phone is asking to pair');
    }
    const asksAgain = allow && canUseFullAccess === true;
    const again = asksAgain ? await this.presence.confirm() : { isUnverified: false };
    const isUnverified = this.isOfferUnverified || again.isUnverified;
    const answer = this.pairing.answer(allow);
    if (!answer) return this.runtime.fail('not_found', 'no phone is asking to pair');
    if (answer.kind === 'refused') return { state: 'refused' };
    if (answer.kind === 'failed') {
      return this.runtime.fail('keychain_failed', 'the pairing could not be saved', PAIRINGS);
    }
    const entry = newPairedPhone(answer, this.link.state === 'connected', this.runtime.now());
    entry.phone.canUseFullAccess = canUseFullAccess === true;
    this.phones.push(entry);
    const { id } = entry.phone;
    this.pairing.paired(id, answer.name, isUnverified);
    // The phone opens its first session right after the answer reaches it; in tests when
    // `scenarios.phoneConnects` says so.
    if (this.runtime.options.live) this.later(1_500, () => this.connectPhone(entry));
    return { state: 'paired', phone: id, name: answer.name, ...unverified(isUnverified) };
  };

  private connectPhone(entry: MockPhone): void {
    if (!this.phones.includes(entry) || !entry.phone.isOnline || entry.phone.isConnected) return;
    entry.phone.isConnected = true;
    entry.activity.unshift({
      at: this.runtime.timestamp(),
      action: 'sessionStarted',
      outcome: 'succeeded',
    });
    this.changed();
  }

  private phoneSet: Handler<'remote.phoneSet'> = async ({
    phone,
    name,
    canSend,
    canAnswer,
    canUseFullAccess,
    canStartStop,
    canUseTerminal,
  }) => {
    const problem = name === undefined ? null : nameProblem(name);
    if (problem)
      this.runtime.fail('invalid_name', 'the phone name is not allowed', { reason: problem });
    // As the daemon does: each switch builds on the one it needs (answering and starting and
    // stopping on sending, full access on answering, the terminal on full access), so turning
    // one on over one the change leaves off is refused before anything is asked, and turning one
    // off turns off what builds on it.
    const before = this.find(phone).phone;
    const sends = canSend ?? before.canSend;
    const answers = canAnswer ?? before.canAnswer;
    const fullAccesses = canUseFullAccess ?? before.canUseFullAccess;
    const buildsOn = (needs: string) =>
      this.runtime.fail('invalid_request', 'a switch can only be on over the one it builds on', {
        needs,
      });
    const raisesOverSending =
      canAnswer === true || canUseFullAccess === true || canStartStop === true;
    if ((raisesOverSending || canUseTerminal === true) && !sends) buildsOn('canSend');
    if ((canUseFullAccess === true || canUseTerminal === true) && !answers) buildsOn('canAnswer');
    if (canUseTerminal === true && !fullAccesses) buildsOn('canUseFullAccess');
    // The terminal also needs an app that asked for it.
    if (canUseTerminal === true && !before.canUseTerminal && !before.hasTerminalApp) {
      this.runtime.fail('invalid_request', 'the phone app does not have the terminal', {
        needs: 'terminalApp',
      });
    }
    // Turning any switch on waits for one verification, and a miss changes nothing, the name
    // included; turning one off or renaming never asks.
    const turnsOn =
      (canSend === true && !before.canSend) ||
      (canAnswer === true && !before.canAnswer) ||
      (canUseFullAccess === true && !before.canUseFullAccess) ||
      (canStartStop === true && !before.canStartStop) ||
      (canUseTerminal === true && !before.canUseTerminal);
    const { isUnverified } = turnsOn ? await this.presence.confirm() : { isUnverified: false };
    const entry = this.find(phone);
    const send = canSend ?? entry.phone.canSend;
    const answer = (canAnswer ?? entry.phone.canAnswer) && send;
    const fullAccess = (canUseFullAccess ?? entry.phone.canUseFullAccess) && answer;
    const startStop = (canStartStop ?? entry.phone.canStartStop) && send;
    const terminal = (canUseTerminal ?? entry.phone.canUseTerminal) && fullAccess;
    const hadTerminal = entry.phone.canUseTerminal;
    entry.phone = {
      ...entry.phone,
      ...(name !== undefined ? { name } : {}),
      canSend: send,
      canAnswer: answer,
      canUseFullAccess: fullAccess,
      canStartStop: startStop,
      canUseTerminal: terminal,
    };
    if (hadTerminal && !terminal) this.terminals?.switchedOff(entry.phone.id);
    this.changed();
    return { ...entry.phone, ...unverified(isUnverified) };
  };

  private phoneRemove: Handler<'remote.phoneRemove'> = ({ phone, signOut = true }) => {
    const entry = this.find(phone);
    this.drop(entry);
    if (!signOut) return { isSignedOut: false };
    if (!this.signOutFails) return { isSignedOut: true };
    // The removal stands; a notice offers to sign it out again.
    this.notices.add({
      device: entry.device,
      kind: 'signOutFailed',
      name: entry.phone.name,
      at: this.runtime.timestamp(),
    });
    this.changed();
    return { isSignedOut: false };
  };

  private activity: Handler<'remote.activity'> = ({ phone, limit }) => {
    const count = limit ?? MAX_ACTIVITY;
    if (!Number.isInteger(count) || count < 1 || count > MAX_ACTIVITY) {
      this.runtime.fail('invalid_request', 'limit must be 1 to 50', { max: String(MAX_ACTIVITY) });
    }
    return this.find(phone).activity.slice(0, count);
  };

  private phoneTerminalEnd: Handler<'remote.phoneTerminalEnd'> = ({ phone, host }) => {
    this.find(phone);
    this.terminals?.end(phone, host);
    return null;
  };

  private noticeDismiss: Handler<'remote.noticeDismiss'> = ({ device }) => {
    if (!this.notices.find(device)) this.runtime.fail('not_found', 'no such notice', { device });
    this.notices.remove(device);
    this.changed();
    return null;
  };

  private phoneSignOut: Handler<'remote.phoneSignOut'> = ({ device }) => {
    if (!this.notices.find(device)) this.runtime.fail('not_found', 'no such notice', { device });
    const paired = this.phones.find((entry) => entry.device === device);
    if (paired) this.drop(paired);
    if (this.signOutFails) return { isSignedOut: false };
    this.notices.remove(device);
    this.changed();
    return { isSignedOut: true };
  };

  handlers() {
    return {
      'remote.status': () => this.status(),
      'remote.setEnabled': this.setEnabled,
      'remote.reconnect': this.reconnect,
      'remote.pairBegin': this.pairBegin,
      'remote.pairCancel': this.pairCancel,
      'remote.pairAnswer': this.pairAnswer,
      'remote.phoneSet': this.phoneSet,
      'remote.phoneRemove': this.phoneRemove,
      'remote.activity': this.activity,
      'remote.noticeDismiss': this.noticeDismiss,
      'remote.phoneSignOut': this.phoneSignOut,
      'remote.phoneTerminalEnd': this.phoneTerminalEnd,
    } satisfies { [M in keyof Methods & `remote.${string}`]: Handler<M> };
  }

  // ── Development and tests ──

  /** A phone scans the code on screen and asks to pair. */
  requestPairing(): void {
    if (this.pairing.view?.state === 'waiting') this.pairing.request();
  }

  /** A second phone scans the code the asking one used. */
  secondPhoneScans(): void {
    this.pairing.conflict();
  }

  /** The phone that asked gives its request up. */
  phoneWithdraws(): void {
    this.pairing.withdraw();
  }

  /** Nobody answers the phone that asked in time. */
  requestTimesOut(): void {
    this.pairing.timeOut();
  }

  /** The phone paired last opens its first session. */
  phoneConnects(): void {
    const entry = this.phones.at(-1);
    if (entry) this.connectPhone(entry);
  }

  /**
   * A phone signs in to the member with a code from one of the member's other computers. While
   * this computer's own pairing is open the daemon waits for it to end: the phone that scanned
   * the code here signs in just before it asks.
   */
  newPhoneSignsIn(): void {
    const notice = sampleNotice('newPhone', SIGNED_IN_PHONE.name, this.runtime.now());
    if (this.isBeginning || this.pairing.isUnderWay()) {
      this.parked.push(notice);
      return;
    }
    this.notices.add(notice);
    this.changed();
  }

  /** Once no pairing is open, what was parked shows, except a phone that paired here. */
  private settleNotices(): void {
    if (this.parked.length === 0 || this.isBeginning || this.pairing.isUnderWay()) return;
    for (const notice of this.parked) {
      if (!this.phones.some((entry) => entry.device === notice.device)) this.notices.add(notice);
    }
    this.parked = [];
  }

  /** Whether the server signs phones out when asked. */
  failSignOuts(fails: boolean): void {
    this.signOutFails = fails;
  }

  /**
   * The first phone with a session open may use the terminal, its switches under it on too: the
   * phone that opens one in the preview. `null` without such a phone.
   */
  letConnectedPhoneUseTerminal(): { phone: string; name: string } | null {
    const entry = this.phones.find((candidate) => candidate.phone.isConnected);
    if (!entry) return null;
    entry.phone = {
      ...entry.phone,
      canSend: true,
      canAnswer: true,
      canUseFullAccess: true,
      canUseTerminal: true,
      hasTerminalApp: true,
    };
    this.changed();
    return { phone: entry.phone.id, name: entry.phone.name };
  }

  /** Whether the phone may have a terminal open now. */
  mayUseTerminal(phone: string): boolean {
    return this.phones.some((entry) => entry.phone.id === phone && entry.phone.canUseTerminal);
  }

  /** What the system's verification answers from now on. */
  presenceAnswers(answer: MockPresenceAnswer): void {
    this.presence.answer = answer;
  }
}

/** `isUnverified` only when the app's own confirmation alone allowed it, as the daemon says it. */
function unverified(isUnverified: boolean): { isUnverified?: true } {
  return isUnverified ? { isUnverified: true } : {};
}
