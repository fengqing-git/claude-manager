import { Repeat2 } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { PriorityChip } from '@/features/team/orders/PriorityChip';
import type { TeamJobState, TeamPriority } from '@/ipc/types';
import { type Asks, JobStateIcon, useStateWord } from './JobStateChip';
import styles from './TaskLineView.module.css';

export interface TaskLineProps {
  title: string;
  state: TeamJobState | null;
  /** With 待回答: who the question waits on. */
  asks?: Asks;
  priority: TeamPriority | null;
  /** Times it was sent back. */
  round?: number;
  /** Who works on it or may take it, at the end of the row. */
  who?: ReactNode;
  /** Marked high-risk: reviewed as soon as it is handed in. */
  isRisky?: boolean;
  /** Being reviewed in the background now. */
  isActive?: boolean;
  /** Just accepted, while the row is on screen. */
  isFresh?: boolean;
  /** More about it, for the pointer resting on the row. */
  detail?: string;
  /** Opens it on the 協作 page; a row without one is only read. */
  onOpen?: () => void;
}

/**
 * One task in a short list of the chat: its state's mark, title, priority when it is not 中,
 * the round once sent back, and who. Rows of one list share their columns, so tags and faces
 * line up and a state that changes moves nothing.
 */
export function TaskLineView({
  title,
  state,
  asks,
  priority,
  round = 0,
  who,
  isRisky = false,
  isActive,
  isFresh,
  detail,
  onOpen,
}: TaskLineProps) {
  const { t } = useTranslation();
  const word = useStateWord();
  const shownTitle = title || t('teamChat.task.untitled');
  const roundWords = round > 0 ? t('teamChat.task.round', { round: round + 1 }) : null;
  const parts = [
    shownTitle,
    priority && priority !== 'normal' ? t(`teamOrders.priority.${priority}`) : null,
    state ? word(state, asks) : null,
    roundWords,
    isRisky ? t('teamChat.task.risky') : null,
  ].filter(Boolean);
  const content = (
    <>
      <span className={styles.mark} aria-hidden="true">
        {state ? (
          <JobStateIcon
            state={state}
            asks={asks}
            size="glyph"
            isActive={isActive}
            isFresh={isFresh}
          />
        ) : (
          <span className={styles.pending} />
        )}
      </span>
      <span className={styles.title} aria-hidden="true">
        {shownTitle}
      </span>
      <span className={styles.tags} aria-hidden="true">
        {isRisky && <span className={styles.risky}>{t('teamChat.task.risky')}</span>}
        {roundWords && (
          <span className={styles.round}>
            <Repeat2 />
            {roundWords}
          </span>
        )}
        {priority && priority !== 'normal' && <PriorityChip priority={priority} />}
      </span>
      <span className={styles.who} aria-hidden="true">
        {who}
      </span>
    </>
  );
  const label = parts.join(t('common.listSeparator'));
  return (
    <li className={styles.item}>
      {onOpen ? (
        <button
          type="button"
          className={styles.row}
          title={detail}
          aria-label={label}
          onClick={onOpen}
        >
          {content}
        </button>
      ) : (
        <div className={styles.row} title={detail}>
          <span className="visually-hidden">{label}</span>
          {content}
        </div>
      )}
    </li>
  );
}

/** A list of task rows that share their columns. */
export function TaskLines({
  label,
  children,
  isScrolling = false,
}: {
  label: string;
  children: ReactNode;
  /** A long list keeps to a few rows' height and scrolls inside. */
  isScrolling?: boolean;
}) {
  return (
    <ul className={styles.list} aria-label={label} data-scrolling={isScrolling || undefined}>
      {children}
    </ul>
  );
}
