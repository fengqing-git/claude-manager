import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError } from '@/ipc/types';
import { showToast } from '@/ui/Toast';

export type RestartState =
  | { phase: 'idle' }
  | { phase: 'restarting' }
  | { phase: 'failed'; error: ApiError };

/**
 * The way out when the background service doesn't answer, through the shell alone: restarting
 * the service once the person agreed, showing the logs, and copying what the shell can gather.
 * `onRestarted` runs once the restarted service answers.
 */
export function useServiceRecovery(onRestarted: () => void) {
  const { t } = useTranslation();
  const host = useHost();
  const [isConfirming, setConfirming] = useState(false);
  const [restart, setRestart] = useState<RestartState>({ phase: 'idle' });
  const [isCopying, setCopying] = useState(false);
  // State lags a render behind a double press; these don't.
  const isRestartRunning = useRef(false);
  const isCopyRunning = useRef(false);

  const reportFailure = (title: string, error: unknown) => {
    const text = describeError(toApiError(error), currentLanguage());
    showToast({ title, description: text.title, tone: 'error' });
  };

  const askToRestart = () => {
    if (!isRestartRunning.current) setConfirming(true);
  };

  const restartService = async () => {
    if (isRestartRunning.current) return;
    isRestartRunning.current = true;
    setConfirming(false);
    setRestart({ phase: 'restarting' });
    try {
      await host.restartBackgroundService();
      setRestart({ phase: 'idle' });
      showToast({ title: t('authGate.restartDone'), tone: 'success' });
      onRestarted();
    } catch (error) {
      setRestart({ phase: 'failed', error: toApiError(error) });
    } finally {
      isRestartRunning.current = false;
    }
  };

  const revealLogs = () => {
    host.revealLogs().catch((error: unknown) => reportFailure(t('authGate.logsFailed'), error));
  };

  const copyDiagnostics = async () => {
    if (isCopyRunning.current) return;
    isCopyRunning.current = true;
    setCopying(true);
    try {
      await host.copyText(await host.collectDiagnostics());
      showToast({
        title: t('authGate.diagnosticsCopied'),
        description: t('authGate.diagnosticsCopiedHint'),
        tone: 'success',
      });
    } catch (error) {
      reportFailure(t('authGate.diagnosticsFailed'), error);
    } finally {
      isCopyRunning.current = false;
      setCopying(false);
    }
  };

  return {
    restart,
    isRestarting: restart.phase === 'restarting',
    isConfirming,
    setConfirming,
    askToRestart,
    restartService,
    revealLogs,
    isCopying,
    copyDiagnostics,
  };
}

export type ServiceRecoveryState = ReturnType<typeof useServiceRecovery>;
