import { useRef, useState } from 'react';
import type { HostBridge, Settle } from '@/ipc/client';
import { apiError, toApiError } from '@/ipc/errors';
import type { ApiError } from '@/ipc/types';

/** `checking` asks whether a background service runs; `settling` waits for the shell to quit. */
export type SettleStep = 'idle' | 'checking' | 'confirming' | 'settling';

export interface SettleProblem {
  error: ApiError;
  /** Pressing the button again may work: nothing was moved, and the cause can go away. */
  isRetryable: boolean;
}

/** Another copy's background service holds the data folder but doesn't answer. */
export function isServiceUnreachable(error: ApiError): boolean {
  return error.code === 'app_move_failed' && error.params?.reason === 'service_unreachable';
}

const SERVICE_UNREACHABLE = apiError('app_move_failed', 'the background service does not answer', {
  reason: 'service_unreachable',
});

/**
 * Getting the blocked app into an Applications folder as `settle` says. Before a move the shell
 * stops a running background service, so the person agrees first when it runs accounts.
 */
export function useSettle(host: HostBridge, settle: Settle) {
  const [step, setStep] = useState<SettleStep>('idle');
  // State lags a render behind a double press; this doesn't.
  const current = useRef<SettleStep>('idle');
  /** Kept after the confirmation closes, so its text stays while it fades out. */
  const [accounts, setAccounts] = useState<number | null>(null);
  const [problem, setProblem] = useState<SettleProblem | null>(null);

  const go = (next: SettleStep) => {
    current.current = next;
    setStep(next);
  };

  const fail = (error: ApiError, isRetryable: boolean) => {
    setProblem({ error, isRetryable: isRetryable || isServiceUnreachable(error) });
    go('idle');
  };

  const settleNow = async () => {
    go('settling');
    try {
      // In the app the shell quits before this resolves.
      await host.moveToApplications();
      go('idle');
    } catch (failure) {
      fail(toApiError(failure), false);
    }
  };

  const start = async () => {
    if (current.current !== 'idle') return;
    setProblem(null);
    if (settle !== 'move') return settleNow();
    go('checking');
    try {
      const service = await host.launchBlockedService();
      if (service.state === 'unreachable') return fail(SERVICE_UNREACHABLE, true);
      if (service.state === 'running' && service.accounts !== 0) {
        setAccounts(service.accounts);
        go('confirming');
        return;
      }
    } catch (failure) {
      return fail(toApiError(failure), true);
    }
    await settleNow();
  };

  const confirm = async () => {
    if (current.current === 'confirming') await settleNow();
  };

  const cancel = () => {
    if (current.current === 'confirming') go('idle');
  };

  return { step, accounts, problem, start, confirm, cancel };
}
