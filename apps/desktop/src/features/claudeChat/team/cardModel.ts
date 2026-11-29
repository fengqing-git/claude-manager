import { type DelegateReply, parseDelegateReply, refusalOf } from '@/features/team/delegateResult';
import type { TeamJob } from '@/ipc/types';
import type { ToolChild } from '../chatModel';

const MAX_REASON_CHARS = 600;

/** Where a delegate call is: asked, refused, or a task the card can follow. */
export type CardView =
  | { kind: 'sending' }
  | { kind: 'refused'; reason: string }
  | { kind: 'unreadable' }
  /** The task list isn't read yet. */
  | { kind: 'waiting'; reply: DelegateReply }
  /** The daemon no longer keeps it: only what the reply said is left. */
  | { kind: 'cleared'; reply: DelegateReply }
  | { kind: 'job'; reply: DelegateReply; job: TeamJob };

export function cardView(tool: ToolChild, jobs: readonly TeamJob[] | undefined): CardView {
  if (tool.state === 'running') return { kind: 'sending' };
  if (tool.state !== 'done') {
    return { kind: 'refused', reason: refusalOf(tool.output).slice(0, MAX_REASON_CHARS) };
  }
  const reply = parseDelegateReply(tool.output);
  if (!reply) return { kind: 'unreadable' };
  if (!jobs) return { kind: 'waiting', reply };
  const job = jobs.find((candidate) => candidate.id === reply.job);
  return job ? { kind: 'job', reply, job } : { kind: 'cleared', reply };
}

/** The job id a delegate call started, for finding its card. */
export function jobOfCall(tool: ToolChild): string | null {
  return tool.state === 'done' ? (parseDelegateReply(tool.output)?.job ?? null) : null;
}
