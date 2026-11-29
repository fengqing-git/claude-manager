import { isWorking } from '@/features/team/jobState';
import type { Methods } from '../methods';
import type { TeamDeleted, TeamDeleteRefusal, TeamJob, TeamWorkLoss } from '../types';
import type { MockRuntime } from './runtime';
import { sampleReport } from './teamSamples';

/** What deleting needs of the mock's task list. */
export interface DeleteHost {
  runtime: MockRuntime;
  lookup(id: string): TeamJob | undefined;
  /** Stops the task as `team.cancel` does. */
  cancel(job: TeamJob): void;
  remove(id: string): void;
}

/** A sample task whose branch the leader has not merged, so the second question can be seen. */
const UNMERGED: ReadonlySet<string> = new Set(['ta2d4']);
/** How long a cancelled task takes to stop while the mock is live. */
const STOP_MS = 1000;

/** What cleaning a task up would lose, in the daemon's words; null when nothing would be. */
function lostWork(job: TeamJob): { loss: TeamWorkLoss; message: string } | null {
  if (sampleReport(job).uncommitted.length > 0) {
    return {
      loss: 'uncommitted',
      message: 'the worktree has changes that are not committed; clean up with force to drop them',
    };
  }
  if (UNMERGED.has(job.id)) {
    return {
      loss: 'unmerged',
      message: `${job.branch} is not merged into the main account's current branch; delete it with force to drop its commits`,
    };
  }
  return null;
}

async function deleteOne(
  host: DeleteHost,
  id: string,
  params: Methods['team.delete']['params'],
): Promise<TeamDeleteRefusal | null> {
  const job = host.lookup(id);
  if (!job) return { job: id, reason: 'not_found', message: 'there is no such task' };
  const isRunning = isWorking(job.state);
  if (isRunning && !params.cancel) {
    return { job: id, reason: 'running', message: `the task is ${job.state}; cancel it first` };
  }
  if (isRunning || (params.cancel && job.state === 'paused')) {
    host.cancel(job);
    if (isRunning) await host.runtime.sleep(host.runtime.options.latency > 0 ? STOP_MS : 0);
  }
  if (params.clean && !job.cleaned && !params.force) {
    const lost = lostWork(job);
    if (lost) return { job: id, reason: 'needs_force', ...lost };
  }
  host.remove(id);
  host.runtime.emit({ event: 'team.jobRemoved', data: { id } });
  return null;
}

/** `team.delete` as the daemon answers it: each task deleted or refused on its own. */
export function deleteHandlers(host: DeleteHost) {
  return {
    'team.delete': async (params: Methods['team.delete']['params']): Promise<TeamDeleted> => {
      const deleted: string[] = [];
      const refused: TeamDeleteRefusal[] = [];
      for (const id of params.jobs) {
        const refusal = await deleteOne(host, id, params);
        if (refusal) refused.push(refusal);
        else deleted.push(id);
      }
      return { deleted, refused };
    },
  };
}
