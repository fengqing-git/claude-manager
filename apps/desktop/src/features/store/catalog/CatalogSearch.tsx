import { Search, X } from 'lucide-react';
import { useRef } from 'react';
import { Button, Input, SearchField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { SHORTCUTS, useShortcuts } from '@/app/shortcuts';
import { KeyHint } from '@/ui/KeyHint';
import styles from './CatalogSearch.module.css';

export interface CatalogSearchProps {
  value: string;
  onChange: (value: string) => void;
  /** Return in the field: on to the first result. */
  onSubmit?: () => void;
}

/** Finds plugins by name, summary, developer or code name. ⌘F comes here from anywhere on the page. */
export function CatalogSearch({ value, onChange, onSubmit }: CatalogSearchProps) {
  const { t } = useTranslation();
  const input = useRef<HTMLInputElement>(null);
  useShortcuts([
    {
      shortcut: SHORTCUTS.find,
      run: () => {
        input.current?.focus();
        input.current?.select();
      },
    },
  ]);
  return (
    <SearchField
      className={styles.search}
      aria-label={t('store.search.label')}
      value={value}
      onChange={onChange}
      onSubmit={onSubmit}
      maxLength={100}
    >
      <Search className={styles.icon} aria-hidden="true" />
      <Input ref={input} className={styles.input} placeholder={t('store.search.placeholder')} />
      {value ? (
        <Button className={styles.clear} aria-label={t('store.search.clear')}>
          <X aria-hidden="true" />
        </Button>
      ) : (
        <KeyHint keys={SHORTCUTS.find.display} className={styles.hint} />
      )}
    </SearchField>
  );
}
