import type { TFunction } from 'i18next';
import { taskName } from '@/features/team/orders/taskTitle';
import { stateWord } from '@/features/team/question/question';
import type texts from '@/i18n/locales/zh-TW/teamChat.json';
import type { TeamJobState, TeamPriority } from '@/ipc/types';
import { tightenPunctuation } from '@/lib/quotes';
import type { ToolChild } from '../chatModel';
import {
  acceptedOf,
  factoryOf,
  type TaskLine,
  taskAnswerOf,
  taskListOf,
  waitResultOf,
} from './toolResult';

/** The work-order tools of the `team` server: the queue, its order and the reviews. */
export const ORDER_TOOLS = [
  'create_tasks',
  'list_tasks',
  'get_task',
  'history',
  'update_task',
  'move_task',
  'accept',
  'send_back',
  'retry',
  'reassign',
  'factory',
  'message_task',
  'answer',
] as const;

export type OrderTool = (typeof ORDER_TOOLS)[number];

/** The tools of the built-in `team` server, as Claude Code names them. */
export type TeamTool =
  | 'helpers'
  | 'delegate'
  | 'wait'
  | 'pause'
  | 'resume'
  | 'reply'
  | 'cancel'
  | OrderTool;

const TOOLS: ReadonlySet<string> = new Set<TeamTool>([
  'helpers',
  'delegate',
  'wait',
  'pause',
  'resume',
  'reply',
  'cancel',
  ...ORDER_TOOLS,
]);

/** Calls drawn as a card of their own: a task handed over, or tasks added to the queue. */
export const isCardTool = (tool: TeamTool | null): boolean =>
  tool === 'delegate' || tool === 'create_tasks';

/**
 * The server as the conversation reached it: added to Claude Code directly, or through Claude
 * Desktop's plugin, whose servers' tools carry the plugin's name.
 */
const PREFIXES = ['mcp__team__', 'mcp__plugin_cm-desktop_team__'] as const;

export function teamToolOf(tool: string): TeamTool | null {
  const prefix = PREFIXES.find((candidate) => tool.startsWith(candidate));
  if (prefix === undefined) return null;
  const name = tool.slice(prefix.length);
  return TOOLS.has(name) ? (name as TeamTool) : null;
}

/** A call that handed a task over, whichever way its conversation reached the tools. */
export const isDelegateTool = (tool: string): boolean => teamToolOf(tool) === 'delegate';

function record(input: unknown): Record<string, unknown> {
  return typeof input === 'object' && input !== null && !Array.isArray(input)
    ? (input as Record<string, unknown>)
    : {};
}

function text(value: unknown): string {
  return typeof value === 'string' ? value.trim() : '';
}

const PRIORITIES: readonly TeamPriority[] = ['urgent', 'high', 'normal', 'low'];

type Steps = (typeof texts)['teamChat']['step'];
/** Phrases said both while a call runs and after: the rest only once it answered. */
type StepKey = keyof Steps['live'] & keyof Steps['done'];
type DoneKey = keyof Steps['done'];
type Values = Record<string, string | number>;

function priorityIn(value: unknown): TeamPriority | null {
  return typeof value === 'string' && (PRIORITIES as readonly string[]).includes(value)
    ? (value as TeamPriority)
    : null;
}

/** What the leader asked for, read from its call before any answer exists. */
export interface DelegateInput {
  /** The helper as the leader named it: a name or `claudeN`. */
  account: string;
  title: string;
  task: string;
  model: string | null;
  effort: string | null;
}

export function delegateInput(input: unknown): DelegateInput {
  const fields = record(input);
  return {
    account: text(fields.account) || text(fields.agent),
    title: text(fields.title),
    task: typeof fields.task === 'string' ? fields.task : '',
    model: text(fields.model) || null,
    effort: text(fields.effort) || null,
  };
}

/** A task a `create_tasks` call asks for, before it answers. */
export interface AskedTask {
  title: string;
  priority: TeamPriority;
  isRisky: boolean;
}

