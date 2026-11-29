import { Ellipsis, Folder, FolderSearch, FolderX, RefreshCw } from 'lucide-react';
import { useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import { useFolderMutation } from '@/ipc/mutations';
import type { FolderView, InstanceView } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import type { ListMotionRowProps } from '@/lib/motion/useListMotion';
import { baseName, tildePath } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { Chip } from '@/ui/Chip';
import { ContextMenu, useContextMenu } from '@/ui/ContextMenu';
import { IconButton } from '@/ui/IconButton';
import { ListRow, ListRowButton } from '@/ui/List';
import { Menu, MenuItem } from '@/ui/Menu';
import { showToast } from '@/ui/Toast';
import { canWrite, taskShareOf } from './access';
import { FolderProblem } from './FolderProblem';
import styles from './FolderRow.module.css';
import { folderProblem } from './problems';

export interface FolderRowProps {
  folder: FolderView;
  accounts: InstanceView[];
  onOpen: (folder: FolderView) => void;
  onStopSharing: (folder: FolderView) => void;
  /** From the list's `useListMotion`. */
  motion?: ListMotionRowProps;
}

/** One shared folder: where it is and who can see it. The row opens its access settings. */
export function FolderRow({ folder, accounts, onOpen, onStopSharing, motion }: FolderRowProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const host = useHost();
  const showError = useErrorToast();
  const windows = isWindows();
  const { triggerProps, state: menuState } = useContextMenu();
  const name = baseName(folder.path);
  const [rechecking, setRechecking] = useState(false);
  const refresh = useFolderMutation('folder.refresh', {
    onError: (error) => showError(error),
    onSettled: () => setRechecking(false),
  });
  const recheck = () => {
    setRechecking(true);
    // Only a fixed problem is news; a folder that was fine all along stays quiet.
    const hadProblem = folder.state !== 'ok';
    refresh.mutate(
      { id: folder.id },
      {
        onSuccess: (result) => {
          if (hadProblem && result.state === 'ok') {
            showToast({ title: t('folders.rechecked', { name }), tone: 'success' });
          }
        },
      },
    );
  };
  const revealLabel = t(windows ? 'folders.windows.showInFinder' : 'folders.showInFinder');
  const menuLabel = t('folders.more', { name });
  // Accounts that may change the folder come first; those that only read it are named.
  const writes = (view: InstanceView) => canWrite(folder, view.instance.id);
  const sharers = accounts
    .filter((view) => folder.instances.includes(view.instance.id))
    .sort((a, b) => Number(writes(b)) - Number(writes(a)));
  const readers = sharers.filter((view) => !writes(view));
  // Accounts a collaboration task gave access to, or let change the folder.
  const tasked = sharers.filter((view) => taskShareOf(folder, view.instance.id) !== undefined);

  const problem = folderProblem(folder, windows);
  const badge = !problem ? null : problem.since ? (
    // Waited out rather than fixed: calm, and gone by itself once the folder opens.
    <Chip variant="warn">{t('folders.states.unreachable')}</Chip>
  ) : (
    <Chip variant={problem.kind === 'changed' ? 'warn' : 'danger'}>
      {windows && problem.kind === 'inaccessible'
        ? t('folders.states.windows.inaccessible')
        : t(`folders.states.${problem.kind}`)}
    </Chip>
  );

  const items = (
    <>
      <MenuItem id="recheck" icon={<RefreshCw />} onAction={recheck}>
        {t('folders.recheck')}
      </MenuItem>
      <MenuItem id="stop" icon={<FolderX />} isDestructive onAction={() => onStopSharing(folder)}>
        {t('folders.stopSharing')}
      </MenuItem>
    </>
  );

  return (
    <ListRow className={styles.row} data-state={folder.state} {...triggerProps} {...motion}>
      <span className={styles.icon} aria-hidden="true">
        <Folder />
      </span>
      <div className={styles.identity}>
        <p className={styles.title}>
          <ListRowButton onPress={() => onOpen(folder)} className={styles.name}>
            {name}
          </ListRowButton>
          {badge}
        </p>
        <p className={styles.path}>{tildePath(folder.path)}</p>
      </div>
      <div className={styles.access}>
        {sharers.length === 0 ? (
          <p className={styles.none}>{t('folders.noAccess')}</p>
        ) : (
          <>
            <p className="visually-hidden">
              {t('folders.accessSummary', {
                accounts: format.list(sharers.map((view) => view.instance.name)),
              })}
            </p>
            <p className={styles.avatars} aria-hidden="true">
              {sharers.map((view) => (
                <AccountAvatar key={view.instance.id} instance={view.instance} />
              ))}
            </p>
            {readers.length > 0 && (
              <p className={styles.readers}>
                {t('folders.readersSummary', {
                  accounts: format.list(readers.map((view) => view.instance.name)),
                })}
              </p>
            )}
            {tasked.length > 0 && (
              <p className={styles.tasks}>
                {t('folders.taskSummary', {
                  accounts: format.list(tasked.map((view) => view.instance.name)),
                })}
              </p>
            )}
          </>
        )}
      </div>
      <div className={styles.actions}>
        <IconButton
          label={revealLabel}
          icon={<FolderSearch />}
          isDisabled={folder.state === 'missing'}
          onPress={() => void host.revealInFinder(folder.path)}
        />
        <MenuTrigger>
          <IconButton label={menuLabel} icon={<Ellipsis />} />
          <Menu aria-label={menuLabel}>{items}</Menu>
        </MenuTrigger>
      </div>
      <Collapse isOpen={problem !== null} className={styles.notice}>
        <FolderProblem
          folder={folder}
          isRechecking={rechecking}
          onRecheck={recheck}
          onStopSharing={() => onStopSharing(folder)}
        />
      </Collapse>
      <ContextMenu state={menuState} aria-label={name}>
        {items}
      </ContextMenu>
    </ListRow>
  );
}
