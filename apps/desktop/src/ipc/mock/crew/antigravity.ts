// The accounts' Antigravity as workers of 協作 in the preview and the tests, beside the Claude and
// the Codex of the same account (`./codex` says how each is called).
import { accountOf, isAccount } from '@/features/crew/model/workers';
import type { CrewProblem, CrewWorker, ProviderStatus } from '../../types';
import type { MockInstance } from '../fixtures';
import { workerKey } from './samples';
import type { CrewState } from './state';

/** What keeps it from working, as the daemon tells it (`crew/workers/antigravity.rs`). */
function problemOf({ setup, signIn, problem }: ProviderStatus): CrewProblem | null {
  if (setup.kind === 'failed') return 'program_missing';
  if (['signedOut', 'ended', 'leftBehind'].includes(signIn.kind)) return 'signed_out';
  if (!problem) return null;
  return problem.kind === 'keyRefused' ? 'signed_out' : 'cannot_start';
}

/** One worker for each account that has it, as it stands now; called `nameOf` where it is new. */
export function followAntigravity(
  crew: CrewState,
  accounts: readonly MockInstance[],
  nameOf: (entry: MockInstance) => string,
): void {
  const having = accounts.filter(({ instance }) => instance.hasAntigravity);
  crew.workers = crew.workers.filter(
    ({ worker }) =>
      !('antigravity' in worker) ||
      having.some(({ instance }) => instance.id === worker.antigravity),
  );
  for (const entry of having) {
    const { workers } = crew;
    const reference = { antigravity: entry.instance.id };
    const key = workerKey(reference);
    let worker = workers.find((each) => workerKey(each.worker) === key);
    if (!worker) {
      worker = {
        worker: reference,
        name: nameOf(entry),
        kind: 'account',
        state: 'ready',
        running: [],
        isLive: true,
      } satisfies CrewWorker;
      const own = workers.findLastIndex((each) => accountOf(each.worker) === entry.instance.id);
      const agents = workers.findIndex((each) => !isAccount(each.worker));
      const end = agents < 0 ? workers.length : agents;
      workers.splice(own < 0 ? end : own + 1, 0, worker);
    }
    const status = entry.status.providers?.find((each) => each.provider === 'antigravity');
    const problem = status ? problemOf(status) : null;
    delete worker.problem;
    if (problem) Object.assign(worker, { problem, state: 'unavailable' });
    else if (worker.state === 'unavailable') worker.state = 'ready';
  }
}
