import { CircleAlert, ImageIcon } from 'lucide-react';
import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import type { QueuedPrompt } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { LeadNoteRow } from '@/features/claudeChat/crew/LeadNoteRow';
import {
  type LeadNoteKind,
  type LeadNotes,
  leadNotesOf,
  type OpenedBy,
} from '@/features/claudeChat/crew/leadNotes';
import { trackTakeBack } from '@/features/claudeChat/queue/takenBack';
import { sendNow, takeBack } from '@/features/claudeChat/queue/waitingQueue';
import type { QueuedMessage } from '@/gen/proto';
import { useListMotion } from '@/lib/motion/useListMotion';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { ownWords, verdictIn } from '../task/frames';
import { TalkButton } from '../ui/TalkButton';
import styles from './LeadQueue.module.css';
import { FIRST_KEY, forgetSaid, type Placed } from './outbox';
import { QueueStage, stageOf } from './QueueStage';
import { isShownEntry, isWithdrawable } from './queueModel';

const NO_WAITING: readonly QueuedPrompt[] = [];
const NO_QUEUE: readonly QueuedMessage[] = [];

/** One message that Claude did not read yet. */
interface Unread {
  /** The same while it goes from the box into the conversation's queue. */
  id: string;
  /** Its entry in the conversation's queue; null before it is there. */
  entry: string | null;
  text: string;
  /** The daemon's own words to 駕駛員, in place of a bubble. */
  note: LeadNoteKind | null;
  /** With an `opened` note: whose goal opened it, and its brief. */
  opened?: OpenedBy | undefined;
  photos: number;
  isFailed: boolean;
  stage: QueuedMessage['stage'];
  since: number;
  canWithdraw: boolean;
}

/** The note shown for a message that is the daemon's words alone; none with the person's. */
function noteOf({ notes, said, opened }: LeadNotes): Pick<Unread, 'note' | 'opened'> {
  if (said !== '') return { note: null, opened: undefined };
  return opened ? { note: 'opened', opened } : { note: notes[0] ?? null, opened: undefined };
}

/**
 * The messages nobody read yet, at the end of the conversation: the person's, and a goal's first,
 * as outlined bubbles, each with where it is on its way and for how long. Until it is handed to
 * Claude the person's own goes back into the box; until it is read 駕駛員's turn can be stopped for
 * it. A message sent opens into place, and one that goes (read, or withdrawn) fades and folds away.
 */
