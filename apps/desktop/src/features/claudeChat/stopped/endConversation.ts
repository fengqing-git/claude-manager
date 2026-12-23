// The end of a chat tab's conversation, as the tab shows it. The daemon says it on the
// conversation's stream and the session's own end on the terminal's, in either order: what was
// said stays on screen over both. A `claude` that goes on without its conversation (the engine
// failed, not the session) has only its terminal to show, which comes up instead.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { UnavailableReason } from '../chatModel';
import { useChatStore } from '../chatStore';
import { logChatTab } from '../sessionLog';
import { withView } from '../viewer/daemonState';
import { changeDaemonChat, daemonChatOf, withViewer } from '../viewer/daemonStore';
import { endViewer } from '../viewer/viewerOver';
import { endView, fallBackView } from '../viewer/viewState';
import { hasConversation } from './endedChat';

/** Both ends come at about the same time: a session still there after this long goes on. */
export const LIVES_ON_MS = 1000;

export function endConversation(tabId: string, reason: UnavailableReason): void {
  const stays = hasConversation(useChatStore.getState().chats[tabId]);
  changeDaemonChat(tabId, (state) =>
    withView(withViewer(state, endViewer(state.viewer, Date.now())), (view) =>
      stays ? endView(view, reason) : fallBackView(view, reason),
    ),
  );
  if (stays) followSession(tabId, reason);
}

/** Shows the terminal once the tab's session has gone on for a while; done when that ends too. */
function followSession(tabId: string, reason: UnavailableReason): void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const look = () => {
    const tab = useTerminalStore.getState().tabs[tabId];
    const isDone =
      !tab || tab.phase === 'exited' || daemonChatOf(tabId)?.view.phase !== 'unavailable';
    const goesOn = !isDone && tab.phase === 'ready' && !tab.endedByStop;
    if (isDone) stop();
    if (goesOn) timer ??= setTimeout(showTerminal, LIVES_ON_MS);
    else {
      clearTimeout(timer);
      timer = undefined;
    }
  };
  const showTerminal = () => {
    stop();
    // Another conversation may have begun in the tab.
    if (daemonChatOf(tabId)?.view.phase !== 'unavailable') return;
    logChatTab(tabId, 'a chat tab on the daemon engine fell back to the terminal', { reason });
    changeDaemonChat(tabId, (state) => withView(state, (view) => fallBackView(view, reason)));
  };
  const stop = useTerminalStore.subscribe(look);
  look();
}
