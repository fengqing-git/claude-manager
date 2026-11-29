import type { TeamJobState } from '@/ipc/types';
import '@/features/team/orders/orderTones.css';
import {
  Ban,
  CircleAlert,
  CirclePause,
  ClipboardCheck,
  Clock3,
  LoaderCircle,
  MessageCircleQuestionMark,
  Undo2,
} from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { type Asks, stateWord } from '@/features/team/question/question';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ICON_XS } from '../kit/icons';
import styles from './JobStateChip.module.css';

/** States a card can be in before there is a task to follow. */
export type ChipState = TeamJobState | 'refused' | 'unknown';

/** A circled check, the mark of a task accepted. */
function Check() {
  return (
    <svg
      viewBox="0 0 24 24"
      width="12"
      height="12"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <circle cx="12" cy="12" r="10" />
      <path d="m8 12.5 2.8 2.8L16.2 9.4" />
    </svg>
  );
}

const ICONS: Record<ChipState, ReactNode> = {
  queued: <Clock3 {...ICON_XS} />,
  starting: <LoaderCircle {...ICON_XS} data-spin />,
  working: <DotsSpinner isSmall />,
  waiting_answer: <MessageCircleQuestionMark {...ICON_XS} />,
  pausing: <CirclePause {...ICON_XS} data-breathe />,
  paused: <CirclePause {...ICON_XS} />,
  review: <ClipboardCheck {...ICON_XS} />,
  changes_requested: <Undo2 {...ICON_XS} />,
  done: <Check />,
  failed: <CircleAlert {...ICON_XS} />,
  cancelled: <Ban {...ICON_XS} />,
  refused: <CircleAlert {...ICON_XS} />,
  unknown: null,
};

export type { Asks };

export function useStateWord(): (state: TeamJobState, asks?: Asks) => string {
  const { t } = useTranslation();
  return (state, asks) => stateWord(t, state, asks);
}

/**
 * A task's state in words with its own mark and tint, the one mapping the conversation, the
 * list and the 協作 page share, so it reads without color too: 待完成 is a quiet clock, 進行中
 * folds Claude's dots, 待回答 asks in blue, 待驗收 is violet, 需修改 rose, 已暫停 slate and
 * still, 失敗 amber; 已完成 is green only as it happens, then steps back.
 */
export function JobStateChip({
  state,
  asks,
  label,
  isFresh = false,
  isActive = false,
}: {
  state: ChipState;
  /** With 待回答: who the question waits on. */
  asks?: Asks;
  label?: string;
  /** Just done: the moment it shows its color. */
  isFresh?: boolean;
  /** Being looked at now, as a review under way: the mark breathes. */
  isActive?: boolean;
}) {
  const word = useStateWord();
  const text = label ?? (state === 'refused' || state === 'unknown' ? '' : word(state, asks));
  if (!text) return null;
  return (
    <span
      className={styles.chip}
      data-state={state}
      data-asks={asks}
      data-fresh={isFresh || undefined}
      data-active={isActive || undefined}
    >
      {ICONS[state]}
      <span>{text}</span>
    </span>
  );
}

/** Just the state's mark, for a list where every row has one; its name is read, not shown. */
export function JobStateIcon({
  state,
  asks,
  size = 'small',
  isActive = false,
  isFresh = false,
}: {
  state: TeamJobState;
  /** With 待回答: who the question waits on. */
  asks?: Asks;
  size?: 'glyph' | 'small' | 'large';
  /** Being looked at now, as a review under way: the mark breathes. */
  isActive?: boolean;
  /** Just done: the moment it shows its color. */
  isFresh?: boolean;
}) {
  const word = useStateWord();
  return (
    <span
      className={styles.icon}
      data-state={state}
      data-size={size}
      data-active={isActive || undefined}
      data-fresh={isFresh || undefined}
      data-asks={asks}
    >
      {ICONS[state]}
      <span className="visually-hidden">{word(state, asks)}</span>
    </span>
  );
}
