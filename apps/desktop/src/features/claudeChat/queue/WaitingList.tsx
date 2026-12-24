import {
  CircleAlert,
  CircleCheck,
  Clock3,
  File as FileIcon,
  Hourglass,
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
import { limitKeeping, type UsageLimit } from '../limit/limitModel';
import { useHasReset, useLimitWords } from '../limit/useLimit';
import { useTabPlugin } from '../pluginChat';
import { hasUnsent } from './sendButton';
import { wasTakenBack } from './takenBack';
import styles from './WaitingList.module.css';

const NO_WAITING: readonly QueuedPrompt[] = [];
const SEND_NOW_KEYS = '⌘↩';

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
 * message, that goes when the turn ends. Each line can go back into the box or be deleted. After a
 * turn that a used-up limit ended it stays until the person sends it.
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
  const limit = useChatStore((state) => limitKeeping(state.chats[tabId]));
  const hasReset = useHasReset(limit);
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
      if (!present.has(entry.id) && !wasTakenBack(entry.id)) isSent = true;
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

  // The turn's own row tells of the limit; what that means for these is told here, once each.
  const keeps = limit && (hasReset ? 'unsent' : 'kept');
  const told = useRef(keeps);
  // biome-ignore lint/correctness/useExhaustiveDependencies: tells of a change, not of each count.
  useEffect(() => {
    if (told.current === keeps) return;
    told.current = keeps;
    if (!keeps) return;
    const words = t(`chat.limit.${keeps}`, { count: waiting.length });
    announce(hasReset ? `${t('chat.limit.reset')} ${words}` : words);
  }, [keeps]);

  const onBlur = (event: FocusEvent<HTMLElement>) => {
    const next = event.relatedTarget;
    if (next !== null && !event.currentTarget.contains(next)) hasFocus.current = false;
  };

  if (waiting.length === 0) return null;
  const isFailed = hasUnsent(waiting) && !limit;
  const action = isFailed ? t('chat.queue.retry') : t('chat.queue.sendNow');
  const hint = limit ? 'chat.limit.sendNowHint' : 'chat.queue.sendNowHint';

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
        {limit ? (
          <KeptTitle limit={limit} hasReset={hasReset} count={waiting.length} />
        ) : (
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
        )}
        <ChatTooltip
          content={action}
          description={isFailed || hasReset ? undefined : t(hint)}
          keys={shortcutLabel(SEND_NOW_KEYS)}
        >
          <Button
            ref={head}
            className={styles.sendNow}
            data-primary={hasReset || undefined}
            onPress={onSendNow}
          >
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
            isKept={limit !== null}
            onTakeBack={() => onTakeBack(entry.id)}
            onDiscard={() => onDiscard(entry.id)}
          />
        ))}
      </ul>
    </section>
  );
}

/**
 * In place of when they go: which limit keeps them and until when, then that there is room again
 * and the person's next message takes them along.
 */
function KeptTitle({
  limit,
  hasReset,
  count,
}: {
  limit: UsageLimit;
  hasReset: boolean;
  count: number;
}) {
  const { t } = useTranslation();
  const used = useLimitWords(limit);
  const Glyph = hasReset ? CircleCheck : Hourglass;
  return (
    <span className={styles.kept} data-reset={hasReset || undefined}>
      <Glyph {...ICON_SM} className={styles.keptGlyph} />
      <span className={styles.keptTitle}>{hasReset ? t('chat.limit.reset') : used}</span>
      <span className={styles.keptNote}>
        {t(hasReset ? 'chat.limit.unsent' : 'chat.limit.kept', { count })}
      </span>
    </span>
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
  isKept,
  onTakeBack,
  onDiscard,
}: {
  tabId: string;
  entry: QueuedPrompt;
  /** A used-up limit keeps the list: nothing went wrong with the message itself. */
  isKept: boolean;
  onTakeBack: () => void;
  onDiscard: () => void;
}) {
  const { t } = useTranslation();
  const isFailed = entry.state === 'failed' && !isKept;
  const photos = entry.images.length;
  // A plugin's words wait under its name, and never go into the person's box.
  const said = pluginWords(entry.text);
  const speaker = usePluginSpeaker(tabId, said?.plugin ?? null);
  const { words, files } = splitAttachedFiles(said?.text ?? entry.text);
  const full = [speaker, words, ...files.map((file) => file.name)].filter(Boolean).join('\n');
  return (
    <li className={styles.entry} data-state={isFailed ? 'failed' : 'waiting'}>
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
