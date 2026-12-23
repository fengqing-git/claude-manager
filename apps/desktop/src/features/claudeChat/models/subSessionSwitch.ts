// 「子對話也用這個」: the daemon has every open sub-session of a tab's conversation go on with the
// model and the effort the conversation itself runs with. It answers once each idle one took them,
// which may be a minute and a half later; one toast then says how they all came out.
import { create } from 'zustand';
import { i18n } from '@/i18n';
import { toApiError } from '@/ipc/errors';
import type { ChatRef, ErrorCode } from '@/ipc/types';
import { showToast, type ToastMessage } from '@/ui/Toast';
import { linkOf, onCurrentChat } from '../viewer/daemonLink';
import { type RunsOn, refusedWords, switchWords, unheardWords } from './subSessionWords';

/** Longer than most toasts: these say why. */
const PROBLEM_MS = 10_000;

/**
 * These leave open whether the request came in: the daemon then asked every sub-session at once,
 * and they switch whatever becomes of the connection. Any other error is a refusal, given before
 * one was asked.
 */
const UNHEARD: readonly ErrorCode[] = ['disconnected', 'internal'];

const useUnderWay = create<{ tabs: ReadonlySet<string> }>()(() => ({ tabs: new Set() }));

/** Whether the tab's sub-sessions are being switched already. */
export function useIsSwitchingSubSessions(tabId: string): boolean {
  return useUnderWay((state) => state.tabs.has(tabId));
}

async function switched(tabId: string, runsOn: RunsOn): Promise<ToastMessage> {
  const t = i18n.t.bind(i18n);
  const link = linkOf(tabId);
  if (!link) return refusedWords(runsOn, t);
  // It goes twice where the connection drops: a refusal of the second says nothing of the first.
  let isUnheard = false;
  const ask = async (chat: ChatRef) => {
    try {
      return await link.calls.switchSubSessions({ chat });
    } catch (cause) {
      isUnheard ||= UNHEARD.includes(toApiError(cause).code);
      throw cause;
    }
  };
  try {
    const { sessions } = await onCurrentChat(link, ask);
    return switchWords(sessions, runsOn, t);
  } catch {
    return isUnheard ? unheardWords(runsOn, t) : refusedWords(runsOn, t);
  }
}

/** `runsOn`: what the menu said they would go on with. One such switch at a time in a tab. */
export async function switchSubSessions(tabId: string, runsOn: RunsOn): Promise<void> {
  const { tabs } = useUnderWay.getState();
  if (tabs.has(tabId)) return;
  useUnderWay.setState({ tabs: new Set([...tabs, tabId]) });
  const message = await switched(tabId, runsOn);
  useUnderWay.setState((state) => ({
    tabs: new Set([...state.tabs].filter((other) => other !== tabId)),
  }));
  showToast(
    { ...message, leavesBoxFree: true, waitsForSomebody: true },
    message.tone === 'warn' ? { timeout: PROBLEM_MS } : {},
  );
}
