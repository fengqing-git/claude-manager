// A goal's main conversation on the daemon's chat engine (docs/role-teams.md, 協作頁怎麼看): the
// chat's own viewer, link and watch, under a key of the goal's instead of a terminal tab's. The
// chat's transcript and cards read it as they read a tab; when the lead changes, the goal's
// `chat` changes and the viewer starts afresh on the new lead's account.
import { useEffect } from 'react';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { forgetDaemonChat } from '@/features/claudeChat/viewer/daemonLeave';
import { linkOf, putLink } from '@/features/claudeChat/viewer/daemonLink';
import { createDaemonChat } from '@/features/claudeChat/viewer/daemonState';
import {
  changeDaemonChat,
  daemonChatOf,
  putDaemonChat,
} from '@/features/claudeChat/viewer/daemonStore';
import { watchChat } from '@/features/claudeChat/viewer/daemonWatch';
import { isSameChat } from '@/features/claudeChat/viewer/decode';
import { forgetEngineFailure } from '@/features/claudeChat/viewer/engineFailure';
import { DESKTOP_CAPABILITIES, noteEngine } from '@/features/claudeChat/viewer/engineSwitch';
import { activateView, INITIAL_VIEW } from '@/features/claudeChat/viewer/viewState';
import { chatCalls } from '@/ipc/chat';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { ChatRef } from '@/ipc/types';

const GOAL_KEY = 'team-goal-';

/** The key the chat knows a goal's conversation by. */
export function leadChatKey(goal: string): string {
  return `${GOAL_KEY}${goal}`;
}

/** The goal a conversation key names, the other way round from `leadChatKey`. */
export function goalOfChatKey(key: string): string | undefined {
  return key.startsWith(GOAL_KEY) ? key.slice(GOAL_KEY.length) : undefined;
}

/**
 * Watches `chat` under `key`. The same conversation watched already stays as it is, or is
 * watched again if its watch ended (the lead's Linux stopped, the connection dropped); another
 * lead's conversation takes the place of the last, what shows staying until its snapshot comes.
 */
export function bindLeadChat(key: string, client: DaemonClient, chat: ChatRef): void {
  const link = linkOf(key);
  if (link && isSameChat(link.chat, chat)) {
    if (link.watch === null) watchChat(key);
    return;
  }
  noteEngine(key, 'daemon');
  forgetEngineFailure(key);
  // A new link closes the old one's watch: nothing the old conversation sends lands.
  putLink({
    tabId: key,
    calls: chatCalls(client),
    client,
    instance: chat.instance,
    host: '',
    // The app's own connection: the daemon gives it what a desktop window may do, cards included.
    capabilities: [...DESKTOP_CAPABILITIES],
    chat,
  });
  const held = daemonChatOf(key);
  if (held) {
    const isSame = isSameChat(held.viewer.chat, chat);
    changeDaemonChat(key, (state) => ({
      ...state,
      // A watch that ended left the view as a stopped tab's: it is a conversation again.
      view: { ...activateView(state.view), reason: null },
      viewer: isSame
        ? { ...state.viewer, isReopening: false, end: null }
        : {
            ...state.viewer,
            chat,
            epoch: null,
            next: 0,
            isReopening: false,
            end: null,
            following: null,
          },
    }));
  } else {
    putDaemonChat(key, createDaemonChat(chat, activateView(INITIAL_VIEW)));
  }
  watchChat(key);
}

/** Lets the conversation go: its watch closes and what the chat held of it goes. */
export function releaseLeadChat(key: string): void {
  forgetDaemonChat(key);
  useChatStore.setState((state) => {
    if (!state.viewers[key] && !state.chats[key]) return state;
    const { [key]: _viewer, ...viewers } = state.viewers;
    const { [key]: _chat, ...chats } = state.chats;
    return { viewers, chats };
  });
}

/**
 * Watches the goal's conversation for as long as it shows, on the lead that runs it now: a new
 * `chat` (another lead took it up) watches the new one.
 */
export function useLeadChat(
  goal: string,
  chat: ChatRef | undefined,
  /** The goal's state: a lead taking it up again watches it again, even on the same account. */
  state?: string,
): string {
  const client = useDaemon();
  const key = leadChatKey(goal);
  const instance = chat?.instance;
  const session = chat?.session;
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new state is the moment to look again.
  useEffect(() => {
    if (!instance || !session) return;
    bindLeadChat(key, client, { instance, session });
  }, [client, key, instance, session, state]);
  useEffect(() => {
    holdLeadChat(key);
    return () => letGoLeadChat(key);
  }, [key]);
  return key;
}

/** How many views watch each goal's conversation: the last to go lets it go. */
const holders = new Map<string, number>();

function holdLeadChat(key: string): void {
  holders.set(key, (holders.get(key) ?? 0) + 1);
}

/**
 * One view of the conversation goes: the conversation stays while another (the 對話 panel, a
 * member's live view over it) still shows it, and is let go with the last.
 */
function letGoLeadChat(key: string): void {
  const left = (holders.get(key) ?? 1) - 1;
  if (left > 0) {
    holders.set(key, left);
    return;
  }
  holders.delete(key);
  releaseLeadChat(key);
}
