// The tasks this conversation handed to other accounts, for its background tasks panel. Their
// state lives in the daemon's task list; this only remembers which ones are this tab's.
import { parseDelegateReply } from '@/features/team/delegateResult';
import type { ChatItem } from '../chatModel';
import { isDelegateTool } from './teamTools';

const MAX_REFS = 400;

export interface TeamRef {
  /** The delegate call's id, which names the row in the panel. */
  id: string;
  job: string;
  /** What the leader asked for: the panel reads the task's words and model from it. */
  input: unknown;
  isCleared: boolean;
  /**
   * The saved conversation the call was read from, which handed the task out: a tab that writes
   * on in a fork of it holds another session.
   */
  from?: string;
}

/** Remembers the task a delegate call started, once its answer names one. */
export function noteDelegation(
  refs: readonly TeamRef[],
  call: { id: string; tool: string; input: unknown },
  output: string,
): readonly TeamRef[] {
  if (!isDelegateTool(call.tool)) return refs;
  const reply = parseDelegateReply(output);
  if (!reply || refs.some((ref) => ref.job === reply.job)) return refs;
  return [...refs, { id: call.id, job: reply.job, input: call.input, isCleared: false }].slice(
    -MAX_REFS,
  );
}

/** The tasks a saved conversation handed over, in its order; `from` names that conversation. */
export function refsFromSaved(items: readonly ChatItem[], from?: string): readonly TeamRef[] {
  let refs: readonly TeamRef[] = [];
  for (const item of items) {
    if (item.kind === 'tool' && item.state === 'done')
      refs = noteDelegation(refs, item, item.output);
  }
  return from ? refs.map((ref) => ({ ...ref, from })) : refs;
}

/** Joins saved tasks to those already known, without naming one twice. */
export function mergeRefs(
  saved: readonly TeamRef[],
  current: readonly TeamRef[],
): readonly TeamRef[] {
  const known = new Set(current.map((ref) => ref.job));
  return [...saved.filter((ref) => !known.has(ref.job)), ...current].slice(-MAX_REFS);
}

/** 「清除已完成」: `jobs` are the finished ones, which only the daemon's list can tell. */
export function clearRefs(refs: readonly TeamRef[], jobs: readonly string[]): readonly TeamRef[] {
  if (jobs.length === 0) return refs;
  return refs.map((ref) => (jobs.includes(ref.job) ? { ...ref, isCleared: true } : ref));
}
