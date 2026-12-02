import { Building2, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import styles from './AccountDesktopSeatNotice.module.css';

export interface AccountDesktopSeatNoticeProps {
  name: string;
  onOpenTerminal: () => void;
  onDismiss: () => void;
}

/**
 * A company seat's checks and plugins follow Claude Code's sign-in, or Claude Desktop's where
 * Claude Code has none, so one of them has to be signed in to the company account.
 */
export function AccountDesktopSeatNotice({
  name,
  onOpenTerminal,
  onDismiss,
}: AccountDesktopSeatNoticeProps) {
  const { t } = useTranslation();
  return (
    <div className={styles.notice} role="status">
      <Building2 aria-hidden="true" className={styles.icon} />
      <span className={styles.text}>{t('desktopApp.seatNotice', { name })}</span>
      <div className={styles.actions}>
        <Button size="small" onPress={onOpenTerminal}>
          {t('status.signInOpenTerminal')}
        </Button>
        <IconButton size="small" label={t('common.dismiss')} icon={<X />} onPress={onDismiss} />
      </div>
    </div>
  );
}
