// Why a chat tab's conversation stopped while the app was away, for the tab to say so. When the
// tab carries on, the conversation marks where it went on (`notice` row `host_ended`) and tells
// the same reason on hover.
import type { ChatHostEndedBy } from '@/ipc/types';

const ENDED_KEYS = {
  exited: 'chat.host.ended.exited',
  instance_stopping: 'chat.host.ended.instanceStopping',
  idle: 'chat.host.ended.idle',
  daemon_restarted: 'chat.host.ended.daemonRestarted',
  claude_desktop: 'chat.host.ended.claudeDesktop',
  terminal: 'chat.host.ended.terminal',
} as const satisfies Record<ChatHostEndedBy, string>;

const RESUMED_KEYS = {
  exited: 'chat.host.resumed.exited',
  instance_stopping: 'chat.host.resumed.instanceStopping',
  idle: 'chat.host.resumed.idle',
  daemon_restarted: 'chat.host.resumed.daemonRestarted',
  claude_desktop: 'chat.host.resumed.claudeDesktop',
  terminal: 'chat.host.resumed.terminal',
} as const satisfies Record<ChatHostEndedBy, string>;

const ENDED_BY = Object.keys(ENDED_KEYS) as ChatHostEndedBy[];

/** Tabs whose host had ended when the app came back, by why; until the tab carries on. */
const ended = new Map<string, ChatHostEndedBy>();

export function isEndedBy(value: unknown): value is ChatHostEndedBy {
  return ENDED_BY.some((reason) => reason === value);
}

/** The words for why a conversation stopped; an unknown reason reads as having ended. */
export function hostEndedKey(endedBy: string): (typeof ENDED_KEYS)[ChatHostEndedBy] {
  return isEndedBy(endedBy) ? ENDED_KEYS[endedBy] : ENDED_KEYS.exited;
}

/** The words for where the conversation went on after it stopped, by why it stopped. */
export function hostResumedKey(endedBy: string): (typeof RESUMED_KEYS)[ChatHostEndedBy] {
  return isEndedBy(endedBy) ? RESUMED_KEYS[endedBy] : RESUMED_KEYS.exited;
}

export function noteHostEnded(tabId: string, endedBy: ChatHostEndedBy): void {
  ended.set(tabId, endedBy);
}

/** Why the tab's conversation stopped while the app was away; null when it did not. */
export function hostEndedOf(tabId: string): ChatHostEndedBy | null {
  return ended.get(tabId) ?? null;
}

/** The tab carries on, or closed: the reason is told once, here. */
export function takeHostEnded(tabId: string): ChatHostEndedBy | null {
  const reason = ended.get(tabId) ?? null;
  ended.delete(tabId);
  return reason;
}
