// A conversation the daemon had to start again never comes back with full access by itself
// (`supervisor.rs`, `go_on_as`): the person hears so where it happened, or they would only wonder
// why Claude asks again.
import type { NoticeCode } from '../chatModel';
import { useChatStore } from '../chatStore';
import type { DaemonChatState } from './daemonState';
import { daemonChatOf } from './daemonStore';
import { isSameChat } from './decode';

const CODE: NoticeCode = 'full_access_ended';

/**
 * Tells it once a snapshot took the place of what the tab `held` before. Started again and again,
 * a conversation says it at the newest start, as long as it goes on in the mode that names.
 */
export function noteFullAccessEnded(tabId: string, held: DaemonChatState | null): void {
  const now = daemonChatOf(tabId)?.viewer;
  if (!held || !now || held.viewer.epoch === null || held.viewer.epoch === now.epoch) return;
  if (!isSameChat(held.viewer.chat, now.chat)) return;
  const { mode } = now.controls;
  if (mode === undefined || mode === 'bypass' || mode === 'unknown') return;
  const { controls } = held.viewer;
  // On its way out of full access by the person's own choice, there is nothing to tell.
  const isLost = controls.mode === 'bypass' && controls.switching?.mode === undefined;
  const isTold = held.notices.some(({ code, detail }) => code === CODE && detail === mode);
  if (isLost || isTold) useChatStore.getState().notify(tabId, CODE, mode);
}
