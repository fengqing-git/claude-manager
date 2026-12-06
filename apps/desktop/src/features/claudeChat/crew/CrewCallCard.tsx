import type { TFunction } from 'i18next';
import {
  Check,
  CircleAlert,
  GitMerge,
  ListOrdered,
  type LucideIcon,
  MessageCircleReply,
  Send,
  UsersRound,
  Zap,
} from 'lucide-react';
import { type ReactNode, useId } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { MemberAvatar } from '@/features/crew/people/MemberAvatar';
import { useRunsWith } from '@/features/crew/useRunsWith';
import type { CrewTask } from '@/ipc/types';
import { tightenPunctuation } from '@/lib/quotes';
import { Spinner } from '@/ui/Spinner';
import { Tooltip } from '@/ui/Tooltip';
import type { ToolItem } from '../chatModel';
import styles from './CrewCallCard.module.css';
import { useCrewCalls, useTaskTitles } from './crewCalls';
import {
  answerText,
  answerWent,
  crewToolOf,
  landedAs,
  lineupSize,
  type MergedTask,
  mergedTasks,
  refusalIn,
  startedTasks,
  tasksOfCall,
  type UpdatedTask,
  updatedTask,
} from './crewTools';
import { crewStepTitle } from './crewWords';
import { mergeNote } from './mergeNote';

/** Files a conflict names before it says how many more. */
const MAX_FILES = 4;

/** With no question open, an `answer` is no failure: it went as a message, or decided nothing. */
const ANSWER_TITLES = {
  running: 'crew.call.answering',
  answered: 'crew.call.answered',
  message: 'crew.call.answeredAsMessage',
  nothing: 'crew.call.notAnswered',
} as const;

type Tone = 'plain' | 'ok' | 'warn';

