import { ChevronRight, Folder as FolderIcon } from 'lucide-react';
import type { ReactNode, Ref } from 'react';
import {
  Button as AriaButton,
  GridList,
  GridListItem,
  type Key,
  type Selection,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Checkbox } from '@/ui/Checkbox';
import styles from './FolderList.module.css';
import type { Folder } from './pickerState';

export interface FolderListProps {
  folders: Folder[];
  multiple: boolean;
  selected: string[];
  label: string;
  isLoading: boolean;
  /** Shown when the folder has no folders to list. */
  emptyState: ReactNode;
  onSelect(paths: string[]): void;
  onOpen(folder: Folder): void;
  gridRef?: Ref<HTMLDivElement>;
}

const SKELETON_WIDTHS = [62, 44, 71, 38, 55, 48, 66];

/**
 * The folders inside the one shown. One click selects, a double click or Enter opens; with
 * several allowed, ⌘ or Ctrl adds to the selection and each row has a box to tick. Typing a
 * name's first letters jumps to it.
 */
export function FolderList({
  folders,
  multiple,
  selected,
  label,
  isLoading,
  emptyState,
  onSelect,
  onOpen,
  gridRef,
}: FolderListProps) {
  const { t } = useTranslation();
  const byPath = new Map(folders.map((folder) => [folder.path, folder]));

  const onSelectionChange = (keys: Selection) => {
    if (keys === 'all') {
      onSelect(folders.map((folder) => folder.path));
      return;
    }
    // Kept in the list's order, so the answer reads as the folder does.
    onSelect(folders.filter((folder) => keys.has(folder.path)).map((folder) => folder.path));
  };

  const onAction = (key: Key) => {
    const folder = typeof key === 'string' ? byPath.get(key) : undefined;
    if (folder) onOpen(folder);
  };

  return (
    <GridList
      ref={gridRef}
      aria-label={label}
      aria-busy={isLoading || undefined}
      className={styles.list}
      items={folders}
      selectionMode={multiple ? 'multiple' : 'single'}
      selectionBehavior="replace"
      escapeKeyBehavior="none"
      selectedKeys={selected}
      onSelectionChange={onSelectionChange}
      onAction={onAction}
      data-multiple={multiple || undefined}
      renderEmptyState={() =>
        isLoading ? <Skeleton /> : <div className={styles.empty}>{emptyState}</div>
      }
    >
      {(folder) => (
        <GridListItem id={folder.path} textValue={folder.name} className={styles.row}>
          {multiple && <Checkbox slot="selection" className={styles.check} />}
          <span className={styles.icon} data-quiet={folder.hidden || undefined} aria-hidden="true">
            <FolderIcon />
          </span>
          <span className={styles.name} data-quiet={folder.hidden || undefined}>
            {folder.name}
          </span>
          {folder.sharing === 'shared' && (
            <span className={styles.tag}>{t('desktopPicker.list.shared')}</span>
          )}
          <AriaButton
            className={styles.open}
            aria-label={t('desktopPicker.list.openNamed', { name: folder.name })}
            onPress={() => onOpen(folder)}
          >
            <ChevronRight aria-hidden="true" />
          </AriaButton>
        </GridListItem>
      )}
    </GridList>
  );
}

/** Rows that hold the place while a folder is listed; they show only if listing takes a while. */
function Skeleton() {
  return (
    <div className={styles.skeleton} aria-hidden="true">
      {SKELETON_WIDTHS.map((width) => (
        <div key={width} className={styles.skeletonRow}>
          <span className={styles.skeletonIcon} />
          <span className={styles.skeletonName} style={{ width: `${width}%` }} />
        </div>
      ))}
    </div>
  );
}
