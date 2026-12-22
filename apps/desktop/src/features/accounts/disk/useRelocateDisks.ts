import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { useHost } from '@/ipc/DaemonProvider';
import { useDiskLocationMutation } from '@/ipc/mutations';
import type { InstanceView } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { useDiskError } from './useDiskError';

/**
 * 「重新指定位置…」: the person picks where the account's place is now, and every account whose
 * sandbox is in it comes back. Not offered in the default place, which never moves, nor where the
 * folder would be picked on another computer.
 */
export function useRelocateDisks({ instance }: InstanceView) {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const readError = useDiskError();
  const isLinked = useLinkedWindow() !== null;
  const [isPicking, setPicking] = useState(false);
  const { diskLocation: location, name } = instance;
  const relocate = useDiskLocationMutation('diskLocation.relocate', {
    onSuccess: ({ locations }, params) => {
      const place = locations.find(({ id }) => id === params.location);
      const count = place?.accounts.length ?? 1;
      showToast({
        title:
          count > 1
            ? t('disks.missing.foundSeveral', { count })
            : t('disks.missing.found', { name }),
        tone: 'success',
      });
    },
  });

  const locate = async () => {
    if (!location || isPicking) return;
    setPicking(true);
    try {
      const path = await host.pickFolder();
      if (path) relocate.mutate({ location, path });
    } catch (error) {
      showError(error, { instanceId: instance.id });
    } finally {
      setPicking(false);
    }
  };

  return {
    canLocate: location !== undefined && !isLinked,
    locate: () => void locate(),
    isPending: relocate.isPending,
    /** Why the folder picked last is not the place. */
    error: relocate.error ? readError(relocate.error) : null,
  };
}
