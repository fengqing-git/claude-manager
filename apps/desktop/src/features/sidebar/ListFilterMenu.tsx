import { ListFilter } from 'lucide-react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { InstanceId } from '@/ipc/types';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem } from '@/ui/Menu';
import styles from './ConversationSidebar.module.css';
import { setShowHeadless } from './sidebarStore';

const HEADLESS = 'headless';

/**
 * What the list leaves out, beside the search: conversations that ran headless (`claude -p` —
 * scripts, the tasks other accounts hand out) stay hidden until the person asks, per account.
 */
export function ListFilterMenu({
  account,
  showHeadless,
  hiddenHeadless,
}: {
  account: InstanceId;
  showHeadless: boolean;
  /** How many of them are left out now. */
  hiddenHeadless: number;
}) {
  const { t } = useTranslation();
  return (
    <MenuTrigger>
      <IconButton
        label={t('sidebar.filter.label')}
        icon={<ListFilter />}
        size="small"
        className={showHeadless ? styles.filterOn : styles.filter}
      />
      <Menu
        placement="bottom end"
        aria-label={t('sidebar.filter.label')}
        selectionMode="multiple"
        // One switch: the list behind it shows the change at once.
        shouldCloseOnSelect
        selectedKeys={showHeadless ? [HEADLESS] : []}
        onSelectionChange={(keys) => setShowHeadless(account, keys === 'all' || keys.has(HEADLESS))}
      >
        <MenuItem
          id={HEADLESS}
          textValue={t('sidebar.filter.showHeadless')}
          detail={
            hiddenHeadless > 0
              ? t('sidebar.filter.hidden', { count: hiddenHeadless })
              : t('sidebar.filter.headlessHint')
          }
        >
          {t('sidebar.filter.showHeadless')}
        </MenuItem>
      </Menu>
    </MenuTrigger>
  );
}
