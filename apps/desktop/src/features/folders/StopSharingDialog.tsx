import { FolderX } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemonMutation } from '@/ipc/mutations';
import type { FolderView, InstanceView } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';

export function StopSharingDialog({
  folder,
  accounts,
  ...props
}: ModalProps & { folder: FolderView; accounts: InstanceView[] }) {
  const { t } = useTranslation();
  const format = useFormat();
  const windows = isWindows();
  const showError = useErrorToast();
  const name = baseName(folder.path);
  const names = accounts
    .filter((view) => folder.instances.includes(view.instance.id))
    .map((view) => view.instance.name);
  const remove = useDaemonMutation('folder.remove', {
    onSuccess: () => {
      props.onOpenChange(false);
      showToast({ title: t('folders.stopped', { name }), tone: 'success' });
    },
    onError: (error) => showError(error),
  });
  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<FolderX />}
      title={t('folders.stopSharingTitle', { name })}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={remove.isPending}
            onPress={() => remove.mutate({ id: folder.id })}
          >
            {t('folders.stopSharingConfirm')}
          </Button>
        </>
      )}
    >
      <p>
        {names.length > 0
          ? t(windows ? 'folders.windows.stopSharingBody' : 'folders.stopSharingBody', {
              accounts: format.list(names),
            })
          : t(windows ? 'folders.windows.stopSharingNobody' : 'folders.stopSharingNobody')}
      </p>
    </AlertDialog>
  );
}
