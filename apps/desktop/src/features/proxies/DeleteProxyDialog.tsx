import { useQueryClient } from '@tanstack/react-query';
import { Route, Trash, TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import { useInstances, useProxies } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, ProxyServer } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import styles from './DeleteProxyDialog.module.css';
import { isLinkProxy } from './proxyLink';
import { directlyBehind } from './proxyRoute';

/**
 * A proxy in use can't be deleted: the dialog says which accounts use it and which proxies go
 * through it, and links to where each one can switch. An unused proxy is deleted after a
 * confirmation.
 */
export function DeleteProxyDialog({ proxy, ...props }: ModalProps & { proxy: ProxyServer }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const queryClient = useQueryClient();
  const { data: instances } = useInstances();
  const { data: proxies } = useProxies();
  const [error, setError] = useState<ApiError | null>(null);
  const remove = useDaemonMutation('proxy.delete', {
    onSuccess: () => {
      props.onOpenChange(false);
      showToast({ title: t('proxies.deleted', { name: proxy.name }), tone: 'success' });
    },
    onError: (failure) => {
      const apiError = toApiError(failure);
      setError(apiError);
      // Something took it up meanwhile: the fresh lists turn this into the in-use view.
      if (apiError.code === 'proxy_in_use') {
        void queryClient.invalidateQueries({ queryKey: queryKeys.instances });
        void queryClient.invalidateQueries({ queryKey: queryKeys.proxies });
      }
    },
  });
  const users = (instances ?? []).filter((view) => view.instance.proxyId === proxy.id);
  const passers = directlyBehind(proxy.id, proxies ?? []);

  if (users.length > 0 || passers.length > 0) {
    let body: string = t('proxies.inUseBody');
    if (users.length === 0) body = t('proxies.inUseBodyProxies');
    else if (passers.length > 0) body = t('proxies.inUseBodyBoth');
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
        <p>{body}</p>
        <ul className={styles.list}>
          {users.map((view) => (
            <li key={view.instance.id} className={styles.item}>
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
          {passers.map((passer) => (
            <li key={passer.id} className={styles.item}>
              <span className={styles.icon} aria-hidden="true">
                <Route />
              </span>
              <span className={styles.name}>{passer.name}</span>
              <Link
                className={styles.link}
                aria-label={t('proxies.changeName', { name: passer.name })}
                onPress={() => dialogs.open({ kind: 'proxyEditor', proxyId: passer.id })}
              >
                {t('proxies.change')}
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
      {isLinkProxy(proxy) ? (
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
