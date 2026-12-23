import { useDialogs } from '@/app/dialogs';
import { hushMoveEnd, troubleOf } from '@/features/accounts/disk/moveEnds';
import { isMoveSheetOpen } from '@/features/accounts/disk/openMoveSheets';
import type { DeskNoticePlace } from '@/ipc/types';
import { useAccountPage } from './useAccountPage';
import { useOnce } from './useOnce';

type Place = Extract<DeskNoticePlace, { kind: 'diskMove' }>;

/** An account's page once its sandbox moved, under the sheet that says what went wrong with it. */
export function DiskMovePlace({ instance, trouble }: Omit<Place, 'kind'>) {
  const dialogs = useDialogs();
  const view = useAccountPage(instance);
  useOnce(
    view
      ? () => {
          if (!trouble || isMoveSheetOpen(instance)) return;
          hushMoveEnd(instance);
          dialogs.open({
            kind: 'moveDisk',
            instanceId: instance,
            trouble: troubleOf(trouble),
          });
        }
      : null,
  );
  return null;
}
