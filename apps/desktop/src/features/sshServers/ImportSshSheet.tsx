import { useQueryClient } from '@tanstack/react-query';
import { CircleAlert, CircleCheck, FileCog, ShieldCheck, ShieldQuestion } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import { upsertBy } from '@/ipc/events';
import { useDaemonMutation } from '@/ipc/mutations';
import { useInstances, useSshConfigHosts } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type {
  ApiError,
  InstanceId,
  SshConfigHost,
  SshConfigKeyState,
  SshImportResult,
  SshServer,
} from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { Chip, type ChipProps } from '@/ui/Chip';
import { EmptyState } from '@/ui/EmptyState';
import { SecureField } from '@/ui/SecureField';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { showToast } from '@/ui/Toast';
import styles from './ImportSshSheet.module.css';
import { SshAccessGroup } from './SshAccessGroup';
import { sshAddress } from './sshServer';

const KEY_TONES: Readonly<Record<SshConfigKeyState, ChipProps['variant']>> = {
  ready: 'ok',
  needsPassphrase: 'warn',
  none: 'neutral',
  unreadable: 'danger',
  unsupported: 'danger',
};

/** A host the app can register: new, and with a key it can read (or none, with a password). */
function isImportable(host: SshConfigHost): boolean {
  return host.existing === null && host.key !== 'unreadable' && host.key !== 'unsupported';
}

/** What a selected host still needs typed: its key's passphrase, or a password. */
function secretFor(host: SshConfigHost): 'passphrase' | 'password' | null {
  if (host.key === 'needsPassphrase') return 'passphrase';
  if (host.key === 'none') return 'password';
  return null;
}

/**
 * The hosts of `~/.ssh/config`, to register several at once: each with its key's state and
 * whether `known_hosts` already vouches for it. Afterwards, how each one went.
 */
