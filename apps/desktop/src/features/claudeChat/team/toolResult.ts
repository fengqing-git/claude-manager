// What the work-order tools answered, read back from their text: the daemon writes one JSON
// object for the main account's Claude (`team/tools_view.rs`, `tools_read.rs`). Everything here
// is the answer as it was then; the cards look the live task up by `job` or its number.
import { firstJsonObject } from '@/features/team/delegateResult';
import type { TeamJobState, TeamPriority } from '@/ipc/types';

const STATES: readonly TeamJobState[] = [
  'queued',
  'starting',
  'working',
  'waiting_answer',
  'pausing',
  'paused',
  'review',
  'changes_requested',
  'done',
  'failed',
  'cancelled',
];
const PRIORITIES: readonly TeamPriority[] = ['urgent', 'high', 'normal', 'low'];
const JOB_ID = /^t[a-z0-9]{4}$/;
const SHOWN_ID = /^(T-\d{1,9}|t[a-z0-9]{4})$/;
/** Rows read from one answer; a list never gives more than the tool's own limit. */
const MAX_ROWS = 200;
const MAX_TITLE_CHARS = 200;
const MAX_TEXT_CHARS = 4000;

/** A task as one tool answer showed it. */
export interface TaskLine {
  /** `T-0012`, or the short id of a task from before work orders. */
  id: string;
  /** The short id, when the answer gave it. */
  job: string | null;
  title: string;
  state: TeamJobState | null;
  priority: TeamPriority | null;
  helper: string | null;
  /** Times it was sent back. */
  round: number;
  /** With 待回答: who the question waits on. */
  asks?: 'owner' | 'main';
}

type Fields = Record<string, unknown>;

const record = (value: unknown): Fields | null =>
  typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Fields) : null;

const text = (value: unknown, max = MAX_TEXT_CHARS): string =>
  typeof value === 'string' ? value.trim().slice(0, max) : '';

const count = (value: unknown): number =>
  typeof value === 'number' && Number.isFinite(value) && value > 0 ? Math.floor(value) : 0;

const oneOf = <T extends string>(list: readonly T[], value: unknown): T | null =>
  typeof value === 'string' && (list as readonly string[]).includes(value) ? (value as T) : null;

export const stateIn = (value: unknown): TeamJobState | null => oneOf(STATES, value);

/** A task's name in what the main account wrote: `T-0012` or a short id. */
export function taskRef(value: unknown): string | null {
  const name = text(value, 16);
  if (/^t-\d+$/i.test(name)) return name.toUpperCase();
  return SHOWN_ID.test(name) ? name : null;
}

/** The daemon's answer, also when the text is the MCP content itself. */
export function answerOf(output: string): Fields | null {
  const found = firstJsonObject(output);
  if (found && typeof found.text === 'string' && !('id' in found) && !('error' in found)) {
    return firstJsonObject(found.text) ?? found;
  }
  return found;
}

function lineOf(value: unknown): TaskLine | null {
  const fields = record(value);
  if (!fields) return null;
  const job = text(fields.job, 8);
  const id = taskRef(fields.id) ?? (JOB_ID.test(job) ? job : null);
  if (!id) return null;
  return {
    id,
    job: JOB_ID.test(job) ? job : null,
    title: text(fields.title, MAX_TITLE_CHARS),
    state: stateIn(fields.state),
    priority: oneOf(PRIORITIES, fields.priority),
    helper: text(fields.helper, 64) || null,
    round: count(fields.round),
    ...asksIn(fields.question),
  };
}

/** Who an open question waits on: the snapshot names it, a list row says it in words. */
function asksIn(value: unknown): { asks?: 'owner' | 'main' } {
  const to = record(value)?.to;
  if (to === 'owner' || to === 'main') return { asks: to };
  if (typeof value !== 'string') return {};
  if (/the user/i.test(value)) return { asks: 'owner' };
  return /asks you/i.test(value) ? { asks: 'main' } : {};
}

function linesOf(value: unknown): TaskLine[] {
  if (!Array.isArray(value)) return [];
  return value
    .slice(0, MAX_ROWS)
    .map(lineOf)
    .filter((line): line is TaskLine => line !== null);
}

function refsOf(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  return value
    .slice(0, MAX_ROWS)
    .map(taskRef)
    .filter((ref): ref is string => ref !== null);
}

/** One task after a change, or as `get_task` shows it, with what the change set free. */
export interface TaskAnswer extends TaskLine {
  /** Tasks that may start now that this one was accepted. */
  unblocked: string[];
}

export function taskAnswerOf(output: string): TaskAnswer | null {
  const answer = answerOf(output);
  const line = lineOf(answer);
  if (!answer || !line) return null;
  return { ...line, unblocked: refsOf(answer.unblocked) };
}

/** `create_tasks`: the tasks it added, and a word on the factory when it is paused. */
export interface CreatedTasks {
  tasks: TaskLine[];
  isFactoryPaused: boolean;
}

