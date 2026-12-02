// The one line a task's row and header say (docs/crew.md〈介面〉): what it does, waits for, asks or
// stopped on, in plain words, and whose move it is in its tone. Other tasks are named by their
// titles, never by their ids.
import type { TFunction } from 'i18next';
import type {
  CrewClosedHow,
  CrewMember,
  CrewStopReason,
  CrewTask,
  CrewWait,
  CrewWorker,
} from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { heldWords, problemWords, restWords, type StateWords, shortWords } from './words';

/** What the line takes from the rest of the project. */
export interface WordContext {
  titleOf: (task: string) => string | undefined;
  memberOf: (member: string | undefined) => CrewMember | undefined;
  /** The task's worker, by its card's engine. */
  workerOf: (task: Pick<CrewTask, 'worker' | 'member'>) => CrewWorker | null | undefined;
  clock: (at: string) => string;
  isPaused: boolean;
}

/** One line of plain text: a question or a report may run over several. */
export function oneLine(text: string | undefined): string {
  return (text ?? '').replace(/\s+/g, ' ').trim();
}

function working(task: CrewTask, context: WordContext, t: TFunction): string {
  if (context.isPaused) return t('crew.line.working.pausing');
  const activity = task.activity;
  const text = oneLine(activity?.text);
  switch (activity?.kind) {
    case 'starting':
      return t('crew.line.working.starting');
    case 'thinking':
      return text || t('crew.line.working.thinking');
    case 'command':
      return text ? t('crew.line.working.command', { text }) : t('crew.line.working.commandBare');
    case 'tool':
      return text ? t('crew.line.working.tool', { text }) : t('crew.line.working.toolBare');
    case 'retrying':
      return t('crew.line.working.retrying');
    case undefined:
      return t('crew.line.working.plain');
  }
}

function dependency(wait: CrewWait, isLeads: boolean, context: WordContext, t: TFunction): string {
  const ids = wait.tasks ?? [];
  const first = ids.map(context.titleOf).find((title) => title !== undefined);
  if (first === undefined) return t('crew.line.wait.dependencyUnknown', { count: ids.length });
  if (isLeads) return t('crew.line.wait.dependencyStuck', { title: first });
  return ids.length > 1
    ? t('crew.line.wait.dependencyMany', { title: first, count: ids.length })
    : t('crew.line.wait.dependency', { title: first });
}

/** Why something waits, said the same for one task and for several that share a row. */
export function waitWords(
  task: Pick<CrewTask, 'wait' | 'member' | 'memberName' | 'worker' | 'workerName' | 'next'>,
  context: WordContext,
  t: TFunction,
): string {
  const wait = task.wait;
  switch (wait?.reason) {
    case 'dependency':
      return dependency(wait, task.next === 'lead', context, t);
    case 'seat':
      return context.memberOf(task.member)?.isHeld
        ? heldWords(t, task.memberName)
        : tightenPunctuation(t('crew.line.wait.seat', { member: spacedName(task.memberName) }));
    case 'resting': {
      const worker = context.workerOf(task);
      if (worker?.state === 'unavailable') {
        return problemWords(t, worker.problem, task.workerName);
      }
      return restWords(t, wait.until ?? worker?.until, context.clock, task.workerName);
    }
    case 'memory':
      return shortWords(t, wait.short, task.workerName);
    case 'capacity':
      return wait.capacity
        ? t('crew.line.wait.capacity', { name: wait.capacity })
        : t('crew.line.wait.capacityBare');
    case 'folder':
      return tightenPunctuation(t('crew.line.wait.folder', { name: spacedName(task.workerName) }));
    case 'paused':
      return t('crew.line.wait.paused');
    case undefined:
      return t('crew.line.wait.plain');
  }
}

export function stopWords(reason: CrewStopReason | undefined, t: TFunction): string {
  return reason ? t(`crew.line.stopped.${reason}`) : t('crew.line.stopped.plain');
}

export function closedWords(how: CrewClosedHow | undefined, t: TFunction): string {
  return how ? t(`crew.line.closed.${how}`) : t('crew.line.closed.plain');
}

/** Its line; `isBrief` where the question or the report stands in full beside it. */
export function taskLine(
  task: CrewTask,
  context: WordContext,
  t: TFunction,
  isBrief = false,
): StateWords {
  const isYours = task.next === 'you';
  switch (task.state) {
    case 'working':
      return { text: working(task, context, t), tone: isYours ? 'you' : 'live' };
    case 'waiting':
      return { text: waitWords(task, context, t), tone: isYours ? 'you' : 'quiet' };
    case 'asking': {
      const text = isBrief ? '' : oneLine(task.question?.text);
      const to = task.question?.to ?? (isYours ? 'you' : 'lead');
      return {
        text: text
          ? t(`crew.line.asking.${to}`, { text })
          : t(to === 'you' ? 'crew.state.asking' : 'crew.line.asking.leadBare'),
        tone: isYours ? 'you' : 'quiet',
      };
    }
    case 'stopped': {
      const text = stopWords(task.stop?.reason, t);
      if (isYours) return { text: t('crew.line.forYou', { text }), tone: 'you' };
      const isPlain = task.stop?.reason === 'by_you' || task.stop?.reason === 'by_lead';
      return { text, tone: isPlain || task.stop?.reason === 'update' ? 'quiet' : 'danger' };
    }
    case 'done': {
      const summary = isBrief ? '' : oneLine(task.summary);
      if (task.outcome === 'failed') {
        return {
          text: summary
            ? t('crew.line.done.failed', { text: summary })
            : t('crew.line.done.failedBare'),
          tone: isYours ? 'you' : 'danger',
        };
      }
      return {
        text: summary || t(isYours ? 'crew.line.done.forYou' : 'crew.line.done.plain'),
        tone: isYours ? 'you' : 'ok',
      };
    }
    case 'closed':
      return {
        text: closedWords(task.closed?.how, t),
        tone: 'quiet',
      };
  }
}
