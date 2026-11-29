import { TriangleAlert } from 'lucide-react';
import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useInstances } from '@/ipc/queries';
import type { ApiError, InstanceId, InstanceView, SshAccess } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { StatusDot } from '@/ui/StatusDot';
import { Switch } from '@/ui/Switch';
import { showToast } from '@/ui/Toast';
import styles from './SshSettings.module.css';
import shared from './settings.module.css';
import { useSshAccess } from './useSshAccess';

const TONES = { disabled: 'off', stopped: 'off', ready: 'ok', error: 'danger' } as const;

/**
 * Lets other programs on this computer reach an account's Linux with plain `ssh claude1`.
 * One switch per account: turning it on writes the person's SSH settings and authorizes a
 * key of the account's own inside its Linux.
 */
export function SshSettings() {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const { data: instances } = useInstances();
  const accounts = instances ?? [];
  // Starting or stopping an account changes what the daemon answers.
  const revision = accounts.map((view) => `${view.instance.id}:${view.status.state.kind}`).join();
  const { list, setEnabled, test } = useSshAccess(revision);
  const [refused, setRefused] = useState<Record<InstanceId, ApiError>>({});
  const entries = new Map((list.data ?? []).map((entry) => [entry.instanceId, entry]));
  // Changes go one after another, as each rewrites the same SSH settings; every switch shows
  // the change asked of it at once, until its own save ends.
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const [wanted, setWanted] = useState<Record<InstanceId, boolean>>({});
  const isEnabled = (id: InstanceId) => wanted[id] ?? entries.get(id)?.enabled;
  const off = accounts.filter((view) => isEnabled(view.instance.id) === false);

  const save = (instance: InstanceId, enabled: boolean) => {
    setRefused(({ [instance]: _, ...rest }) => rest);
    setWanted((current) => ({ ...current, [instance]: enabled }));
    const run = () =>
      setEnabled
        .mutateAsync({ instance, enabled })
        .catch((failure) =>
          setRefused((current) => ({ ...current, [instance]: toApiError(failure) })),
        )
        .finally(() =>
          // A later change of the same account keeps showing until its own save ends.
          setWanted(({ [instance]: latest, ...rest }) =>
            latest === enabled ? rest : { ...rest, [instance]: latest as boolean },
          ),
        );
    queue.current = queue.current.then(run);
  };

  const change = (view: InstanceView, enabled: boolean) => save(view.instance.id, enabled);
  const enableAll = () => {
    for (const view of off) save(view.instance.id, true);
  };

  const runTest = (view: InstanceView, entry: SshAccess) =>
    test.mutate(view.instance.id, {
      onSuccess: (result) =>
        result.isReachable
          ? showToast({
              tone: 'success',
              title: t('settings.ssh.reachable', { command: entry.command }),
            })
          : showToast({
              tone: 'warn',
              title: t('settings.ssh.unreachable', { command: entry.command }),
              description: result.detail,
            }),
      onError: (failure) => showError(failure),
    });

  return (
    <div className={shared.stack}>
      <SettingsGroup
        title={t('settings.ssh.accounts')}
        description={t(isWindows() ? 'settings.ssh.windows.lead' : 'settings.ssh.lead')}
        footer={
          off.length > 1 ? (
            <Button size="small" onPress={enableAll}>
              {t('settings.ssh.enableAll')}
            </Button>
          ) : undefined
        }
      >
        {accounts.map((view) => {
          const entry = entries.get(view.instance.id);
          const problem = refused[view.instance.id] ?? entry?.problem;
          return (
            <div key={view.instance.id} className={styles.entry}>
              <SettingsRow
                label={
                  <span className={shared.accountLabel}>
                    <AccountAvatar instance={view.instance} />
                    <span className={styles.account}>
                      <span className={shared.accountName}>{view.instance.name}</span>
                      <Collapse isOpen={Boolean(entry?.enabled)}>
                        {entry && (
                          <code className={`${styles.command} selectable`}>{entry.command}</code>
                        )}
                      </Collapse>
                    </span>
                  </span>
                }
              >
                {entry?.enabled && (
                  <span className={styles.controls}>
                    <span className={styles.state} data-tone={TONES[entry.state]}>
                      <StatusDot tone={TONES[entry.state]} size="small" />
                      {t(`settings.ssh.states.${entry.state}`)}
                    </span>
                    <CopyButton
                      size="small"
                      label={t('settings.ssh.copy', { command: entry.command })}
                      onCopy={() => host.copyText(entry.command)}
                    />
                    <Button
                      size="small"
                      isPending={test.isPending && test.variables === view.instance.id}
                      isDisabled={entry.state !== 'ready'}
                      onPress={() => runTest(view, entry)}
                    >
                      {t('settings.ssh.test')}
                    </Button>
                  </span>
                )}
                <Switch
                  aria-label={t('settings.ssh.allow', { name: view.instance.name })}
                  isSelected={isEnabled(view.instance.id) ?? false}
                  isDisabled={!entry}
                  onChange={(enabled) => change(view, enabled)}
                />
              </SettingsRow>
              <Collapse isOpen={Boolean(problem)} className={styles.problem}>
                {problem && <ErrorNotice error={problem} instanceId={view.instance.id} />}
              </Collapse>
            </div>
          );
        })}
      </SettingsGroup>
      <ul className={styles.notes}>
        <li className={shared.warning}>
          <TriangleAlert aria-hidden="true" />
          {t('settings.ssh.risk')}
        </li>
        <li>{t('settings.ssh.stopped')}</li>
        <li>{t('settings.ssh.files')}</li>
      </ul>
    </div>
  );
}
