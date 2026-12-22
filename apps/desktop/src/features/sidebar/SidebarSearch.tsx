import { Search, X } from 'lucide-react';
import type { Ref } from 'react';
import { Button, Input, SearchField } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { CONVERSATION_FIELD_ATTRIBUTE } from '@/features/terminal/listFocus';
import styles from './ConversationSidebar.module.css';

export interface SidebarSearchProps {
  value: string;
  onChange(value: string): void;
  /** Down arrow or Return: on into the list. */
  onLeave(): void;
  ref?: Ref<HTMLInputElement>;
}

/** Finds a conversation among all of the account's, by its title, first message or folder. */
export function SidebarSearch({ value, onChange, onLeave, ref }: SidebarSearchProps) {
  const { t } = useTranslation();
  return (
    <SearchField
      className={styles.search}
      aria-label={t('sidebar.search.label')}
      value={value}
      onChange={onChange}
      onKeyDown={(event) => {
        if (event.key === 'ArrowDown' || (event.key === 'Enter' && value.trim())) {
          event.preventDefault();
          onLeave();
        }
      }}
    >
      <Search className={styles.searchIcon} aria-hidden="true" />
      <Input
        ref={ref}
        {...{ [CONVERSATION_FIELD_ATTRIBUTE]: '' }}
        className={styles.searchInput}
        placeholder={t('sidebar.search.placeholder')}
        onKeyDownCapture={(event) => {
          // Stopped on its way down, a key that chooses or gives up a candidate neither leaves
          // the field nor clears it.
          if (isComposing(event)) event.stopPropagation();
        }}
      />
      {value && (
        <Button className={styles.searchClear} aria-label={t('sidebar.search.clear')}>
          <X aria-hidden="true" />
        </Button>
      )}
    </SearchField>
  );
}
