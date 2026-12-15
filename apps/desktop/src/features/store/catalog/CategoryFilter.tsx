import { ToggleButton, ToggleButtonGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { STORE_CATEGORIES, type StoreCategory } from '../types';
import styles from './CategoryFilter.module.css';

const ALL = 'all';

export interface CategoryFilterProps {
  value: StoreCategory | null;
  onChange: (value: StoreCategory | null) => void;
}

/** 「全部」 and the eight kinds of plugin: one at a time, arrow keys move between them. */
export function CategoryFilter({ value, onChange }: CategoryFilterProps) {
  const { t } = useTranslation();
  return (
    <ToggleButtonGroup
      aria-label={t('store.categories.label')}
      className={styles.group}
      selectionMode="single"
      disallowEmptySelection
      selectedKeys={[value ?? ALL]}
      onSelectionChange={(keys) => {
        const [key] = keys;
        if (key === undefined) return;
        onChange(key === ALL ? null : (String(key) as StoreCategory));
      }}
    >
      <ToggleButton id={ALL} className={styles.chip}>
        {t('store.categories.all')}
      </ToggleButton>
      {STORE_CATEGORIES.map((category) => (
        <ToggleButton key={category} id={category} className={styles.chip}>
          {t(`store.categories.${category}`)}
        </ToggleButton>
      ))}
    </ToggleButtonGroup>
  );
}
