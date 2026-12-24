// Approving a plan and choosing the mode the work goes on in. The CLI's answer to a plan carries
// no mode, so once the plan's call has ended well the daemon switches it with the CLI's own keys
// (`stage2.md`, `Answer Plan{approve{then}}`); a switch that fails leaves a notice.
import { useChatStore } from '../chatStore';
import * as daemon from '../viewer/daemonChat';

export type PlanFollowMode = 'auto' | 'acceptEdits' | 'default';

export const PLAN_FOLLOW_MODES: readonly PlanFollowMode[] = ['auto', 'acceptEdits', 'default'];

/**
 * The mode the tab was in before plan mode when it is one of the three, else accept edits. No
 * switch leads back to `dontAsk`: manual approval is the one that loosens it least.
 */
export function defaultPlanFollowMode(tabId: string): PlanFollowMode {
  const before = useChatStore.getState().chats[tabId]?.modeBeforePlan;
  if (before === 'dontAsk') return 'default';
  return PLAN_FOLLOW_MODES.find((mode) => mode === before) ?? 'acceptEdits';
}

/** Approves the plan, to go on in `mode` once its call has ended. */
export function approvePlan(tabId: string, itemId: string, mode: PlanFollowMode): void {
  daemon.approvePlan(tabId, itemId, mode);
}
