import type { PairedPhone } from '@/ipc/types';
import { missingFor, type PhoneSwitch } from './switchRules';

/**
 * Why a switch can't go on yet: the phone's app can't use the terminal, or what it builds on is
 * off. For the terminal, full access is all there is to say: it brings the rest along.
 */
export function requirementKey(phone: PairedPhone, key: PhoneSwitch) {
  if (key === 'canUseTerminal' && !phone.hasTerminalApp) return 'settings.phone.needs.terminalApp';
  const missing = missingFor(phone, key);
  if (missing.length === 0) return null;
  if (key === 'canUseTerminal') return 'settings.phone.needs.fullAccess';
  if (missing.length > 1) return 'settings.phone.needs.sendAndAnswer';
  return missing[0] === 'canSend' ? 'settings.phone.needs.send' : 'settings.phone.needs.answer';
}

/**
 * Which switches went off along, by what a change can take with it: the terminal goes with full
 * access, full access with answering, all of them and starting and stopping with sending.
 */
export function alsoOffKey(also: readonly PhoneSwitch[]) {
  const has = (key: PhoneSwitch) => also.includes(key);
  if (has('canStartStop')) {
    if (has('canUseTerminal')) return 'settings.phone.alsoOff.allAndTerminal';
    if (has('canUseFullAccess')) return 'settings.phone.alsoOff.all';
    if (has('canAnswer')) return 'settings.phone.alsoOff.answerAndStartStop';
    return 'settings.phone.alsoOff.startStop';
  }
  if (has('canUseTerminal')) {
    if (has('canAnswer')) return 'settings.phone.alsoOff.answerFullAccessAndTerminal';
    if (has('canUseFullAccess')) return 'settings.phone.alsoOff.fullAccessAndTerminal';
    return 'settings.phone.alsoOff.terminal';
  }
  if (also.length > 1) return 'settings.phone.alsoOff.both';
  return also[0] === 'canAnswer'
    ? 'settings.phone.alsoOff.answer'
    : 'settings.phone.alsoOff.fullAccess';
}

/** The line under that notification: what the phone may do now, or what the rest needs. */
export function alsoOffDescription(key: PhoneSwitch) {
  if (key === 'canSend') return 'settings.phone.alsoOff.viewOnly';
  if (key === 'canUseFullAccess') return 'settings.phone.alsoOff.needsFullAccess';
  return 'settings.phone.alsoOff.needsAnswer';
}
