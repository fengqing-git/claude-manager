import {
  CircleAlert,
  Clock3,
  File as FileIcon,
  ImageIcon,
  Puzzle,
  RotateCw,
  Undo2,
  X,
} from 'lucide-react';
import { type FocusEvent, useEffect, useRef } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { quotedIn, usePluginNames } from '@/features/plugins/pluginNames';
import { pluginWords } from '@/features/plugins/pluginWords';
import type { PluginActor } from '@/ipc/types';
import { shortcutLabel } from '@/lib/platform';
import { announce } from '@/ui/LiveRegion';
import { splitAttachedFiles } from '../attachmentNote';
import type { ChatState, QueuedPrompt } from '../chatModel';
import { useChatStore } from '../chatStore';
import { ChatIconButton } from '../kit/ChatButton';
import { ChatTooltip } from '../kit/ChatTooltip';
import { ICON_SM, ICON_XS } from '../kit/icons';
import { useTabPlugin } from '../pluginChat';
import styles from './WaitingList.module.css';

const NO_WAITING: readonly QueuedPrompt[] = [];
const SEND_NOW_KEYS = '⌘↩';

/** Entries the person took back or deleted: they left the list without being sent. */
const takenBack = new Set<string>();

function waitingOf(tabId: string): readonly QueuedPrompt[] {
  return useChatStore.getState().chats[tabId]?.waiting ?? NO_WAITING;
}

/** Runs a take back; says how many entries it moved into the box, which were not sent. */
export function trackTakeBack<T>(tabId: string, take: () => T): { result: T; moved: number } {
  const before = waitingOf(tabId);
  const result = take();
  const after = new Set(waitingOf(tabId).map((entry) => entry.id));
  let moved = 0;
  for (const entry of before) {
    if (after.has(entry.id)) continue;
    takenBack.add(entry.id);
    moved += 1;
  }
  return { result, moved };
}

/** A card waits for the person: the turn, and so what waits for its end, goes on only after it. */
function isAsking(chat: ChatState | undefined): boolean {
  if (!chat || chat.waiting.length === 0) return false;
  return chat.items.some(
    (item) => item.kind === 'request' && item.state === 'pending' && !item.isAnswering,
  );
}

function isLost(element: Element | null): boolean {
  return element === null || element === document.body || !element.isConnected;
}

/**
 * What was sent while Claude was busy, at the top of the message box: a quiet list, one line a
 * message, that goes when the turn ends. Each line can go back into the box or be deleted.
 */
export function WaitingList({
  tabId,
  onTakeBack,
  onDiscard,
  onSendNow,
  onEmptied,
}: {
  tabId: string;
  onTakeBack: (entryId: string) => void;
  onDiscard: (entryId: string) => void;
  onSendNow: () => void;
  /** The last entry left while the keyboard was in the list. */
  onEmptied: () => void;
}) {
  const { t } = useTranslation();
  const waiting = useChatStore((state) => state.chats[tabId]?.waiting ?? NO_WAITING);
  const waitsForAnswer = useChatStore((state) => isAsking(state.chats[tabId]));
  const seen = useRef(waiting);
  const hasFocus = useRef(false);
  const head = useRef<HTMLButtonElement>(null);
  const entries = useRef<HTMLUListElement>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: looks each time the list changes.
  useEffect(() => {
    const present = new Set(waiting.map((entry) => entry.id));
    const known = new Set(seen.current === waiting ? [] : seen.current.map((entry) => entry.id));
    let isSent = false;
    for (const entry of seen.current) {
      if (!present.has(entry.id) && !takenBack.delete(entry.id)) isSent = true;
    }
    seen.current = waiting;
    // The newest message sits nearest the box: a full list scrolls to show it.
    const list = entries.current;
    if (list && waiting.some((entry) => !known.has(entry.id))) list.scrollTop = list.scrollHeight;
    if (isSent && useChatStore.getState().chats[tabId]?.phase === 'active') {
      announce(t('chat.queue.sent'));
    }
    // The button that had the keyboard went with its entry.
    if (!hasFocus.current || !isLost(document.activeElement)) return;
    if (waiting.length > 0) {
      head.current?.focus({ preventScroll: true });
    } else {
      hasFocus.current = false;
      onEmptied();
    }
  }, [waiting]);

  const onBlur = (event: FocusEvent<HTMLElement>) => {
    const next = event.relatedTarget;
    if (next !== null && !event.currentTarget.contains(next)) hasFocus.current = false;
  };

  if (waiting.length === 0) return null;
  const isFailed = waiting[0]?.state === 'failed';
  const action = isFailed ? t('chat.queue.retry') : t('chat.queue.sendNow');

  return (
    <section
      className={styles.list}
      aria-label={t('chat.queue.label')}
      onFocus={() => {
        hasFocus.current = true;
      }}
      onBlur={onBlur}
    >
      <div className={styles.head}>
        <span className={styles.title} data-failed={isFailed || undefined}>
          {isFailed && <CircleAlert {...ICON_XS} className={styles.alert} />}
          <span className={styles.titleText}>
            {isFailed
              ? t('chat.queue.failedTitle')
              : t(waitsForAnswer ? 'chat.queue.titleAsking' : 'chat.queue.title', {
                  count: waiting.length,
                })}
          </span>
        </span>
        <ChatTooltip
          content={action}
          description={isFailed ? undefined : t('chat.queue.sendNowHint')}
          keys={shortcutLabel(SEND_NOW_KEYS)}
        >
          <Button ref={head} className={styles.sendNow} onPress={onSendNow}>
            {isFailed && <RotateCw {...ICON_XS} />}
            {action}
          </Button>
        </ChatTooltip>
      </div>
      <ul ref={entries} className={styles.entries}>
        {waiting.map((entry) => (
          <WaitingEntry
            key={entry.id}
            tabId={tabId}
            entry={entry}
            onTakeBack={() => onTakeBack(entry.id)}
            onDiscard={() => onDiscard(entry.id)}
          />
        ))}
      </ul>
    </section>
  );
}

