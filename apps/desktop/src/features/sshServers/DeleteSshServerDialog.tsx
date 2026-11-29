import { useQueryClient } from '@tanstack/react-query';
import { Server, Trash, TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useRemoveSshServer } from '@/ipc/mutations';
import { useSshServers } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, SshServer } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import styles from './DeleteSshServerDialog.module.css';
import { jumpersOf, sshAddress } from './sshServer';

/**
 * A server others jump through can't go: the dialog lists them, each a way to its settings.
 * Any other server is deleted, with its secret, after a confirmation.
 */
export function DeleteSshServerDialog({ server, ...props }: ModalProps & { server: SshServer }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const queryClient = useQueryClient();
  const { data: servers } = useSshServers();
  const [error, setError] = useState<ApiError | null>(null);
  const remove = useRemoveSshServer({
    onSuccess: () => {
      props.onOpenChange(false);
      showToast({ title: t('sshServers.deleted', { name: server.name }), tone: 'success' });
    },
    onError: (failure) => {
      const apiError = toApiError(failure);
      setError(apiError);
      // Another server took it as its jump meanwhile: the fresh list turns this into the list.
      if (apiError.code === 'ssh_server_in_use') {
        void queryClient.invalidateQueries({ queryKey: queryKeys.sshServers });
      }
    },
  });
  const jumpers = jumpersOf(server.id, servers ?? []);

  if (jumpers.length > 0) {
    return (
      <AlertDialog
        {...props}
        icon={<TriangleAlert />}
        title={t('sshServers.inUseTitle', { name: server.name })}
        actions={(close) => (
          <Button variant="primary" onPress={close} autoFocus>
            {t('common.done')}
          </Button>
        )}
      >
        <p>{t('sshServers.inUseBody')}</p>
        <ul className={styles.servers}>
          {jumpers.map((jumper) => (
            <li key={jumper.id} className={styles.server}>
              <span className={styles.icon} aria-hidden="true">
                <Server />
              </span>
              <span className={styles.text}>
                <span className={styles.name}>{jumper.name}</span>
                <span className={styles.address}>{sshAddress(jumper)}</span>
              </span>
              <Link
                className={styles.link}
                onPress={() => {
                  props.onOpenChange(false);
                  dialogs.open({ kind: 'sshServerEditor', serverId: jumper.id });
                }}
              >
                {t('sshServers.editFor', { name: jumper.name })}
              </Link>
            </li>
          ))}
        </ul>
      </AlertDialog>
    );
  }

  return (
    <AlertDialog
      {...props}
      tone="danger"
      icon={<Trash />}
      title={t('sshServers.deleteTitle', { name: server.name })}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={remove.isPending}
            onPress={() => remove.mutate({ server: server.id })}
          >
            {t('common.delete')}
          </Button>
        </>
      )}
    >
      <p>{t(isWindows() ? 'sshServers.windows.deleteBody' : 'sshServers.deleteBody')}</p>
      {error && error.code !== 'ssh_server_in_use' && <ErrorNotice error={error} />}
    </AlertDialog>
  );
}
