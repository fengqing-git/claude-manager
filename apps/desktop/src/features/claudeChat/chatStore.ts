import { create } from 'zustand';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type {
  ChatItem,
  ChatMode,
  ChatPane,
  ChatState,
  CliTitle,
  NoticeCode,
  PermissionState,
  QueuedPrompt,
  SessionModes,
  UnavailableReason,
} from './chatModel';
import {
  addNotice,
  addOwnPrompt,
  announceWorktree,
  applyBridgeMessage,
  fallBack,
  INITIAL_CHAT,
  markRequest,
  seedHistory,
  showPane,
  setMode as withMode,
} from './chatModel';
import { restoreWaiting } from './draft/draftStore';
import { releaseImage } from './kit/imageBlobs';
import type { OrgStatus } from './org/orgStatus';
import type { PlanFollowMode } from './plan/planFollowUp';
import type { BridgeMessage } from './protocol';
import type { RewindPoint } from './rewind/rewindActions';
import { setBranch } from './tasks/taskModel';
import {
  addLocalNotice,
  type DaemonChatState,
  markAnswering,
  seeViewer,
  withView,
} from './viewer/daemonState';
import {
  dismissViewSuggestion,
  fallBackView,
  setViewCliTitle,
  setViewDraft,
  setViewRewind,
  setViewWorktree,
  showViewPane,
} from './viewer/viewState';
import type { SessionWorktree } from './worktree/worktreeModel';

interface ChatStore {
  chats: Record<string, ChatState>;
  /**
   * Tabs on the daemon's engine: what their `chats` entry is made from. Every change to one goes
   * through `putViewer`, and the app's own reducer never touches it.
   */
  viewers: Record<string, DaemonChatState>;
  putViewer(tabId: string, viewer: DaemonChatState): void;
  changeViewer(tabId: string, change: (viewer: DaemonChatState) => DaemonChatState): void;
  /** What each account's tabs last learned of its organization, by slot. Not saved. */
  orgBySlot: Record<string, OrgStatus>;
  /** A fresh chat, in `mode` when the tab's `claude` starts in one. Messages still waiting go back to the box. */
  begin(tabId: string, mode?: ChatMode): void;
  waitForPlugin(tabId: string, cli: string | null): void;
  activate(
    tabId: string,
    cli: string,
    model: string | null,
    effort: string | null,
    sessionId?: string | null,
  ): void;
  expectHistory(tabId: string): void;
  setHasDraft(tabId: string, hasDraft: boolean): void;
  /** The person typed, sent or pressed Esc: the suggested prompt is no longer offered. */
  dismissSuggestion(tabId: string): void;
  seedHistory(
    tabId: string,
    past: readonly ChatItem[],
    isPartial: boolean,
    didFail: boolean,
    from?: string,
  ): void;
  receive(tabId: string, message: BridgeMessage): void;
  addPrompt(tabId: string, text: string): void;
  addSentImages(tabId: string, previews: readonly string[]): void;
  /** `at`: when it happened, for a notice that tells it. */
  notify(tabId: string, code: NoticeCode, detail: string, at?: number): void;
  setRequest(tabId: string, id: string, state: PermissionState, summary?: string): void;
  showPane(tabId: string, pane: ChatPane): void;
  clearAttention(tabId: string): void;
  /** Whether a menu this view cannot show holds the terminal (`ChatState.terminalMenu`). */
  setTerminalMenu(tabId: string, isOpen: boolean): void;
  setMode(tabId: string, mode: ChatMode): void;
  setSwitchingEffort(tabId: string, effort: string | null): void;
  setSwitchingModel(tabId: string, model: string | null): void;
  /** The model this app named for the session, in its exact spelling (`ChatState.pickedModel`). */
  setPickedModel(tabId: string, model: string | null): void;
  setModelRead(tabId: string, read: ChatState['modelRead']): void;
  setModelChoices(tabId: string, choices: ChatState['modelChoices']): void;
  setUltracode(tabId: string, isOn: boolean): void;
  setUltracodeSwitching(tabId: string, isSwitching: boolean): void;
  askUltracode(tabId: string): void;
  /** Where the session's directory is: a linked worktree, or null. */
  setWorktree(tabId: string, worktree: SessionWorktree | null): void;
  announceWorktree(tabId: string, row: Parameters<typeof announceWorktree>[1]): void;
  /** The bridge's word on the worktree a subagent works in. */
  setTaskBranch(tabId: string, agent: string, branch: string): void;
  /** The waiting list, changed as `change` says; the queue module owns what goes in and out. */
  updateWaiting(
    tabId: string,
    change: (waiting: readonly QueuedPrompt[]) => readonly QueuedPrompt[],
  ): void;
  /** No longer awaiting also forgets that the prompt came from the waiting list. */
  setAwaitingTurn(tabId: string, isAwaiting: boolean): void;
  /** A batch from the waiting list goes to the CLI: busy until its turn, and its row says so. */
  handOverQueued(tabId: string): void;
  setPlanMode(tabId: string, id: string, mode: PlanFollowMode): void;
  /** What an answered card showed that only the app knew, put back after a rejoin. */
  restoreCardChoice(
    tabId: string,
    id: string,
    choice: { planMode?: PlanFollowMode; summary?: string },
  ): void;
  setPendingRewind(tabId: string, point: RewindPoint | null): void;
  /** Whether a turn ended that the tab has not been seen since; a rejoin works it out itself. */
  setHasUnseenEnd(tabId: string, hasUnseenEnd: boolean): void;
  /** What a switch of fast mode or the output style learned, or that one is under way. */
  patchModes(tabId: string, patch: Partial<SessionModes>): void;
  /** The tab has been seen since its last turn ended. */
  markSeen(tabId: string): void;
  /** What Claude Code calls the tab's session; one for another session is not kept. */
  setCliTitle(tabId: string, title: CliTitle): void;
  /** Terminal only from now on; what was waiting goes back to the box. */
  fallBack(tabId: string, reason: UnavailableReason): void;
  /** The tab is gone, and with it what was waiting. */
  remove(tabId: string): void;
}

