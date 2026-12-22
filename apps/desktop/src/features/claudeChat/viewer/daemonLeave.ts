// A tab lets go of the daemon's conversation: it closed.
import { forgetAttachmentsNotKept } from './attachmentsNotKept';
import { dropDaemonPort } from './daemonAsk';
import { forgetFills } from './daemonContent';
import { dropLink } from './daemonLink';
import { forgetDaemonTab } from './daemonTabs';
import { forgetEngineFailure } from './engineFailure';
import { forgetWaitingPutBack } from './waitingPutBack';

/** The tab closed. */
export function forgetDaemonChat(tabId: string): void {
  dropLink(tabId);
  dropDaemonPort(tabId);
  forgetFills(tabId);
  forgetEngineFailure(tabId);
  forgetWaitingPutBack(tabId);
  forgetAttachmentsNotKept(tabId);
  forgetDaemonTab(tabId);
}
