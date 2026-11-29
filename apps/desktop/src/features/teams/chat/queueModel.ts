// What 監工's conversation holds back, and whether its Claude Code took the conversation up yet,
// read from what the chat already holds of it (its viewer: status, desktop frame and queue).

import { useChatStore } from '@/features/claudeChat/chatStore';
import type { ChatViewer } from '@/features/claudeChat/viewer/viewerTypes';

/** Keys of the daemon's own sends (`lead/start.rs`): a goal's first message, carried messages. */
const LEAD_KEY = 'lead-';
/** The daemon's team news, which is no message of the person's. */
const NEWS_KEY = 'news-';

/**
 * - `starting`: the conversation runs but its Claude Code has not said hello yet (its folder
 *   trust prompt, its start): the daemon holds every message in the queue meanwhile.
 * - `ready`: Claude Code took it up.
 * - `unknown`: nothing says yet (no snapshot, or it ended).
 */
export type LeadReadiness = 'starting' | 'ready' | 'unknown';

/**
 * Claude Code is ready once its plugin said hello to the daemon, which the desktop frame shows
 * as the plugin's version (the plugin always sends it), or once a turn runs. Before that a
 * desktop frame without the version, or messages held in the queue, mean it is starting.
 */
export function leadReadinessOf(viewer: ChatViewer | undefined): LeadReadiness {
  if (!viewer || viewer.epoch === null || !viewer.status.isLive) return 'unknown';
  if (viewer.status.turnStartedAt !== undefined) return 'ready';
  if (viewer.desktop?.org.pluginVersion !== undefined) return 'ready';
  if (viewer.desktop === null && viewer.queue.length === 0) return 'unknown';
  return 'starting';
}

export function useLeadReadiness(chatKey: string): LeadReadiness {
  return useChatStore((state) => leadReadinessOf(state.viewers[chatKey]?.viewer));
}

/** A queued entry the person sees as theirs: what they sent, and the goal's own first message. */
export function isShownEntry(key: string | undefined): boolean {
  return !key?.startsWith(NEWS_KEY);
}

/**
 * Only the person's own sends go back: an entry the daemon sent (the goal's first message, or
 * what it carried over) that left the queue counts as delivered to it, so withdrawing it would
 * drop the goal's words without the daemon sending them again.
 */
export function isWithdrawable(key: string | undefined): boolean {
  return key !== undefined && !key.startsWith(LEAD_KEY) && !key.startsWith(NEWS_KEY);
}
