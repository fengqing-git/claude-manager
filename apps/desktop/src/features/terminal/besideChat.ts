// The terminal beside a chat, for an agent whose conversations have no terminal of their own
// (`claudeChat/provider.ts`): a tab in which its own program goes on with the conversation. To the
// person they are the two sides of one conversation (`conversationSides.ts`). Codex has it open in
// both, so what is said or answered in either shows in the other. An agent that does not share its
// conversations has it open in one of them at a time: the chat ends as the terminal begins, and
// goes on once that is over (`inTerminal/`).
import { useMemo } from 'react';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { hostPath } from '@/features/claudeChat/fileLinks';
import {
  hasTerminal,
  providerOf,
  resumeCommand,
  sharesConversations,
} from '@/features/claudeChat/provider';
import { isLiveTab } from '@/features/sidebar/sidebarTree';
import type { SessionKind } from '@/ipc/types';
import { sessionToReopen } from './closedConversations';
import { chatOf, terminalOf } from './conversationSides';
import { agreeFor } from './inTerminal/agreement';
import { askBack } from './inTerminal/whereabouts';
import { useStopAsk, workIn } from './inTerminal/workToStop';
import { closeTab, closeTabByPerson, openTerminalTab } from './tabActions';
import { type TerminalTab, useTerminalStore } from './terminalStore';

/** What the tab's terminal runs. */
export function programOf({
  kind,
  cwd,
  continues,
}: Pick<TerminalTab, 'kind' | 'cwd' | 'continues'>): {
  kind: SessionKind;
  cwd: string;
  command?: readonly string[];
} {
  if (!continues) return { kind, cwd };
  const { provider, session, folder } = continues;
  return { kind, cwd: folder, command: resumeCommand(provider, session) };
}

/** `chatOf`, as it is now; null too for a tab that is no such terminal. */
export function useChatBeside(tab: TerminalTab): TerminalTab | null {
  const chat = useChatStore(() => chatOf(tab)?.id);
  return useTerminalStore((state) => state.tabs[chat ?? chatOf(tab)?.id ?? ''] ?? null);
}

/**
 * The tab a heading goes by: for a terminal beside a chat that chat's, or, with none open, one as
 * it would be; any other tab itself.
 */
export function useNamingTab(tab: TerminalTab): TerminalTab {
  const chat = useChatBeside(tab);
  return useMemo(() => {
    const { continues, ...rest } = tab;
    if (!continues) return tab;
    const { provider, session } = continues;
    return chat ?? { ...rest, id: '', kind: 'claude', provider, resume: session };
  }, [tab, chat]);
}

/** Whether `goOnInTerminal` has something to go on with in this tab. */
export function useCanGoOnInTerminal(tab: TerminalTab): boolean {
  const isKnown = useChatStore(() => sessionToReopen(tab) !== null);
  return isKnown && !hasTerminal(tab.provider);
}

/**
 * Goes on with the chat tab's conversation in a terminal beside it: the one it has, else a new one.
 * Where the chat ends for that, the person is asked before anything is cut off, and `hasAgreed`.
 */
export function goOnInTerminal(tabId: string, hasAgreed = false): void {
  const { tabs, activateTab } = useTerminalStore.getState();
  const tab = tabs[tabId];
  const session = tab ? sessionToReopen(tab) : null;
  if (!tab || !session) return;
  const { slot, cwd } = tab;
  const known = terminalOf(slot, session);
  if (known && isLiveTab(known)) {
    activateTab(slot, known.id);
    return;
  }
  if (!hasAgreed && !sharesConversations(tab.provider) && workIn(tabId)) {
    useStopAsk.setState({ tabId });
    return;
  }
  // Started in another folder than the conversation's, the program would ask which one to use.
  const works = useChatStore.getState().chats[tabId]?.sessionCwd;
  const folder = works ? hostPath(works, cwd) : cwd;
  const opened = openTerminalTab(slot, 'shell', cwd, {
    continues: { provider: providerOf(tab.provider), session, folder },
    after: known?.id ?? tabId,
  });
  if (hasAgreed) agreeFor(opened);
  if (known) closeTab(known.id);
}

/** Opens such a terminal again, which was refused while the chat still works: the person agreed. */
export function openAfterAsking(tabId: string): void {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab?.continues) return;
  const { slot, cwd, continues } = tab;
  agreeFor(openTerminalTab(slot, 'shell', cwd, { continues, after: tabId }));
  closeTab(tabId);
}

/**
 * Back from such a terminal to the conversation's chat, opened again if it is closed. The terminal
 * stays, out of sight, while it runs; one that ended goes, as nothing leads back to it, and so
 * does one that has the conversation to itself.
 */
export function goBackToChat(tabId: string): void {
  const { tabs, activateTab } = useTerminalStore.getState();
  const tab = tabs[tabId];
  if (!tab?.continues) return;
  const chat = chatOf(tab);
  const { provider, session } = tab.continues;
  const isAlone = !sharesConversations(provider);
  if (chat) {
    if (isAlone && !isLiveTab(chat)) askBack(chat.id);
    activateTab(tab.slot, chat.id);
  } else {
    openTerminalTab(tab.slot, 'claude', tab.cwd, { chat: true, provider, resume: session });
  }
  if (isAlone || !isLiveTab(tab)) closeTab(tabId);
}

/** Closes such a terminal alone; its agent goes on without it, and the chat comes back on screen. */
export function closeTerminal(tabId: string): void {
  const { tabs, active, activateTab } = useTerminalStore.getState();
  const tab = tabs[tabId];
  const chat = tab ? chatOf(tab) : null;
  if (!tab || !chat) {
    closeTabByPerson(tabId);
    return;
  }
  if (active[tab.slot] === tabId) activateTab(tab.slot, chat.id);
  closeTab(tabId);
}
