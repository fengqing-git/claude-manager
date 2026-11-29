// Approving a plan and choosing the mode the work goes on in. The CLI's answer to a plan carries
// no mode (a PreToolUse `allow` has no permission update), so once the plan call has ended well the
// mode is switched the way the menu switches it, with the CLI's own keys.
import { readTerminalTail } from '@/features/terminal/terminalRegistry';
import { answerRequest } from '../bridgeSession';
import type { ChatItem, ChatState } from '../chatModel';
import { useChatStore } from '../chatStore';
import { switchMode } from '../modeControl';
import { parseMode } from '../modeFooter';
import * as daemon from '../viewer/daemonChat';
import { isDaemonTab } from '../viewer/engineSwitch';

export type PlanFollowMode = 'auto' | 'acceptEdits' | 'default';

export const PLAN_FOLLOW_MODES: readonly PlanFollowMode[] = ['auto', 'acceptEdits', 'default'];

/** The whole switch, from the approval on; past it the person is told to switch themselves. */
const SWITCH_WAIT_MS = 15_000;
/** The CLI redraws its footer a moment after it leaves plan mode. */
const FOOTER_WAIT_MS = 2000;
const POLL_MS = 100;
const FOOTER_ROWS = 6;

const sleep = (milliseconds: number) =>
  new Promise((resolve) => window.setTimeout(resolve, milliseconds));

/** The mode the tab was in before plan mode when it is one of the three, else accept edits. */
export function defaultPlanFollowMode(tabId: string): PlanFollowMode {
  const before = useChatStore.getState().chats[tabId]?.modeBeforePlan;
  return PLAN_FOLLOW_MODES.find((mode) => mode === before) ?? 'acceptEdits';
}

/** The plan call's own row: the newest of its tool before the request, else the first after it. */
function planCall(items: readonly ChatItem[], index: number, tool: string): ChatItem | undefined {
  const isCall = (item: ChatItem) => item.kind === 'tool' && item.tool === tool;
  return items.slice(0, index).findLast(isCall) ?? items.slice(index + 1).find(isCall);
}

/** Whether the approved plan went through: true, false, or null while its call still runs. */
function outcome(chat: ChatState | undefined, itemId: string): boolean | null {
  if (!chat) return false;
  const index = chat.items.findIndex((item) => item.id === itemId);
  const request = chat.items[index];
  if (request?.kind !== 'request' || request.state !== 'allowed' || request.settled) return false;
  const call = planCall(chat.items, index, request.tool);
  if (call?.kind !== 'tool' || call.state === 'running') return null;
  return call.state === 'done';
}

function planEnded(tabId: string, itemId: string): Promise<boolean> {
  return new Promise((resolve) => {
    const now = outcome(useChatStore.getState().chats[tabId], itemId);
    if (now !== null) {
      resolve(now);
      return;
    }
    const unsubscribe = useChatStore.subscribe((state) => {
      const next = outcome(state.chats[tabId], itemId);
      if (next === null) return;
      unsubscribe();
      resolve(next);
    });
  });
}

async function footerLeftPlan(tabId: string): Promise<void> {
  for (let waited = 0; waited < FOOTER_WAIT_MS; waited += POLL_MS) {
    const mode = parseMode(readTerminalTail(tabId, FOOTER_ROWS));
    if (mode !== null && mode !== 'plan') return;
    await sleep(POLL_MS);
  }
}

/**
 * Approves the plan, then, once its call has ended without error and nothing beneath overruled
 * it, switches to `mode`. A switch that fails or takes too long leaves a notice.
 */
export async function approvePlan(
  tabId: string,
  itemId: string,
  mode: PlanFollowMode,
): Promise<'done' | 'mode_failed' | 'not_switched'> {
  if (isDaemonTab(tabId)) {
    // The daemon switches the mode itself once the plan's call has ended.
    daemon.approvePlan(tabId, itemId, mode);
    return 'done';
  }
  const store = useChatStore.getState();
  store.setPlanMode(tabId, itemId, mode);
  answerRequest(tabId, itemId, 'allow');
  let timer = 0;
  let isLate = false;
  const deadline = new Promise<'timeout'>((resolve) => {
    timer = window.setTimeout(() => {
      isLate = true;
      resolve('timeout');
    }, SWITCH_WAIT_MS);
  });
  const switched = (async () => {
    if (!(await planEnded(tabId, itemId))) return 'not_switched' as const;
    await footerLeftPlan(tabId);
    // Once the person was told to switch themselves, no key is pressed behind their back.
    if (isLate) return 'failed' as const;
    return (await switchMode(tabId, mode)) === 'done' ? ('done' as const) : ('failed' as const);
  })();
  const result = await Promise.race([switched, deadline]);
  window.clearTimeout(timer);
  if (result === 'done' || result === 'not_switched') return result;
  if (useChatStore.getState().chats[tabId]) {
    useChatStore.getState().notify(tabId, 'plan_mode_failed', mode);
  }
  return 'mode_failed';
}
