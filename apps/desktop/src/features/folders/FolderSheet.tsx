import { Folder } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { commandOf } from '@/features/accounts/accountStatus';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { taskName } from '@/features/team/orders/taskTitle';
import type { FolderView, InstanceId, InstanceView } from '@/ipc/types';
import { baseName, tildePath } from '@/lib/paths';
import { tightenPunctuation } from '@/lib/quotes';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Switch } from '@/ui/Switch';
import { taskShareOf, writersOf } from './access';
import { FolderModeSelect } from './FolderModeSelect';
import styles from './FolderSheet.module.css';
import { useFolderAccess } from './useFolderAccess';

export interface FolderSheetProps extends ModalProps {
  folder: FolderView;
  accounts: InstanceView[];
  onStopSharing: (folder: FolderView) => void;
}

/** Which accounts see a folder, and which of them only read it. Changes apply at once. */
export function FolderSheet({ folder, accounts, onStopSharing, ...props }: FolderSheetProps) {
  const { t } = useTranslation();
  const { access, readOnly, toggle, setReadOnly } = useFolderAccess(folder);
  const name = baseName(folder.path);
  const writers = writersOf({ instances: access, readOnly });
  /** What a collaboration task did to the account's access, and which task, by its title. */
  const taskNote = (id: InstanceId) => {
    const share = taskShareOf({ instances: access, sharedForTasks: folder.sharedForTasks }, id);
    if (!share) return undefined;
    const isMadeWritable = share.change === 'madeWritable';
    // Made read-only again here: the person decided, and the note no longer holds.
    if (isMadeWritable && readOnly.includes(id)) return undefined;
    const leader = accounts.find((view) => view.instance.id === share.leader)?.instance.name;
    // Empty for an old share that kept only the task's number, which is never shown.
    const title = share.label ? taskName(t, share.label) : null;
    const task = leader
      ? title
        ? t('folders.task.name', { label: title, leader })
        : t('folders.task.fromLeader', { leader })
      : (title ?? t('teamChat.task.some', { count: 1 }));
    const key = isMadeWritable ? 'folders.task.madeWritable' : 'folders.task.shared';
    return tightenPunctuation(t(key, { task }));
  };

  return (
    <Sheet
      {...props}
      title={name}
      description={<span className={styles.path}>{tildePath(folder.path)}</span>}
      leading={
        <span className={styles.icon} aria-hidden="true">
          <Folder />
        </span>
      }
      footer={(close) => (
        <>
          <Button
            variant="plain"
            tone="danger"
            className={styles.stop}
            onPress={() => onStopSharing(folder)}
          >
            {t('folders.stopSharing')}
          </Button>
          <Button variant="primary" onPress={close}>
            {t('common.done')}
          </Button>
        </>
      )}
    >
      <SettingsGroup
        title={t('folders.access')}
        footer={
          writers.length > 1 ? (
            <span className={styles.hint}>{t('folders.concurrentWriters')}</span>
          ) : undefined
        }
      >
        {accounts.map((view) => {
          const { id, name: accountName } = view.instance;
          return (
            <SettingsRow
              key={id}
              description={taskNote(id)}
              label={
                <span className={styles.account}>
                  <AccountAvatar instance={view.instance} />
                  <span className={styles.accountName}>{accountName}</span>
                  <span className={styles.command}>{commandOf(view)}</span>
                </span>
              }
            >
              {access.includes(id) && (
                <FolderModeSelect
                  aria-label={t('folders.mode.label', { name: accountName })}
                  isReadOnly={readOnly.includes(id)}
                  onChange={(isReadOnly) => setReadOnly(id, isReadOnly)}
                />
              )}
              <Switch
                aria-label={t('folders.accessToggle', { name: accountName })}
                isSelected={access.includes(id)}
                onChange={(allowed) => toggle(id, allowed)}
              />
            </SettingsRow>
          );
        })}
      </SettingsGroup>
    </Sheet>
  );
}
