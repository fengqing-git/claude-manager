import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import { Button, type ButtonSize } from '@/ui/Button';

/** Where every version of the app can be downloaded by hand. */
export const RELEASES_PAGE = 'https://github.com/zoefix/claude-manager/releases/latest';

/** 「前往下載頁面」: the newest release on GitHub, in the browser. */
export function ReleasesPageButton({ size = 'small' }: { size?: ButtonSize }) {
  const { t } = useTranslation();
  const host = useHost();
  return (
    <Button variant="plain" size={size} onPress={() => void host.openExternal(RELEASES_PAGE)}>
      {t('appUpdate.releasesPage')}
    </Button>
  );
}
