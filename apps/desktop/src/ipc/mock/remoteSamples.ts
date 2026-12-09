import type { PairedPhone, PhoneNotice, PhonePlatform, RemoteActivity } from '../types';
import { ids } from './fixtures';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** How a sample phone shows up once the relay connection is up. */
export type MockPresence = 'connected' | 'online' | 'offline';

export interface MockPhone {
  phone: PairedPhone;
  /** Its device id at the server, which notices name. */
  device: string;
  presence: MockPresence;
  activity: RemoteActivity[];
}

interface Sample {
  name: string;
  platform: PhonePlatform;
  appVersion: string;
  pairedAgo: number;
  lastSeenAgo: number;
  presence: MockPresence;
  isSignedOut?: boolean;
  /** Each builds on the one before, as the daemon keeps them. */
  canSend?: boolean;
  canAnswer?: boolean;
  canUseFullAccess?: boolean;
  /** Off unless turned on, as on a newly paired phone. */
  canStartStop?: boolean;
  /** Builds on full access; off unless turned on. */
  canUseTerminal?: boolean;
  /** The app asked for the terminal when it last connected; apps before 1.0.3 never do. */
  hasTerminalApp: boolean;
}

/** The two phones of 「已連線」; the limit scenario adds the other three. */
const SAMPLES: readonly Sample[] = [
  {
    name: 'Zoe 的 iPhone',
    platform: 'ios',
    appVersion: '1.0.3',
    pairedAgo: 9 * DAY,
    lastSeenAgo: 0,
    presence: 'connected',
    hasTerminalApp: true,
  },
  {
    name: '工作用 Android',
    platform: 'android',
    appVersion: '1.0.2',
    pairedAgo: 30 * DAY,
    lastSeenAgo: 2 * HOUR + 4 * MINUTE,
    presence: 'offline',
    hasTerminalApp: false,
  },
  {
    name: '舊的 iPhone',
    platform: 'ios',
    appVersion: '1.0.0',
    pairedAgo: 80 * DAY,
    lastSeenAgo: 41 * DAY,
    presence: 'offline',
    isSignedOut: true,
    hasTerminalApp: false,
  },
  {
    name: '家裡的平板',
    platform: 'other',
    appVersion: '1.0.3',
    pairedAgo: 12 * DAY,
    lastSeenAgo: 3 * DAY,
    presence: 'offline',
    canSend: false,
    canAnswer: false,
    hasTerminalApp: true,
  },
  {
    name: '測試機',
    platform: 'android',
    appVersion: '1.0.3',
    pairedAgo: 2 * DAY,
    lastSeenAgo: 20 * MINUTE,
    presence: 'online',
    canUseFullAccess: true,
    canUseTerminal: true,
    canStartStop: true,
    hasTerminalApp: true,
  },
];

/** The phone that asks to pair in the mock, with the code both screens show. */
export const REQUESTING_PHONE = {
  name: 'Zoe 的 Pixel',
  platform: 'android',
  appVersion: '1.0.3',
  check: '482913',
} as const;

const at = (now: number, ago: number) => new Date(now - ago).toISOString();
const SECOND = 1_000;

/** One look at a conversation's terminal from the phone, newest first, as the audit log keeps it. */
function terminalVisit(now: number, ago: number, conversation: string): RemoteActivity[] {
  const step = (seconds: number, action: RemoteActivity['action']): RemoteActivity => ({
    at: at(now, ago + seconds * SECOND),
    action,
    instance: ids.work,
    conversation,
    outcome: 'succeeded',
  });
  return [
    step(0, 'terminalClose'),
    step(25, 'terminalInterrupt'),
    step(50, 'terminalSend'),
    step(80, 'terminalKeys'),
    step(110, 'terminalOpen'),
  ];
}

