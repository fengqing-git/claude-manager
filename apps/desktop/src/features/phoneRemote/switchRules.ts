import type { PairedPhone } from '@/ipc/types';

/** What a phone may do besides looking, which pairing alone allows. */
export type PhoneSwitch =
  | 'canSend'
  | 'canAnswer'
  | 'canUseFullAccess'
  | 'canUseTerminal'
  | 'canStartStop';

/** In the order the settings list them. */
export const PHONE_SWITCHES: readonly PhoneSwitch[] = [
  'canSend',
  'canAnswer',
  'canUseFullAccess',
  'canUseTerminal',
  'canStartStop',
];

/**
 * What each switch builds on, as the daemon holds them (`remote/switches.rs`): answering on
 * sending, full access on answering, the terminal on full access, since it does all full access
 * does and more, and starting and stopping accounts on sending alone.
 */
const GROUND: Readonly<Record<PhoneSwitch, readonly PhoneSwitch[]>> = {
  canSend: [],
  canAnswer: ['canSend'],
  canUseFullAccess: ['canSend', 'canAnswer'],
  canUseTerminal: ['canSend', 'canAnswer', 'canUseFullAccess'],
  canStartStop: ['canSend'],
};

type Switches = Pick<PairedPhone, PhoneSwitch>;

/** The switches `key` builds on that are off; empty when it may go on. */
export function missingFor(phone: Switches, key: PhoneSwitch): PhoneSwitch[] {
  return GROUND[key].filter((ground) => !phone[ground]);
}

/** The switches that go off with `key`: those built on it that are on. */
export function turnsOffWith(phone: Switches, key: PhoneSwitch): PhoneSwitch[] {
  return PHONE_SWITCHES.filter((built) => GROUND[built].includes(key) && phone[built]);
}

/** `phone` with `key` set to `isOn`, and off whatever builds on a switch that is off. */
export function withSwitch<T extends Switches>(phone: T, key: PhoneSwitch, isOn: boolean): T {
  const next = { ...phone, [key]: isOn };
  next.canAnswer = next.canAnswer && next.canSend;
  next.canUseFullAccess = next.canUseFullAccess && next.canAnswer;
  next.canUseTerminal = next.canUseTerminal && next.canUseFullAccess;
  next.canStartStop = next.canStartStop && next.canSend;
  return next;
}

/** How much a phone may do, from looking only to the terminal, for its line in the list. */
export type PhoneLevel = 'viewOnly' | 'send' | 'sendAndAnswer' | 'fullAccess' | 'terminal';

export function phoneLevel(phone: Switches): PhoneLevel {
  if (!phone.canSend) return 'viewOnly';
  if (!phone.canAnswer) return 'send';
  if (!phone.canUseFullAccess) return 'sendAndAnswer';
  return phone.canUseTerminal ? 'terminal' : 'fullAccess';
}
