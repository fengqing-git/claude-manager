// What 駕駛員's call cards are made of: a quiet card with a line of words, and the tasks it is about
// as chips that open them.
import { CircleAlert, type LucideIcon, Zap } from 'lucide-react';
import { type ReactNode, useId } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { isTrouble } from '@/features/crew/model/rail';
import { MemberAvatar } from '@/features/crew/people/MemberAvatar';
import { useRunsWith } from '@/features/crew/useRunsWith';
import type { ClaudeEngine, CrewTask } from '@/ipc/types';
import { Spinner } from '@/ui/Spinner';
import { Tooltip } from '@/ui/Tooltip';
import styles from './CrewCallCard.module.css';
import { useCrewCalls } from './crewCalls';

export type Tone = 'plain' | 'ok' | 'warn';

export function Card({
  icon: Icon,
  title,
  tone = 'plain',
  isRunning,
  children,
}: {
  icon: LucideIcon;
  title: string;
  tone?: Tone;
  isRunning: boolean;
  children?: ReactNode;
}) {
  return (
    <div className={styles.card} data-tone={tone}>
      <p className={styles.head}>
        <span className={styles.icon} aria-hidden="true">
          {isRunning ? <Spinner size="small" /> : <Icon />}
        </span>
        <span className={styles.title}>{title}</span>
      </p>
      {children}
    </div>
  );
}

/** How a chip's dot reads: the person's move, at work, done, in trouble; else quiet. */
function dotOf(task: CrewTask): string {
  if (task.next === 'you') return 'you';
  return task.state === 'stopped' && !isTrouble(task) ? 'rests' : task.state;
}

/** Two bolts for this one, as on its card. */
const FASTEST = 'ultrafast';

/** What a task works with, quietly after its title; whole in `id` for a screen reader. */
function ChipRuns({
  id,
  task,
  engine,
}: {
  id: string;
  task: CrewTask;
  engine: ClaudeEngine | undefined;
}) {
  const { t } = useTranslation();
  const runs = useRunsWith(task, engine);
  const tip = [
    runs.words.sentence,
    runs.speed ? t('crewLineup.speed.is', { tier: runs.speed }) : null,
  ]
    .filter(Boolean)
    .join(t('common.listSeparator'));
  return (
    <>
      <span className={styles.chipRuns} title={tip} aria-hidden="true">
        <span className={styles.chipRunsText}>
          {[runs.words.model, runs.words.effort].filter(Boolean).join(' · ')}
        </span>
        {runs.speed && <Zap className={styles.chipSpeed} />}
        {runs.speed && task.tier === FASTEST && <Zap className={styles.chipSpeed} />}
      </span>
      <span id={id} className="visually-hidden">
        {tip}
      </span>
    </>
  );
}

/**
 * A task by its title and what it works with: pressed it opens beside the conversation,
 * ⌘-pressed in the middle.
 */
export function TaskChip({
  id,
  title,
  member,
  problem,
}: {
  id: string | null;
  title: string;
  member?: string;
  problem?: string | null;
}) {
  const { t } = useTranslation();
  const runsId = useId();
  const calls = useCrewCalls();
  const task = id ? calls?.taskOf(id) : undefined;
  const card = calls?.project.members.find((each) => each.id === task?.member);
  const face = card ?? (member ? calls?.memberNamed(member) : undefined);
  const words = task?.title ?? title;
  const shown = words || t('crew.call.someTask');
  const inside = (
    <>
      {face && calls && (
        <MemberAvatar
          project={calls.project.id}
          member={face}
          size={20}
          className={styles.chipFace}
        />
      )}
      <span className={styles.chipTitle}>{shown}</span>
      {task && <ChipRuns id={runsId} task={task} engine={card?.engine} />}
      {task && <span className={styles.chipDot} data-state={dotOf(task)} />}
    </>
  );
  if (problem) {
    return (
      <Tooltip content={problem}>
        <Button className={styles.chip} data-problem="">
          <CircleAlert className={styles.chipAlert} aria-hidden="true" />
          {inside}
        </Button>
      </Tooltip>
    );
  }
  if (!id || !calls) return <span className={styles.chip}>{inside}</span>;
  return (
    <Button
      className={styles.chip}
      data-opens=""
      aria-label={t('crew.call.open', { title: shown })}
      aria-describedby={task ? runsId : undefined}
      onPress={(event) => calls.open(id, event.metaKey || event.ctrlKey ? 'middle' : 'side')}
    >
      {inside}
    </Button>
  );
}

export function Chips({ children }: { children: ReactNode }) {
  return <div className={styles.chips}>{children}</div>;
}
