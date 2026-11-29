import { FolderPlus, Folders } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { SHORTCUTS } from '@/app/shortcuts';
import { useFolders, useInstances } from '@/ipc/queries';
import type { FolderId, FolderView } from '@/ipc/types';
import { SkeletonRows } from '@/lib/motion/SkeletonRows';
import { useListMotion } from '@/lib/motion/useListMotion';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { ListGroup } from '@/ui/List';
import { PageHeader } from '@/ui/PageHeader';
import { PageLayout } from '@/ui/PageLayout';
import { Tooltip } from '@/ui/Tooltip';
import { FolderRow } from './FolderRow';
import { FolderSheet } from './FolderSheet';
import styles from './FoldersPage.module.css';
import { GuardList } from './GuardList';
import { StopSharingDialog } from './StopSharingDialog';

/** Problems first, so they're seen. */
function attention(folder: FolderView): number {
  return folder.state === 'ok' ? 1 : 0;
}

export function FoldersPage() {
  const { t } = useTranslation();
  const windows = isWindows();
  const dialogs = useDialogs();
  const { data: folders } = useFolders();
  const { data: instances } = useInstances();
  // The sheet stays mounted while it closes; it follows the folder as it changes.
  const [opened, setOpened] = useState<{ id: FolderId; isOpen: boolean } | null>(null);
  const [stopping, setStopping] = useState<FolderView | null>(null);
  const accounts = instances ?? [];
  const sorted = [...(folders ?? [])].sort(
    (a, b) => attention(a) - attention(b) || a.path.localeCompare(b.path),
  );
  const motion = useListMotion(folders ? sorted : undefined, (folder) => folder.id);
  const openedFolder = opened && sorted.find((folder) => folder.id === opened.id);
  const stopSharing = (folder: FolderView) => {
    // One sheet or dialog at a time: the confirmation takes the sheet's place.
    setOpened((current) => current && { ...current, isOpen: false });
    setStopping(folder);
  };

  const share = (
    <Tooltip content={t('folders.share')} shortcut={SHORTCUTS.shareFolder.display}>
      <Button
        variant="primary"
        icon={<FolderPlus />}
        onPress={() => dialogs.open({ kind: 'shareFolder' })}
      >
        {t('folders.share')}
      </Button>
    </Tooltip>
  );

  return (
    <PageLayout
      header={
        <PageHeader
          title={t('folders.title')}
          meta={sorted.length > 0 ? t('folders.count', { count: sorted.length }) : undefined}
          actions={sorted.length > 0 ? share : undefined}
        />
      }
    >
      {folders === undefined && <SkeletonRows label={t('common.loading')} lead="icon" />}
      {folders !== undefined && motion.entries.length === 0 && (
        <EmptyState
          icon={<Folders />}
          title={t('folders.emptyTitle')}
          description={t(windows ? 'folders.windows.emptyDescription' : 'folders.emptyDescription')}
          actions={share}
        />
      )}
      {motion.entries.length > 0 && (
        <ListGroup className={styles.list} aria-label={t('folders.list')} {...motion.listProps}>
          {motion.entries.map((entry) => (
            <FolderRow
              key={entry.key}
              folder={entry.item}
              accounts={accounts}
              onOpen={(target) => setOpened({ id: target.id, isOpen: true })}
              onStopSharing={stopSharing}
              motion={motion.rowProps(entry)}
            />
          ))}
        </ListGroup>
      )}
      <GuardList />
      {opened && openedFolder && (
        <FolderSheet
          key={opened.id}
          folder={openedFolder}
          accounts={accounts}
          isOpen={opened.isOpen}
          onOpenChange={(isOpen) => setOpened((current) => current && { ...current, isOpen })}
          onStopSharing={stopSharing}
        />
      )}
      {stopping && (
        <StopSharingDialog
          folder={stopping}
          accounts={accounts}
          isOpen
          onOpenChange={(open) => {
            if (!open) setStopping(null);
          }}
        />
      )}
    </PageLayout>
  );
}