export function createdTasksOf(output: string): CreatedTasks | null {
  const answer = answerOf(output);
  if (!answer || !Array.isArray(answer.jobs)) return null;
  return {
    tasks: linesOf(answer.jobs).filter((line) => line.job !== null),
    isFactoryPaused: typeof answer.note === 'string' && /paused/i.test(answer.note),
  };
}

/** `list_tasks`: the rows it showed, and how many more there were. */
export interface TaskList {
  tasks: TaskLine[];
  more: number;
}

export function taskListOf(output: string): TaskList | null {
  const answer = answerOf(output);
  if (!answer || !Array.isArray(answer.tasks)) return null;
  return { tasks: linesOf(answer.tasks), more: count(answer.more) };
}

/** `factory`: whether tasks start by themselves, how many are in each state, what is next. */
export interface FactoryView {
  isRunning: boolean;
  counts: Partial<Record<TeamJobState, number>>;
  review: string[];
  next: TaskLine[];
}

export function factoryOf(output: string): FactoryView | null {
  const answer = answerOf(output);
  if (!answer || (answer.factory !== 'running' && answer.factory !== 'paused')) return null;
  const counts: Partial<Record<TeamJobState, number>> = {};
  for (const [key, value] of Object.entries(record(answer.counts) ?? {})) {
    const state = stateIn(key);
    if (state && count(value) > 0) counts[state] = count(value);
  }
  return {
    isRunning: answer.factory === 'running',
    counts,
    review: refsOf(answer.review),
    next: linesOf(answer.next),
  };
}

/** One message that went with a team call's answer: a helper's, or what the user told one. */
export interface HelperMessage {
  /** The task, as the answer named it. */
  id: string;
  /** Its short id, when the answer gave it. */
  job: string | null;
  helper: string;
  text: string;
  /** When it was sent, as the answer wrote it; empty when it did not say. */
  sentAt: string;
}

/** `wait`: where each task it waited on stands, and the messages that came. */
export interface WaitResult {
  tasks: TaskLine[];
  /** What the helpers wrote to the main account (`helperMessages`). */
  messages: HelperMessage[];
  /** What the user told a helper, passed on to the main account (`userMessages`). */
  userMessages: HelperMessage[];
  notFound: string[];
}

function messagesOf(value: unknown): HelperMessage[] {
  if (!Array.isArray(value)) return [];
  return value
    .slice(0, MAX_ROWS)
    .map((entry): HelperMessage | null => {
      const fields = record(entry);
      const id = taskRef(fields?.id) ?? taskRef(fields?.job);
      const job = text(fields?.job, 8);
      const message = text(fields?.text);
      return id && message
        ? {
            id,
            job: JOB_ID.test(job) ? job : null,
            helper: text(fields?.helper, 64),
            text: message,
            sentAt: text(fields?.sentAt, 40),
          }
        : null;
    })
    .filter((message): message is HelperMessage => message !== null);
}

export function waitResultOf(output: string): WaitResult | null {
  const answer = answerOf(output);
  if (!answer || !Array.isArray(answer.jobs)) return null;
  return {
    tasks: linesOf(answer.jobs),
    messages: messagesOf(answer.helperMessages),
    userMessages: messagesOf(answer.userMessages),
    notFound: refsOf(answer.notFound),
  };
}

/** One task of an `accept` given several: as it is now, or why it was not accepted. */
export type AcceptResult =
  | { isAccepted: true; line: TaskLine }
  | {
      isAccepted: false;
      /** The task as the main account named it. */
      ref: string;
      /** The daemon's words for Claude. */
      error: string;
    };

/** `accept` with `jobs`: each task in the order given, and how many were accepted. */
export interface AcceptedTasks {
  results: AcceptResult[];
  accepted: number;
  refused: number;
  /** Tasks that may start now that these were accepted. */
  unblocked: string[];
}

export function acceptedOf(output: string): AcceptedTasks | null {
  const answer = answerOf(output);
  if (!answer || !Array.isArray(answer.results)) return null;
  const results = answer.results.slice(0, MAX_ROWS).flatMap((value): AcceptResult[] => {
    const fields = record(value);
    if (!fields) return [];
    if (fields.accepted === true) {
      const line = lineOf(fields);
      return line ? [{ isAccepted: true, line }] : [];
    }
    const ref = text(fields.job, 40);
    return ref ? [{ isAccepted: false, ref, error: text(fields.error, 1200) }] : [];
  });
  const accepted = results.filter((result) => result.isAccepted).length;
  return {
    results,
    accepted,
    refused: results.length - accepted,
    unblocked: refsOf(answer.unblocked),
  };
}

