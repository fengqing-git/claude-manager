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
  /** Down arrow: on into the list. */
  onLeave(): void;
  /** Return: the first conversation found, opened. */
  onOpen(): void;
  ref?: Ref<HTMLInputElement>;
}

/** Finds a conversation among all of the account's, by its title, first message or folder. */
export function SidebarSearch({ value, onChange, onLeave, onOpen, ref }: SidebarSearchProps) {
  const { t } = useTranslation();
  return (
    <SearchField
      className={styles.search}
      aria-label={t('sidebar.search.label')}
      value={value}
      onChange={onChange}
      onKeyDown={(event) => {
        // The app's shortcuts act from here too; the field keeps every other key to itself.
        if (event.metaKey || event.ctrlKey) event.continuePropagation();
        if (event.key === 'ArrowDown') {
          event.preventDefault();
          onLeave();
        } else if (event.key === 'Enter' && !event.repeat) {
          event.preventDefault();
          onOpen();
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
