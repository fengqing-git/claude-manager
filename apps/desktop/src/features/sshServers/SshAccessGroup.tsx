import { useTranslation } from 'react-i18next';
import { commandOf } from '@/features/accounts/accountStatus';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useInstances } from '@/ipc/queries';
import type { InstanceId } from '@/ipc/types';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import styles from './SshServerEditor.module.css';

/**
 * Which accounts' Claude may use the server: one switch each, and 「全部」. The footer says
 * plainly what turning one on allows.
 */
export function SshAccessGroup({
  title,
  value,
  onChange,
}: {
  title?: string;
  value: readonly InstanceId[];
  onChange: (accounts: InstanceId[]) => void;
}) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  const accounts = instances ?? [];
  if (accounts.length === 0) return null;
  const enabled = new Set(value);
  const all = accounts.every((view) => enabled.has(view.instance.id));
  return (
    <SettingsGroup
      title={title ?? t('sshServers.editor.access')}
      footer={t('sshServers.editor.accessWarning')}
    >
      {accounts.length > 1 && (
        <SettingsRow
          label={<span className={styles.allLabel}>{t('sshServers.editor.accessAll')}</span>}
        >
          <Switch
            aria-label={t('sshServers.editor.accessAllLabel')}
            isSelected={all}
            onChange={(on) => onChange(on ? accounts.map((view) => view.instance.id) : [])}
          />
        </SettingsRow>
      )}
      {accounts.map((view) => (
        <SettingsRow
          key={view.instance.id}
          label={
            <span className={styles.account}>
              <AccountAvatar instance={view.instance} />
              <span className={styles.accountName}>{view.instance.name}</span>
              <span className={styles.command}>{commandOf(view)}</span>
            </span>
          }
        >
          <Switch
            aria-label={t('sshServers.editor.accessToggle', { name: view.instance.name })}
            isSelected={enabled.has(view.instance.id)}
            onChange={(on) =>
              onChange(
                on ? [...value, view.instance.id] : value.filter((id) => id !== view.instance.id),
              )
            }
          />
        </SettingsRow>
      ))}
    </SettingsGroup>
  );
}
