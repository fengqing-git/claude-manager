// A chat tab on the daemon's engine, as the rest of the chat reaches it (`stage2.md`, 前端): how
// it starts and is taken up again, its watch, and each of the person's actions. The chat's own
// modules hand an action here when the tab runs on this engine, and keep doing it themselves
// when it runs on the app's.
import type { ChatPane } from '../chatModel';
import { useChatStore } from '../chatStore';
import { noteRecordChange } from '../hosting/recordSignals';
import { linkOf } from './daemonLink';

export { daemonPort, detachDaemonPort, detachedPortSettled } from './daemonAsk';
export {
  answerInTerminal,
  answerQuestion,
  answerRequest,
  answerWithOption,
  approvePlan,
  canSkipQuestions,
  stop,
} from './daemonCommands';
export { fetchImage, fillContent } from './daemonContent';
export {
  reconnectMcp,
  refresh,
  stopTask,
  switchEffort,
  switchFast,
  switchMode,
  switchModel,
  switchOutputStyle,
  switchUltracode,
} from './daemonControls';
export { forgetDaemonChat, leaveDaemonEngine } from './daemonLeave';
export { discard, sendDraft, sendMessage, sendNow, takeBack, takeBackAll } from './daemonQueue';
export { isStartable, startDaemonTab, watchDaemonHost } from './daemonStart';
export { showEarlier, watchChat } from './daemonWatch';
export { isDaemonTab } from './engineSwitch';

/** The person saw how the conversation stands: its "not seen" goes, for every viewer. */
export function markSeen(tabId: string): void {
  useChatStore.getState().markSeen(tabId);
  const link = linkOf(tabId);
  if (link) void link.calls.seen({ chat: link.chat }).catch(() => {});
}

/** Chat or terminal: cards stay in the chat either way, until answered in the terminal. */
export function showPane(tabId: string, pane: ChatPane): void {
  useChatStore.getState().showPane(tabId, pane);
  noteRecordChange(tabId);
}
