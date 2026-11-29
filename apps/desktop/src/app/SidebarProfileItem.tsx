import { useTranslation } from 'react-i18next';
import { UserAvatar } from '@/features/membership/UserAvatar';
import { useAuthStatus } from '@/ipc/queries';
import { SidebarItem } from '@/ui/SidebarItem';
import styles from './SidebarProfileItem.module.css';

/**
 * The signed-in person at the foot of the sidebar, on one line like the rows above: the
 * picture and the name. It leads to 「會員」.
 */
export function SidebarProfileItem({ isCurrent }: { isCurrent: boolean }) {
  const { t } = useTranslation();
  const user = useAuthStatus().data?.user;
  const name = user?.username.trim() || user?.email || '';
  return (
    <SidebarItem
      href="/settings/account"
      icon={
        <span className={styles.avatar}>
          <UserAvatar user={user} size={24} />
        </span>
      }
      label={name || t('nav.settings')}
      aria-label={name ? t('nav.profile', { name }) : t('nav.settings')}
      isCurrent={isCurrent}
    />
  );
}
