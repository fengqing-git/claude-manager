// Claude stopping a command it left in the background on the computer, or typing into one, in plain
// words: 「叫停了 cargo test」. The computer answers only that the signal went out, so no line says
// that the command is over: the next look at it does.
import type { TFunction } from 'i18next';
import { closeUp } from '@/lib/quotes';
import type { ToolChild } from '../chatModel';
import { field } from '../runs/commandWords';

type Step = 'stop' | 'type';

const STEPS: Readonly<Record<string, Step>> = {
  mcp__host__job_signal: 'stop',
  mcp__host__job_write: 'type',
};

function moodOf({ state }: ToolChild, isLive: boolean) {
  if (isLive || state === 'running') return 'live';
  return state === 'error' ? 'failed' : 'done';
}

/** `names`: the commands started earlier, by the id each goes by. Null for a call of another tool. */
export function hostJobTitle(
  item: ToolChild,
  isLive: boolean,
  t: TFunction,
  names?: ReadonlyMap<string, string>,
): string | null {
  const step = STEPS[item.tool];
  if (!step) return null;
  const what = names?.get(field(item.input, 'job')) || t('chat.runs.someJob');
  return closeUp(t(`chat.hostJobs.${moodOf(item, isLive)}.${step}`, { what }), what);
}

/** Asking after one or all of them, where no line of the conversation says which. */
export function hostLookTitle({ tool }: ToolChild, isLive: boolean, t: TFunction): string | null {
  switch (tool) {
    case 'mcp__host__job_read': {
      const what = t('chat.runs.someJob');
      return closeUp(t(isLive ? 'chat.runs.waiting' : 'chat.runs.waited', { what }), what);
    }
    case 'mcp__host__job_list':
      return t('chat.runs.jobList');
    case 'mcp__host__build_queue':
      return t('chat.runs.queue');
    default:
      return null;
  }
}

/** What stands beside those words: what it typed, never the id of the command. */
export function hostJobGiven(item: ToolChild): string | null {
  const step = STEPS[item.tool];
  if (!step) return null;
  return step === 'type' ? (field(item.input, 'text').trim().split('\n', 1)[0] ?? '') : '';
}
