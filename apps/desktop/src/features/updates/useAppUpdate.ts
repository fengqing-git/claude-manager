import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useState } from 'react';
import { settleLastPlace } from '@/app/lastPlace';
import { isActive } from '@/features/accounts/accountStatus';
import { useOpenMoves } from '@/features/accounts/disk/useOpenMoves';
import { saveHeldChats } from '@/features/terminal/chatHosting';
import type { UpdateInstallStage } from '@/ipc/client';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import { useInstances, useUpdateStatus } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, UpdateStatus } from '@/ipc/types';

/** Where getting the newer version stands, as the buttons and texts need it. */
export type UpdateStep = 'none' | 'checking' | 'available' | 'downloading' | 'ready' | 'failed';

export function stepOf(status: UpdateStatus | undefined): UpdateStep {
  if (!status) return 'none';
  const { state, latest } = status;
  switch (state.kind) {
    case 'checking':
      return 'checking';
    case 'downloading':
      return 'downloading';
    case 'ready':
      return latest ? 'ready' : 'none';
    case 'failed':
      return latest ? 'failed' : 'none';
    case 'available':
    case 'idle':
      return latest ? 'available' : 'none';
  }
}

/**
 * Why the last check couldn't say whether a newer version exists (GitHub out of reach, limiting
 * requests, or nothing published yet), while none is known. Not an error the person must act
 * on: checking again later usually works.
 */
export function checkFailureOf(status: UpdateStatus | undefined): ApiError | null {
  return status?.state.kind === 'failed' && !status.latest ? status.state.error : null;
}

/** The `appUpdate.checkFailedReason.*` sentence for a failed check. */
export function checkFailureKey(error: ApiError) {
  switch (error.params?.reason) {
    case 'unreachable':
      return 'appUpdate.checkFailedReason.unreachable' as const;
    case 'rate_limited':
      return 'appUpdate.checkFailedReason.rateLimited' as const;
    case 'not_published':
      return 'appUpdate.checkFailedReason.notPublished' as const;
    default:
      return 'appUpdate.checkFailedReason.other' as const;
  }
}

/** 0–100, or null while the size is unknown. */
export function downloadPercent(status: UpdateStatus | undefined): number | null {
  const state = status?.state;
  if (state?.kind !== 'downloading' || state.total <= 0) return null;
  return Math.min(100, Math.max(0, Math.round((state.received / state.total) * 100)));
}

/** Accounts that stop when the app is replaced or moved. */
export function useRunningAccounts(): number {
  const { data: instances } = useInstances();
  return instances?.filter((view) => isActive(view.status.state)).length ?? 0;
}

/**
 * A newer version of the app and the three things to do with it: check, download (the daemon
 * verifies it), and install, which the shell does by replacing and reopening the app.
 */
export function useAppUpdate() {
  const queryClient = useQueryClient();
  const host = useHost();
  const { data: status } = useUpdateStatus();
  const running = useRunningAccounts();
  const moves = useOpenMoves();
  const [installError, setInstallError] = useState<ApiError | null>(null);
  const [isInstalling, setInstalling] = useState(false);
  const [installStage, setInstallStage] = useState<UpdateInstallStage | null>(null);
  const write = (next: UpdateStatus) => queryClient.setQueryData(queryKeys.update, next);
  const check = useDaemonMutation('update.check', { onSuccess: write });
  const download = useDaemonMutation('update.download', { onSuccess: write });

  useEffect(() => host.onUpdateInstallStage(setInstallStage), [host]);

  const install = useCallback(async () => {
    setInstallError(null);
    setInstallStage(null);
    setInstalling(true);
    try {
      // Drafts and waiting messages go to their hosts first: the update stops the service.
      await saveHeldChats();
      // The new version opens where the person is now, however short they have been there.
      settleLastPlace();
      // In the app the shell quits before this resolves; it returns only when installing failed.
      await host.installUpdate();
    } catch (error) {
      setInstallError(toApiError(error));
      setInstallStage(null);
    } finally {
      setInstalling(false);
    }
  }, [host]);

  const step = stepOf(status);
  // A failed check without a newer version is `checkFailure`, said quietly.
  const stateError = status?.state.kind === 'failed' && status.latest ? status.state.error : null;
  return {
    status,
    step,
    latest: status?.latest,
    percent: downloadPercent(status),
    /** Accounts that stop when the update is installed. */
    running,
    /** Moves of sandboxes that are called off with it. */
    moves,
    error:
      installError ??
      (download.error ? toApiError(download.error) : null) ??
      stateError ??
      (check.error ? toApiError(check.error) : null),
    checkFailure: checkFailureOf(status),
    check: () => {
      setInstallError(null);
      download.reset();
      check.mutate(null);
    },
    download: () => {
      setInstallError(null);
      check.reset();
      download.mutate(null);
    },
    install,
    isChecking: check.isPending || step === 'checking',
    isStartingDownload: download.isPending,
    isInstalling,
    /** Windows: the step installing has reached while the app still runs. */
    installStage: isInstalling ? installStage : null,
  };
}

export type AppUpdate = ReturnType<typeof useAppUpdate>;
