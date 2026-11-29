import { Check, CircleSlash, Lightbulb, Undo2 } from 'lucide-react';
import { useEffect, useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useTeamJobs } from '@/ipc/queries';
import type { Team, TeamSuggestion } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { announce } from '@/ui/LiveRegion';
import { useTeamsNav } from '../useTeamsNav';
import { useWhen } from '../words';
import { cardShown } from './revealCard';
import styles from './SuggestionCard.module.css';
import {
  decidedLine,
  suggestionBody,
  suggestionButton,
  suggestionRole,
  suggestionTitle,
} from './suggestionWords';
import { useActOnSuggestion } from './useDispatchChanges';

/** Tasks a card names by title; the rest are counted. */
const SHOWN_TASKS = 3;

/**
 * A suggestion card (遞補第 5 步): nobody in the team could take some work, and one press
 * fixes it — add a member, put a role back, let a role cover the kind, allow borrowing, or go
 * to 陣容. 「先不要」 leaves the tasks waiting. Once decided it folds into one quiet line.
 */
export function SuggestionCard({
  card,
  team,
  isCompact = false,
  isNew = false,
  className,
}: {
  card: TeamSuggestion;
  team: Team;
  /** In a task's detail rather than the conversation: no time, no list of tasks. */
  isCompact?: boolean;
  /** Set into the conversation just now: it comes in gently. */
  isNew?: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const go = useTeamsNav();
  const act = useActOnSuggestion();
  const showError = useErrorToast();
  const { data: jobs } = useTeamJobs();
  const titleId = useId();
  const box = useRef<HTMLElement | null>(null);
  const setBox = (element: HTMLElement | null) => {
    box.current = element;
  };
  const heading = useRef<HTMLHeadingElement>(null);
  const isOpen = card.state === 'open';
  // The conversation's card is the one a task's 「在對話裡看」 brings into view.
  useEffect(() => {
    if (isCompact) return;
    return cardShown(card.id, () => {
      const isCalm = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
      box.current?.scrollIntoView?.({ block: 'center', behavior: isCalm ? 'auto' : 'smooth' });
      heading.current?.focus({ preventScroll: true });
    });
  }, [card.id, isCompact]);

  const Icon = card.state === 'applied' ? Check : card.state === 'dismissed' ? Undo2 : CircleSlash;
  const title = suggestionTitle(card, team, t);
  const waiting = card.jobs
    .map((id) => jobs?.find((job) => job.id === id))
    .filter((job) => job !== undefined);
  const shown = waiting.slice(0, SHOWN_TASKS);
  const decide = (apply: boolean) =>
    act.mutate(
      { suggestion: card.id, apply },
      {
        onSuccess: () =>
          announce(apply ? t('teamsDispatch.card.done') : t('teamsDispatch.card.kept')),
        onError: (error) => showError(error),
      },
    );
  const primary = () => {
    if (card.action.type === 'openLineup') {
      const role = suggestionRole(card.action);
      const exists = role !== undefined && team.roles.some((one) => one.id === role);
      go({ tab: 'lineup', role: exists ? role : undefined, job: undefined }, { push: true });
      return;
    }
    decide(true);
  };
  return (
    <div
      ref={setBox}
      className={classNames(styles.box, className)}
      data-suggestion={card.id}
      data-state={card.state}
    >
      {/* Decided, the card folds away and the quiet line opens in its place. */}
      <Collapse isOpen={isOpen}>
        <section
          className={styles.card}
          data-compact={isCompact || undefined}
          data-arrived={isNew || undefined}
          aria-labelledby={titleId}
        >
          <span className={styles.tile} aria-hidden="true">
            <Lightbulb />
          </span>
          <div className={styles.body}>
            <div className={styles.head}>
              <h3 id={titleId} ref={heading} className={styles.title} tabIndex={-1}>
                {title}
              </h3>
              {!isCompact && <time className={styles.time}>{when.clock(card.createdAt)}</time>}
            </div>
            <p className={styles.text}>{suggestionBody(card, team, t)}</p>
            {!isCompact && waiting.length > 0 && (
              <div className={styles.tasks}>
                <span className={styles.count}>
                  {t('teamsDispatch.card.waiting', { count: waiting.length })}
                </span>
                <ul className={styles.list}>
                  {shown.map((job) => (
                    <li key={job.id}>
                      <button
                        type="button"
                        className={styles.task}
                        onClick={() => go({ job: job.id }, { push: true })}
                      >
                        {job.title}
                      </button>
                    </li>
                  ))}
                  {waiting.length > shown.length && (
                    <li className={styles.more}>
                      {t('teamsDispatch.card.more', { count: waiting.length - shown.length })}
                    </li>
                  )}
                </ul>
              </div>
            )}
            <div className={styles.actions}>
              <Button
                variant="primary"
                size="small"
                isPending={act.isPending && act.variables?.apply === true}
                isDisabled={act.isPending}
                onPress={primary}
              >
                {suggestionButton(card.action, t)}
              </Button>
              <Button
                variant="plain"
                size="small"
                isPending={act.isPending && act.variables?.apply === false}
                isDisabled={act.isPending}
                onPress={() => decide(false)}
              >
                {t('teamsDispatch.card.later')}
              </Button>
            </div>
          </div>
        </section>
      </Collapse>
      <Collapse isOpen={!isOpen}>
        <div className={styles.line} data-state={card.state} role="note">
          <span className={styles.lineText}>
            <Icon className={styles.lineIcon} aria-hidden="true" />
            {t('teamsDispatch.card.at', {
              line: decidedLine(card, team, t),
              time: when.clock(card.decidedAt ?? card.createdAt),
            })}
          </span>
        </div>
      </Collapse>
    </div>
  );
}
