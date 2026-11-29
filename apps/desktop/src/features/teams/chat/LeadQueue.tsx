import { CircleAlert, Clock, ImageIcon } from 'lucide-react';
import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import type { QueuedPrompt } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { trackTakeBack } from '@/features/claudeChat/queue/WaitingList';
import { takeBack } from '@/features/claudeChat/queue/waitingQueue';
import { useListMotion } from '@/lib/motion/useListMotion';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { requestLeadFocus } from './focusLead';
import styles from './LeadQueue.module.css';
import { isShownEntry, isWithdrawable, useLeadReadiness } from './queueModel';
import { TalkButton } from './TalkButton';

const NO_WAITING: readonly QueuedPrompt[] = [];
const NO_KEYS: readonly { id: string; key: string }[] = [];

/**
 * What waits to go to 監工, at the end of its conversation: the goal's first message and what
 * the person sent since, as outlined bubbles, and under the last when they go. The person's own
 * sends can be withdrawn into the box; the goal's own words stay. A message sent opens into
 * place, and one that goes (sent on, or withdrawn) fades and folds away.
 */
export function LeadQueue({
  chatKey,
  goal,
  isReadOnly = false,
}: {
  chatKey: string;
  /** The goal whose box takes the focus once nothing else here can be taken back. */
  goal?: string;
  /** Watched from a member's sheet: nothing here can be taken back. */
  isReadOnly?: boolean;
}) {
  const { t } = useTranslation();
  const list = useRef<HTMLUListElement>(null);
  const waiting = useChatStore((state) => state.chats[chatKey]?.waiting ?? NO_WAITING);
  const queue = useChatStore((state) => state.viewers[chatKey]?.viewer.queue ?? NO_KEYS);
  const isRunning = useChatStore((state) => state.chats[chatKey]?.isRunning === true);
  const readiness = useLeadReadiness(chatKey);
  const keys = new Map(queue.map((entry) => [entry.id, entry.key]));
  const shown = waiting.filter((entry) => isShownEntry(keys.get(entry.id)));
  const motion = useListMotion(shown, (entry) => entry.id);
  // Withdrawn, a message folds away; sent on, it goes at once, as its own bubble takes its place
  // in the conversation in the same moment.
  const withdrawn = useRef(new Set<string>());
  if (motion.entries.length === 0) return null;
  const note = isRunning
    ? t('teams.talk.queue.afterTurn')
    : readiness === 'ready'
      ? null
      : t('teams.queue.whenReady');
  const withdrawable = isReadOnly
    ? []
    : shown.filter((entry) => isWithdrawable(keys.get(entry.id))).map((entry) => entry.id);
  const withdraw = (entryId: string) => {
    withdrawn.current.add(entryId);
    // The focus was on the button that goes with the entry: it moves to the next one's (else the
    // one before), and to the box the words went back into when none is left.
    const at = withdrawable.indexOf(entryId);
    const next = withdrawable[at + 1] ?? withdrawable[at - 1];
    const { result: isWhole, moved } = trackTakeBack(chatKey, () => takeBack(chatKey, entryId));
    if (!isWhole) showToast({ title: t('chat.queue.noRoom'), tone: 'warn' });
    if (moved > 0) announce(t('chat.queue.taken'));
    requestAnimationFrame(() => {
      const button = [...(list.current?.children ?? [])]
        .find((item) => (item as HTMLElement).dataset.entry === next)
        ?.querySelector<HTMLElement>('[data-withdraw]');
      if (button) button.focus();
      else requestLeadFocus(goal);
    });
  };
  return (
    <section className={styles.queue} aria-label={t('teams.queue.label')}>
      <ul ref={list} className={styles.entries} {...motion.listProps}>
        {motion.entries.map((motionEntry) => {
          const entry = motionEntry.item;
          const isFailed = entry.state === 'failed';
          const canWithdraw = withdrawable.includes(entry.id);
          const words = isFailed
            ? t('teams.talk.queue.failed')
            : entry.id === shown[shown.length - 1]?.id
              ? note
              : null;
          const photos = entry.images.length;
          return (
            <li
              key={motionEntry.key}
              className={styles.entry}
              data-state={entry.state}
              data-entry={entry.id}
              {...motion.rowProps(motionEntry)}
              hidden={(motionEntry.isExiting && !withdrawn.current.has(entry.id)) || undefined}
            >
              <div className={styles.bubble} title={entry.text || undefined}>
                {entry.text && <span className={styles.text}>{entry.text}</span>}
                {photos > 0 && (
                  <span className={styles.photos}>
                    <ImageIcon size={12} strokeWidth={1.9} aria-hidden="true" />
                    {t('chat.queue.images', { count: photos })}
                  </span>
                )}
              </div>
              {(words || canWithdraw) && (
                <div className={styles.line}>
                  {words && (
                    <>
                      {isFailed ? (
                        <CircleAlert size={12} strokeWidth={2} aria-hidden="true" />
                      ) : (
                        <Clock size={12} strokeWidth={2} aria-hidden="true" />
                      )}
                      <span>{words}</span>
                    </>
                  )}
                  {words && canWithdraw && <span className={styles.sep} aria-hidden="true" />}
                  {canWithdraw && (
                    <TalkButton
                      variant="link"
                      className={styles.withdraw}
                      data-withdraw
                      onPress={() => withdraw(entry.id)}
                    >
                      {t('teams.talk.queue.withdraw')}
                    </TalkButton>
                  )}
                </div>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
