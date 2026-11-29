import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DroppedFile } from '@/ipc/client';
import { useHost } from '@/ipc/DaemonProvider';
import { useFolders, useInstanceBySlot } from '@/ipc/queries';
import { showToast } from '@/ui/Toast';
import { isDropClaimedElsewhere } from '../kit/dropOwner';
import { isDialogOpen } from '../kit/isDialogOpen';
import { isShown } from '../kit/isShown';
import { planDrop } from './fileDrop';
import { sessionFolder } from './fileList';

export interface DropTarget {
  /** False while the box takes nothing, such as a draft on its way to another session. */
  isEnabled: boolean;
  onImages: (images: readonly File[]) => void;
  onMentions: (mentions: readonly string[]) => void;
}

/**
 * Files dragged from this computer onto the window, for the message box `target` while it is on
 * screen: photos are attached, files in the account's shared folders are mentioned, the rest
 * are explained in one notice. True while files hover over the window.
 */
export function useFileDrop(
  tabId: string,
  target: RefObject<HTMLElement | null>,
  drop: DropTarget,
): boolean {
  const { t } = useTranslation();
  const host = useHost();
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot ?? -1);
  const account = useInstanceBySlot(slot)?.instance;
  const { data: folders } = useFolders();
  const [isOver, setIsOver] = useState(false);

  const shared = (folders ?? [])
    .filter((folder) => account && folder.instances.includes(account.id) && folder.state === 'ok')
    .map((folder) => folder.path);

  const take = (files: readonly DroppedFile[]) => {
    const plan = planDrop(files, { sharedFolders: shared, folder: sessionFolder(tabId) });
    if (plan.images.length > 0) drop.onImages(plan.images);
    if (plan.mentions.length > 0) drop.onMentions(plan.mentions);
    const [first] = plan.refused;
    if (first) {
      showToast({
        title: t('chat.drop.refusedTitle', { count: plan.refused.length }),
        description: t(`chat.drop.${first.reason}`, {
          name: first.name,
          account: account?.name ?? `claude${slot}`,
        }),
        tone: 'warn',
      });
    }
    if (plan.isCut) showToast({ title: t('chat.drop.tooMany'), tone: 'warn' });
  };

  const latest = useRef({ isEnabled: drop.isEnabled, take });
  useLayoutEffect(() => {
    latest.current = { isEnabled: drop.isEnabled, take };
  });

  useEffect(
    () =>
      host.onFileDrop((event) => {
        if (event.phase === 'over') return;
        const isTaken =
          latest.current.isEnabled &&
          isShown(target.current) &&
          // While a dialog is open, a drop belongs to it, or to nothing.
          !isDialogOpen() &&
          !isDropClaimedElsewhere(target.current);
        if (event.phase === 'enter') {
          setIsOver(isTaken);
          return;
        }
        setIsOver(false);
        if (event.phase === 'drop' && isTaken) latest.current.take(event.files);
      }),
    [host, target],
  );

  return isOver;
}