function Card({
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
  const reason = task.stop?.reason;
  const isMeant = reason === 'by_you' || reason === 'by_lead' || reason === 'update';
  return task.state === 'stopped' && isMeant ? 'rests' : task.state;
}

/** Two bolts for this one, as on its card. */
const FASTEST = 'ultrafast';

/** What a task works with, quietly after its title; whole in `id` for a screen reader. */
function ChipRuns({ id, task }: { id: string; task: CrewTask }) {
  const { t } = useTranslation();
  const runs = useRunsWith(task);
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
function TaskChip({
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
      {task && <ChipRuns id={runsId} task={task} />}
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

function Chips({ children }: { children: ReactNode }) {
  return <div className={styles.chips}>{children}</div>;
}

/** The lead's call that did not go through: what, and why in one line. */
function Refused({ tool, reason }: { tool: ToolItem; reason: string }) {
  const { t } = useTranslation();
  return (
    <Card icon={CircleAlert} title={crewStepTitle(tool, false, t)} tone="warn" isRunning={false}>
      {reason && <p className={styles.note}>{reason}</p>}
    </Card>
  );
}

function StartCard({ tool }: { tool: ToolItem }) {
  const { t } = useTranslation();
  const isRunning = tool.state === 'running';
  const tasks = startedTasks(tool);
  const problems = tasks.filter((task) => task.problem !== null).length;
  const count = tasks.length - problems;
  const title = isRunning
    ? t('crew.call.live.start', { count: tasks.length })
    : problems > 0
      ? t('crew.call.startedSome', { count, problems })
      : t('crew.call.done.start', { count });
  return (
    <Card icon={Send} title={title} isRunning={isRunning}>
      <Chips>
        {tasks.map((task, at) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: a call's tasks never change places.
          <TaskChip key={at} {...task} />
        ))}
      </Chips>
    </Card>
  );
}

function MergeCard({ tool }: { tool: ToolItem }) {
  const { t } = useTranslation();
  const titleOf = useTaskTitles([tool]);
  const isRunning = tool.state === 'running';
  const results = mergedTasks(tool);
  if (isRunning || results.length === 0) {
    const ids = tasksOfCall(tool);
    return (
      <Card
        icon={GitMerge}
        // An answer that could not be read: what was asked, not what became of it.
        title={
          isRunning ? t('crew.call.live.merge', { count: ids.length }) : t('crew.call.what.merge')
        }
        isRunning={isRunning}
      >
        <Chips>
          {ids.map((id) => (
            <TaskChip key={id} id={id} title={titleOf(id) ?? ''} />
          ))}
        </Chips>
      </Card>
    );
  }
  const nameOf = (one: MergedTask) => one.title || (one.id && titleOf(one.id)) || '';
  const merged = results.filter((one) => one.result === 'merged' || one.result === 'nothing');
  const rest = results.filter((one) => one.result === 'conflict' || one.result === 'refused');
  return (
    <>
      {merged.length > 0 && (
        <Card
          icon={GitMerge}
          title={t('crew.call.done.merge', { count: merged.length })}
          tone="ok"
          isRunning={false}
        >
          <Chips>
            {merged.map((one, at) => (
              <TaskChip key={one.id ?? at} id={one.id} title={nameOf(one)} />
            ))}
          </Chips>
          {merged.map(
            (one, at) =>
              one.reason && (
                <p key={one.id ?? at} className={styles.note} title={one.reason}>
                  {mergeNote(one.reason, t)}
                </p>
              ),
          )}
        </Card>
      )}
      {rest.map((one, at) => (
        <Card
          key={one.id ?? at}
          icon={CircleAlert}
          title={t(one.result === 'conflict' ? 'crew.call.conflict' : 'crew.call.notMerged')}
          tone="warn"
          isRunning={false}
        >
          <Chips>
            <TaskChip id={one.id} title={nameOf(one)} />
          </Chips>
          {one.files.length > 0 && <Files files={one.files} />}
          {one.reason && <p className={styles.note}>{one.reason}</p>}
        </Card>
      ))}
    </>
  );
}

/** The files in a merge's way: the first few, and how many more. */
export function Files({ files }: { files: readonly string[] }) {
  const { t } = useTranslation();
  const shown = files.slice(0, MAX_FILES);
  return (
    <ul className={styles.files} title={files.join('\n')}>
      {shown.map((file) => (
        <li key={file}>{file}</li>
      ))}
      {files.length > shown.length && (
        <li className={styles.moreFiles}>
          {t('crew.call.moreFiles', { count: files.length - shown.length })}
        </li>
      )}
    </ul>
  );
}

/** More tasks than this are counted. */
const MAX_NAMED = 3;

/** What a task waits for from now on, in one line; null where the call says nothing of it. */
function waitWords(
  { dependsOn, uses, isFirst }: UpdatedTask,
  titleOf: (id: string) => string | undefined,
  t: TFunction,
): string | null {
  const join = t('chat.tools.join');
  const parts: string[] = [];
  if (dependsOn) {
    const named = dependsOn.map((id) => {
      const title = titleOf(id);
      return title ? t('crew.call.task', { title }) : null;
    });
    const isNamed = named.length <= MAX_NAMED && named.every((each) => each !== null);
    if (dependsOn.length === 0) parts.push(t('crew.call.waits.none'));
    else if (isNamed) parts.push(t('crew.call.waits.tasks', { tasks: named.join(join) }));
    else parts.push(t('crew.call.waits.many', { count: dependsOn.length }));
  }
  if (uses) {
    const names = uses.map((name) => t('crew.call.task', { title: name })).join(join);
    parts.push(
      uses.length > 0 ? t('crew.call.waits.uses', { names }) : t('crew.call.waits.noUses'),
    );
  }
  if (isFirst !== null) parts.push(t(`crew.call.waits.${isFirst ? 'first' : 'inOrder'}`));
  return parts.length > 0 ? tightenPunctuation(parts.join(t('crew.call.waits.join'))) : null;
}

function UpdateCard({ tool }: { tool: ToolItem }) {
  const { t } = useTranslation();
  const titleOf = useTaskTitles([tool]);
  const isRunning = tool.state === 'running';
  const [id] = tasksOfCall(tool);
  const words = waitWords(updatedTask(tool), titleOf, t);
  return (
    <Card
      icon={ListOrdered}
      title={t(isRunning ? 'crew.call.updating' : 'crew.call.updated')}
      isRunning={isRunning}
    >
      {id && (
        <Chips>
          <TaskChip id={id} title={titleOf(id) ?? ''} />
        </Chips>
      )}
      {words && <p className={styles.note}>{words}</p>}
    </Card>
  );
}

function LandCard({ tool }: { tool: ToolItem }) {
  const { t } = useTranslation();
  const isRunning = tool.state === 'running';
  const landed = landedAs(tool);
  const into = landed?.into;
  let title = t(isRunning ? 'crew.call.live.land' : 'crew.call.what.land');
  if (landed?.isLanded && into) title = t('crew.call.landedInto', { into });
  else if (landed && !landed.isLanded) title = t('crew.call.notLanded');
  const isWarn = landed !== null && !landed.isLanded;
  return (
    <Card
      icon={isWarn ? CircleAlert : landed ? Check : GitMerge}
      title={title}
      tone={isWarn ? 'warn' : landed?.isLanded ? 'ok' : 'plain'}
      isRunning={isRunning}
    />
  );
}

/**
 * One of 監工's calls that matters to the person, as a quiet card in plain words: tasks handed
 * out, taken in, a conflict, an answer, what a task waits for, the goal landed, a lineup proposed.
 */
export function CrewCallCard({ tool }: { tool: ToolItem }) {
  const { t } = useTranslation();
  const titleOf = useTaskTitles([tool]);
  const reason = refusalIn(tool);
  if (reason !== null) return <Refused tool={tool} reason={reason} />;
  const isRunning = tool.state === 'running';
  switch (crewToolOf(tool.tool)) {
    case 'start':
      return <StartCard tool={tool} />;
    case 'merge':
      return <MergeCard tool={tool} />;
    case 'update':
      return <UpdateCard tool={tool} />;
    case 'land':
      return <LandCard tool={tool} />;
    case 'answer': {
      const [id] = tasksOfCall(tool);
      const words = answerText(tool);
      const title = ANSWER_TITLES[isRunning ? 'running' : answerWent(tool)];
      return (
        <Card icon={MessageCircleReply} title={t(title)} isRunning={isRunning}>
          {id && (
            <Chips>
              <TaskChip id={id} title={titleOf(id) ?? ''} />
            </Chips>
          )}
          {words && <p className={styles.note}>{words}</p>}
        </Card>
      );
    }
    default:
      return (
        <Card
          icon={UsersRound}
          title={t(`crew.call.${isRunning ? 'live' : 'done'}.propose_lineup`, {
            count: lineupSize(tool),
          })}
          isRunning={isRunning}
        />
      );
  }
}
