import type { CrewGoalWaiting } from '@/ipc/types';

/**
 * When the lead of a goal that waits is started again by itself: its sandbox was too busy to get
 * Claude Code ready in time, and nothing else is wrong.
 */
export function triedAgainAt(waiting: CrewGoalWaiting | undefined): string | undefined {
  return waiting?.reason === 'claude_not_ready' ? waiting.until : undefined;
}
