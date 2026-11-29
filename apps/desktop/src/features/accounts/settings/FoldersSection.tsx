import { FolderPlus } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { FolderModeSelect } from '@/features/folders/FolderModeSelect';
import { ShareFailureNotice } from '@/features/folders/ShareFailureNotice';
import { usePendingReadOnly } from '@/features/folders/usePendingReadOnly';
import { useShareFolder } from '@/features/folders/useShareFolder';
import { useHost } from '@/ipc/DaemonProvider';
import { useFolderMutation } from '@/ipc/mutations';
import { useFolders } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { baseName, tildePath } from '@/lib/paths';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import styles from './sections.module.css';

/** Which shared folders this account sees, and whether it may change them or only read. */
export function FoldersSection({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const { data: folders } = useFolders();
  const setAccess = useFolderMutation('folder.setAccess', {
    onError: (error) => showError(error, { instanceId: view.instance.id }),
  });
  const setReadOnly = useFolderMutation('folder.setReadOnly', {
    onError: (error) => showError(error, { instanceId: view.instance.id }),
  });
  const pendingReadOnly = usePendingReadOnly();
  const sharing = useShareFolder();
  const { id } = view.instance;

  const toggle = (folderId: string, instances: string[], allowed: boolean) =>
    setAccess.mutate({
      id: folderId,
      instances: allowed ? [...instances, id] : instances.filter((other) => other !== id),
    });

  return (
    <div className={styles.section}>
      <SettingsGroup>
        {folders !== undefined && folders.length === 0 && (
          <SettingsRow
            label={<span className={styles.empty}>{t('accountSettings.noFolders')}</span>}
          />
        )}
        {(folders ?? []).map((folder) => {
          const hasAccess = folder.instances.includes(id);
          const name = baseName(folder.path);
          return (
            <SettingsRow key={folder.id}>
              <div className={styles.folderRow}>
                <Checkbox
                  className={styles.folder}
                  isSelected={hasAccess}
                  onChange={(allowed) => toggle(folder.id, folder.instances, allowed)}
                  description={<span className={styles.folderPath}>{tildePath(folder.path)}</span>}
                >
                  {name}
                </Checkbox>
                {hasAccess && (
                  <FolderModeSelect
                    aria-label={t('accountSettings.folderMode', { folder: name })}
                    isReadOnly={pendingReadOnly(folder.id, id) ?? folder.readOnly.includes(id)}
                    onChange={(readOnly) =>
                      setReadOnly.mutate({ id: folder.id, instance: id, readOnly })
                    }
                  />
                )}
              </div>
            </SettingsRow>
          );
        })}
      </SettingsGroup>
      <div className={styles.groupActions}>
        <Button
          size="small"
          icon={<FolderPlus />}
          isPending={sharing.isSharing}
          onPress={async () => {
            const path = await host.pickFolder();
            if (path) sharing.share({ path, instanceIds: [id] });
          }}
        >
          {t('accountSettings.shareOther')}
        </Button>
      </div>
      <ShareFailureNotice sharing={sharing} />
    </div>
  );
}