export function newTasks(input: unknown): AskedTask[] {
  const { tasks } = record(input);
  if (!Array.isArray(tasks)) return [];
  return tasks.map((task) => {
    const fields = record(task);
    return {
      title: text(fields.title),
      priority: priorityIn(fields.priority) ?? 'normal',
      isRisky: fields.risk === 'high',
    };
  });
}

/** The titles a `create_tasks` call asks for, before it answers. */
export function newTaskTitles(input: unknown): string[] {
  return newTasks(input).map((task) => task.title);
}

/** The tasks a call is about: `wait` may name several, or none for all of them. */
export function jobsOf(input: unknown): string[] {
  const { job, jobs } = record(input);
  if (Array.isArray(jobs)) return jobs.filter((id): id is string => typeof id === 'string');
  return typeof job === 'string' && job.trim() ? [job.trim()] : [];
}

/** The fields an `update_task` call changes, in the order the tool lists them. */
const FIELDS = ['title', 'task', 'criteria', 'priority', 'eligibility', 'depends_on'] as const;

export function changedFields(input: unknown): (typeof FIELDS)[number][] {
  const fields = record(input);
  return FIELDS.filter((field) => fields[field] !== undefined);
}

/** How a step names a task, when the task list knows it: by its title, never its number. */
export interface KnownJob {
  title: string;
}

export interface StepContext {
  known?: (job: string) => KnownJob | null;
  /** Names joined as the language lists them. */
  list?: (names: readonly string[]) => string;
}

/** A wait names this many tasks before it says how many more. */
const NAMED_TASKS = 3;

/**
 * A team call as one line that names the task by its title and says what changed:
 * 「把「登入頁」送回修改，進入第 2 輪」, 「把「報表」調到「高」」. A task the list no longer has is
 * 「一個任務」: its number is never shown.
 */
export function teamStepTitle(
  item: ToolChild,
  isLive: boolean,
  t: TFunction,
  context: StepContext = {},
): string {
  return tightenPunctuation(stepTitle(item, isLive, t, context));
}