function releaseWaiting(waiting: readonly QueuedPrompt[]): void {
  for (const entry of waiting) for (const image of entry.images) releaseImage(image.preview);
}

let project: ((viewer: DaemonChatState) => ChatState) | null = null;

/** How a tab on the daemon's engine reads as a `ChatState`; `daemonStore.ts` installs it. */
export function installDaemonProjection(projection: (viewer: DaemonChatState) => ChatState) {
  project = projection;
}

/** Per-tab chat state. Like the tabs themselves it belongs to this window and is not saved. */
export const useChatStore = create<ChatStore>()((set, get) => {
  const withChat = (state: ChatStore, tabId: string, next: ChatState) => {
    const chat = state.chats[tabId];
    const chats = { ...state.chats, [tabId]: next };
    if (next.org === chat?.org) return { chats };
    // A tab that is already closed has no account to speak for.
    const slot = useTerminalStore.getState().tabs[tabId]?.slot;
    return slot === undefined
      ? { chats }
      : { chats, orgBySlot: { ...state.orgBySlot, [String(slot)]: next.org } };
  };
  const update = (tabId: string, change: (chat: ChatState) => ChatState) =>
    set((state) => {
      const chat = state.chats[tabId];
      // The daemon's engine keeps a viewer's tab: only `putViewer` changes it.
      if (!chat || state.viewers[tabId]) return state;
      return withChat(state, tabId, change(chat));
    });
  const putViewer = (tabId: string, viewer: DaemonChatState) =>
    set((state) => {
      if (!project) return state;
      return {
        ...withChat(state, tabId, project(viewer)),
        viewers: { ...state.viewers, [tabId]: viewer },
      };
    });
  /** True when the tab is on the daemon's engine, and its viewer took `change`. */
  const daemon = (tabId: string, change: (viewer: DaemonChatState) => DaemonChatState) => {
    const viewer = get().viewers[tabId];
    if (!viewer) return false;
    const next = change(viewer);
    if (next !== viewer) putViewer(tabId, next);
    return true;
  };
  return {
    chats: {},
    viewers: {},
    orgBySlot: {},
    putViewer,
    changeViewer(tabId, change) {
      daemon(tabId, change);
    },
    begin(tabId, mode) {
      const waiting = get().chats[tabId]?.waiting ?? [];
      restoreWaiting(tabId, waiting);
      set((state) => {
        const { [tabId]: _viewer, ...viewers } = state.viewers;
        return {
          chats: { ...state.chats, [tabId]: mode ? { ...INITIAL_CHAT, mode } : INITIAL_CHAT },
          ...(_viewer ? { viewers } : {}),
        };
      });
    },
    waitForPlugin(tabId, cli) {
      update(tabId, (chat) => ({ ...chat, phase: 'waiting', cli }));
    },
    activate(tabId, cli, model, effort, sessionId = null) {
      update(tabId, (chat) =>
        chat.phase === 'active'
          ? chat
          : { ...chat, phase: 'active', cli, model, effort, sessionId, pane: 'chat' },
      );
    },
    setHasDraft(tabId, hasDraft) {
      if (daemon(tabId, (tab) => withView(tab, (view) => setViewDraft(view, hasDraft)))) return;
      update(tabId, (chat) => (chat.hasDraft === hasDraft ? chat : { ...chat, hasDraft }));
    },
    dismissSuggestion(tabId) {
      const offered = get().chats[tabId]?.suggestion ?? null;
      if (daemon(tabId, (tab) => withView(tab, (view) => dismissViewSuggestion(view, offered)))) {
        return;
      }
      update(tabId, (chat) => (chat.suggestion === null ? chat : { ...chat, suggestion: null }));
    },
    expectHistory(tabId) {
      update(tabId, (chat) => ({ ...chat, isLoadingHistory: true }));
    },
    seedHistory(tabId, past, isPartial, didFail, from) {
      update(tabId, (chat) => seedHistory(chat, past, isPartial, didFail, from));
    },
    receive(tabId, message) {
      update(tabId, (chat) => applyBridgeMessage(chat, message));
    },
    addPrompt(tabId, text) {
      update(tabId, (chat) => addOwnPrompt(chat, text));
    },
    addSentImages(tabId, previews) {
      update(tabId, (chat) => ({ ...chat, sentImages: [...chat.sentImages, ...previews] }));
    },
    notify(tabId, code, detail, at) {
      if (daemon(tabId, (tab) => addLocalNotice(tab, code, detail, at))) return;
      update(tabId, (chat) => addNotice(chat, code, detail, at));
    },
    setRequest(tabId, id, permission, summary) {
      const answer = { state: permission, summary: summary ?? '' };
      if (daemon(tabId, (tab) => markAnswering(tab, id, answer))) return;
      update(tabId, (chat) => markRequest(chat, id, permission, summary));
    },
    showPane(tabId, pane) {
      if (daemon(tabId, (tab) => withView(tab, (view) => showViewPane(view, pane)))) return;
      update(tabId, (chat) => (chat.phase === 'active' ? showPane(chat, pane) : chat));
    },
    clearAttention(tabId) {
      update(tabId, (chat) => (chat.attention === null ? chat : { ...chat, attention: null }));
    },
    setTerminalMenu(tabId, terminalMenu) {
      update(tabId, (chat) =>
        chat.terminalMenu === terminalMenu ? chat : { ...chat, terminalMenu },
      );
    },
    setMode(tabId, mode) {
      update(tabId, (chat) => withMode(chat, mode));
    },
    setModelRead(tabId, modelRead) {
      update(tabId, (chat) => ({ ...chat, modelRead }));
    },
    setModelChoices(tabId, modelChoices) {
      update(tabId, (chat) => ({ ...chat, modelChoices }));
    },
    setUltracode(tabId, isUltracode) {
      update(tabId, (chat) => ({ ...chat, isUltracode }));
    },
    setUltracodeSwitching(tabId, isSwitchingUltracode) {
      update(tabId, (chat) => ({ ...chat, isSwitchingUltracode }));
    },
    askUltracode(tabId) {
      update(tabId, (chat) => ({ ...chat, ultracodeUnanswered: chat.ultracodeUnanswered + 1 }));
    },
    setSwitchingEffort(tabId, switchingEffort) {
      update(tabId, (chat) => ({ ...chat, switchingEffort }));
    },
    setSwitchingModel(tabId, switchingModel) {
      update(tabId, (chat) => ({ ...chat, switchingModel }));
    },
    setPickedModel(tabId, pickedModel) {
      update(tabId, (chat) => (chat.pickedModel === pickedModel ? chat : { ...chat, pickedModel }));
    },
    setWorktree(tabId, worktree) {
      if (daemon(tabId, (tab) => withView(tab, (view) => setViewWorktree(view, worktree)))) return;
      update(tabId, (chat) => (chat.worktree === worktree ? chat : { ...chat, worktree }));
    },
    announceWorktree(tabId, row) {
      update(tabId, (chat) => announceWorktree(chat, row));
    },
    setTaskBranch(tabId, agent, branch) {
      update(tabId, (chat) => {
        const tasks = setBranch(chat.tasks, { agent }, branch);
        return tasks === chat.tasks ? chat : { ...chat, tasks };
      });
    },
    updateWaiting(tabId, change) {
      update(tabId, (chat) => {
        const waiting = change(chat.waiting);
        return waiting === chat.waiting ? chat : { ...chat, waiting };
      });
    },
    setAwaitingTurn(tabId, awaitingTurn) {
      update(tabId, (chat) => {
        if (awaitingTurn) return chat.awaitingTurn ? chat : { ...chat, awaitingTurn };
        return chat.awaitingTurn || chat.isQueuedHandover
          ? { ...chat, awaitingTurn, isQueuedHandover: false }
          : chat;
      });
    },
    handOverQueued(tabId) {
      update(tabId, (chat) => ({ ...chat, awaitingTurn: true, isQueuedHandover: true }));
    },
    setPlanMode(tabId, id, planMode) {
      update(tabId, (chat) => ({
        ...chat,
        items: chat.items.map((item) =>
          item.kind === 'request' && item.id === id ? { ...item, planMode } : item,
        ),
      }));
    },
    restoreCardChoice(tabId, id, choice) {
      update(tabId, (chat) => {
        const index = chat.items.findIndex((item) => item.kind === 'request' && item.id === id);
        const item = chat.items[index];
        if (item?.kind !== 'request' || item.state === 'pending') return chat;
        const planMode = item.planMode ?? choice.planMode;
        const summary = item.summary || (choice.summary ?? '');
        if (planMode === item.planMode && summary === item.summary) return chat;
        const items = [...chat.items];
        items[index] = { ...item, summary, ...(planMode ? { planMode } : {}) };
        return { ...chat, items };
      });
    },
    setPendingRewind(tabId, pendingRewind) {
      if (daemon(tabId, (tab) => withView(tab, (view) => setViewRewind(view, pendingRewind)))) {
        return;
      }
      update(tabId, (chat) =>
        chat.pendingRewind === pendingRewind ? chat : { ...chat, pendingRewind },
      );
    },
    setHasUnseenEnd(tabId, hasUnseenEnd) {
      update(tabId, (chat) =>
        chat.hasUnseenEnd === hasUnseenEnd ? chat : { ...chat, hasUnseenEnd },
      );
    },
    patchModes(tabId, patch) {
      update(tabId, (chat) => ({ ...chat, modes: { ...chat.modes, ...patch } }));
    },
    setCliTitle(tabId, title) {
      const session = get().viewers[tabId]?.viewer.chat.session ?? '';
      if (daemon(tabId, (tab) => withView(tab, (view) => setViewCliTitle(view, session, title)))) {
        return;
      }
      update(tabId, (chat) => {
        if (chat.sessionId !== title.session) return chat;
        const was = chat.cliTitle;
        if (was?.session === title.session && was.title === title.title) {
          return was.isCustom === title.isCustom ? chat : { ...chat, cliTitle: title };
        }
        return { ...chat, cliTitle: title };
      });
    },
    markSeen(tabId) {
      if (daemon(tabId, seeViewer)) return;
      update(tabId, (chat) => (chat.hasUnseenEnd ? { ...chat, hasUnseenEnd: false } : chat));
    },
    fallBack(tabId, reason) {
      if (daemon(tabId, (tab) => withView(tab, (view) => fallBackView(view, reason)))) return;
      restoreWaiting(tabId, get().chats[tabId]?.waiting ?? []);
      update(tabId, (chat) => fallBack(chat, reason));
    },
    remove(tabId) {
      const viewer = get().viewers[tabId];
      // A viewer's queue is the daemon's; only its own previews are this window's.
      if (viewer)
        for (const image of Object.values(viewer.view.sentImages)) releaseImage(image.preview);
      else releaseWaiting(get().chats[tabId]?.waiting ?? []);
      set((state) => {
        const { [tabId]: _removed, ...chats } = state.chats;
        if (!viewer) return { chats };
        const { [tabId]: _viewer, ...viewers } = state.viewers;
        return { chats, viewers };
      });
    },
  };
});

/**
 * How many messages wait to be sent across the chat tabs: what the quit dialog tells, since
 * they go only once the app is back and their turn comes.
 */
export function selectWaitingMessageCount(
  state: Pick<ChatStore, 'chats'> & Partial<Pick<ChatStore, 'viewers'>>,
): number {
  let count = 0;
  // The daemon's engine sends what waits when the turn ends, whether the app is open or not.
  for (const [tabId, chat] of Object.entries(state.chats)) {
    if (!state.viewers?.[tabId]) count += chat.waiting.length;
  }
  return count;
}

/** What an account's tabs last learned of its organization; null until one of them has. */
export function useOrgStatusForSlot(slot: string | number): OrgStatus | null {
  return useChatStore((state) => state.orgBySlot[String(slot)] ?? null);
}
