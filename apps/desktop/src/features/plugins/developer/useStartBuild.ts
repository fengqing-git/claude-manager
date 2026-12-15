import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { toApiError } from '@/ipc/errors';
import { showToast } from '@/ui/Toast';
import { useDevBuild } from './useDevActions';

/** Builds started from here, and the toast for a refusal; a cancelled build ends quietly. */
export function useStartBuild() {
  const { t } = useTranslation();
  const build = useDevBuild();
  const showError = useErrorToast();
  const start = (folder: string) =>
    build.mutate(folder, {
      onError: (error) => {
        const apiError = toApiError(error);
        if (apiError.code === 'cancelled') return;
        if (apiError.code === 'busy') {
          showToast({
            title: t('developer.load.busy'),
            description: t('developer.load.busyHint'),
            tone: 'error',
          });
          return;
        }
        showError(error);
      },
    });
  return { start, isPending: build.isPending, folder: build.variables };
}
