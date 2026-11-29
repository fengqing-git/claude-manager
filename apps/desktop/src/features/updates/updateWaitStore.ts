import { create } from 'zustand';
import type { ChatInProgress } from './chatsInProgress';
import { IDLE, startWaiting, type UpdateWait } from './updateWait';

/**
 * The wait for turns to end before updating, while this window is open. Never saved: quitting
 * the app or reloading the page ends it, and the next launch shows the update as it stands.
 */
const useUpdateWaitStore = create<{ wait: UpdateWait }>(() => ({ wait: IDLE }));

export function useUpdateWait(): UpdateWait {
  return useUpdateWaitStore((state) => state.wait);
}

export function currentUpdateWait(): UpdateWait {
  return useUpdateWaitStore.getState().wait;
}

export function setUpdateWait(wait: UpdateWait): void {
  if (useUpdateWaitStore.getState().wait !== wait) useUpdateWaitStore.setState({ wait });
}

/** 「這一輪結束後再更新」: waits for the turns at work in `chats` now. */
export function waitForTurns(
  version: string,
  isRequired: boolean,
  chats: readonly ChatInProgress[],
): void {
  setUpdateWait(startWaiting(version, isRequired, chats, Date.now()));
}

export function cancelUpdateWait(): void {
  setUpdateWait(IDLE);
}

/** As a new launch of the app starts: nothing waits. */
export function resetUpdateWait(): void {
  useUpdateWaitStore.setState({ wait: IDLE });
}
