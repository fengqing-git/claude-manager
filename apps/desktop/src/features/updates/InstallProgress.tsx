import { useTranslation } from 'react-i18next';
import { ProgressBar } from '@/ui/ProgressBar';
import type { AppUpdate } from './useAppUpdate';

/**
 * Windows: what happens between 「安裝並重新開啟」 and the app quitting, so the administrator
 * prompt and the setup program's window are no surprise.
 */
export function InstallProgress({ update }: { update: AppUpdate }) {
  const { t } = useTranslation();
  switch (update.installStage) {
    case 'preparing':
      return <ProgressBar label={t('appUpdate.stage.preparing')} isIndeterminate />;
    case 'elevating':
      return (
        <ProgressBar
          label={t('appUpdate.stage.elevating')}
          detail={t('appUpdate.stage.elevatingDetail')}
          isIndeterminate
        />
      );
    case 'stopping':
      return (
        <ProgressBar
          label={t('appUpdate.stage.stopping')}
          detail={t('appUpdate.stage.stoppingDetail')}
          isIndeterminate
        />
      );
    case 'stoppingWithoutReopen':
      return (
        <ProgressBar
          label={t('appUpdate.stage.stopping')}
          detail={t('appUpdate.stage.noReopenDetail')}
          isIndeterminate
        />
      );
    case null:
      return null;
  }
}
