import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { PairedPhoneRemoved, PhoneNotice, RemoteStatus } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { remoteKeys } from './useRemoteStatus';

/** The cached status without the notice about `device`, and without the phone it named. */
function without(status: RemoteStatus | undefined, notice: PhoneNotice, phoneToo: boolean) {
  if (!status) return status;
  return {
    ...status,
    notices: status.notices?.filter((known) => known.device !== notice.device),
    phones: phoneToo ? status.phones.filter((phone) => phone.id !== notice.phone) : status.phones,
  };
}

/**
 * Closing a notice, and signing out the phone one names. A closed notice goes at once and comes
 * back when the daemon refuses; a sign-out keeps its notice until the server has done it, so a
 * failed one can simply be tried again.
 */
export function useNoticeActions() {
  const { t } = useTranslation();
  const client = useDaemon();
  const cache = useQueryClient();
  const showError = useErrorToast();

  const dismiss = useMutation<null, Error, PhoneNotice, { previous?: RemoteStatus }>({
    mutationKey: ['remote.noticeDismiss'],
    mutationFn: (notice) => client.call('remote.noticeDismiss', { device: notice.device }),
    async onMutate(notice) {
      await cache.cancelQueries({ queryKey: remoteKeys.status, exact: true });
      const previous = cache.getQueryData<RemoteStatus>(remoteKeys.status);
      cache.setQueryData<RemoteStatus>(remoteKeys.status, (status) =>
        without(status, notice, false),
      );
      return { previous };
    },
    onError(error, _notice, context) {
      if (context?.previous) cache.setQueryData(remoteKeys.status, context.previous);
      showError(error);
    },
  });

  const signOut = useMutation<PairedPhoneRemoved, Error, PhoneNotice>({
    mutationKey: ['remote.phoneSignOut'],
    mutationFn: (notice) => client.call('remote.phoneSignOut', { device: notice.device }),
    onSuccess({ isSignedOut }, notice) {
      if (isSignedOut) {
        cache.setQueryData<RemoteStatus>(remoteKeys.status, (status) =>
          without(status, notice, true),
        );
        showToast({ tone: 'success', title: t('settings.phone.notice.signedOut') });
      } else {
        showToast({ tone: 'warn', title: t('settings.phone.notice.failed') });
      }
    },
    onError: (error) => showError(error),
  });

  return {
    /** The device being signed out now, if any. */
    signingOut: signOut.isPending ? (signOut.variables?.device ?? null) : null,
    dismiss: (notice: PhoneNotice) => dismiss.mutate(notice),
    signOut: (notice: PhoneNotice, onSettled?: () => void) =>
      signOut.mutate(notice, { onSettled: () => onSettled?.() }),
  };
}
