import {
  ArrowUpRight,
  Ban,
  CircleAlert,
  CircleCheck,
  CirclePause,
  GitMerge,
  Handshake,
  MessageSquareQuote,
  MessageSquareText,
  Repeat2,
} from 'lucide-react';
import type { CSSProperties, ReactNode } from 'react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { FileTarget } from '@/features/claudeChat/fileLinks';
import { ChatButton } from '@/features/claudeChat/kit/ChatButton';
import { ChatTooltip } from '@/features/claudeChat/kit/ChatTooltip';
import { ICON_SM, ICON_XS } from '@/features/claudeChat/kit/icons';
import { Markdown } from '@/features/claudeChat/Markdown';
import { useJustReached } from '@/features/claudeChat/team/cardHooks';
import { JobStateChip } from '@/features/claudeChat/team/JobStateChip';
import { QuestionBlock } from '@/features/claudeChat/team/QuestionBlock';
import { useOpenTask, useTaskLookup } from '@/features/claudeChat/team/useTaskLookup';
import { CollaboratorFace } from '@/features/team/CollaboratorFace';
import { collaboratorNamed, collaboratorOf } from '@/features/team/collaborator';
import { roundOf } from '@/features/team/orders/orderModel';
import { PriorityChip } from '@/features/team/orders/PriorityChip';
import { isOwnNotice, withoutTaskNumbers } from '@/features/team/orders/taskTitle';
import { droppedWords } from '@/features/team/orders/waitWords';
import { useSentAnswer } from '@/features/team/question/answered';
import { asksOf, questionOf } from '@/features/team/question/question';
import { useHostAgents, useInstances } from '@/ipc/queries';
import type { TeamJob, TeamNotificationKind } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import styles from './NotifyCard.module.css';
import { NOTIFY_HEAD, type NotifyEntry, parseNotifyMessage, withoutFacts } from './notifyMessage';

/** Lines past this fold away until the person asks for the rest. */
const FOLDED_LINES = 6;
const FOLDED_CHARS = 600;

/**
 * What the quoted words are, said over them: the report's start, the reason, the helper's
 * message, or what the person told the helper.
 */
const TEXT_LABELS = {
  finished: 'teamChat.notify.text.finished',
  failed: 'teamChat.notify.text.failed',
  paused: 'teamChat.notify.text.paused',
  cancelled: null,
  message: 'teamChat.notify.text.message',
  user_message: 'teamNotify.card.userMessage',
  // Integration news reaches only a team's 監工, never an account's conversation.
  integration: null,
} as const satisfies Readonly<Record<TeamNotificationKind, string | null>>;

/** The message quiets `@` for the box; read, it is the helper's own. */
const shown = (text: string) => text.replace(/＠/g, '@');

const KIND_ICONS: Readonly<Record<TeamNotificationKind, ReactNode>> = {
  finished: <CircleCheck {...ICON_XS} />,
  failed: <CircleAlert {...ICON_XS} />,
  paused: <CirclePause {...ICON_XS} />,
  cancelled: <Ban {...ICON_XS} />,
  message: <MessageSquareText {...ICON_XS} />,
  user_message: <MessageSquareQuote {...ICON_XS} />,
  integration: <GitMerge {...ICON_XS} />,
};

/** Who did the task, as the task list knows them now, else by the name the message gave. */
function useHelper(entry: NotifyEntry, find: (ref: string) => TeamJob | undefined) {
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  const job = find(entry.job);
  return {
    job,
    helper: job
      ? collaboratorOf(job, instances, agents)
      : collaboratorNamed(shown(entry.helper), instances, agents),
  };
}

/** How the task stands now: its live state, or how it went when it is no longer listed. */
function Standing({ entry, job }: { entry: NotifyEntry; job: TeamJob | undefined }) {
  const { t } = useTranslation();
  const isFresh = useJustReached(job?.state ?? null, 'done');
  if (job) {
    return (
      <JobStateChip
        state={job.state}
        label={
          job.waiting?.reason === 'dependency_dropped'
            ? t('teamOrders.dropped.chip')
            : job.cancelling
              ? t('teamOrders.detail.cancelling')
              : undefined
        }
        asks={asksOf(job)}
        isActive={job.reviewing}
        isFresh={isFresh}
      />
    );
  }
  return (
    <span className={styles.kind} data-kind={entry.kind}>
      {KIND_ICONS[entry.kind]}
      <span>{t(`teamNotify.card.kind.${entry.kind}`)}</span>
    </span>
  );
}

