import { useTranslation } from 'react-i18next';
import { useChatStore } from '@/features/claudeChat/chatStore';
import {
  useSubSessionStore,
  useSubSessionTitle,
} from '@/features/claudeChat/subSession/subSessionStore';
import { shortName } from '@/features/claudeChat/worktree/worktreeModel';
import { useTabWorktree } from '@/features/claudeChat/worktree/worktreeStore';
import { beginsAsPluginWords } from '@/features/plugins/pluginWords';
import { isThisComputer } from '@/features/workspace/thisComputer';
import { useFolders } from '@/ipc/queries';
import type { IndexedConversation } from '@/ipc/types';
import { useIndexedFor, useSessionLabel, useTabSession } from './conversationLabels';
import type { TerminalTab } from './terminalStore';

export interface ConversationLabel {
  /** What the list and the header call it. */
  title: string;
  /** Where it works: its worktree's name, else its folder's, or "This computer". */
  place: string;
  /** It works on "This computer" rather than in a project. */
  isThisComputer: boolean;
  /** The title says what the conversation is about, not where it works. */
  isNamed: boolean;
  /** The person gave the title in this app. */
  isCustom: boolean;
  /** What it would go by without the person's title, for renaming it. */
  automaticTitle: string;
  /** Pinned to the top of the account's list. */
  isPinned: boolean;
  /** The Claude Code session it holds, once known. */
  session: string | null;
}

export interface TitleSources {
  /** The person's own, given in this app. */
  custom: string | null;
  /** Claude Code's own: given with `/rename`, or one it made up. */
  cli: { title: string; isCustom: boolean } | null;
  /** The title a sub-session was started with. */
  given: string | null;
  /** The conversation's first message. */
  said: string | null;
  /** Its first message was nothing but a paste without a line of words. */
  wasPasted: boolean;
}

/**
 * The best name a conversation has: the person's own, then one Claude Code was given, the one
 * it was started with as a sub-session, the one Claude Code made up, its first message, and a
 * paste's placeholder. Null leaves the place to name it.
 */
export function chooseTitle(sources: TitleSources, pastedWords: string): string | null {
  const { custom, cli, given, said, wasPasted } = sources;
  return (
    custom ??
    (cli?.isCustom ? cli.title : null) ??
    given ??
    cli?.title ??
    said ??
    (wasPasted ? pastedWords : null)
  );
}

/** What is known of a conversation that may name it. */
export interface TitleFacts {
  /** The title the person gave it in this app. */
  custom: string | null | undefined;
  /** What its tab's chat says, as far as it was read. */
  chat: Pick<TitleSources, 'cli' | 'said' | 'wasPasted'> | undefined;
  /** The list's entry for it (`indexedFor`). */
  indexed: IndexedConversation | null;
  /** The title its tab was started with as a sub-session. */
  tabTitle: string | null | undefined;
  /** The title kept with its link to the conversation it was started from. */
  linkTitle: string | null | undefined;
}

/** The index's first line, even an empty one, unless it is only the start of a plugin's marks. */
function ownWords(prompt: string | undefined): string | null {
  return prompt === undefined || beginsAsPluginWords(prompt) ? null : prompt;
}

/** Where a title is taken from, the same for the list's rows and the header. */
export function titleSources(facts: TitleFacts): TitleSources {
  const { custom, chat, indexed, tabTitle, linkTitle } = facts;
  const first = ownWords(indexed?.prompt);
  return {
    custom: custom || null,
    cli:
      chat?.cli ??
      (indexed?.title ? { title: indexed.title, isCustom: indexed.isTitleCustom } : null),
    // The daemon has the latest; a tab or a link may still hold the one before.
    given: indexed?.givenTitle || tabTitle || linkTitle || null,
    // A chat's is the first in the pages it has read, which may be one from the middle.
    said: first || chat?.said || first,
    wasPasted: chat?.wasPasted === true || indexed?.isPasteOnly === true,
  };
}

/** Stands in while there is no tab, so that hooks run the same either way. */
const NO_TAB: TerminalTab = {
  id: '',
  slot: -1,
  kind: 'shell',
  cwd: '',
  chat: false,
  title: '',
  phase: 'exited',
  exitCode: null,
  endedByStop: false,
  error: null,
};

/**
 * A Claude tab goes by its best title (`chooseTitle`); anything else, and a conversation with
 * none yet, by where it works. Without a tab, an empty label.
 */
export function useConversationLabel(source: TerminalTab | null): ConversationLabel {
  const tab = source ?? NO_TAB;
  const { t } = useTranslation();
  const worktree = useTabWorktree(tab.id);
  const { data: folders } = useFolders();
  const session = useTabSession(tab);
  const label = useSessionLabel(tab.slot, tab.kind === 'claude' ? session : null);
  const indexed = useIndexedFor(tab, session);
  const tabTitle = useSubSessionTitle(tab.id);
  const linkTitle = useSubSessionStore((state) => session && state.links[session]?.title);
  const chat = useChatStore((state) => (tab.kind === 'claude' ? state.chats[tab.id] : undefined));
  const sources = titleSources({
    custom: label?.title,
    chat: chat && {
      cli: chat.cliTitle?.session === session ? chat.cliTitle : null,
      said: chat.title,
      wasPasted: chat.isTitlePasted,
    },
    indexed,
    tabTitle,
    linkTitle,
  });
  const pasted = t('tabs.pastedContent');
  const title = chooseTitle(sources, pasted);
  const automatic = chooseTitle({ ...sources, custom: null }, pasted);
  const onThisComputer = isThisComputer(tab.cwd, folders);
  const place = worktree
    ? shortName(worktree.name)
    : onThisComputer
      ? t('tabs.thisComputer')
      : tab.title;
  return {
    title: title ?? place,
    place,
    isThisComputer: onThisComputer,
    isNamed: title !== null,
    isCustom: sources.custom !== null,
    automaticTitle: automatic ?? place,
    isPinned: label?.pinned === true,
    session,
  };
}
