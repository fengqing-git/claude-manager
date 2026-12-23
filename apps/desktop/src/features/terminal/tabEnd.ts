// Why a tab's session ended, for whichever bar says it: the one under its terminal
// (TabStatusBar), or the one where the message box of its conversation was (StoppedBar).
import type { TFunction } from 'i18next';
import { hostEndedKey } from '@/features/claudeChat/hostSeam';
import type { ChatHostRecovery, ChatRecoveryCause } from '@/ipc/types';
import type { HeldEnd, HeldState, TerminalTab } from './terminalStore';

/** Why a held tab's programs went while the app was away; a program that exited says so plainly. */
const INTERRUPTIONS = {
  instance_stopping: 'terminal.held.accountStopped',
  idle: 'terminal.held.idle',
  daemon_restarted: 'terminal.held.serviceRestarted',
  claude_desktop: 'terminal.held.claudeDesktop',
  otherVersion: 'terminal.held.otherVersion',
} as const satisfies Record<Exclude<HeldEnd, 'exited'>, string>;

/** What broke last under a conversation the daemon stopped rebuilding. */
const RECOVERY_CAUSES = {
  runnerFailed: 'chat.recovery.cause.runnerFailed',
  bridgeEnded: 'chat.recovery.cause.bridgeEnded',
  claudeEnded: 'chat.recovery.cause.claudeEnded',
  startFailed: 'chat.recovery.cause.startFailed',
  unknown: 'chat.recovery.cause.unknown',
} as const satisfies Record<ChatRecoveryCause, string>;

export interface TabEndProps {
  tab: Pick<TerminalTab, 'endedByStop' | 'exitCode'> & { id?: string; held?: HeldState };
  /** Why a chat tab's conversation stopped while the app was away, as the chat view tells it. */
  chatEnded?: string | null;
  /** That the daemon stopped rebuilding it after it broke too often. */
  recovery?: ChatHostRecovery | null;
  /** Where the conversation is open is being looked up, before it goes on here. */
  isChecking?: boolean;
  onReopen: () => void;
  onClose: () => void;
}

export interface TabEnd {
  /** Why it ended, in words. */
  message: string;
  /** Nothing is to be said of it but that it ended. */
  isPlain: boolean;
  /** The daemon gave up rebuilding the conversation. */
  isGivenUp: boolean;
  /** Another window has it now. */
  isTakenOver: boolean;
}

export function tabEndOf(
  t: TFunction,
  { tab, chatEnded = null, recovery = null }: Pick<TabEndProps, 'tab' | 'chatEnded' | 'recovery'>,
): TabEnd {
  const { held } = tab;
  const isTakenOver = held?.kind === 'takenOver';
  const says = (message: string, isPlain = false) => ({
    message,
    isPlain,
    isGivenUp: false,
    isTakenOver,
  });
  if (isTakenOver) return says(t('terminal.held.takenOver'));
  if (recovery?.state === 'stopped') {
    const cause = t(RECOVERY_CAUSES[recovery.cause] ?? RECOVERY_CAUSES.unknown);
    const message = t('chat.recovery.stopped', { attempt: recovery.attempt, cause });
    return { ...says(message), isGivenUp: true };
  }
  if (held?.kind === 'ended') {
    if (chatEnded !== null) return says(t(hostEndedKey(chatEnded)));
    if (held.reason !== 'exited') return says(t(INTERRUPTIONS[held.reason]));
  } else {
    if (tab.endedByStop) return says(t('terminal.endedByStop'));
    if (tab.exitCode) return says(t('terminal.exited', { code: tab.exitCode }));
  }
  return says(t('terminal.exitedOk'), true);
}