export function ImportSshSheet(props: ModalProps) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const { data: hosts, error, refetch, isFetching } = useSshConfigHosts(props.isOpen);
  const { data: instances } = useInstances();
  const [picked, setPicked] = useState<Set<string> | null>(null);
  const [secrets, setSecrets] = useState<Record<string, string>>({});
  const [accounts, setAccounts] = useState<InstanceId[]>([]);
  const [submitted, setSubmitted] = useState(false);
  const [results, setResults] = useState<SshImportResult[] | null>(null);
  const [failure, setFailure] = useState<ApiError | null>(null);

  const list = hosts ?? [];
  const importable = list.filter(isImportable);
  // Ready hosts start checked; the ones that need something typed wait to be chosen.
  const selected =
    picked ?? new Set(importable.filter((host) => host.key === 'ready').map((host) => host.alias));
  const chosen = importable.filter((host) => selected.has(host.alias));
  const missing = chosen.filter((host) => secretFor(host) && !secrets[host.alias]);

  const run = useDaemonMutation('sshServer.import', {
    onSuccess: (answers) => {
      const added = answers.flatMap((answer) => (answer.server ? [answer.server] : []));
      queryClient.setQueryData<SshServer[]>(queryKeys.sshServers, (current) =>
        added.reduce((next, server) => upsertBy(next, server, (entry) => entry.id), current ?? []),
      );
      setResults(answers);
      if (added.length > 0) {
        showToast({
          title: t('sshServers.import.imported', { count: added.length }),
          tone: 'success',
        });
      }
    },
    onError: (cause) => setFailure(toApiError(cause)),
  });

  const toggle = (host: SshConfigHost, on: boolean) => {
    const next = new Set(selected);
    if (on) {
      next.add(host.alias);
      // A host behind a jump host of the same file brings that one along.
      const jump = list.find((other) => other.alias === host.jump);
      if (jump && isImportable(jump)) next.add(jump.alias);
    } else next.delete(host.alias);
    setPicked(next);
  };

  const submit = () => {
    setSubmitted(true);
    setFailure(null);
    if (chosen.length === 0 || missing.length > 0) return;
    run.mutate({
      hosts: chosen.map((host) => {
        const kind = secretFor(host);
        const secret = secrets[host.alias] || null;
        return {
          alias: host.alias,
          name: null,
          passphrase: kind === 'passphrase' ? secret : null,
          password: kind === 'password' ? secret : null,
        };
      }),
      accounts,
    });
  };

  const allChosen = importable.length > 0 && chosen.length === importable.length;

  if (results) {
    return (
      <Sheet
        {...props}
        title={t('sshServers.import.title')}
        description="~/.ssh/config"
        leading={
          <span className={styles.icon} aria-hidden="true">
            <FileCog />
          </span>
        }
        footer={(close) => (
          <Button variant="primary" onPress={close} autoFocus>
            {t('common.done')}
          </Button>
        )}
      >
        <ul className={styles.results} aria-label={t('sshServers.import.hosts')}>
          {results.map((result) => {
            const text = result.error && describeError(result.error, currentLanguage());
            return (
              <li key={result.alias} className={styles.result} data-ok={Boolean(result.server)}>
                <span className={styles.resultIcon} aria-hidden="true">
                  {result.server ? <CircleCheck /> : <CircleAlert />}
                </span>
                <span className={styles.resultText}>
                  <span className={styles.resultTitle}>
                    {result.server
                      ? t('sshServers.import.added', { name: result.server.name })
                      : result.alias}
                  </span>
                  <span className={styles.resultDetail}>
                    {result.server ? sshAddress(result.server) : text?.title}
                  </span>
                  {text?.hint && <span className={styles.resultHint}>{text.hint}</span>}
                </span>
              </li>
            );
          })}
        </ul>
      </Sheet>
    );
  }

  return (
    <Sheet
      {...props}
      title={t('sshServers.import.title')}
      description="~/.ssh/config"
      leading={
        <span className={styles.icon} aria-hidden="true">
          <FileCog />
        </span>
      }
      isDismissable={!run.isPending}
      footer={(close) => (
        <>
          {submitted && missing.length > 0 && (
            <p className={styles.footerNote} role="status">
              {t('sshServers.import.needsInput')}
            </p>
          )}
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            isPending={run.isPending}
            isDisabled={chosen.length === 0}
            onPress={submit}
          >
            {t('sshServers.import.submit', { count: chosen.length })}
          </Button>
        </>
      )}
    >
      {!hosts && isFetching && (
        <div className={styles.loading} role="status">
          <Spinner />
          <span>{t('sshServers.import.loading')}</span>
        </div>
      )}
      {error && !hosts && (
        <ErrorNotice
          error={toApiError(error)}
          title={t('sshServers.import.loadFailed')}
          retry={() => void refetch()}
        />
      )}
      {hosts && list.length === 0 && (
        <EmptyState icon={<FileCog />} title={t('sshServers.import.empty')} headingLevel={3} />
      )}
      {list.length > 0 && (
        <form
          className={styles.body}
          onSubmit={(event) => {
            event.preventDefault();
            submit();
          }}
        >
          {failure && <ErrorNotice error={failure} />}
          <div className={styles.listHeader}>
            <Checkbox
              isSelected={allChosen}
              isIndeterminate={chosen.length > 0 && !allChosen}
              isDisabled={importable.length === 0}
              onChange={(on) => setPicked(new Set(on ? importable.map((host) => host.alias) : []))}
            >
              {t('sshServers.import.selectAll')}
            </Checkbox>
          </div>
          <ul className={styles.hosts} aria-label={t('sshServers.import.hosts')}>
            {list.map((host) => {
              const canImport = isImportable(host);
              const isChosen = canImport && selected.has(host.alias);
              const kind = isChosen ? secretFor(host) : null;
              return (
                <li
                  key={host.alias}
                  className={styles.host}
                  data-disabled={!canImport || undefined}
                >
                  <div className={styles.hostLine}>
                    <Checkbox
                      className={styles.check}
                      isSelected={isChosen}
                      isDisabled={!canImport}
                      onChange={(on) => toggle(host, on)}
                    >
                      <span className={styles.hostText}>
                        <span className={styles.alias}>{host.alias}</span>
                        <span className={styles.address}>
                          {sshAddress(host)}
                          {host.jump && (
                            <span className={styles.via}>
                              {t('sshServers.import.via', { name: host.jump })}
                            </span>
                          )}
                        </span>
                      </span>
                    </Checkbox>
                    <span className={styles.facts}>
                      {host.existing ? (
                        <Chip>{t('sshServers.import.registered')}</Chip>
                      ) : (
                        <>
                          <Chip variant={KEY_TONES[host.key]}>
                            {t(`sshServers.import.key.${host.key}`)}
                          </Chip>
                          <span
                            className={styles.known}
                            data-known={host.knownHostKey ? true : undefined}
                          >
                            {host.knownHostKey ? (
                              <ShieldCheck aria-hidden="true" />
                            ) : (
                              <ShieldQuestion aria-hidden="true" />
                            )}
                            {t(
                              host.knownHostKey
                                ? 'sshServers.import.knownHost'
                                : 'sshServers.import.unknownHost',
                            )}
                          </span>
                        </>
                      )}
                    </span>
                  </div>
                  {kind && (
                    <div className={styles.secret}>
                      <SecureField
                        label={t(
                          kind === 'passphrase'
                            ? 'sshServers.import.passphrase'
                            : 'sshServers.import.password',
                          { alias: host.alias },
                        )}
                        value={secrets[host.alias] ?? ''}
                        onChange={(value) =>
                          setSecrets((current) => ({ ...current, [host.alias]: value }))
                        }
                        errorMessage={
                          submitted && !secrets[host.alias]
                            ? t(
                                kind === 'passphrase'
                                  ? 'sshServers.import.key.needsPassphrase'
                                  : 'sshServers.editor.errors.password',
                              )
                            : undefined
                        }
                      />
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
          {(instances ?? []).length > 0 && (
            <SshAccessGroup
              title={t('sshServers.import.accounts')}
              value={accounts}
              onChange={setAccounts}
            />
          )}
          <button type="submit" hidden />
        </form>
      )}
    </Sheet>
  );
}
