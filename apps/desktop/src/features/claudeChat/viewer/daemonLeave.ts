// A tab lets go of the daemon's engine: it closed, or its conversation starts again on the app's
// own. Nothing here touches a tab that never ran on the daemon's engine.
import { useChatStore } from '../chatStore';
import { forgetAppRequests } from './daemonAppRequests';
import { dropDaemonPort } from './daemonAsk';
import { forgetFills } from './daemonContent';
import { dropLink, linkOf } from './daemonLink';
import { forgetEngineFailure } from './engineFailure';
import { forgetEngine, isDaemonTab, noteEngine } from './engineSwitch';
import { forgetWaitingPutBack } from './waitingPutBack';

function letGo(tabId: string): void {
  dropLink(tabId);
  dropDaemonPort(tabId);
  forgetAppRequests(tabId);
  forgetFills(tabId);
  forgetEngineFailure(tabId);
}

/**
 * The tab starts on the app's own engine: what it shows stays until that engine's chat begins,
 * which hands the words of what waited back to the box, with this window's own pictures.
 */
export function leaveDaemonEngine(tabId: string): void {
  if (!isDaemonTab(tabId) && !linkOf(tabId)) return;
  letGo(tabId);
  noteEngine(tabId, 'app');
  useChatStore.setState((state) => {
    if (!state.viewers[tabId]) return state;
    const { [tabId]: _viewer, ...viewers } = state.viewers;
    const chat = state.chats[tabId];
    if (!chat) return { viewers };
    const waiting = chat.waiting.map((entry) => ({
      ...entry,
      images: entry.images.filter((image) => image.file.size > 0),
    }));
    return { viewers, chats: { ...state.chats, [tabId]: { ...chat, waiting } } };
  });
}

/** The tab closed. */
export function forgetDaemonChat(tabId: string): void {
  letGo(tabId);
  forgetWaitingPutBack(tabId);
  forgetEngine(tabId);
}
