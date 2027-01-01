import { providerOf } from '@/features/claudeChat/provider';
import type { Work } from '@/features/continueInDesktop/work';
import { goBackToChat, goOnInTerminal, openAfterAsking } from '../besideChat';
import { chatOf } from '../conversationSides';
import type { TerminalTab } from '../terminalStore';
import { StopDialog } from './StopDialog';
import { isAtWork, useStopAsk, workIn } from './workToStop';

const UNKNOWN: Work = { kind: 'busy', tasks: 0, queued: 0, button: null };

/**
 * Asks before what the conversation does here is cut off for a terminal: over the chat, or over
 * the terminal that the background service would not open for it.
 */
export function StopAsk({ tab }: { tab: TerminalTab }) {
  const isAsked = useStopAsk((state) => state.tabId === tab.id);
  const { continues, phase, error } = tab;
  const isRefused = continues !== undefined && phase === 'failed' && isAtWork(error);
  const chat = isRefused ? chatOf(tab)?.id : tab.id;
  const work = isAsked || isRefused ? (workIn(chat ?? '') ?? UNKNOWN) : null;
  const put = () => useStopAsk.setState({ tabId: null });
  return (
    <StopDialog
      work={work}
      provider={providerOf(continues?.provider ?? tab.provider)}
      onStop={() => {
        put();
        if (isRefused) openAfterAsking(tab.id);
        else goOnInTerminal(tab.id, true);
      }}
      onCancel={() => {
        put();
        if (isRefused) goBackToChat(tab.id);
      }}
    />
  );
}
