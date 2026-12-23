import { Trash, TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import type { InstanceId, OldDisk } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';

/** Deleting what a move left behind before the daemon does it by itself. */
export function RemoveOldDialog({
  instance,
  oldDisk,
  ...props
}: ModalProps & { instance: InstanceId; oldDisk: OldDisk }) {
  const { t } = useTranslation();
  const format = useFormat();
  // The account's status forgets the files before the dialog has closed.
  const [{ bytes, canGoBack }] = useState(oldDisk);
  const size = format.bytes(bytes);
  const remove = useDaemonMutation('instance.moveDisk.removeOld', {
    onSuccess: () => {
      props.onOpenChange(false);
      showToast({ title: t('disks.old.deleted', { size }), tone: 'success' });
    },
  });
  const failure = remove.error ? toApiError(remove.error) : null;
  if (failure?.params?.reason === 'used_elsewhere') {
    return (
      <AlertDialog
        {...props}
        icon={<TriangleAlert />}
        title={t('disks.old.failed.title')}
        actions={(close) => (
          <Button key="close" autoFocus onPress={close}>
            {t('common.close')}
          </Button>
        )}
      >
        <p role="alert">{t('disks.old.failed.theirs')}</p>
      </AlertDialog>
    );
  }
  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<Trash />}
      title={t('disks.old.title', { size })}
      isDismissable={!remove.isPending}
      actions={(close) => (
        <>
          <Button autoFocus isDisabled={remove.isPending} onPress={close}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={remove.isPending}
            onPress={() => remove.mutate({ instance })}
          >
            {t('disks.old.delete')}
          </Button>
        </>
      )}
    >
      <p>{t(canGoBack ? 'disks.old.body' : 'disks.old.unused')}</p>
      {failure && (
        <ErrorNotice
          error={failure}
          instanceId={instance}
          {...(failure.code === 'internal' && {
            title: t('disks.old.failed.title'),
            hint: t('disks.old.failed.hint'),
          })}
        />
      )}
    </AlertDialog>
  );
}