function Entry({
  entry,
  find,
  onLink,
  onPath,
}: {
  entry: NotifyEntry;
  find: (ref: string) => TeamJob | undefined;
  onLink: (url: string) => void;
  onPath?: (target: FileTarget) => void;
}) {
  const { t } = useTranslation();
  const openTask = useOpenTask();
  const bodyId = useId();
  const { job, helper } = useHelper(entry, find);
  const answered = useSentAnswer(job?.id ?? '');
  const [isOpen, setIsOpen] = useState(false);
  const title = job?.title || shown(entry.title) || t('teamNotify.card.untitled');
  const format = useFormat();
  // A task that cannot start for what it waits on is said in the app's words, not the daemon's;
  // the daemon's own words never show a task number, whenever they were written.
  const isStuck = job?.waiting?.reason === 'dependency_dropped';
  const text =
    isStuck && job
      ? droppedWords(t, job, find, format.list)
      : isOwnNotice(entry.kind)
        ? withoutTaskNumbers(shown(entry.text), (number) => find(number)?.title)
        : shown(entry.text);
  const isLong = text.split('\n').length > FOLDED_LINES || text.length > FOLDED_CHARS;
  const round = job ? roundOf(job) : 0;
  const target = job?.id ?? entry.job;
  const label = isStuck ? undefined : TEXT_LABELS[entry.kind];
  const hue =
    helper.kind === 'account'
      ? ({ '--face-hue': `var(--hue-${helper.view.instance.color})` } as CSSProperties)
      : undefined;
  return (
    <li className={styles.entry} data-kind={entry.kind} style={hue}>
      <div className={styles.line}>
        <span className={styles.face}>
          <CollaboratorFace collaborator={helper} size="tiny" />
        </span>
        <span className={styles.who}>
          <span className={styles.helper}>{helper.name}</span>
          <span className={styles.title}>{title}</span>
          {job && job.priority !== 'normal' && <PriorityChip priority={job.priority} />}
          {round > 1 && (
            <span className={styles.round}>
              <Repeat2 aria-hidden="true" />
              {t('teamChat.task.round', { round })}
            </span>
          )}
        </span>
        <Standing entry={entry} job={job} />
        {/* Words where the card has room; a narrow card keeps the arrow, said on hover. */}
        <ChatTooltip content={t('teamNotify.card.openTaskNamed', { title })}>
          <ChatButton
            size="small"
            variant="ghost"
            aria-label={t('teamNotify.card.openTaskNamed', { title })}
            onPress={() => openTask(target)}
          >
            <span className={styles.open}>{t('teamNotify.card.openTask')}</span>
            <ArrowUpRight {...ICON_XS} />
          </ChatButton>
        </ChatTooltip>
      </div>
      {text && (
        <div className={styles.quote}>
          {label && <span className={styles.quoteLabel}>{t(label, { helper: helper.name })}</span>}
          <div id={bodyId} className={styles.body} data-folded={(isLong && !isOpen) || undefined}>
            <Markdown text={text} onLink={onLink} onPath={onPath} />
          </div>
        </div>
      )}
      {text && isLong && (
        <div className={styles.foot}>
          <ChatButton
            size="small"
            variant="ghost"
            aria-expanded={isOpen}
            aria-controls={bodyId}
            onPress={() => setIsOpen((open) => !open)}
          >
            {t(isOpen ? 'teamNotify.card.hide' : 'teamNotify.card.show')}
          </ChatButton>
        </div>
      )}
      {job && (questionOf(job) || answered) && (
        <div className={styles.question}>
          <QuestionBlock job={job} helperName={helper.name} />
        </div>
      )}
    </li>
  );
}

/**
 * News of the conversation's tasks as the app handed it over: not the person's words, so no
 * bubble of theirs and none of their message's actions; one line per task with who did it and
 * how it went, the helper's own words under it, and the way to the task.
 */
export function NotifyCard({
  tabId,
  itemId,
  text,
  onLink,
  onPath,
}: {
  /** The conversation it is drawn in, whose main account its task numbers belong to. */
  tabId?: string;
  itemId: string;
  text: string;
  onLink: (url: string) => void;
  onPath?: (target: FileTarget) => void;
}) {
  const { t } = useTranslation();
  const headId = useId();
  const find = useTaskLookup(tabId);
  const entries = parseNotifyMessage(text) ?? [];
  return (
    <article className={styles.card} data-item-id={itemId} aria-labelledby={headId}>
      <div className={styles.head}>
        <Handshake {...ICON_SM} />
        <span id={headId}>
          {t('teamNotify.card.title', { count: Math.max(entries.length, 1) })}
        </span>
      </div>
      {entries.length > 0 ? (
        <ul className={styles.entries}>
          {entries.map((entry, index) => (
            <Entry
              // biome-ignore lint/suspicious/noArrayIndexKey: a message's entries never change.
              key={index}
              entry={entry}
              find={find}
              onLink={onLink}
              onPath={onPath}
            />
          ))}
        </ul>
      ) : (
        <div className={styles.body}>
          <Markdown
            text={withoutFacts(text.trimStart().slice(NOTIFY_HEAD.length)).trim()}
            onLink={onLink}
          />
        </div>
      )}
    </article>
  );
}
