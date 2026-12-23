import { createContext } from 'react';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot } from '@/ipc/queries';

/** The tab whose conversation is read, for a row above it that says what is out of reach. */
export const ReadTab = createContext('');

/** What it takes to see more of a conversation that is over than this window holds of it. */
export function EndedPast({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const state = useInstanceBySlot(slot ?? -1)?.status.state.kind;
  const isUp = state === 'running' || state === 'starting';
  return t(isUp ? 'chat.stopped.afterContinue' : 'chat.stopped.afterStart');
}
