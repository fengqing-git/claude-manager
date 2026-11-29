import { Unplug } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useRemoveMcpServer } from '@/ipc/mutations';
import type { McpServer } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { vmSource } from './mcpServer';

export function RemoveMcpServerDialog({
  server,
  isDisabled,
  sourceAccount,
  ...props
}: ModalProps & { server: McpServer; isDisabled?: boolean; sourceAccount?: string }) {
  const { t } = useTranslation();
  const vm = vmSource(server);
  const showError = useErrorToast();
  const remove = useRemoveMcpServer({
    onSuccess: () => {
      props.onOpenChange(false);
      showToast({ title: t('mcp.removed', { name: server.name }), tone: 'success' });
    },
    onError: (error) => showError(error),
  });
  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<Unplug />}
      title={t('mcp.removeTitle', { name: server.name })}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={remove.isPending}
            isDisabled={isDisabled}
            onPress={() => remove.mutate({ server: server.id })}
          >
            {t('mcp.removeConfirm')}
          </Button>
        </>
      )}
    >
      {vm && (
        <p>
          {t(`mcp.vm.source.${vm.scope}`, { name: sourceAccount ?? vm.instance })}
          {vm.path && <> · {vm.path}</>}
        </p>
      )}
      <p>
        {t(
          vm?.scope === 'project'
            ? 'mcp.vm.removeProjectBody'
            : vm
              ? 'mcp.vm.removeBody'
              : 'mcp.removeBody',
        )}
      </p>
      {isDisabled && <p>{t('mcp.vm.offline')}</p>}
    </AlertDialog>
  );
}
