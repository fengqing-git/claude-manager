import { useQueryClient } from '@tanstack/react-query';
import { Trash, TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, ProxyServer } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import styles from './DeleteProxyDialog.module.css';
import { isLinkProtocol } from './proxyLink';

/**
 * A proxy in use can't be deleted: the dialog says which accounts use it and links to
 * where each one can switch. An unused proxy is deleted after a confirmation.
 */
export function DeleteProxyDialog({ proxy, ...props }: ModalProps & { proxy: ProxyServer }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const queryClient = useQueryClient();
  const { data: instances } = useInstances();
  const [error, setError] = useState<ApiError | null>(null);
  const remove = useDaemonMutation('proxy.delete', {
    onSuccess: () => {
      props.onOpenChange(false);
      showToast({ title: t('proxies.deleted', { name: proxy.name }), tone: 'success' });
    },
    onError: (failure) => {
      const apiError = toApiError(failure);
      setError(apiError);
      // An account took it up meanwhile: the fresh list turns this into the in-use view.
      if (apiError.code === 'proxy_in_use') {
        void queryClient.invalidateQueries({ queryKey: queryKeys.instances });
      }
    },
  });
  const users = (instances ?? []).filter((view) => view.instance.proxyId === proxy.id);

  if (users.length > 0) {
    return (
      <AlertDialog
        {...props}
        icon={<TriangleAlert />}
        title={t('proxies.inUseTitle', { name: proxy.name })}
        actions={(close) => (
          <Button variant="primary" onPress={close} autoFocus>
            {t('common.done')}
          </Button>
        )}
      >
        <p>{t('proxies.inUseBody')}</p>
        <ul className={styles.accounts}>
          {users.map((view) => (
            <li key={view.instance.id} className={styles.account}>
              <AccountAvatar instance={view.instance} />
              <span className={styles.name}>{view.instance.name}</span>
              <Link
                className={styles.link}
                onPress={() =>
                  dialogs.open({
                    kind: 'accountSettings',
                    instanceId: view.instance.id,
                    section: 'connection',
                  })
                }
              >
                {t('proxies.changeFor', { name: view.instance.name })}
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
      title={t('proxies.deleteTitle', { name: proxy.name })}
      actions={(close) => (
        <>
          <Button onPress={close} autoFocus>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={remove.isPending}
            onPress={() => remove.mutate({ id: proxy.id })}
          >
            {t('common.delete')}
          </Button>
        </>
      )}
    >
      {isLinkProtocol(proxy.protocol) ? (
        <p>{t(isWindows() ? 'proxies.windows.deleteBodyLink' : 'proxies.deleteBodyLink')}</p>
      ) : (
        proxy.hasCredentials && (
          <p>{t(isWindows() ? 'proxies.windows.deleteBody' : 'proxies.deleteBody')}</p>
        )
      )}
      {error && <ErrorNotice error={error} />}
    </AlertDialog>
  );
}