export function LeadQueue({
  chatKey,
  goal,
  onEmpty,
}: {
  chatKey: string;
  /** With 駕駛員, whose turn may be stopped: its goal, and what the person told it. */
  goal?: { id: string; said: Placed };
  /** The keyboard was here and nothing is left to take back: where it goes. */
  onEmpty: () => void;
}) {
  const { t } = useTranslation();
  const list = useRef<HTMLUListElement>(null);
  const waiting = useChatStore((state) => state.chats[chatKey]?.waiting ?? NO_WAITING);
  const queue = useChatStore((state) => state.viewers[chatKey]?.viewer.queue ?? NO_QUEUE);
  const isRunning = useChatStore((state) => state.chats[chatKey]?.isRunning === true);
  const firstSeen = useRef(new Map<string, number>()).current;
  const sinceOf = (entry: string) => {
    const at = firstSeen.get(entry) ?? Date.now();
    firstSeen.set(entry, at);
    return at;
  };

  const entries = new Map(queue.map((entry) => [entry.id, entry]));
  const shown: Unread[] = [];
  for (const prompt of waiting) {
    const entry = entries.get(prompt.id);
    if (!isShownEntry(entry?.key)) continue;
    const said = goal?.said.queued.get(prompt.id);
    const notes = leadNotesOf(prompt.text);
    // To a member: what came of a command it asked to run, said as it will be once it is read, and
    // the person's words without the board's part, which goes in with them.
    const decided = goal ? null : verdictIn(prompt.text);
    const words = goal ? notes.said : ownWords(notes.said);
    shown.push({
      id: said?.key ?? prompt.id,
      entry: prompt.id,
      text: decided ? t(`crewTask.decided.${decided}`) : words,
      ...noteOf(notes),
      photos: prompt.images.length,
      isFailed: prompt.state === 'failed',
      stage: entry?.stage,
      since: said?.at ?? sinceOf(prompt.id),
      canWithdraw:
        entry !== undefined && isWithdrawable(entry, said !== undefined && said.key !== FIRST_KEY),
    });
  }
  for (const { key, text, photos, at } of goal?.said.left ?? []) {
    shown.push({
      id: key,
      entry: null,
      text,
      note: null,
      photos: photos ?? 0,
      isFailed: false,
      stage: 'waiting',
      since: at,
      canWithdraw: false,
    });
  }
  const motion = useListMotion(shown, (unread) => unread.id);
  // Withdrawn, a message folds away; read, it goes at once, as its own bubble takes its place in
  // the conversation in the same moment.
  const withdrawn = useRef(new Set<string>());
  if (motion.entries.length === 0) return null;

  const withdrawable = shown.filter((unread) => unread.canWithdraw).map((unread) => unread.id);
  const withdraw = (unread: Unread) => {
    if (unread.entry === null) return;
    const entry = unread.entry;
    withdrawn.current.add(unread.id);
    // The focus was on the button that goes with the entry: it moves to the next one's (else the
    // one before), and to the box the words went back into when none is left.
    const at = withdrawable.indexOf(unread.id);
    const next = withdrawable[at + 1] ?? withdrawable[at - 1];
    const { result: isWhole, moved } = trackTakeBack(chatKey, () => takeBack(chatKey, entry));
    if (!isWhole) showToast({ title: t('chat.queue.noRoom'), tone: 'warn' });
    if (moved > 0) announce(t('chat.queue.taken'));
    if (isWhole && goal) forgetSaid(goal.id, [unread.id]);
    requestAnimationFrame(() => {
      const button = [...(list.current?.children ?? [])]
        .find((item) => (item as HTMLElement).dataset.entry === next)
        ?.querySelector<HTMLElement>('[data-withdraw]');
      if (button) button.focus();
      else onEmpty();
    });
  };

  // The turn stops for all of them: one button, with the newest.
  const unread = shown.filter((each) => each.entry !== null && !each.isFailed && !each.note);
  const isStopping = unread.some((each) => !mayInterrupt(each.stage));
  const last = goal && isRunning && !isStopping ? unread.at(-1)?.id : undefined;
  const interrupt = () => {
    sendNow(chatKey);
    onEmpty();
  };

  return (
    <section className={styles.queue} aria-label={t('crew.queue.label')}>
      <ul ref={list} className={styles.entries} {...motion.listProps}>
        {motion.entries.map((motionEntry) => {
          const each = motionEntry.item;
          if (each.note) {
            return (
              <li
                key={motionEntry.key}
                className={styles.note}
                {...motion.rowProps(motionEntry)}
                hidden={motionEntry.isExiting || undefined}
              >
                <LeadNoteRow kind={each.note} opened={each.opened} />
              </li>
            );
          }
          return (
            <li
              key={motionEntry.key}
              className={styles.entry}
              data-state={each.isFailed ? 'failed' : 'waiting'}
              data-entry={each.id}
              {...motion.rowProps(motionEntry)}
              hidden={(motionEntry.isExiting && !withdrawn.current.has(each.id)) || undefined}
            >
              <div className={styles.bubble} title={each.text || undefined}>
                {each.text && <span className={styles.text}>{each.text}</span>}
                {each.photos > 0 && (
                  <span className={styles.photos}>
                    <ImageIcon size={12} strokeWidth={1.9} aria-hidden="true" />
                    {t('chat.queue.images', { count: each.photos })}
                  </span>
                )}
              </div>
              <div className={styles.line}>
                {each.isFailed ? (
                  <>
                    <CircleAlert size={12} strokeWidth={2} aria-hidden="true" />
                    <span>{t('crew.queue.failed')}</span>
                  </>
                ) : (
                  <QueueStage stage={each.stage} since={each.since} />
                )}
                {each.canWithdraw && (
                  <>
                    <span className={styles.sep} aria-hidden="true" />
                    <TalkButton
                      variant="link"
                      className={styles.action}
                      data-withdraw
                      onPress={() => withdraw(each)}
                    >
                      {t('crew.queue.withdraw')}
                    </TalkButton>
                  </>
                )}
                {each.id === last && (
                  <>
                    <span className={styles.sep} aria-hidden="true" />
                    <TalkButton variant="link" className={styles.action} onPress={interrupt}>
                      {t('crew.queue.interrupt')}
                    </TalkButton>
                  </>
                )}
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** The turn is stopping already, or the conversation is being compacted, which is let finish. */
function mayInterrupt(stage: QueuedMessage['stage']): boolean {
  const at = stageOf(stage);
  return at !== 'interrupting' && at !== 'compacting';
}
