import { Store } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { SidebarItem } from '@/ui/SidebarItem';
import { useInstalledPlugins } from './data/useInstalledPlugins';
import { useStoreReach } from './StoreGate';
import styles from './StoreSidebarItem.module.css';

function StoreRow({ isCurrent }: { isCurrent: boolean }) {
  const { t } = useTranslation();
  const { updates } = useInstalledPlugins();
  return (
    <SidebarItem
      href="/store"
      icon={<Store />}
      label={t('store.title')}
      aria-label={updates > 0 ? t('store.sidebar.updates', { count: updates }) : undefined}
      isCurrent={isCurrent}
      trailing={updates > 0 ? <span className={styles.count}>{updates}</span> : undefined}
    />
  );
}

/** 應用商店 in the sidebar, while the store is open to this member or plugins are installed. */
export function StoreSidebarItem({ isCurrent }: { isCurrent: boolean }) {
  const { isReachable } = useStoreReach();
  if (!isReachable) return null;
  return (
    <li>
      <StoreRow isCurrent={isCurrent} />
    </li>
  );
}