/** Who a plugin's waiting message is from: the plugin, by the name the app gives it. */
function usePluginSpeaker(tabId: string, plugin: PluginActor | null): string | null {
  const { t } = useTranslation();
  const opener = useTabPlugin(tabId);
  const nameOf = usePluginNames();
  if (!plugin) return null;
  const name = nameOf(opener ?? plugin);
  return t('chat.plugin.says', { name: quotedIn(t('chat.plugin.says', { name: '' }), name) });
}

function WaitingEntry({
  tabId,
  entry,
  onTakeBack,
  onDiscard,
}: {
  tabId: string;
  entry: QueuedPrompt;
  onTakeBack: () => void;
  onDiscard: () => void;
}) {
  const { t } = useTranslation();
  const isFailed = entry.state === 'failed';
  const photos = entry.images.length;
  // A plugin's words wait under its name, and never go into the person's box.
  const said = pluginWords(entry.text);
  const speaker = usePluginSpeaker(tabId, said?.plugin ?? null);
  const { words, files } = splitAttachedFiles(said?.text ?? entry.text);
  const full = [speaker, words, ...files.map((file) => file.name)].filter(Boolean).join('\n');
  return (
    <li className={styles.entry} data-state={entry.state}>
      {isFailed ? (
        <CircleAlert {...ICON_SM} className={styles.alert} />
      ) : (
        <Clock3 {...ICON_SM} className={styles.clock} />
      )}
      <span className={styles.body} title={full || undefined}>
        {isFailed && <span className={styles.failed}>{t('chat.queue.failedTitle')}</span>}
        {speaker && (
          <span className={styles.from}>
            <Puzzle {...ICON_XS} />
            {speaker}
          </span>
        )}
        {words && <span className={styles.text}>{words}</span>}
        {photos > 0 && (
          <span className={styles.photos}>
            <ImageIcon {...ICON_XS} />
            {t('chat.queue.images', { count: photos })}
          </span>
        )}
        {files.length > 0 && (
          <span className={styles.photos}>
            <FileIcon {...ICON_XS} />
            {t('chat.queue.files', { count: files.length })}
          </span>
        )}
      </span>
      <span className={styles.actions}>
        {!said && (
          <ChatIconButton
            label={t('chat.queue.takeBack')}
            hint={t('chat.queue.takeBackHint')}
            size="small"
            isMuted
            icon={<Undo2 {...ICON_SM} />}
            onPress={onTakeBack}
          />
        )}
        <ChatIconButton
          label={t('chat.queue.discard')}
          hint={t('chat.queue.discardHint')}
          size="small"
          isMuted
          icon={<X {...ICON_SM} />}
          onPress={onDiscard}
        />
      </span>
    </li>
  );
}
