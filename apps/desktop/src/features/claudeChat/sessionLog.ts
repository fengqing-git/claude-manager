// What became of chat tabs' sessions, written to gui.log beside the background service's logs so
// a report of a conversation that dropped can be traced. Never a title, a path or what was said.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { detectHost } from '@/lib/platform';
import { isSubSessionTab } from './subSession/subSessionStore';

type Fields = Record<string, string | number | boolean>;

function describeTab(tabId: string): Fields {
  const tab = useTerminalStore.getState().tabs[tabId];
  return {
    sub_session: tab !== undefined && isSubSessionTab(tab),
    holds_session: tab?.resume !== undefined,
  };
}

/** One line in gui.log about a chat tab; nothing outside the desktop app. */
export function logChatTab(tabId: string, message: string, fields: Fields = {}): void {
  if (detectHost() !== 'tauri') return;
  const all = { ...describeTab(tabId), ...fields };
  const line = `${message} ${Object.entries(all)
    .map(([key, value]) => `${key}=${value}`)
    .join(' ')}`;
  void import('@tauri-apps/plugin-log').then(({ warn }) => warn(line)).catch(() => {});
}
