// A conversation the daemon could no longer run, or that ended: the tab goes on as its terminal.
// Where the engine itself failed, the tab offers to start the conversation again, taking it up
// where it was.
import { create } from 'zustand';
import type { ChatEndReason } from '@/gen/proto';
import { useChatStore } from '../chatStore';
import { logChatTab } from '../sessionLog';
import { forgetCloseAsk } from '../worktree/worktreeClose';
import { dropLink } from './daemonLink';
import { withView } from './daemonState';
import { changeDaemonChat } from './daemonStore';
import { fallBackView, unavailableReason } from './viewState';

export const useEngineFailures = create<{ tabs: Readonly<Record<string, true>> }>()(() => ({
  tabs: {},
}));

export function hasEngineFailed(tabId: string): boolean {
  return useEngineFailures.getState().tabs[tabId] === true;
}

export function forgetEngineFailure(tabId: string): void {
  useEngineFailures.setState((state) => {
    if (!state.tabs[tabId]) return state;
    const { [tabId]: _gone, ...tabs } = state.tabs;
    return { tabs };
  });
}

/** The conversation is over for this tab: what the daemon said is why. */
export function endedByEngine(tabId: string, reason: ChatEndReason): void {
  if (!useChatStore.getState().viewers[tabId]) return;
  logChatTab(tabId, 'a chat tab on the daemon engine fell back to the terminal', { reason });
  // A question about closing the tab was about the session that just ended.
  forgetCloseAsk(tabId);
  dropLink(tabId);
  // Said first: the bar over the terminal tells it, in place of the tab's usual notice.
  if (reason === 'failed' || reason === 'unsupported' || reason === 'unknown') {
    useEngineFailures.setState((state) => ({ tabs: { ...state.tabs, [tabId]: true } }));
  }
  changeDaemonChat(tabId, (state) =>
    withView(state, (view) =>
      view.phase === 'unavailable' ? view : fallBackView(view, unavailableReason(reason)),
    ),
  );
}
