import { HardDrive } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { diskName } from '@/i18n/diskText';
import type { DiskFolderCheck } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { PlaceWarnings } from './PlaceWarnings';

export interface PlaceConfirmDialogProps extends ModalProps {
  check: DiskFolderCheck;
  /** The choice is on its way: the dialog waits for it. */
  isPending: boolean;
  onConfirm: () => void;
}

/** What to know about a place before sandboxes go there. Leaving it changes nothing. */
export function PlaceConfirmDialog({
  check,
  isPending,
  onConfirm,
  ...props
}: PlaceConfirmDialogProps) {
  const { t } = useTranslation();
  const warningsId = useId();
  return (
    <AlertDialog
      {...props}
      icon={<HardDrive />}
      title={t('disks.confirm.title', { drive: diskName(check.path, t) })}
      describedBy={warningsId}
      isDismissable={!isPending}
      actions={(close) => (
        <>
          <Button onPress={close} isDisabled={isPending} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button variant="primary" isPending={isPending} onPress={onConfirm}>
            {t('disks.confirm.use')}
          </Button>
        </>
      )}
    >
      <div id={warningsId}>
        <PlaceWarnings check={check} />
      </div>
    </AlertDialog>
  );
}
