import { useCallback, useMemo } from 'react';
import { enginesOf, resolveEngine } from '@/features/engines/engineModel';
import { useCrewWorkers } from '@/ipc/crewQueries';
import { useInstances } from '@/ipc/queries';
import type { ClaudeEngine, CrewWorker, InstanceView, TeamMemberRef } from '@/ipc/types';
import { workerAs } from './model/engines';
import { type ShownWorker, type SignInReading, signInReading, workerWith } from './model/signIns';
import { accountOf, hasEngines, workerOf } from './model/workers';

type Choice = ClaudeEngine | undefined;
type EngineOf = (worker: TeamMemberRef, choice: Choice) => ClaudeEngine;

function useViewOf(): (worker: TeamMemberRef) => InstanceView | undefined {
  const { data: instances } = useInstances();
  return useMemo(() => {
    const views = new Map(instances?.map((view) => [view.instance.id, view]));
    return (worker) => {
      const account = accountOf(worker);
      return account ? views.get(account) : undefined;
    };
  }, [instances]);
}

/** The engine an account's Claude works with: the card's choice, else the account's own. */
export function useEngineOf(): EngineOf {
  const viewOf = useViewOf();
  return useCallback(
    (worker, choice) => {
      const view = hasEngines(worker) ? viewOf(worker) : undefined;
      if (!view) return choice ?? 'cli';
      return resolveEngine(enginesOf(view.status), choice, view.instance.engine);
    },
    [viewOf],
  );
}

/** What the sign-in an account's agent works with says, by the card's engine or the account's. */
export function useSignInOf(): (worker: TeamMemberRef, choice: Choice) => SignInReading {
  const viewOf = useViewOf();
  const engineOf = useEngineOf();
  return useCallback(
    (worker, choice) => signInReading(viewOf(worker), worker, engineOf(worker, choice)),
    [viewOf, engineOf],
  );
}

/** Every account and agent as it is now, an account by the engine it works with itself. */
export function useWorkers(): {
  workers: ShownWorker[] | undefined;
  /** A card's worker, by the card's engine; `undefined` while not read, `null` once gone. */
  workerFor: (card: { worker: TeamMemberRef; engine?: Choice }) => ShownWorker | null | undefined;
} {
  const { data } = useCrewWorkers();
  const engineOf = useEngineOf();
  const signInOf = useSignInOf();
  return useMemo(() => {
    const shown = (worker: CrewWorker, choice: Choice) =>
      workerWith(
        workerAs(worker, engineOf(worker.worker, choice)),
        signInOf(worker.worker, choice),
      );
    return {
      workers: data?.map((worker) => shown(worker, undefined)),
      workerFor: ({ worker: reference, engine }) => {
        const worker = workerOf(data, reference);
        return worker ? shown(worker, engine) : worker;
      },
    };
  }, [data, engineOf, signInOf]);
}