export type HistoryLine =
  | { kind: 'created'; at: string }
  | {
      kind: 'run';
      helper: string;
      cause: 'task' | 'continue' | 'reply' | 'fix';
      outcome: TeamJobState | null;
      workedSeconds: number;
      commits: number;
      at: string;
    }
  | {
      kind: 'review';
      round: number;
      isAccepted: boolean;
      /** The automatic check sent it back, not the main account. */
      isCheck: boolean;
      text: string;
      at: string;
    }
  | {
      kind: 'check';
      outcome: 'passed' | 'failed' | 'timed_out' | 'did_not_run';
      action: 'review' | 'sent_back' | 'needs_you';
      /** Checks in a row that failed the same way. */
      streak: number;
      command: string;
      at: string;
    }
  | { kind: 'reassigned'; from: string; at: string }
  /** 再試一次 asked for; `isAuto` when Claude Manager tried again by itself. */
  | { kind: 'retry'; isAuto: boolean; isYours: boolean; at: string }
  | { kind: 'cancelled'; isYours: boolean; at: string }
  | { kind: 'question'; to: 'owner' | 'main'; text: string; at: string }
  | { kind: 'answer'; isLeader: boolean; text: string; at: string };

/** `history`: what happened to a task, oldest first. */
export interface HistoryView {
  id: string;
  entries: HistoryLine[];
}

const CAUSES = ['task', 'continue', 'reply', 'fix'] as const;
const CHECK_OUTCOMES = ['passed', 'failed', 'timed_out', 'did_not_run'] as const;
const CHECK_ACTIONS = ['review', 'sent_back', 'needs_you'] as const;

function historyLine(value: unknown): HistoryLine | null {
  const fields = record(value);
  if (!fields) return null;
  const at = text(fields.at ?? fields.endedAt, 40);
  switch (fields.kind) {
    case 'created':
      return { kind: 'created', at };
    case 'run':
      return {
        kind: 'run',
        helper: text(fields.helper, 64),
        cause: oneOf(CAUSES, fields.cause) ?? 'task',
        outcome: stateIn(fields.outcome),
        workedSeconds: count(fields.workedSeconds),
        commits: Array.isArray(fields.commits) ? fields.commits.length : 0,
        at: text(fields.endedAt, 40),
      };
    case 'review':
      return {
        kind: 'review',
        round: count(fields.round),
        isAccepted: fields.verdict === 'accepted',
        isCheck: fields.by === 'automatic_check' || fields.by === 'check',
        text: text(fields.text),
        at,
      };
    case 'check':
      return {
        kind: 'check',
        outcome: oneOf(CHECK_OUTCOMES, fields.outcome) ?? 'did_not_run',
        action: oneOf(CHECK_ACTIONS, fields.action) ?? 'review',
        streak: count(fields.streak),
        command: text(fields.command, 200),
        at,
      };
    case 'reassigned':
      return { kind: 'reassigned', from: text(fields.from, 64), at };
    case 'retry':
      return {
        kind: 'retry',
        isAuto: fields.by === undefined || fields.by === 'claude_manager',
        isYours: fields.by === 'user',
        at,
      };
    case 'cancelled':
      return { kind: 'cancelled', isYours: fields.by === 'user', at };
    case 'question': {
      const question = record(fields.question);
      return {
        kind: 'question',
        to: question?.to === 'main' ? 'main' : 'owner',
        text: text(question?.question),
        at,
      };
    }
    case 'answer':
      return {
        kind: 'answer',
        isLeader: fields.by === 'leader' || fields.by === 'main_account',
        text: text(fields.text),
        at,
      };
    default:
      return null;
  }
}

export function historyOf(output: string): HistoryView | null {
  const answer = answerOf(output);
  const id = taskRef(answer?.id);
  if (!answer || !id || !Array.isArray(answer.entries)) return null;
  return {
    id,
    entries: answer.entries
      .slice(0, MAX_ROWS)
      .map(historyLine)
      .filter((line): line is HistoryLine => line !== null),
  };
}

/** One collaborator as `helpers` lists it. */
export interface HelperLine {
  name: string;
  isAgent: boolean;
  /** `claude3`, or the agent's kind. */
  detail: string;
  isReady: boolean;
  active: number;
  /** How many at once, when the account or agent has its own number. */
  limit: number | null;
}

export function helpersOf(output: string): HelperLine[] | null {
  const answer = answerOf(output);
  if (!answer || !Array.isArray(answer.helpers)) return null;
  return answer.helpers.slice(0, MAX_ROWS).flatMap((value): HelperLine[] => {
    const fields = record(value);
    if (!fields) return [];
    const isAgent = fields.type === 'agent';
    const name = text(isAgent ? fields.agent : fields.account, 64);
    if (!name) return [];
    return [
      {
        name,
        isAgent,
        detail: text(isAgent ? fields.kind : fields.command, 64),
        isReady: isAgent ? fields.available !== false : fields.state === 'running',
        active: count(fields.activeJobs),
        limit: typeof fields.concurrency === 'number' ? count(fields.concurrency) : null,
      },
    ];
  });
}

/** `message_task`: the message went to the task's worker, and how far it got. */
export interface MessageSent {
  job: string;
  delivery: 'queued' | 'sent' | 'delivered' | 'failed' | null;
}

export function messageSentOf(output: string): MessageSent | null {
  const answer = answerOf(output);
  const job = text(answer?.job, 8);
  if (!answer || !JOB_ID.test(job) || typeof answer.message !== 'string') return null;
  return { job, delivery: oneOf(['queued', 'sent', 'delivered', 'failed'] as const, answer.state) };
}
