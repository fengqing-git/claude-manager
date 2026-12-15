import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { FolderLabel, useFolderNote, useFolderWords } from '@/features/plugins/folders/FolderLabel';
import {
  folderChoices,
  foldersToSave,
  MAX_PLUGIN_FOLDERS,
  type Unavailable,
} from '@/features/plugins/folders/pluginFolders';
import { Clipped } from '@/features/store/community/Clipped';
import { toApiError } from '@/ipc/errors';
import { useFolders } from '@/ipc/queries';
import type { InstalledPlugin } from '@/ipc/types';
import { SkeletonRows } from '@/lib/motion/SkeletonRows';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import styles from './FoldersSheet.module.css';
import { useSetPluginFolders } from './usePlugins';

const UNAVAILABLE_WORDS = {
  unshared: 'plugins.folders.unshared',
  otherAccounts: 'plugins.folders.otherAccounts',
} as const satisfies Record<Unavailable, string>;

/**
 * Picks the shared folders the conversations a plugin opens may read; none leaves it opening
 * none. A folder it had that it can no longer use is shown, and can only be taken off.
 */
export function FoldersSheet({ plugin, ...props }: ModalProps & { plugin: InstalledPlugin }) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const save = useSetPluginFolders((error) => showError(error));
  const folderList = useFolders();
  const shared = folderList.data;
  const noteOf = useFolderNote();
  const wordsOf = useFolderWords();
  const [checked, setChecked] = useState<ReadonlySet<string>>(() => new Set(plugin.folders));
  const [openedWith, setOpenedWith] = useState(props.isOpen);
  // Each opening starts from what the plugin has now.
  if (props.isOpen !== openedWith) {
    setOpenedWith(props.isOpen);
    if (props.isOpen) setChecked(new Set(plugin.folders));
  }
  const choices = shared ? folderChoices(plugin.folders, shared, plugin.kind, plugin.accounts) : [];
  const before = new Set(plugin.folders);
  const isChanged = checked.size !== before.size || [...checked].some((path) => !before.has(path));
  const isFull = checked.size >= MAX_PLUGIN_FOLDERS;
  const hint = isFull
    ? t('plugins.folders.limit', { count: MAX_PLUGIN_FOLDERS })
    : checked.size === 0
      ? t('plugins.folders.none')
      : null;
  const toggle = (path: string, isSelected: boolean) =>
    setChecked((current) => {
      const next = new Set(current);
      if (isSelected) next.add(path);
      else next.delete(path);
      return next;
    });

  return (
    <Sheet
      {...props}
      size="small"
      title={<Clipped>{t('plugins.folders.title', { name: plugin.name })}</Clipped>}
      description={t('plugins.folders.description')}
      isDismissable={!isChanged}
      footer={(close) => (
        <>
          {hint && <p className={styles.hint}>{hint}</p>}
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            isDisabled={!isChanged || !shared}
            onPress={() => {
              save.mutate({ plugin: plugin.id, folders: foldersToSave(checked, choices) });
              close();
            }}
          >
            {t('common.save')}
          </Button>
        </>
      )}
    >
      {!shared ? (
        folderList.error ? (
          <ErrorNotice
            error={toApiError(folderList.error)}
            retry={() => void folderList.refetch()}
          />
        ) : (
          <SkeletonRows label={t('common.loading')} variant="settings" lead="icon" rows={2} />
        )
      ) : choices.length > 0 ? (
        <ul className={styles.list} aria-label={t('plugins.folders.list')}>
          {choices.map((choice) => {
            const isChecked = checked.has(choice.path);
            const note = choice.unavailable
              ? t(UNAVAILABLE_WORDS[choice.unavailable])
              : noteOf(choice.folder);
            return (
              <li
                key={choice.path}
                className={styles.item}
                data-unavailable={choice.unavailable !== null || undefined}
              >
                <Checkbox
                  isSelected={isChecked}
                  isDisabled={!isChecked && (choice.unavailable !== null || isFull)}
                  aria-label={wordsOf(choice.path, note)}
                  onChange={(isSelected) => toggle(choice.path, isSelected)}
                  className={styles.checkbox}
                >
                  <FolderLabel path={choice.path} note={note} />
                </Checkbox>
              </li>
            );
          })}
        </ul>
      ) : (
        <p className={styles.empty}>{t('plugins.folders.empty')}</p>
      )}
    </Sheet>
  );
}
