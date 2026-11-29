import { type FocusEvent, type KeyboardEvent, memo, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { useStateWord } from '@/features/claudeChat/team/JobStateChip';
import type { TeamJob } from '@/ipc/types';
import { useCollaborator } from '../../collaborator';
import { asksOf } from '../../question/question';
import { useOutcomeLine } from '../../rowText';
import { nodeKey } from '../layout/scene';
import { FINISHED_GROUP, type MapFamily, type MapGoal } from '../mapModel';
import styles from './MapOutline.module.css';

type FocusNode = (key: string | null, isVisible: boolean) => void;

interface OutlineProps {
  goals: readonly MapGoal[];
  titleOf: (goal: MapGoal) => string;
  summaryOf: (goal: MapGoal) => string;
  expanded: string | null;
  showEnded: boolean;
  showFinished: boolean;
  onToggleGoal: (goal: string) => void;
  onOpenTask: (job: string) => void;
  onToggleEnded: () => void;
  onCollapse: () => void;
  /** The node the keyboard is on, and whether its ring should show. */
  onFocusNode: FocusNode;
}

function isFocusVisible(element: Element): boolean {
  try {
    return element.matches(':focus-visible');
  } catch {
    return true;
  }
}

const focusHandlers = (key: string, onFocusNode: FocusNode) => ({
  onFocus: (event: FocusEvent<HTMLButtonElement>) =>
    onFocusNode(key, isFocusVisible(event.currentTarget)),
  onBlur: () => onFocusNode(null, false),
});

/**
 * The map as a list, for the keyboard and for screen readers: each conversation, and once it is
 * opened, its tasks. It is not drawn; the map draws the focus where the list is. While a goal is
 * open, the others (out of sight) leave the tab order.
 */
export const MapOutline = memo(function MapOutline({
  goals,
  titleOf,
  summaryOf,
  expanded,
  showEnded,
  showFinished,
  onToggleGoal,
  onOpenTask,
  onToggleEnded,
  onCollapse,
  onFocusNode,
}: OutlineProps) {
  const { t } = useTranslation();
  const hint = useId();
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key !== 'Escape' || !expanded) return;
    event.stopPropagation();
    const goal = event.currentTarget.querySelector<HTMLButtonElement>(
      `[data-outline="${CSS.escape(nodeKey.goal(expanded))}"]`,
    );
    goal?.focus();
    onCollapse();
  };
  return (
    <div className={styles.outline}>
      <p id={hint}>{t('teamMap.outline.hint')}</p>
      <ul aria-label={t('teamMap.outline.label')} aria-describedby={hint} onKeyDown={onKeyDown}>
        {goals.map((goal) => {
          const isOpen = goal.key === expanded;
          const isGroup = goal.key === FINISHED_GROUP;
          const shown = showEnded ? goal.pillOrder : goal.pillOrder.filter((task) => !task.isEnded);
          const ended =
            goal.pillOrder.length - goal.pillOrder.filter((task) => !task.isEnded).length;
          return (
            <li key={goal.key}>
              <button
                type="button"
                data-outline={nodeKey.goal(goal.key)}
                aria-expanded={isGroup ? showFinished : isOpen}
                tabIndex={expanded && !isOpen ? -1 : undefined}
                onClick={() => onToggleGoal(goal.key)}
                {...focusHandlers(nodeKey.goal(goal.key), onFocusNode)}
              >
                {isGroup
                  ? titleOf(goal)
                  : t('teamMap.goal.label', { title: titleOf(goal), summary: summaryOf(goal) })}
              </button>
              {isOpen && (
                <ul>
                  {shown.map((task) => (
                    <li key={task.id}>
                      <OutlineTask
                        job={task.job}
                        family={task.family}
                        isEnded={task.isEnded}
                        onOpen={onOpenTask}
                        onFocusNode={onFocusNode}
                      />
                    </li>
                  ))}
                  {ended > 0 && (
                    <li>
                      <button
                        type="button"
                        data-outline={nodeKey.fold}
                        aria-expanded={showEnded}
                        onClick={onToggleEnded}
                        {...focusHandlers(nodeKey.fold, onFocusNode)}
                      >
                        {showEnded
                          ? t('teamMap.pill.hide')
                          : t('teamMap.pill.ended', { count: ended })}
                      </button>
                    </li>
                  )}
                </ul>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
});

/** One task in the list: re-rendered only when its own task changes. */
const OutlineTask = memo(function OutlineTask({
  job,
  isEnded,
  onOpen,
  onFocusNode,
}: {
  job: TeamJob;
  family: MapFamily;
  isEnded: boolean;
  onOpen: (job: string) => void;
  onFocusNode: FocusNode;
}) {
  const { t } = useTranslation();
  const word = useStateWord();
  const collaborator = useCollaborator(job);
  const outcome = useOutcomeLine(job);
  const who = job.helper || job.agent ? collaborator.name : t('teamMap.task.nobody');
  const facts = { title: job.title, state: word(job.state, asksOf(job)), who };
  return (
    <button
      type="button"
      data-outline={nodeKey.task(job.id)}
      onClick={() => onOpen(job.id)}
      {...focusHandlers(nodeKey.task(job.id), onFocusNode)}
    >
      {isEnded || !outcome.text
        ? t('teamMap.task.label', facts)
        : t('teamMap.task.labelStep', { ...facts, step: outcome.text })}
    </button>
  );
});
