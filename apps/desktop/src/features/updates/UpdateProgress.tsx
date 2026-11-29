import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import { ProgressBar } from '@/ui/ProgressBar';
import type { AppUpdate } from './useAppUpdate';

/** The download as it goes; once every byte is in, the daemon checks it against its signature. */
export function UpdateProgress({ update }: { update: AppUpdate }) {
  const { t } = useTranslation();
  const format = useFormat();
  const state = update.status?.state;
  if (state?.kind !== 'downloading') return null;
  const isVerifying = state.total > 0 && state.received >= state.total;
  return (
    <ProgressBar
      label={t(isVerifying ? 'appUpdate.verifying' : 'appUpdate.downloading')}
      detail={
        state.total > 0
          ? t('appUpdate.progress', {
              received: format.bytes(state.received),
              total: format.bytes(state.total),
            })
          : format.bytes(state.received)
      }
      value={state.received}
      maxValue={state.total > 0 ? state.total : undefined}
      isIndeterminate={state.total <= 0 || isVerifying}
    />
  );
}