/** What a phone did lately, newest first: the kinds and ids the audit log keeps. */
function sampleActivity(now: number, pairedAgo: number, isBusy: boolean): RemoteActivity[] {
  const conversation = crypto.randomUUID();
  const other = crypto.randomUUID();
  const busy: RemoteActivity[] = [
    {
      at: at(now, 2 * MINUTE),
      action: 'answer',
      instance: ids.work,
      conversation,
      outcome: 'succeeded',
    },
    {
      at: at(now, 4 * MINUTE),
      action: 'resumeChat',
      instance: ids.work,
      conversation: other,
      outcome: 'succeeded',
    },
    {
      at: at(now, 6 * MINUTE),
      action: 'send',
      instance: ids.work,
      conversation,
      outcome: 'succeeded',
    },
    {
      at: at(now, 7 * MINUTE),
      action: 'crewAnswer',
      conversation: 't4k2az',
      outcome: 'succeeded',
    },
    {
      at: at(now, 9 * MINUTE),
      action: 'fullAccess',
      instance: ids.work,
      conversation,
      outcome: 'refused',
    },
    ...terminalVisit(now, 10 * MINUTE, conversation),
    {
      at: at(now, 12 * MINUTE),
      action: 'stopAccount',
      instance: ids.work,
      outcome: 'succeeded',
    },
    {
      at: at(now, 14 * MINUTE),
      action: 'setModel',
      instance: ids.work,
      conversation,
      outcome: 'succeeded',
    },
    {
      at: at(now, 15 * MINUTE),
      action: 'startChat',
      instance: ids.work,
      conversation,
      outcome: 'succeeded',
    },
    { at: at(now, 16 * MINUTE), action: 'sessionStarted', outcome: 'succeeded' },
    { at: at(now, 3 * HOUR), action: 'sessionEnded', outcome: 'succeeded' },
    {
      at: at(now, 3 * HOUR + 2 * MINUTE),
      action: 'stop',
      instance: ids.personal,
      conversation: other,
      outcome: 'succeeded',
    },
    {
      at: at(now, 3 * HOUR + 5 * MINUTE),
      action: 'send',
      instance: ids.personal,
      conversation: other,
      outcome: 'failed',
    },
    {
      at: at(now, 3 * HOUR + 6 * MINUTE),
      action: 'startAccount',
      instance: ids.research,
      outcome: 'succeeded',
    },
    {
      at: at(now, 3 * HOUR + 7 * MINUTE),
      action: 'setMode',
      instance: ids.personal,
      conversation: other,
      outcome: 'succeeded',
    },
    { at: at(now, 3 * HOUR + 9 * MINUTE), action: 'sessionStarted', outcome: 'succeeded' },
  ];
  const paired: RemoteActivity = { at: at(now, pairedAgo), action: 'paired', outcome: 'succeeded' };
  return isBusy ? [...busy, paired] : [paired];
}

export function samplePhones(count: number, now: number): MockPhone[] {
  return SAMPLES.slice(0, count).map((sample, index) => ({
    device: crypto.randomUUID(),
    presence: sample.presence,
    phone: {
      id: crypto.randomUUID(),
      name: sample.name,
      platform: sample.platform,
      appVersion: sample.appVersion,
      pairedAt: at(now, sample.pairedAgo),
      lastSeenAt: at(now, sample.lastSeenAgo),
      isOnline: false,
      isConnected: false,
      isSignedOut: sample.isSignedOut ?? false,
      canSend: sample.canSend ?? true,
      canAnswer: sample.canAnswer ?? true,
      canUseFullAccess: sample.canUseFullAccess ?? false,
      canStartStop: sample.canStartStop ?? false,
      canUseTerminal: sample.canUseTerminal ?? false,
      hasTerminalApp: sample.hasTerminalApp,
    },
    activity: sampleActivity(now, sample.pairedAgo, index === 0),
  }));
}

/** A phone just allowed to pair: online, its first session still to come. */
export function newPairedPhone(
  answer: { name: string; platform: PhonePlatform; appVersion: string },
  isOnline: boolean,
  now: number,
): MockPhone {
  const at = new Date(now).toISOString();
  return {
    device: crypto.randomUUID(),
    presence: 'connected',
    phone: {
      id: crypto.randomUUID(),
      name: answer.name,
      platform: answer.platform,
      appVersion: answer.appVersion,
      pairedAt: at,
      lastSeenAt: at,
      isOnline,
      isConnected: false,
      isSignedOut: false,
      canSend: true,
      canAnswer: true,
      canUseFullAccess: false,
      canStartStop: false,
      canUseTerminal: false,
      hasTerminalApp: true,
    },
    activity: [{ at, action: 'paired', outcome: 'succeeded' }],
  };
}

/** The phone of the 「有新的手機登入」 notice: one nobody paired here. */
export const SIGNED_IN_PHONE = { name: 'Galaxy S25', ago: 3 * MINUTE } as const;

export function sampleNotice(
  kind: PhoneNotice['kind'],
  name: string,
  now: number,
  ago = 0,
): PhoneNotice {
  return { device: crypto.randomUUID(), kind, name, at: new Date(now - ago).toISOString() };
}

const BASE32 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';

function randomText(length: number, alphabet: string): string {
  const bytes = crypto.getRandomValues(new Uint8Array(length));
  return Array.from(bytes, (byte) => alphabet[byte % alphabet.length]).join('');
}

/**
 * A pairing text shaped like `PairingInvite`: upper-case letters, digits and colons, about 370
 * characters. Random every time, and never logged.
 */
export function sampleQrText(): string {
  return [
    'CMPAIR1',
    'CMC.MOE',
    randomText(8, 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789'),
    randomText(26, BASE32),
    randomText(52, BASE32),
    randomText(52, BASE32),
    randomText(220, BASE32),
  ].join(':');
}
