// What a rewind leaves behind: the conversation as it was stays in the list, beside the copy that
// took its place under the same name. It is marked as the one from before, the person's own title
// and the pin go on with the copy, and a toast says where the old one is.
import { chatHostOf, type HostClient, hostClientOf } from '@/features/terminal/chatHosts';
import { chooseTitle } from '@/features/terminal/conversationLabel';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { currentLanguage, i18n, LANGUAGES } from '@/i18n';
import type { InstanceId, Language } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { useChatStore } from '../chatStore';
import { useSubSessionStore } from '../subSession/subSessionStore';

/** The longest title the background service keeps (`MAX_CONVERSATION_TITLE`). */
const TITLE_LIMIT = 200;

/** The conversation a rewind leaves, as its tab knew it. */
export interface LeftConversation {
  client: HostClient;
  instance: InstanceId;
  session: string;
  /** What the list calls it without a title of the person's own. */
  automatic: string;
}

function withMark(title: string, number: number, language: Language = currentLanguage()): string {
  return i18n.t('chat.rewind.originalTitle', { title, number, lng: language });
}

/** Any mark a title may start with: the app may have been in another language when it was given. */
const MARK = new RegExp(
  `^(?:${LANGUAGES.map((language) =>
    withMark('', 2, language)
      .replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
      .replace(' 2', '(?: \\d+)?'),
  ).join('|')})`,
);

/** The title as it was before a rewind marked it. */
export function unmarked(title: string): string {
  return title.replace(MARK, '');
}

function shortened(title: string, room: number): string {
  const characters = Array.from(title);
  return characters.length <= room ? title : `${characters.slice(0, room - 1).join('')}…`;
}

/**
 * `title` marked as from before a rewind, and numbered when others in the list have that name. The
 * mark comes first and the title loses its end, both here and where the list has no room for it.
 */
export function marked(title: string, taken: ReadonlySet<string>): string {
  // The background service refuses control characters.
  const plain = unmarked(title.replace(/\p{Cc}+/gu, ' ').trim());
  for (let number = 1; ; number += 1) {
    const room = TITLE_LIMIT - Array.from(withMark('', number)).length;
    const named = withMark(shortened(plain, room), number);
    if (!taken.has(named)) return named;
  }
}

/** Reads what is needed of the conversation while its tab is still open; null without a host. */
export function leftConversation(tabId: string, session: string): LeftConversation | null {
  const tab = useTerminalStore.getState().tabs[tabId];
  const chat = useChatStore.getState().chats[tabId];
  const client = hostClientOf(tabId);
  const instance = chatHostOf(tabId)?.instance;
  if (!tab || !chat || !client || !instance) return null;
  const { titles, links } = useSubSessionStore.getState();
  const named = chooseTitle(
    {
      custom: null,
      cli: chat.cliTitle?.session === session ? chat.cliTitle : null,
      given: titles[tabId] ?? links[session]?.title ?? null,
      said: chat.title,
      wasPasted: chat.isTitlePasted,
    },
    i18n.t('tabs.pastedContent'),
  );
  return { client, instance, session, automatic: named ?? tab.title };
}

/** Whether the old conversation carries the mark in the end. */
async function handOn(left: LeftConversation, copy: string | undefined): Promise<boolean> {
  const { client, instance, session, automatic } = left;
  const { labels } = await client.call('conversations.labels', { instance });
  const isDone = (call: Promise<unknown>) =>
    call.then(
      () => true,
      () => false,
    );
  const rename = (of: string, title: string) =>
    isDone(client.call('conversations.rename', { instance, session: of, title }));
  const pin = (of: string, pinned: boolean) =>
    isDone(client.call('conversations.pin', { instance, session: of, pinned }));

  const label = labels.find((entry) => entry.session === session);
  const own = label?.title ? unmarked(label.title) : null;
  // One at a time: each answer tells every window the whole list.
  if (copy && own && own !== automatic) await rename(copy, own);
  if (copy && label?.pinned && (await pin(copy, true))) await pin(session, false);
  // Marked by an earlier rewind: once is enough.
  if (label?.title && own !== label.title) return true;
  const taken = new Set(labels.flatMap((entry) => entry.title ?? []));
  return rename(session, marked(own ?? automatic, taken));
}

/**
 * Tells the two conversations of a rewind apart, and says so. Nothing here can undo the rewind:
 * what the background service refuses stays as it was, and the toast claims no mark.
 */
export async function settleRewind(
  left: LeftConversation | null,
  copy: string | undefined,
): Promise<void> {
  const isMarked = left ? await handOn(left, copy).catch(() => false) : false;
  showToast({
    title: i18n.t('chat.rewind.done'),
    description: isMarked
      ? i18n.t('chat.rewind.originalMarked')
      : i18n.t('chat.rewind.originalKept'),
    tone: 'success',
    // The message is back in the box, to be changed and sent again.
    leavesBoxFree: true,
  });
}
