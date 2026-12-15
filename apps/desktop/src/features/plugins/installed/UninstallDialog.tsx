import { useMutation, useQueryClient } from '@tanstack/react-query';
import { Trash } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { Clipped } from '@/features/store/community/Clipped';
import { calmMarks } from '@/features/store/community/memberText';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { InstalledPlugin } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { pluginKeys } from './usePlugins';

/** Asks before uninstalling; the plugin's data is kept for a while, so it can come back. */
export function UninstallDialog({ plugin, ...props }: ModalProps & { plugin: InstalledPlugin }) {
  const { t } = useTranslation();
  const client = useDaemon();
  const cache = useQueryClient();
  const showError = useErrorToast();
  const refresh = () => cache.invalidateQueries({ queryKey: pluginKeys.list, exact: true });

  // The row, and this dialog with it, is gone by the time these run: they keep to the cache.
  const undo = () =>
    client
      .call('plugin.restore', { plugin: plugin.id })
      .then(() =>
        showToast({
          title: t('plugins.removed.restored', { name: calmMarks(plugin.name) }),
          tone: 'success',
        }),
      )
      .catch((error: unknown) => showError(error))
      .finally(refresh);
  const uninstall = useMutation({
    mutationFn: () => client.call('plugin.uninstall', { plugin: plugin.id }),
    onSuccess: () =>
      showToast({
        title: t('plugins.uninstall.done', { name: calmMarks(plugin.name) }),
        tone: 'success',
        action: { label: t('plugins.removed.restore'), onAction: () => void undo() },
      }),
    onError: (error) => showError(error),
    onSettled: refresh,
  });

  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<Trash />}
      title={<Clipped>{t('plugins.uninstall.title', { name: plugin.name })}</Clipped>}
      isDismissable={!uninstall.isPending}
      actions={(close) => (
        <>
          <Button autoFocus isDisabled={uninstall.isPending} onPress={close}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={uninstall.isPending}
            onPress={() => uninstall.mutate(undefined, { onSettled: close })}
          >
            {t('plugins.uninstall.confirm')}
          </Button>
        </>
      )}
    >
      {t('plugins.uninstall.message')}
    </AlertDialog>
  );
}
