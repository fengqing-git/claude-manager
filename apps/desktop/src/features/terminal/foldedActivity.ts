import { useShallow } from 'zustand/react/shallow';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { type TabActivity, tabActivityOf } from '@/features/claudeChat/tabActivity';
import { useTerminalStore } from './terminalStore';

const URGENCY: readonly TabActivity[] = ['waiting', 'working', 'unseen'];

/** The mark that matters most: an answer wanted, then work going on, then news. */
export function mostUrgent(activities: readonly (TabActivity | null)[]): TabActivity | null {
  return URGENCY.find((activity) => activities.includes(activity)) ?? null;
}

/**
 * What the most pressing of these tabs is up to, as their own rows would show it: only a
 * session that is up has a turn to tell of, and the tab on screen has no news.
 */
export function useFoldedActivity(ids: readonly string[]): TabActivity | null {
  const live = useTerminalStore(
    useShallow((state) => ids.filter((id) => state.tabs[id]?.phase === 'ready')),
  );
  const onScreen = useTerminalStore((state) => {
    const slot = live[0] === undefined ? undefined : state.tabs[live[0]]?.slot;
    return slot === undefined ? null : (state.active[slot] ?? null);
  });
  return useChatStore((state) =>
    mostUrgent(
      live.map((id) => {
        const activity = tabActivityOf(state.chats[id]);
        return activity === 'unseen' && id === onScreen ? null : activity;
      }),
    ),
  );
}
