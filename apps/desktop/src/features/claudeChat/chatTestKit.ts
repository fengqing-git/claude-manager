// Test helpers: a tab's conversation as the view reads it, written straight into the store, so a
// component can be shown in any state without a daemon. Only tests import this.
import { type ChatItem, type ChatState, INITIAL_CHAT } from './chatModel';
import { useChatStore } from './chatStore';
import type { ModelChoice } from './modelCatalog';

export const TEST_CLI = '2.1.330';
export const TEST_SESSION = '33333333-2222-4333-8444-555555555555';

/** What the account's Claude Code lists: the tests' own, whatever a real one offers by now. */
export const TEST_MODELS: readonly ModelChoice[] = [
  { value: 'opus', name: 'Opus 5.5', model: 'claude-opus-5-5' },
  { value: 'sonnet', name: 'Sonnet 5.5', model: 'claude-sonnet-5-5' },
  { value: 'fable', name: 'Fable 5.2', model: 'claude-fable-5-2' },
  { value: 'haiku', name: 'Haiku 5.5', model: 'claude-haiku-5-5' },
  { value: 'claude-opus-5', name: 'Opus 5', isOlder: true },
  { value: 'claude-sonnet-5', name: 'Sonnet 5', isOlder: true },
  { value: 'claude-opus-4-8', name: 'Opus 4.8', isOlder: true },
];
export const TEST_EFFORTS: readonly string[] = ['low', 'medium', 'high', 'xhigh', 'max'];

/** The tab shows an open conversation, idle, with `patch` on top. */
export function showChat(tabId: string, patch: Partial<ChatState> = {}): void {
  useChatStore.setState((state) => ({
    chats: {
      ...state.chats,
      [tabId]: {
        ...INITIAL_CHAT,
        phase: 'active',
        pane: 'chat',
        cli: TEST_CLI,
        model: 'claude-opus-5-5',
        effort: 'high',
        modelChoices: TEST_MODELS,
        efforts: TEST_EFFORTS,
        sessionId: TEST_SESSION,
        ...patch,
      },
    },
  }));
}

/** Changes the tab's conversation as the daemon's next events would. */
export function patchChat(tabId: string, patch: Partial<ChatState>): void {
  useChatStore.setState((state) => {
    const chat = state.chats[tabId];
    return chat ? { chats: { ...state.chats, [tabId]: { ...chat, ...patch } } } : state;
  });
}

/** Items added to the end of the tab's conversation. */
export function addItems(tabId: string, ...items: ChatItem[]): void {
  const chat = useChatStore.getState().chats[tabId];
  if (chat) patchChat(tabId, { items: [...chat.items, ...items] });
}

/** A turn starts or ends. */
export function setRunning(tabId: string, isRunning: boolean): void {
  patchChat(tabId, isRunning ? { isRunning, turnStartedAt: Date.now() } : { isRunning });
}

/**
 * The store's view-only actions (a dismissed suggestion, the pane, a card's answer, a turn seen)
 * change `chats` straight away, as the tab's viewer would, for a test that shows no viewer.
 */
export function actAsViewer(): void {
  const change = (tabId: string, next: (chat: ChatState) => Partial<ChatState>) => {
    const chat = useChatStore.getState().chats[tabId];
    if (chat) patchChat(tabId, next(chat));
  };
  useChatStore.setState({
    dismissSuggestion: (tabId) => patchChat(tabId, { suggestion: null }),
    showPane: (tabId, pane) => patchChat(tabId, { pane }),
    setWorktree: (tabId, worktree) => patchChat(tabId, { worktree }),
    setPendingRewind: (tabId, pendingRewind) => patchChat(tabId, { pendingRewind }),
    markSeen: (tabId) => patchChat(tabId, { hasUnseenEnd: false }),
    setRequest: (tabId, id, state, summary) =>
      change(tabId, (chat) => ({
        items: chat.items.map((item) =>
          item.kind === 'request' && item.id === id
            ? { ...item, state, summary: summary ?? item.summary }
            : item,
        ),
      })),
  });
}
