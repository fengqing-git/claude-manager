import { useId } from 'react';
import { CheckboxGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { FolderLabel, useFolderNote, useFolderWords } from '@/features/plugins/folders/FolderLabel';
import { MAX_PLUGIN_FOLDERS } from '@/features/plugins/folders/pluginFolders';
import type { ApiError, FolderView } from '@/ipc/types';
import { SkeletonRows } from '@/lib/motion/SkeletonRows';
import { Checkbox } from '@/ui/Checkbox';
import styles from './FolderPicker.module.css';

export interface FolderPickerProps {
  /** The shared folders it may pick from; null while they are read. */
  folders: readonly FolderView[] | null;
  /** Why they could not be read. */
  error?: ApiError | null;
  onRetry?: () => void;
  value: readonly string[];
  onChange: (value: string[]) => void;
  /** An account plugin with no account chosen yet: there is nothing to pick from. */
  isWaitingForAccounts: boolean;
  isDisabled?: boolean;
}

/**
 * 對話可以讀取哪些資料夾: a plugin that opens conversations opens them only in the shared folders
 * picked here, and reads nothing else. None may be picked; it then opens none until some are.
 */
export function FolderPicker({
  folders,
  error = null,
  onRetry,
  value,
  onChange,
  isWaitingForAccounts,
  isDisabled,
}: FolderPickerProps) {
  const { t } = useTranslation();
  const headingId = useId();
  const noteOf = useFolderNote();
  const wordsOf = useFolderWords();
  const isFull = value.length >= MAX_PLUGIN_FOLDERS;
  const footnote = isFull
    ? t('store.install.foldersLimit', { count: MAX_PLUGIN_FOLDERS })
    : value.length === 0
      ? t('store.install.foldersNone')
      : t('store.install.foldersReadOnly');

  const body = () => {
    if (isWaitingForAccounts) {
      return <p className={styles.empty}>{t('store.install.foldersAfterAccounts')}</p>;
    }
    if (error) return <ErrorNotice error={error} retry={onRetry} />;
    if (folders === null) {
      return <SkeletonRows label={t('common.loading')} variant="settings" lead="icon" rows={2} />;
    }
    if (folders.length === 0) {
      return <p className={styles.empty}>{t('store.install.foldersEmpty')}</p>;
    }
    return (
      <>
        <CheckboxGroup
          aria-labelledby={headingId}
          value={[...value]}
          onChange={onChange}
          isDisabled={isDisabled}
          className={styles.rows}
        >
          {folders.map((folder) => {
            const note = noteOf(folder);
            return (
              <Checkbox
                key={folder.id}
                value={folder.path}
                aria-label={wordsOf(folder.path, note)}
                isDisabled={isFull && !value.includes(folder.path)}
                className={styles.row}
              >
                <FolderLabel path={folder.path} note={note} />
              </Checkbox>
            );
          })}
        </CheckboxGroup>
        <p className={styles.footnote} data-hint={value.length === 0 || undefined}>
          {footnote}
        </p>
      </>
    );
  };

  return (
    <section className={styles.picker} aria-labelledby={headingId}>
      <h3 id={headingId} className={styles.heading}>
        {t('store.install.folders')}
      </h3>
      {body()}
    </section>
  );
}
