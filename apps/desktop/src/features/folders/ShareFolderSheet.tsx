import { Folder, FolderOpen } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { SharedFolder } from '@/app/dialogs';
import { commandOf } from '@/features/accounts/accountStatus';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useHost } from '@/ipc/DaemonProvider';
import { useInstances } from '@/ipc/queries';
import type { ApiError, InstanceId } from '@/ipc/types';
import { baseName, tildePath } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { EmptyState } from '@/ui/EmptyState';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { ShareFailureNotice } from './ShareFailureNotice';
import styles from './ShareFolderSheet.module.css';
import { useShareFolder } from './useShareFolder';

export interface ShareFolderSheetProps extends ModalProps {
  path?: string;
  instanceIds?: InstanceId[];
  /** An overlap found while sharing `path` elsewhere, shown with its choices right away. */
  overlap?: ApiError;
  /** Hears what was shared, or null once it was put away without. */
  onEnd?: (shared: SharedFolder | null) => void;
}

/** ⇧⌘O: choose a folder and the accounts that may see it. */
export function ShareFolderSheet({
  path: initialPath,
  instanceIds,
  overlap,
  onEnd,
  ...props
}: ShareFolderSheetProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const windows = isWindows();
  const host = useHost();
  const { data: instances } = useInstances();
  const [path, setPath] = useState<string | null>(initialPath ?? null);
  const [selected, setSelected] = useState<InstanceId[]>(instanceIds ?? []);
  const [choosing, setChoosing] = useState(false);
  const sharing = useShareFolder(
    (folder) => {
      props.onOpenChange(false);
      const names = (instances ?? [])
        .filter((view) => folder.instances.includes(view.instance.id))
        .map((view) => view.instance.name);
      showToast({
        title: t('folders.sheet.shared', {
          name: baseName(folder.path),
          accounts: format.list(names),
        }),
        tone: 'success',
      });
      onEnd?.({ path: path ?? folder.path, folder });
    },
    overlap && initialPath
      ? { request: { path: initialPath, instanceIds: instanceIds ?? [] }, error: overlap }
      : null,
  );

  // With nothing chosen yet, an account-less request preselects every account that runs.
  useEffect(() => {
    if (instanceIds || selected.length > 0 || !instances) return;
    setSelected(instances.map((view) => view.instance.id));
  }, [instances, instanceIds, selected.length]);

  const choose = async () => {
    setChoosing(true);
    try {
      const picked = await host.pickFolder();
      if (picked) {
        setPath(picked);
        sharing.clearFailure();
      }
    } finally {
      setChoosing(false);
    }
  };

  return (
    <Sheet
      {...props}
      onOpenChange={(isOpen) => {
        props.onOpenChange(isOpen);
        if (!isOpen) onEnd?.(null);
      }}
      title={t('folders.sheet.title')}
      footer={(close) => (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            isDisabled={!path || selected.length === 0}
            isPending={sharing.isSharing}
            onPress={() => path && sharing.share({ path, instanceIds: selected })}
          >
            {t('folders.sheet.share')}
          </Button>
        </>
      )}
    >
      <div className={styles.body}>
        {path ? (
          <div className={styles.folder}>
            <span className={styles.icon} aria-hidden="true">
              <Folder />
            </span>
            <div className={styles.titles}>
              <span className={styles.name}>{baseName(path)}</span>
              <span className={`${styles.path} selectable`}>{tildePath(path)}</span>
            </div>
            <Button size="small" isPending={choosing} onPress={() => void choose()}>
              {t('folders.sheet.change')}
            </Button>
          </div>
        ) : (
          <EmptyState
            headingLevel={3}
            className={styles.choose}
            icon={<FolderOpen />}
            title={t('folders.sheet.chooseTitle')}
            description={t(
              windows
                ? 'folders.sheet.windows.chooseDescription'
                : 'folders.sheet.chooseDescription',
            )}
            actions={
              <Button variant="primary" isPending={choosing} onPress={() => void choose()}>
                {t('folders.sheet.choose')}
              </Button>
            }
          />
        )}
        {path && (
          <SettingsGroup
            title={t('folders.sheet.accounts')}
            footer={
              selected.length === 0 ? (
                <span className={styles.warn}>{t('folders.sheet.noAccounts')}</span>
              ) : selected.length > 1 ? (
                <span className={styles.hint}>{t('folders.sheet.everyoneWrites')}</span>
              ) : undefined
            }
          >
            {(instances ?? []).map((view) => (
              <SettingsRow key={view.instance.id}>
                <Checkbox
                  isSelected={selected.includes(view.instance.id)}
                  onChange={(checked) =>
                    setSelected((current) =>
                      checked
                        ? [...current, view.instance.id]
                        : current.filter((id) => id !== view.instance.id),
                    )
                  }
                >
                  <span className={styles.account}>
                    <AccountAvatar instance={view.instance} />
                    {view.instance.name}
                    <span className={styles.command}>{commandOf(view)}</span>
                  </span>
                </Checkbox>
              </SettingsRow>
            ))}
          </SettingsGroup>
        )}
        <ShareFailureNotice sharing={sharing} />
      </div>
    </Sheet>
  );
}
