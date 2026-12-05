// An account may have two sign-ins (docs/engines.md): the worker as one of them has it.
import type { ClaudeEngine, CrewWorker } from '@/ipc/types';

/** The account as `engine` finds it; its 桌面版 sign-in says how it stands itself, where it has one. */
export function workerAs(worker: CrewWorker, engine: ClaudeEngine): CrewWorker {
  const { desktop } = worker;
  if (engine !== 'desktop' || !desktop) return worker;
  // Dropped first: where 桌面版's sign-in leaves one of these out, the CLI's must not show through.
  const {
    until: _until,
    problem: _problem,
    detail: _detail,
    windows: _windows,
    holdsNewStarts: _holds,
    ...rest
  } = worker;
  return { ...rest, ...desktop };
}

/** It waits for the person to authorize it once. */
export function needsAuthorization(worker: CrewWorker | null | undefined): boolean {
  return worker?.state === 'unavailable' && worker.problem === 'needs_authorization';
}
