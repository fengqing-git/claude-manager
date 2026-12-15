import { ChevronDown } from 'lucide-react';
import { Button, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { StoreCatalogSort } from '@/ipc/types';
import { Menu, MenuItem } from '@/ui/Menu';
import { CATALOG_SORTS } from '../data/catalogSort';
import styles from './SortMenu.module.css';

export interface SortMenuProps {
  value: StoreCatalogSort;
  onChange: (sort: StoreCatalogSort) => void;
}

/** The list's order, as a quiet word at the end of its heading: 熱門優先, 最新上架 or 評分最高. */
export function SortMenu({ value, onChange }: SortMenuProps) {
  const { t } = useTranslation();
  const label = t(`store.sort.${value}`);
  return (
    <MenuTrigger>
      <Button className={styles.trigger} aria-label={t('store.sort.button', { sort: label })}>
        {label}
        <ChevronDown aria-hidden="true" />
      </Button>
      <Menu
        placement="bottom end"
        aria-label={t('store.sort.label')}
        selectionMode="single"
        disallowEmptySelection
        selectedKeys={[value]}
        onSelectionChange={(keys) => {
          if (keys === 'all') return;
          const [key] = keys;
          if (typeof key === 'string' && key !== value) onChange(key as StoreCatalogSort);
        }}
      >
        {CATALOG_SORTS.map((sort) => (
          <MenuItem key={sort} id={sort}>
            {t(`store.sort.${sort}`)}
          </MenuItem>
        ))}
      </Menu>
    </MenuTrigger>
  );
}
