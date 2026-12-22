import { useQueryClient } from '@tanstack/react-query';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { currentLanguage } from '@/i18n';
import { diskName } from '@/i18n/diskText';
import { describeError } from '@/i18n/errorText';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { DiskMoveEnded, InstanceView, Notice } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { showToast } from '@/ui/Toast';
import { isMoveSheetOpen } from './openMoveSheets';
import { useDiskError } from './useDiskError';
import { usePlaceText } from './usePlaceText';

/** Long enough to read two sentences and decide. */
const LASTING = { timeout: 15_000 };

/**
 * How each sandbox's move ended, and what the daemon found out about old copies by itself. What
 * went wrong with a move whose sheet is open shows there instead.
 */
export function useDiskMoveToasts(): void {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const client = useDaemon();
  const dialogs = useDialogs();
  const format = useFormat();
  const showError = useErrorToast();
  const readError = useDiskError();
  const places = usePlaceText();

  const accountOf = (instance: string | null | undefined) =>
    queryClient
      .getQueryData<InstanceView[]>(queryKeys.instances)
      ?.find((view) => view.instance.id === instance);

  const moveAgain = (instanceId: string) => ({
    label: t('disks.move.again'),
    onAction: () => dialogs.open({ kind: 'moveDisk', instanceId }),
  });

  const ended = ({ instance, from, to, outcome }: DiskMoveEnded) => {
    const view = accountOf(instance);
    if (!view) return;
    const { name } = view.instance;
    const { oldDisk } = view.status;
    switch (outcome.kind) {
      case 'moved':
        showToast({
          title: places.done(name, to),
          description:
            outcome.freed > 0
              ? t('disks.move.freed', {
                  drive: diskName(from, t),
                  size: format.bytes(outcome.freed),
                })
              : oldDisk
                ? t('disks.move.kept')
                : undefined,
          tone: 'success',
        });
        return;
      case 'notChecked':
        showToast(
          {
            title: places.done(name, to),
            description:
              oldDisk && t('disks.move.notChecked', { size: format.bytes(oldDisk.bytes) }),
          },
          LASTING,
        );
        return;
      case 'startFailed':
        if (isMoveSheetOpen(instance)) return;
        showToast(
          {
            title: t('disks.move.startFailed.title', { name }),
            description: t('disks.move.startFailed.hint'),
            tone: 'error',
            action: {
              label: t('disks.move.back'),
              onAction: () =>
                void client
                  .call('instance.moveDisk.back', { instance })
                  .then(() =>
                    showToast({ title: t('disks.move.backDone', { name }), tone: 'success' }),
                  )
                  .catch((error: unknown) => showError(error, { instanceId: instance })),
            },
          },
          LASTING,
        );
        return;
      case 'failed': {
        if (isMoveSheetOpen(instance)) return;
        const text = describeError(readError(outcome.error), currentLanguage());
        showToast(
          {
            title: text.title,
            description: text.hint,
            tone: 'error',
            action: moveAgain(instance),
          },
          LASTING,
        );
        return;
      }
      case 'cancelled':
        showToast({ title: t('disks.move.cancelled', { name }) });
        return;
    }
  };

  const told = ({ code, instance, params = {} }: Notice) => {
    const drive = diskName(params.path ?? '', t);
    // One account a line: names may hold any other character.
    const accounts = (params.accounts ?? '').split('\n').filter(Boolean);
    const names = format.list(accounts.map((name) => t('disks.leftover.name', { name })));
    switch (code) {
      case 'disk_move_unfinished': {
        const view = accountOf(instance);
        if (!view) return;
        const { id, name } = view.instance;
        showToast(
          {
            title: t('disks.move.unfinished', { name }),
            description: t('disks.move.unfinishedHint'),
            tone: 'warn',
            action: moveAgain(id),
          },
          LASTING,
        );
        return;
      }
      case 'disk_leftover':
        showToast(
          {
            title: t('disks.leftover.kept', { names, drive }),
            description: t('disks.leftover.keptHint'),
          },
          LASTING,
        );
        return;
      case 'disk_leftover_removed':
        showToast({
          title: t('disks.leftover.removed', {
            names,
            drive,
            size: format.bytes(Number(params.bytes ?? 0)),
          }),
          tone: 'success',
        });
        return;
      default:
        return;
    }
  };

  useDaemonEvents((event) => {
    if (event.event === 'instance.moveDisk.ended') ended(event.data);
    else if (event.event === 'notice') told(event.data);
  });
}
