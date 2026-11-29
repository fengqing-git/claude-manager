import { CircleCheck } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useSshServerMutation } from '@/ipc/mutations';
import { useSshServer } from '@/ipc/queries';
import type { ApiError, SshServer } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { SecureField } from '@/ui/SecureField';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { HostKeyCard } from './HostKeyCard';
import { PublicKeyBox } from './SshAuthFields';
import styles from './SshServerEditor.module.css';
import { pendingHostKey } from './sshServer';
import { isHostKeyError, useAcceptedHostKey, useSshTestResult, useSshTests } from './useSshTests';

/**
 * After adding a server with a generated key and no password: the public key to put on the
 * server, or a password to let the app put it there now.
 */
export function PublicKeyPanel({ server: created, ...props }: ModalProps & { server: SshServer }) {
  const { t } = useTranslation();
  const server = useSshServer(created.id) ?? created;
  const tests = useSshTests();
  const result = useSshTestResult(server);
  const accepted = useAcceptedHostKey(server.id);
  const [password, setPassword] = useState('');
  const [error, setError] = useState<ApiError | null>(null);
  const [isTrusting, setTrusting] = useState(false);
  const install = useSshServerMutation('sshServer.installKey', {
    onSuccess: (saved) => {
      props.onOpenChange(false);
      showToast({ title: t('sshServers.editor.installed', { name: saved.name }), tone: 'success' });
    },
    onError: (failure) => {
      const apiError = toApiError(failure);
      // The server was never recognized: its key is shown to compare before the password goes.
      if (isHostKeyError(apiError)) void tests.test(server);
      else setError(apiError);
    },
  });
  const pending = pendingHostKey(result, accepted);
  const publicKey = server.auth.kind === 'key' ? server.auth.publicKey : '';
  const submit = () => {
    setError(null);
    if (password) install.mutate({ server: server.id, password });
  };

  return (
    <Sheet
      {...props}
      title={t('sshServers.publicKey.title', { name: server.name })}
      leading={
        <span className={styles.doneIcon} aria-hidden="true">
          <CircleCheck />
        </span>
      }
      footer={(close) => (
        <Button variant="primary" onPress={close}>
          {t('common.done')}
        </Button>
      )}
    >
      <div className={styles.form}>
        <div className={styles.field}>
          <p className={styles.lead}>{t('sshServers.publicKey.body')}</p>
          <PublicKeyBox publicKey={publicKey} />
        </div>
        <form
          className={styles.install}
          onSubmit={(event) => {
            event.preventDefault();
            submit();
          }}
        >
          <SecureField
            label={t('sshServers.publicKey.orInstall')}
            placeholder={t('sshServers.editor.password')}
            value={password}
            onChange={(value) => {
              setPassword(value);
              setError(null);
            }}
          />
          <Button
            type="submit"
            isPending={install.isPending}
            isDisabled={!password || pending !== null}
          >
            {t('sshServers.publicKey.install')}
          </Button>
        </form>
        {pending && (
          <HostKeyCard
            key={pending.key}
            presented={pending}
            previous={server.hostKey}
            isPending={isTrusting}
            onCancel={() => tests.dismiss(server.id)}
            onTrust={async () => {
              setTrusting(true);
              await tests.trust(server, pending.key);
              setTrusting(false);
              submit();
            }}
          />
        )}
        {error && <ErrorNotice error={error} />}
      </div>
    </Sheet>
  );
}