function stepTitle(
  item: ToolChild,
  isLive: boolean,
  t: TFunction,
  { known = () => null, list }: StepContext,
): string {
  const tool = teamToolOf(item.tool);
  if (tool === null) return item.tool;
  const mood = isLive ? 'live' : 'done';
  const isDone = !isLive && item.state === 'done';
  const join = (names: readonly string[]) => (list ? list(names) : names.join('、'));
  const someTask = () => t('teamChat.task.some', { count: 1 });
  const titleOf = (ref: string) => known(ref)?.title;
  const name = (ref: string) => {
    const title = titleOf(ref);
    return title === undefined ? someTask() : taskName(t, title);
  };
  /** Several tasks: the first few the list knows by title, then how many in all. */
  const names = (titles: readonly (string | undefined)[]) => {
    const shown = titles
      .filter((title): title is string => title !== undefined)
      .slice(0, NAMED_TASKS)
      .map((title) => taskName(t, title));
    if (shown.length === 0) return t('teamChat.task.some', { count: titles.length });
    return shown.length < titles.length
      ? t('teamChat.step.moreTasks', { tasks: join(shown), count: titles.length })
      : join(shown);
  };
  const step = (key: StepKey, values: Values = {}) => t(`teamChat.step.${mood}.${key}`, values);
  const done = (key: DoneKey, values: Values = {}) => t(`teamChat.step.done.${key}`, values);
  const fields = record(item.input);
  const [job = ''] = jobsOf(item.input);
  // A task gone from the list is still named by the title the call's answer gave.
  const answered = isDone && !known(job) ? taskAnswerOf(item.output)?.title : undefined;
  const task = answered ? taskName(t, answered) : name(job);

  switch (tool) {
    case 'helpers':
    case 'list_tasks':
    case 'factory':
      if (isDone && tool === 'list_tasks') {
        const answer = taskListOf(item.output);
        if (answer) return done('list_tasksCount', { count: answer.tasks.length + answer.more });
      }
      if (isDone && tool === 'factory') {
        const answer = factoryOf(item.output);
        if (answer) return done(answer.isRunning ? 'factoryRunning' : 'factoryPaused');
      }
      return step(tool);
    case 'delegate': {
      const input = delegateInput(item.input);
      return step('delegate', { task: taskName(t, input.title), helper: input.account });
    }
    case 'create_tasks':
      return step('create_tasks', { count: newTasks(item.input).length });
    case 'wait': {
      const refs = jobsOf(item.input);
      const tasks = names(refs.map(titleOf));
      const all = refs.length === 0;
      const answer = isDone ? waitResultOf(item.output) : null;
      if (!answer) return all ? step('waitAll') : step('wait', { tasks });
      const lineName = (line: TaskLine) => {
        const title = (line.job ? titleOf(line.job) : undefined) ?? titleOf(line.id);
        if (title !== undefined) return taskName(t, title);
        return line.title ? taskName(t, line.title) : someTask();
      };
      const changes = answer.tasks.flatMap((line) =>
        line.state && hasNews(line.state)
          ? [
              t('teamChat.step.change', {
                task: lineName(line),
                state: stateWord(t, line.state, line.asks),
              }),
            ]
          : [],
      );
      if (answer.messages.length > 0) {
        changes.push(t('teamChat.step.messages', { count: answer.messages.length }));
      }
      if (answer.userMessages.length > 0) {
        changes.push(t('teamChat.step.userMessages', { count: answer.userMessages.length }));
      }
      if (changes.length === 0) {
        return all ? step('waitAll') : done('waitNothing', { tasks });
      }
      return all
        ? done('waitAllChanged', { changes: join(changes) })
        : done('waitChanged', { tasks, changes: join(changes) });
    }
    case 'update_task': {
      const changed = changedFields(item.input);
      if (isLive || changed.length === 0) return step('update_task', { task });
      return done('update_taskFields', {
        task,
        fields: join(changed.map((field) => t(`teamChat.field.${field}`))),
      });
    }
    case 'move_task': {
      if (isLive) return step('move_task', { task });
      const priority = priorityIn(fields.priority);
      const before = text(fields.before);
      const level = priority ? t(`teamOrders.priority.${priority}`) : '';
      if (priority && before) {
        return done('move_taskPriorityBefore', { task, priority: level, before: name(before) });
      }
      if (priority) return done('move_taskPriority', { task, priority: level });
      if (before) return done('move_taskBefore', { task, before: name(before) });
      return done('move_taskLast', { task });
    }
    case 'accept': {
      if (!Array.isArray(fields.jobs)) return step('accept', { task });
      const answer = isDone ? acceptedOf(item.output) : null;
      if (!answer) return step('acceptMany', { tasks: names(jobsOf(item.input).map(titleOf)) });
      const tasks = names(
        answer.results.map((result) =>
          result.isAccepted
            ? (titleOf(result.line.job ?? result.line.id) ?? result.line.title)
            : titleOf(result.ref),
        ),
      );
      return answer.refused === 0
        ? done('acceptMany', { tasks })
        : done('acceptSome', { tasks, accepted: answer.accepted, refused: answer.refused });
    }
    case 'send_back': {
      const round = isDone ? taskAnswerOf(item.output)?.round : undefined;
      return round
        ? done('send_backRound', { task, round: round + 1 })
        : step('send_back', { task });
    }
    case 'retry': {
      const helper = isDone ? taskAnswerOf(item.output)?.helper : null;
      return helper ? done('retryHelper', { task, helper }) : step('retry', { task });
    }
    default:
      return step(tool, { task });
  }
}

/** States a wait stops for: the main account has something to do, or to know. */
function hasNews(state: TeamJobState): boolean {
  return (
    state === 'review' ||
    state === 'waiting_answer' ||
    state === 'paused' ||
    state === 'failed' ||
    state === 'done' ||
    state === 'cancelled'
  );
}
