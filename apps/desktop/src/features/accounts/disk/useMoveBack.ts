import { useTranslation } from 'react-i18next';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import type { InstanceView } from '@/ipc/types';
import { showToast } from '@/ui/Toast';

interface Ends {
  onDone?: () => void;
  onFailed?: () => void;
}

/** 「搬回原位置」: the account uses its original files again, and the copy goes. */
export function useMoveBack({ instance }: InstanceView, { onDone, onFailed }: Ends = {}) {
  const { t } = useTranslation();
  const back = useDaemonMutation('instance.moveDisk.back', {
    onSuccess: () => {
      showToast({ title: t('disks.move.backDone', { name: instance.name }), tone: 'success' });
      onDone?.();
    },
    onError: onFailed,
  });
  return {
    start: () => back.mutate({ instance: instance.id }),
    isPending: back.isPending,
    error: back.error ? toApiError(back.error) : null,
  };
}
