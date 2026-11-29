import type { TFunction } from 'i18next';
import { refusalOf } from '@/features/team/delegateResult';
import { taskNames } from '@/features/team/orders/taskTitle';
import { tightenPunctuation } from '@/lib/quotes';
import type { ToolChild } from '../chatModel';
import { jobsOf, type StepContext, type TeamTool, teamStepTitle, teamToolOf } from './teamTools';
import { stateIn } from './toolResult';

const MAX_DETAIL_CHARS = 1200;

const defaultList = (names: readonly string[]) => names.join('、');

/** The daemon's words for Claude, without the JSON around them or a code in front. */
export function refusalWords(output: string): string {
  return refusalOf(output)
    .replace(/^[a-z_]+:\s*/, '')
    .slice(0, MAX_DETAIL_CHARS)
    .trim();
}

type Reason =
  | { kind: 'missing' }
  | { kind: 'started' }
  | { kind: 'state'; state: string }
  /** Only a task that waits, paused or failed can go to someone else. */
  | { kind: 'notReassignable' }
  /** The main account tried it again twice and it still did not report. */
  | { kind: 'retriedTwice' }
  | { kind: 'busy' }
  | { kind: 'feedback' };

/** What a refusal comes down to, read from the daemon's English for the main account. */
function reasonOf(words: string): Reason | null {
  if (/\bno task\b|not found/i.test(words)) return { kind: 'missing' };
  if (/only a waiting task|started already|already started|not waiting/i.test(words)) {
    return { kind: 'started' };
  }
  if (/only a task that waits, paused or failed/i.test(words)) return { kind: 'notReassignable' };
  if (/tried this task again twice/i.test(words)) return { kind: 'retriedTwice' };
  const state = /task that is ([a-z_]+)/i.exec(words)?.[1];
  if (state && stateIn(state)) return { kind: 'state', state };
  if (/times in the last minute|try again shortly|rate/i.test(words)) return { kind: 'busy' };
  if (/feedback is empty/i.test(words)) return { kind: 'feedback' };
  return null;
}

/**
 * Why the daemon refused a call about `task` (its name in a sentence), when the reason is one the
 * app knows: 「「報表」已經開始，不能再調整順序」.
 */
export function knownRefusal(
  tool: TeamTool | null,
  task: string,
  words: string,
  t: TFunction,
): string | null {
  const reason = reasonOf(words);
  switch (reason?.kind) {
    case undefined:
      return null;
    case 'missing':
      return t('teamChat.refused.missing');
    case 'started':
      return task && (tool === 'move_task' || tool === 'update_task' || tool === 'reassign')
        ? t(`teamChat.refused.started.${tool}`, { task })
        : null;
    case 'state':
      return task
        ? t('teamChat.refused.inState', {
            task,
            state: t(`team.state.${stateIn(reason.state) ?? 'queued'}`),
          })
        : null;
    case 'notReassignable':
      return task ? t('teamChat.refused.notReassignable', { task }) : null;
    case 'retriedTwice':
      return task ? t('teamChat.refused.retriedTwice', { task }) : null;
    case 'busy':
      return t('teamChat.refused.busy');
    case 'feedback':
      return t('teamChat.refused.feedback');
  }
}

/**
 * A refused work-order call in one plain sentence: why, when the reason is one the app knows
 * (「「報表」已經開始，不能再調整順序」), else what did not happen (「沒能把「報表」調到『緊急』」).
 * Tasks are named by their titles, never their numbers.
 */
export function refusalSentence(item: ToolChild, t: TFunction, context: StepContext = {}): string {
  const tool = teamToolOf(item.tool);
  const refs = jobsOf(item.input);
  const titles = refs.map((ref) => context.known?.(ref)?.title);
  const task = refs.length > 0 ? taskNames(t, titles, context.list ?? defaultList) : '';
  const known = knownRefusal(tool, task, refusalWords(item.output), t);
  if (known) return tightenPunctuation(known);
  if (tool === 'accept' && task) {
    return tightenPunctuation(t('teamChat.refused.accept', { task }));
  }
  const action = teamStepTitle({ ...item, state: 'error' }, false, t, context);
  return tightenPunctuation(t('teamChat.refused.generic', { action }));
}
