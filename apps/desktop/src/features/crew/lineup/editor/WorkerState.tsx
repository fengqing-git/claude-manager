import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDaemonMutation } from '@/ipc/mutations';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { ClaudeEngine, CrewWorker, TeamMemberRef } from '@/ipc/types';
import { useNow } from '@/lib/useFormat';
import { problemWords, workerWords } from '../../model/words';
import { EngineFixButton } from '../../ui/EngineFixButton';
import { useRefusal } from '../../useRefusal';
import { useWhen } from '../../useWhen';
import { canTryNow } from '../model/cards';
import styles from './WorkerState.module.css';

const isSignIn = ({ problem }: CrewWorker) =>
  problem === 'signed_out' || problem === 'needs_authorization';

/**
 * Why a worker takes nothing now, and the one thing to do about it: a usage limit may be over
 * sooner than it said, so it can be tried now; an account signs in or is authorized right here.
 */
export function WorkerState({
  worker,
  reference,
  engine,
}: {
  /** `null` once it is known to be gone. */
  worker: CrewWorker | null;
  reference: TeamMemberRef;
  /** Whose sign-in an account works with here. */
  engine: ClaudeEngine;
}) {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const now = useNow(30_000);
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const refuse = useRefusal();
  const { data: instances } = useInstances();
  const end = useDaemonMutation('crew.endRest', {
    onSuccess: (workers) => queryClient.setQueryData(queryKeys.crewWorkers, workers),
    onError: refuse,
  });
  if (worker && worker.state !== 'resting' && worker.state !== 'unavailable') return null;
  const words = worker
    ? workerWords(t, worker, now, clock)
    : { text: problemWords(t, 'gone'), tone: 'danger' as const };
  const view =
    'account' in reference
      ? instances?.find((each) => each.instance.id === reference.account)
      : undefined;
  const openAccount = view && (
    <Button
      className={styles.action}
      onPress={() =>
        void navigate({
          to: '/accounts/$slot',
          params: { slot: view.instance.slot },
        })
      }
    >
      {t('crewLineup.editor.openAccount')}
    </Button>
  );
  return (
    <div className={styles.state} data-tone={words.tone} role="status">
      <div className={styles.text}>
        <span className={styles.main}>{words.text}</span>
        {worker?.detail && worker.state === 'unavailable' && (
          <span className={styles.detail}>{worker.detail}</span>
        )}
      </div>
      {canTryNow(worker) ? (
        <Button
          className={styles.action}
          isPending={end.isPending}
          onPress={() =>
            end.mutate(
              'account' in reference ? { helper: reference.account } : { agent: reference.agent },
            )
          }
        >
          {t('crewLineup.editor.tryNow')}
        </Button>
      ) : view && worker && isSignIn(worker) ? (
        <EngineFixButton account={view.instance.id} engine={engine} fallback={openAccount} />
      ) : (
        openAccount
      )}
    </div>
  );
}
