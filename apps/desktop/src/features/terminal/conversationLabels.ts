// The titles the person gave an account's conversations and which are pinned, as the daemon
// keeps them by Claude Code's session id. A tab knows its session once its `claude` says, or
// from the session it took up again.
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback } from 'react';
import type { ChatState } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useConversationLabels, useInstanceBySlot } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type {
  ConversationLabel,
  ConversationLabels,
  IndexedConversation,
  InstanceId,
} from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import type { TerminalTab } from './terminalStore';

const NO_LABELS: readonly ConversationLabel[] = [];

/** The CLI session a tab holds: what its `claude` said, else the one it resumed. A fork's is new. */
export function sessionOf(
  tab: Pick<TerminalTab, 'resume' | 'fork'>,
  chat: Pick<ChatState, 'sessionId'> | undefined,
): string | null {
  return chat?.sessionId ?? (tab.fork ? null : (tab.resume ?? null));
}

export function useTabSession(tab: TerminalTab): string | null {
  const said = useChatStore((state) => state.chats[tab.id]?.sessionId ?? null);
  return sessionOf(tab, { sessionId: said });
}

/**
 * The list's entry that names a tab's conversation: its own, else, for a copy nothing was said in
 * yet, that of the conversation it was made from.
 */
export function indexedFor(
  tab: Pick<TerminalTab, 'resume' | 'fork'> | null,
  session: string | null,
  find: (session: string) => IndexedConversation | undefined,
): IndexedConversation | null {
  const own = session === null ? undefined : find(session);
  return own ?? (tab?.fork && tab.resume ? find(tab.resume) : undefined) ?? null;
}

/** `indexedFor` a tab, in what the list has read of its account; it never asks for more. */
export function useIndexedFor(
  tab: TerminalTab,
  session: string | null,
): IndexedConversation | null {
  const client = useDaemon();
  const instance = useInstanceBySlot(tab.slot)?.instance.id ?? '';
  const { data } = useQuery({
    queryKey: queryKeys.conversationIndex(instance),
    // Both as `useConversationIndex` has them: a query goes by the options it was given last.
    queryFn: () => client.call('conversations.index', { instance }),
    retry: false,
    enabled: false,
    select: (index) =>
      indexedFor(tab, session, (id) => index.conversations.find((item) => item.session === id)),
  });
  return data ?? null;
}

export interface AccountLabels {
  instance: InstanceId | null;
  labels: readonly ConversationLabel[];
}

/** The account's labels, pinned ones first in the order they were pinned. */
export function useAccountLabels(slot: number): AccountLabels {
  const instance = useInstanceBySlot(slot)?.instance.id ?? null;
  const { data } = useConversationLabels(instance);
  return { instance, labels: data?.labels ?? NO_LABELS };
}

/** The label of one session, if the person gave it a title or pinned it. */
export function useSessionLabel(slot: number, session: string | null): ConversationLabel | null {
  const { labels } = useAccountLabels(slot);
  return session === null ? null : (labels.find((label) => label.session === session) ?? null);
}

/** Where each pinned session stands among the pinned, from 0. */
export function pinRanks(labels: readonly ConversationLabel[]): Map<string, number> {
  const ranks = new Map<string, number>();
  for (const label of labels) if (label.pinned) ranks.set(label.session, ranks.size);
  return ranks;
}

/** One session's label changed as `change` says, the rest kept; a label left empty goes. */
export function withLabel(
  labels: ConversationLabels,
  session: string,
  change: (label: ConversationLabel) => ConversationLabel,
): ConversationLabels {
  const at = labels.labels.findIndex((label) => label.session === session);
  const before = labels.labels[at] ?? { session, pinned: false };
  const after = change(before);
  const rest = labels.labels.filter((label) => label.session !== session);
  if (!after.title && !after.pinned) return { ...labels, labels: rest };
  if (after.pinned !== before.pinned) {
    // A new pin goes after those pinned before it; an unpinned one leads the rest.
    const pinned = rest.filter((label) => label.pinned);
    const others = rest.filter((label) => !label.pinned);
    return { ...labels, labels: [...pinned, after, ...others] };
  }
  const kept = [...labels.labels];
  kept[at < 0 ? kept.length : at] = after;
  return { ...labels, labels: kept };
}

/**
 * Renames or pins at once on screen; the daemon's answer, or its event, settles it. A refusal
 * puts the label back and says why.
 */
export function useLabelChanges(instance: InstanceId | null) {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const change = useCallback(
    async (
      session: string,
      edit: (label: ConversationLabel) => ConversationLabel,
      call: () => Promise<ConversationLabels>,
    ) => {
      if (instance === null) return;
      const key = queryKeys.conversationLabels(instance);
      await queryClient.cancelQueries({ queryKey: key });
      const before = queryClient.getQueryData<ConversationLabels>(key);
      queryClient.setQueryData<ConversationLabels>(key, (labels) =>
        withLabel(labels ?? { instance, labels: [] }, session, edit),
      );
      try {
        queryClient.setQueryData(key, await call());
      } catch (error) {
        queryClient.setQueryData(key, before);
        showToast({
          title: describeError(toApiError(error), currentLanguage()).title,
          tone: 'error',
        });
      }
    },
    [instance, queryClient],
  );
  return {
    /** A title of the person's own; null or blanks give the automatic one back. */
    rename: (session: string, title: string | null) => {
      const kept = title?.trim() || null;
      return change(
        session,
        ({ title: _old, ...label }) => (kept ? { ...label, title: kept } : label),
        () =>
          client.call('conversations.rename', {
            instance: instance ?? '',
            session,
            title: kept,
          }),
      );
    },
    pin: (session: string, pinned: boolean) =>
      change(
        session,
        (label) => ({ ...label, pinned }),
        () => client.call('conversations.pin', { instance: instance ?? '', session, pinned }),
      ),
  };
}
