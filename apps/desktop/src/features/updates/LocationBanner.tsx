import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { dismissLocationBanner, useUiPreferences } from '@/app/uiPreferences';
import { Banner } from '@/ui/Banner';
import { Button } from '@/ui/Button';
import { shouldMoveToApplications, useAppLocation } from './useAppLocation';

/**
 * Opened straight from the download or a disk image, the app can't update itself: a calm line
 * with the way to move it into the Applications folder. Once closed, it stays closed.
 */
export function LocationBanner({ className }: { className?: string }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const { data: location } = useAppLocation();
  const { locationBannerDismissed } = useUiPreferences();
  if (locationBannerDismissed || !shouldMoveToApplications(location)) return null;
  return (
    <Banner
      tone="info"
      className={className}
      onDismiss={dismissLocationBanner}
      actions={
        <Button size="small" onPress={() => dialogs.open({ kind: 'moveToApplications' })}>
          {t('appLocation.move')}
        </Button>
      }
    >
      {t('appLocation.banner')}
    </Banner>
  );
}
