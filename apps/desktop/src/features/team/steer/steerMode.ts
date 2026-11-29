import { isWorking } from '@/features/team/jobState';
import type { TeamInput, TeamJob, TeamSteerWhen } from '@/ipc/types';

/**
 * What the message box under a task can do now:
 * - `live`: the helper reads messages while it works (Claude Code), at its next step.
 * - `queued`: it can't; the message waits for the run to end, or interrupts it.
 * - `followUp`: the run is over and a message starts another one.
 * - `closed`: nothing more can reach it; `reason` says why.
 * - `loading`: the transcript, which says how messages reach the helper, hasn't come yet.
 */
export type SteerMode =
  | { kind: 'loading' }
  | { kind: 'live' }
  | { kind: 'queued' }
  | { kind: 'followUp'; isPaused: boolean }
  | { kind: 'closed'; reason: 'cancelled' | 'cleaned' | 'cannotContinue' };

export function steerMode(
  job: Pick<TeamJob, 'state' | 'cleaned'>,
  input: TeamInput | null,
): SteerMode {
  if (job.state === 'cancelled') return { kind: 'closed', reason: 'cancelled' };
  if (job.cleaned) return { kind: 'closed', reason: 'cleaned' };
  if (input === null) return { kind: 'loading' };
  if (isWorking(job.state)) return { kind: input.isLive ? 'live' : 'queued' };
  if (input.canContinue) return { kind: 'followUp', isPaused: job.state === 'paused' };
  return { kind: 'closed', reason: 'cannotContinue' };
}

export function canSteer(mode: SteerMode): boolean {
  return mode.kind === 'live' || mode.kind === 'queued' || mode.kind === 'followUp';
}

/** What Return sends with; a helper that can't read while it works gets it once the step ends. */
export function defaultWhen(mode: SteerMode): TeamSteerWhen {
  return mode.kind === 'queued' ? 'after_run' : 'now';
}

/** ⌘Return, as in the chat's "send now": interrupts a helper that can't read while it works. */
export function urgentWhen(mode: SteerMode): TeamSteerWhen {
  return mode.kind === 'queued' ? 'interrupt' : 'now';
}

export type HintKey =
  | 'live'
  | 'queued'
  | 'paused'
  | 'followUp'
  | 'cancelled'
  | 'cleaned'
  | 'cannotContinue';

/** The `teamSteer.hint.*` line under the box; none while the transcript loads. */
export function hintKey(mode: SteerMode): HintKey | null {
  switch (mode.kind) {
    case 'loading':
      return null;
    case 'live':
    case 'queued':
      return mode.kind;
    case 'followUp':
      return mode.isPaused ? 'paused' : 'followUp';
    case 'closed':
      return mode.reason;
  }
}
