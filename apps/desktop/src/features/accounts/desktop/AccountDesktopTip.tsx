import { ChevronRight, Menu as MenuIcon, MessagesSquare, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { dismissDesktopListTip } from '@/app/uiPreferences';
import { IconButton } from '@/ui/IconButton';
import styles from './AccountDesktopTip.module.css';

/** Claude Desktop's own menu labels, in English as its Linux build shows them. */
const MENU_PATH = ['Help', 'Troubleshooting', 'Import Claude Code CLI Sessions…'] as const;

/**
 * Claude Desktop lists only the conversations it started; the others are already synced into
 * the account, and its own import puts them in its list.
 */
export function AccountDesktopTip() {
  const { t } = useTranslation();
  return (
    <div className={styles.tip} role="note">
      <MessagesSquare aria-hidden="true" className={styles.icon} />
      <div className={styles.body}>
        <p className={styles.text}>{t('desktopApp.listTip.lead')}</p>
        <p className={styles.path}>
          <span className={styles.step}>
            <MenuIcon aria-hidden="true" className={styles.menuIcon} />
            <span className="visually-hidden">{t('desktopApp.listTip.menu')}</span>
          </span>
          {MENU_PATH.map((label) => (
            <span key={label} className={styles.segment}>
              <ChevronRight aria-hidden="true" className={styles.chevron} />
              <span className={styles.step}>{label}</span>
            </span>
          ))}
        </p>
        <p className={styles.after}>{t('desktopApp.listTip.after')}</p>
      </div>
      <IconButton
        size="small"
        label={t('common.dismiss')}
        icon={<X />}
        className={styles.dismiss}
        onPress={dismissDesktopListTip}
      />
    </div>
  );
}
