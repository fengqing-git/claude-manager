// Pausing all 協作 work and resuming it: each answer goes into the cache at once, and a pause can
// be taken back from its toast. The callbacks sit on the mutations themselves, so an undo pressed
// after the page went away still resumes, says so, and reports a failure.
import { useIsMutating, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useCrewPause } from '@/ipc/crewQueries';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { TeamsPauseState } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';

export interface PauseAll {
  /** Undefined until read. */
  state: TeamsPauseState | undefined;
  isPaused: boolean;
  /** The daemon answered: pausing all work can be offered. */
  isAvailable: boolean;
  /** A pause or a resume is on its way, from here or elsewhere in the app. */
  isBusy: boolean;
  pause: () => void;
  resume: () => void;
  toggle: () => void;
}

export function usePauseAll(): PauseAll {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const { data: state } = useCrewPause();
  const write = (next: TeamsPauseState) => queryClient.setQueryData(queryKeys.crewPause, next);
  const resumeCall = useDaemonMutation('crew.resumeAll', {
    onSuccess(next) {
      write(next);
      announce(t('crew.pause.announce.resumed'));
    },
    onError: (error) => showError(error),
  });
  const pauseCall = useDaemonMutation('crew.pauseAll', {
    onSuccess(next) {
      write(next);
      showToast({
        title: t('crew.pause.toast.paused'),
        action: { label: t('crew.pause.toast.undo'), onAction: () => resumeCall.mutate(null) },
      });
    },
    onError: (error) => showError(error),
  });
  const busy =
    useIsMutating({ mutationKey: ['crew.pauseAll'] }) +
    useIsMutating({ mutationKey: ['crew.resumeAll'] });
  const isBusy = busy > 0;
  const isPaused = state?.paused === true;
  const pause = () => {
    if (!isBusy) pauseCall.mutate(null);
  };
  const resume = () => {
    if (!isBusy) resumeCall.mutate(null);
  };
  return {
    state,
    isPaused,
    isAvailable: state !== undefined,
    isBusy,
    pause,
    resume,
    toggle: () => {
      if (state) (isPaused ? resume : pause)();
    },
  };
}
